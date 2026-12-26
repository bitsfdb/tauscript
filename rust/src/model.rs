//! Symbol model across packages: classes, properties, functions, natives.
//!
//! `World` is immutable and shared between threads. Each thread works through
//! its own `Ctx`, which holds caches and the compiler's pending package edits.

use std::borrow::Cow;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::OnceLock;

use rustc_hash::FxHashMap;

use crate::par;
use crate::upk::{eq_lower, lower, Edits, Import, NameRef, Package, Reader, Res, NO_EDITS};

pub const SCRIPT_PACKAGES: [&str; 9] = [
    "Core",
    "Engine",
    "GFxUI",
    "AkAudio",
    "IpDrv",
    "OnlineSubsystemEOS",
    "OnlineSubsystemSteamworks",
    "ProjectX",
    "TAGame",
];

pub const CPF_OPTIONAL: u64 = 0x10;
pub const CPF_NET: u64 = 0x20;
pub const CPF_PARM: u64 = 0x80;
pub const CPF_OUT: u64 = 0x100;
pub const CPF_RETURN: u64 = 0x400;

pub const FUNC_FINAL: u64 = 0x1;
pub const FUNC_ITERATOR: u64 = 0x4;
pub const FUNC_LATENT: u64 = 0x8;
pub const FUNC_PREOPERATOR: u64 = 0x10;
pub const FUNC_NET: u64 = 0x40;
pub const FUNC_SIMULATED: u64 = 0x100;
pub const FUNC_EXEC: u64 = 0x200;
pub const FUNC_NATIVE: u64 = 0x400;
pub const FUNC_EVENT: u64 = 0x800;
pub const FUNC_OPERATOR: u64 = 0x1000;
pub const FUNC_STATIC: u64 = 0x2000;
pub const FUNC_DELEGATE: u64 = 0x100000;

/// An export (index > 0), or an import no loaded package provides (index < 0).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ObjId {
    pub pkg: u8,
    pub index: i32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Unknown,
    Void,
    Object,
    Interface,
    Class,
    Struct,
    Array,
    Byte,
    Int,
    Bool,
    Float,
    Str,
    Name,
    QWord,
    SQWord,
    Delegate,
    Map,
}

impl Kind {
    pub fn text(self) -> &'static str {
        match self {
            Kind::Unknown => "unknown",
            Kind::Void => "void",
            Kind::Object => "object",
            Kind::Interface => "interface",
            Kind::Class => "class",
            Kind::Struct => "struct",
            Kind::Array => "array",
            Kind::Byte => "byte",
            Kind::Int => "int",
            Kind::Bool => "bool",
            Kind::Float => "float",
            Kind::Str => "string",
            Kind::Name => "name",
            Kind::QWord => "qword",
            Kind::SQWord => "sqword",
            Kind::Delegate => "delegate",
            Kind::Map => "map",
        }
    }
}

/// Metaclass of an object.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cls {
    Class,
    ScriptStruct,
    State,
    Function,
    Const,
    Prop(Kind),
    Other,
}

impl Cls {
    fn parse(s: &str) -> Cls {
        let Some(p) = s.strip_suffix("Property") else {
            return match s {
                "Class" => Cls::Class,
                "ScriptStruct" => Cls::ScriptStruct,
                "State" => Cls::State,
                "Function" => Cls::Function,
                "Const" => Cls::Const,
                _ => Cls::Other,
            };
        };
        Cls::Prop(match p {
            "Byte" => Kind::Byte,
            "Int" => Kind::Int,
            "Bool" => Kind::Bool,
            "Float" => Kind::Float,
            "Str" => Kind::Str,
            "Name" => Kind::Name,
            "QWord" => Kind::QWord,
            "SQWord" => Kind::SQWord,
            "Delegate" => Kind::Delegate,
            "Map" => Kind::Map,
            "Object" | "Component" => Kind::Object,
            "Interface" => Kind::Interface,
            "Class" => Kind::Class,
            "Struct" => Kind::Struct,
            "Array" => Kind::Array,
            _ => Kind::Unknown,
        })
    }

    pub fn is_prop(self) -> bool {
        matches!(self, Cls::Prop(_))
    }
}

#[derive(Clone, Copy)]
pub struct StructInfo {
    pub children: i32,
    pub script_mem: i32,
    pub script_disk: usize,
    pub script_off: usize,
    pub native: u16,
    pub precedence: u8,
    pub func_flags: u64,
    pub friendly: Option<NameRef>,
}

fn parse_struct(d: &[u8], cls: Cls) -> Option<StructInfo> {
    if d.len() < 48 {
        return None;
    }
    let mut r = Reader::new(d, if cls == Cls::Class { 12 } else { 20 });
    r.i32()?;
    let children = r.i32()?;
    r.raw(12)?;
    let script_mem = r.i32()?;
    let script_disk = usize::try_from(r.i32()?).ok()?;
    let script_off = r.p;
    let mut s = StructInfo {
        children,
        script_mem,
        script_disk,
        script_off,
        native: 0,
        precedence: 0,
        func_flags: 0,
        friendly: None,
    };
    if cls == Cls::Function {
        r.raw(script_disk)?;
        s.native = r.u16()?;
        s.precedence = r.u8()?;
        s.func_flags = r.u64()?;
        if s.func_flags & FUNC_NET != 0 {
            r.u16()?;
        }
        s.friendly = Some(r.name()?);
    }
    Some(s)
}

#[derive(Clone, Copy)]
pub struct PropInfo {
    pub flags: u64,
    pub kind: Kind,
    pub reference: i32,
    /// The class limit of a `class<X>` property.
    pub limit: i32,
}

fn parse_prop(d: &[u8], kind: Kind) -> Option<PropInfo> {
    let mut r = Reader::new(d, 20);
    let flags = r.u64()?;
    r.raw(12)?;
    if flags & CPF_NET != 0 {
        r.u16()?;
    }
    r.skip_fstring()?;
    let mut p = PropInfo { flags, kind, reference: 0, limit: 0 };
    match kind {
        Kind::Object | Kind::Interface => p.reference = r.i32()?,
        Kind::Class => {
            p.reference = r.i32()?;
            r.raw(8)?;
            p.limit = r.i32()?;
        }
        Kind::Struct | Kind::Array | Kind::Byte | Kind::Delegate => p.reference = r.i32().unwrap_or(0),
        _ => {}
    }
    Some(p)
}

/// All script packages of an installation.
pub struct World {
    pub pkgs: Vec<Package>,
    natives: OnceLock<Natives>,
    cache: Option<PathBuf>,
}

pub struct Natives {
    /// In the order they were found.
    pub list: Vec<(u16, ObjId)>,
    by_index: FxHashMap<u16, ObjId>,
}

impl World {
    pub fn load(dir: &Path, use_cache: bool) -> Res<World> {
        let paths: Vec<PathBuf> =
            SCRIPT_PACKAGES.iter().map(|n| dir.join(format!("{n}.upk"))).filter(|p| p.exists()).collect();
        if paths.is_empty() {
            return Err(format!("no script packages (Core.upk, TAGame.upk, ...) in {}", dir.display()));
        }
        // Largest file first, so one big package does not finish alone at the end.
        let mut order: Vec<usize> = (0..paths.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(paths[i].metadata().map_or(0, |m| m.len())));
        let loaded = par::map(paths.len(), |k| {
            let p = Package::open(&paths[order[k]])?;
            p.index_exports();
            Ok::<_, String>(p)
        });
        let mut slots: Vec<Option<Package>> = paths.iter().map(|_| None).collect();
        for (k, p) in loaded.into_iter().enumerate() {
            slots[order[k]] = Some(p?);
        }
        let cache = if use_cache { cache_file(dir) } else { None };
        Ok(World { pkgs: slots.into_iter().flatten().collect(), natives: OnceLock::new(), cache })
    }

    pub fn package(&self, name: &str) -> Option<u8> {
        self.pkgs.iter().position(|p| p.short == name).map(|i| i as u8)
    }

    /// First export with this path in package load order, ignoring case.
    pub fn find(&self, path: &str) -> Option<ObjId> {
        self.pkgs
            .iter()
            .enumerate()
            .find_map(|(i, p)| p.find_export(path).map(|index| ObjId { pkg: i as u8, index }))
    }

    pub fn cls(&self, o: ObjId) -> Cls {
        Cls::parse(&self.pkgs[o.pkg as usize].obj_class(&NO_EDITS, o.index))
    }

    pub fn data(&self, o: ObjId) -> Cow<'_, [u8]> {
        let p = &self.pkgs[o.pkg as usize];
        p.export(o.index).map_or(Cow::Borrowed(&[]), |e| p.export_data(e))
    }

    pub fn struct_info(&self, o: ObjId) -> Option<StructInfo> {
        if o.index <= 0 {
            return None;
        }
        match self.cls(o) {
            c @ (Cls::Class | Cls::ScriptStruct | Cls::State | Cls::Function) => parse_struct(&self.data(o), c),
            _ => None,
        }
    }

    pub fn has_script(&self, o: ObjId) -> bool {
        self.struct_info(o).is_some_and(|s| s.script_disk > 0)
    }

    pub fn script(&self, o: ObjId) -> Vec<u8> {
        let Some(s) = self.struct_info(o) else { return Vec::new() };
        let d = self.data(o);
        d[s.script_off..(s.script_off + s.script_disk).min(d.len())].to_vec()
    }

    pub fn path(&self, o: ObjId) -> String {
        self.pkgs[o.pkg as usize].obj_path(&NO_EDITS, o.index)
    }

    /// Exports of a package that hold bytecode.
    pub fn scripts(&self, pkg: u8, states: bool) -> Vec<ObjId> {
        (1..=self.pkgs[pkg as usize].exports.len() as i32)
            .map(|index| ObjId { pkg, index })
            .filter(|&o| match self.cls(o) {
                Cls::Function => true,
                Cls::State => states,
                _ => false,
            })
            .filter(|&o| self.has_script(o))
            .collect()
    }

    /// Decompress packages in parallel, for work that reads all of them.
    pub fn preload(&self, pkgs: impl Iterator<Item = usize>) {
        let jobs: Vec<(usize, usize)> = pkgs.flat_map(|p| (0..self.pkgs[p].chunk_count()).map(move |c| (p, c))).collect();
        par::map(jobs.len(), |i| self.pkgs[jobs[i].0].preload_chunk(jobs[i].1));
    }

    // ---------------------------------------------------------- natives

    /// Functions with a native index. Finding them reads every function in the
    /// game, so the list is cached on disk until a package changes.
    pub fn natives(&self) -> &Natives {
        self.natives.get_or_init(|| {
            let key = self.fingerprint();
            let list = self.read_cache(&key).unwrap_or_else(|| {
                let list = self.scan_natives();
                self.write_cache(&key, &list);
                list
            });
            Natives { by_index: list.iter().copied().collect(), list }
        })
    }

    pub fn native(&self, idx: u32) -> Option<ObjId> {
        self.natives().by_index.get(&u16::try_from(idx).ok()?).copied()
    }

    fn scan_natives(&self) -> Vec<(u16, ObjId)> {
        self.preload(0..self.pkgs.len());
        let mut list: Vec<(u16, ObjId)> = Vec::new();
        let mut seen = FxHashMap::default();
        for (p, pk) in self.pkgs.iter().enumerate() {
            for index in 1..=pk.exports.len() as i32 {
                let o = ObjId { pkg: p as u8, index };
                if self.cls(o) != Cls::Function {
                    continue;
                }
                let native = self.struct_info(o).map_or(0, |s| s.native);
                if native != 0 && !seen.contains_key(&native) && self.find(&self.path(o)) == Some(o) {
                    seen.insert(native, ());
                    list.push((native, o));
                }
            }
        }
        list
    }

    fn fingerprint(&self) -> String {
        let mut s = String::from("tauscript natives 1\n");
        for p in &self.pkgs {
            let mtime = p.path.metadata().and_then(|m| m.modified()).ok();
            let t = mtime.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
            let h = p.summary_bytes().iter().fold(0u64, |h, &b| (h.rotate_left(5) ^ b as u64).wrapping_mul(0x517c_c1b7_2722_0a95));
            s += &format!("{} {} {t} {h:x}\n", p.short, p.file_len);
        }
        s + "--\n"
    }

    fn read_cache(&self, key: &str) -> Option<Vec<(u16, ObjId)>> {
        let text = std::fs::read_to_string(self.cache.as_ref()?).ok()?;
        let body = text.strip_prefix(key)?.strip_suffix("end\n")?;
        body.lines()
            .map(|l| {
                let mut f = l.split(' ');
                let native = f.next()?.parse().ok()?;
                let o = ObjId { pkg: f.next()?.parse().ok()?, index: f.next()?.parse().ok()? };
                self.pkgs.get(o.pkg as usize)?.export(o.index)?;
                Some((native, o))
            })
            .collect()
    }

    /// Best effort: without a cache the next run is only slower.
    fn write_cache(&self, key: &str, list: &[(u16, ObjId)]) {
        let Some(path) = &self.cache else { return };
        let mut s = key.to_string();
        for (n, o) in list {
            s += &format!("{n} {} {}\n", o.pkg, o.index);
        }
        s += "end\n";
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        let _ = path.parent().map(std::fs::create_dir_all);
        if std::fs::write(&tmp, s).and_then(|_| std::fs::rename(&tmp, path)).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

fn cache_file(dir: &Path) -> Option<PathBuf> {
    let var = |n: &str| std::env::var_os(n).filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = var("TAUSCRIPT_CACHE")
        .or_else(|| var("LOCALAPPDATA").filter(|_| cfg!(windows)).map(|p| p.join("tauscript")))
        .or_else(|| var("XDG_CACHE_HOME").map(|p| p.join("tauscript")))
        .or_else(|| var("HOME").map(|p| p.join(".cache/tauscript")))?;
    let dir = dir.canonicalize().ok()?;
    let h = dir.to_string_lossy().bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    Some(base.join(format!("natives-{h:016x}.txt")))
}

// -------------------------------------------------------------------- types

/// Type of an expression. For arrays, `obj` is the element property.
#[derive(Clone, Copy)]
pub struct Type {
    pub kind: Kind,
    pub obj: Option<ObjId>,
}

pub const UNKNOWN: Type = Type { kind: Kind::Unknown, obj: None };

pub fn ty(kind: Kind) -> Type {
    Type { kind, obj: None }
}

pub struct Params {
    pub list: Vec<ObjId>,
    pub ret: Option<ObjId>,
}

/// Lower-case member name -> object.
pub type Members = FxHashMap<Box<str>, ObjId>;

pub struct Operator {
    pub index: u16,
    pub func: ObjId,
    pub prefix: bool,
    pub params: Vec<Type>,
}

#[derive(Default)]
struct ImportMaps {
    /// Import paths, with and without the package name.
    any: FxHashMap<String, i32>,
    full: FxHashMap<String, i32>,
}

struct PkgState {
    edits: RefCell<Edits>,
    resolved: RefCell<FxHashMap<i32, Option<ObjId>>>,
    imports: RefCell<Option<ImportMaps>>,
    refs: RefCell<FxHashMap<ObjId, i32>>,
}

pub struct Ctx<'w> {
    pub w: &'w World,
    state: Vec<PkgState>,
    props: RefCell<FxHashMap<ObjId, Option<PropInfo>>>,
    params: RefCell<FxHashMap<ObjId, Rc<Params>>>,
    members: RefCell<FxHashMap<ObjId, Rc<Members>>>,
    operators: RefCell<Option<Rc<FxHashMap<String, Vec<Operator>>>>>,
    core_structs: RefCell<FxHashMap<&'static str, Option<ObjId>>>,
}

impl<'w> Ctx<'w> {
    pub fn new(w: &'w World) -> Self {
        let state = |_| PkgState {
            edits: RefCell::new(Edits::new()),
            resolved: Default::default(),
            imports: Default::default(),
            refs: Default::default(),
        };
        Ctx {
            w,
            state: w.pkgs.iter().map(state).collect(),
            props: Default::default(),
            params: Default::default(),
            members: Default::default(),
            operators: Default::default(),
            core_structs: Default::default(),
        }
    }

    pub fn pkg(&self, p: u8) -> &'w Package {
        &self.w.pkgs[p as usize]
    }

    pub fn edits(&self, p: u8) -> std::cell::Ref<'_, Edits> {
        self.state[p as usize].edits.borrow()
    }

    pub fn name(&self, o: ObjId) -> Cow<'w, str> {
        self.pkg(o.pkg).obj_name(&self.edits(o.pkg), o.index)
    }

    pub fn path(&self, o: ObjId) -> String {
        self.ref_path(o.pkg, o.index)
    }

    pub fn ref_path(&self, p: u8, r: i32) -> String {
        self.pkg(p).obj_path(&self.edits(p), r)
    }

    pub fn cls_name(&self, o: ObjId) -> Cow<'w, str> {
        self.pkg(o.pkg).obj_class(&self.edits(o.pkg), o.index)
    }

    pub fn cls(&self, o: ObjId) -> Cls {
        Cls::parse(&self.cls_name(o))
    }

    pub fn fname(&self, p: u8, n: NameRef) -> Cow<'w, str> {
        self.pkg(p).fname(&self.edits(p), n)
    }

    pub fn outer(&self, o: ObjId) -> Option<ObjId> {
        let outer = if o.index > 0 {
            self.pkg(o.pkg).export(o.index)?.outer
        } else {
            self.pkg(o.pkg).import(&self.edits(o.pkg), o.index)?.outer
        };
        self.resolve(o.pkg, outer)
    }

    /// Package-local reference -> object, following imports into other packages.
    pub fn resolve(&self, p: u8, r: i32) -> Option<ObjId> {
        if r == 0 {
            return None;
        }
        if r > 0 {
            return self.pkg(p).export(r).map(|_| ObjId { pkg: p, index: r });
        }
        if let Some(&o) = self.state[p as usize].resolved.borrow().get(&r) {
            return o;
        }
        self.pkg(p).import(&self.edits(p), r)?;
        let path = self.ref_path(p, r);
        let o = self.find_qualified(&path).or(Some(ObjId { pkg: p, index: r }));
        self.state[p as usize].resolved.borrow_mut().insert(r, o);
        o
    }

    /// Find a path that may start with a package name.
    pub fn find_qualified(&self, path: &str) -> Option<ObjId> {
        self.w.find(path).or_else(|| {
            let (pkg, rest) = path.split_once('.')?;
            self.w.package(pkg)?;
            self.w.find(rest)
        })
    }

    /// `Object.<name>`, for the built-in structs.
    pub fn core_struct(&self, name: &'static str) -> Option<ObjId> {
        *self.core_structs.borrow_mut().entry(name).or_insert_with(|| self.w.find(&format!("Object.{name}")))
    }

    pub fn prop(&self, o: ObjId) -> Option<PropInfo> {
        if o.index <= 0 {
            return None;
        }
        if let Some(p) = self.props.borrow().get(&o) {
            return *p;
        }
        let p = match self.cls(o) {
            Cls::Prop(k) => parse_prop(&self.w.data(o), k),
            _ => None,
        };
        self.props.borrow_mut().insert(o, p);
        p
    }

    pub fn children(&self, o: ObjId) -> Vec<ObjId> {
        let mut out = Vec::new();
        let mut c = self.w.struct_info(o).map_or(0, |s| s.children);
        while c != 0 && out.len() < 100_000 {
            let Some(co) = self.resolve(o.pkg, c).filter(|c| c.index > 0) else { break };
            out.push(co);
            let at = if self.cls(co) == Cls::Class { 4 } else { 12 };
            let Some(next) = Reader::new(&self.w.data(co), at).i32() else { break };
            c = next;
        }
        out
    }

    pub fn super_of(&self, o: ObjId) -> Option<ObjId> {
        let e = self.pkg(o.pkg).export(o.index)?;
        self.resolve(o.pkg, e.super_index)
    }

    pub fn params(&self, f: ObjId) -> Rc<Params> {
        if let Some(p) = self.params.borrow().get(&f) {
            return p.clone();
        }
        let mut p = Params { list: Vec::new(), ret: None };
        for c in self.children(f) {
            match self.prop(c) {
                Some(i) if i.flags & CPF_PARM == 0 => {}
                Some(i) if i.flags & CPF_RETURN != 0 => p.ret = Some(c),
                Some(_) => p.list.push(c),
                None => {}
            }
        }
        let p = Rc::new(p);
        self.params.borrow_mut().insert(f, p.clone());
        p
    }

    /// Members of a class, struct or state, including inherited ones.
    pub fn members(&self, o: ObjId) -> Rc<Members> {
        if let Some(m) = self.members.borrow().get(&o) {
            return m.clone();
        }
        let mut m = Members::default();
        let mut at = Some(o);
        for _ in 0..64 {
            let Some(o) = at else { break };
            for c in self.children(o) {
                m.entry(lower(&self.name(c)).into()).or_insert(c);
            }
            at = self.super_of(o);
        }
        let m = Rc::new(m);
        self.members.borrow_mut().insert(o, m.clone());
        m
    }

    pub fn member(&self, o: Option<ObjId>, name: &str) -> Option<ObjId> {
        self.members(o?).get(lower(name).as_str()).copied()
    }

    pub fn prop_type(&self, p: Option<ObjId>) -> Type {
        let Some((p, i)) = p.and_then(|p| Some((p, self.prop(p)?))) else { return UNKNOWN };
        let obj = match i.kind {
            Kind::Object | Kind::Interface | Kind::Struct | Kind::Array | Kind::Byte => self.resolve(p.pkg, i.reference),
            Kind::Class => self.resolve(p.pkg, i.limit),
            _ => None,
        };
        Type { kind: i.kind, obj }
    }

    pub fn return_type(&self, f: Option<ObjId>) -> Type {
        let Some(f) = f else { return UNKNOWN };
        match self.params(f).ret {
            Some(r) => self.prop_type(Some(r)),
            None => ty(Kind::Void),
        }
    }

    /// The function a delegate property is declared with.
    pub fn delegate_func(&self, p: ObjId) -> Option<ObjId> {
        self.resolve(p.pkg, self.prop(p)?.reference)
    }

    pub fn type_name(&self, p: ObjId) -> String {
        let cls = self.cls_name(p);
        let Some(i) = self.prop(p) else { return lower(&cls.replace("Property", "")) };
        let named = |r: i32, default: &str| match self.resolve(p.pkg, r) {
            Some(o) => self.name(o).into_owned(),
            None => default.to_string(),
        };
        match i.kind {
            Kind::Object => named(i.reference, "Object"),
            Kind::Interface => named(i.reference, "Interface"),
            Kind::Struct => named(i.reference, "struct"),
            Kind::Byte => named(i.reference, "byte"),
            Kind::Class if i.limit != 0 => format!("class<{}>", named(i.limit, "")),
            Kind::Delegate if i.reference != 0 => format!("delegate<{}>", named(i.reference, "")),
            Kind::Array => match self.resolve(p.pkg, i.reference) {
                Some(inner) => format!("array<{}>", self.type_name(inner)),
                None => "array".into(),
            },
            Kind::Unknown => cls.into_owned(),
            k => k.text().into(),
        }
    }

    /// Native operator functions by symbol.
    pub fn operators(&self) -> Rc<FxHashMap<String, Vec<Operator>>> {
        if let Some(t) = &*self.operators.borrow() {
            return t.clone();
        }
        let mut t: FxHashMap<String, Vec<Operator>> = FxHashMap::default();
        for &(index, func) in &self.w.natives().list {
            let Some(s) = self.w.struct_info(func).filter(|s| s.func_flags & FUNC_OPERATOR != 0) else { continue };
            let Some(sym) = s.friendly else { continue };
            let params = self.params(func).list.iter().map(|&p| self.prop_type(Some(p))).collect();
            let op = Operator { index, func, prefix: s.func_flags & FUNC_PREOPERATOR != 0, params };
            t.entry(self.fname(func.pkg, sym).into_owned()).or_default().push(op);
        }
        let t = Rc::new(t);
        *self.operators.borrow_mut() = Some(t.clone());
        t
    }

    // ---------------------------------------------------- package edits

    pub fn find_name(&self, p: u8, s: &str) -> Option<i32> {
        self.pkg(p).find_name(&self.edits(p), s)
    }

    pub fn add_name(&self, p: u8, s: &str) -> i32 {
        self.pkg(p).add_name(&mut self.state[p as usize].edits.borrow_mut(), s)
    }

    fn with_imports<T>(&self, p: u8, f: impl FnOnce(&mut ImportMaps) -> T) -> T {
        let mut slot = self.state[p as usize].imports.borrow_mut();
        let maps = slot.get_or_insert_with(|| {
            let mut m = ImportMaps::default();
            let n = self.pkg(p).imports.len() + self.edits(p).imports.len();
            for i in 1..=n as i32 {
                m.insert(lower(&self.ref_path(p, -i)), -i);
            }
            m
        });
        f(maps)
    }

    /// Reference to an import by path, with or without its package name.
    pub fn find_import(&self, p: u8, path: &str) -> Option<i32> {
        self.with_imports(p, |m| m.any.get(lower(path).as_str()).copied())
    }

    /// Reference to an object from package `p`, or None if it needs an import.
    pub fn find_ref(&self, p: u8, o: ObjId) -> Option<i32> {
        if o.pkg == p {
            return Some(o.index);
        }
        if let Some(&r) = self.state[p as usize].refs.borrow().get(&o) {
            return Some(r);
        }
        let path = self.path(o);
        let r = self
            .find_import(p, &path)
            .or_else(|| self.find_import(p, &format!("{}.{path}", self.pkg(o.pkg).short)))?;
        self.state[p as usize].refs.borrow_mut().insert(o, r);
        Some(r)
    }

    /// Import an object, along with any of its outers that are missing.
    pub fn add_import_chain(&self, p: u8, obj: ObjId) -> i32 {
        let mut chain = vec![obj];
        while let Some(o) = self.outer(chain[chain.len() - 1]).filter(|_| chain.len() < 64) {
            chain.push(o);
        }
        let known = |path: &str| {
            self.pkg(p).find_export(path).or_else(|| self.with_imports(p, |m| m.full.get(lower(path).as_str()).copied()))
        };
        let mut path = self.pkg(obj.pkg).short.clone();
        let mut outer = known(&path).unwrap_or_else(|| self.add_import(p, "Core", "Package", 0, &path));
        for &o in chain.iter().rev() {
            let name = self.name(o);
            path = format!("{path}.{name}");
            outer = known(&path).unwrap_or_else(|| {
                let cls = self.cls_name(o);
                let class = self.w.find(&cls).filter(|&c| self.cls(c) == Cls::Class);
                let class_pkg = class.map_or("Core", |c| &self.pkg(c.pkg).short);
                self.add_import(p, class_pkg, &cls, outer, &name)
            });
        }
        outer
    }

    fn add_import(&self, p: u8, class_package: &str, class_name: &str, outer: i32, name: &str) -> i32 {
        let pk = self.pkg(p);
        let n = pk.imports.len() + self.edits(p).imports.len();
        let same = |r: &i32| {
            let ed = self.edits(p);
            let im = *pk.import(&ed, *r).unwrap();
            im.outer == outer && eq_lower(&pk.fname(&ed, im.name), name) && eq_lower(&pk.fname(&ed, im.class_name), class_name)
        };
        if let Some(r) = (1..=n as i32).map(|i| -i).find(same) {
            return r;
        }
        let add = |s: &str| NameRef { idx: self.add_name(p, s), num: 0 };
        let im = Import { class_package: add(class_package), class_name: add(class_name), outer, name: add(name) };
        self.state[p as usize].edits.borrow_mut().imports.push(im);
        let r = -(n as i32 + 1);
        let path = lower(&self.ref_path(p, r));
        self.with_imports(p, |m| m.insert(path, r));
        r
    }
}

impl ImportMaps {
    fn insert(&mut self, path: String, r: i32) {
        if let Some((_, rest)) = path.split_once('.') {
            // The full path is entered first, so it wins over a same-named suffix.
            self.any.entry(path.clone()).or_insert(r);
            self.any.entry(rest.to_string()).or_insert(r);
        } else {
            self.any.entry(path.clone()).or_insert(r);
        }
        self.full.entry(path).or_insert(r);
    }
}
