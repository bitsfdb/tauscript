//! Self-checking source printer.
//!
//! Every node's text is compiled again and compared with the original bytes.
//! Text that would not reproduce them is replaced by the fallback syntax.

use std::fmt::Write;
use std::rc::Rc;

use rustc_hash::FxHashMap;

use crate::bytecode::*;
use crate::compiler::{Parser, Scope, Slot};
use crate::lexer::{escape, K};
use crate::model::*;
use crate::opcodes::*;
use crate::pyfmt::fmt_float;
use crate::upk::{NameRef, Res};

fn is_ident(s: &str) -> bool {
    let b = s.as_bytes();
    b.first().is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_') && b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_')
}

fn quote_name(s: &str) -> String {
    format!("'{}'", escape(s.encode_utf16(), b'\''))
}

#[derive(Clone, Copy, Default)]
pub struct Stats {
    pub nodes: u64,
    /// Nodes printed in fallback form.
    pub universal: u64,
}

pub struct Decompiled {
    pub text: String,
    pub stats: Stats,
    /// Range of the body, between the braces.
    pub body: std::ops::Range<usize>,
}

pub fn decompile(cx: &Ctx, func: ObjId) -> Res<Decompiled> {
    let script = cx.w.script(func);
    let stmts = decode(&script).map_err(|e| format!("{}: {e}", cx.path(func)))?;
    let mut labels = FxHashMap::default();
    for s in &stmts {
        collect_targets(s, &mut labels);
    }
    let mut d = Printer {
        cx,
        s: Scope::new(cx, func, false),
        script: &script,
        by_label: labels.iter().map(|(&v, l)| (l.clone(), v)).collect(),
        labels,
        stats: Stats::default(),
        memo: FxHashMap::default(),
    };
    let mut text = header(cx, func);
    text += "\n{\n";
    let start = text.len() - 1;
    let ends = stmts.last().is_some_and(|s| s.is(END_OF_SCRIPT));
    let body = &stmts[..stmts.len() - ends as usize];
    for s in body {
        if let Some(l) = u16::try_from(s.mem).ok().and_then(|m| d.labels.get(&m)) {
            let _ = writeln!(text, "{l}:");
        }
        let t = d.stmt(s);
        let _ = writeln!(text, "    {t}");
    }
    if let Some(l) = stmts.last().filter(|_| ends).and_then(|s| d.labels.get(&u16::try_from(s.mem).ok()?)) {
        let _ = writeln!(text, "{l}:");
    } else if body.is_empty() {
        text.push('\n');
    }
    let body = start..text.len();
    text += "}\n";
    Ok(Decompiled { text, stats: d.stats, body })
}

fn collect_targets(n: &Node, out: &mut FxHashMap<u16, String>) {
    for o in &n.ops {
        match o {
            Op::J(Jump::Abs(v)) | Op::C(Jump::Abs(v), Some(_)) => {
                out.entry(*v).or_insert_with(|| format!("L_{v:04X}"));
            }
            _ => {}
        }
    }
    n.for_children(&mut |c| collect_targets(c, out));
}

/// Comment lines describing the declaration, then `function Path`.
fn header(cx: &Ctx, f: ObjId) -> String {
    let path = cx.path(f);
    if cx.cls(f) != Cls::Function {
        return format!("\n{} {path}", if cx.cls(f) == Cls::State { "state" } else { "function" });
    }
    let Some(st) = cx.w.struct_info(f) else { return format!("\nfunction {path}") };
    let params = cx.params(f);
    let mut flags: Vec<String> = [
        (FUNC_STATIC, "static"),
        (FUNC_FINAL, "final"),
        (FUNC_NATIVE, "native"),
        (FUNC_SIMULATED, "simulated"),
        (FUNC_EVENT, "event"),
        (FUNC_EXEC, "exec"),
        (FUNC_ITERATOR, "iterator"),
        (FUNC_LATENT, "latent"),
        (FUNC_DELEGATE, "delegate"),
        (FUNC_OPERATOR, "operator"),
    ]
    .iter()
    .filter(|(bit, _)| st.func_flags & bit != 0)
    .map(|(_, n)| n.to_string())
    .collect();
    if st.native != 0 {
        flags.push(format!("native({})", st.native));
    }
    let list: Vec<String> = params.list.iter().map(|&p| param_text(cx, p, "optional ", "out ")).collect();
    let ret = params.ret.map_or(String::new(), |r| cx.type_name(r) + " ");
    let sig = format!("// {} {ret}{}({})", flags.join(" "), cx.name(f), list.join(", "));
    let mut out = sig.replace("//  ", "// ");
    for c in cx.children(f) {
        if cx.prop(c).is_some_and(|i| i.flags & CPF_PARM == 0) {
            let _ = write!(out, "\n//   local {} {};", cx.type_name(c), cx.name(c));
        }
    }
    let _ = write!(out, "\n// flags=0x{:X} mem={} disk={}\nfunction {path}", st.func_flags, st.script_mem, st.script_disk);
    out
}

pub fn param_text(cx: &Ctx, p: ObjId, optional: &str, out: &str) -> String {
    let flags = cx.prop(p).map_or(0, |i| i.flags);
    let q = |bit, s| if flags & bit != 0 { s } else { "" };
    format!("{}{}{} {}", q(CPF_OPTIONAL, optional), q(CPF_OUT, out), cx.type_name(p), cx.name(p))
}

struct Printer<'c, 'w, 'x> {
    cx: &'c Ctx<'w>,
    s: Scope<'c, 'w>,
    script: &'x [u8],
    labels: FxHashMap<u16, String>,
    by_label: FxHashMap<String, u16>,
    stats: Stats,
    /// Finished text by node address and slot. Candidates that fail their check
    /// share their operands' text with the next one instead of printing it again.
    memo: FxHashMap<(usize, Slot), (Rc<str>, Stats)>,
}

/// Offer a candidate text: return it if it compiles back to the node.
macro_rules! offer {
    ($d:expr, $n:expr, $slot:expr, $text:expr) => {
        let text = $text;
        match $slot {
            None => return Some(text),
            Some(slot) => {
                if $d.check(&text, $n, slot) {
                    return Some(text);
                }
            }
        }
    };
}

impl Printer<'_, '_, '_> {
    fn label(&self, j: &Jump) -> String {
        match j {
            Jump::Abs(v) => self.labels.get(v).cloned().unwrap_or_else(|| v.to_string()),
            Jump::Label(l) => l.to_string(),
        }
    }

    fn stmt(&mut self, n: &Node) -> String {
        match n.token() {
            Some(0x06) => {
                let Op::J(j) = &n.ops[0] else { unreachable!() };
                return format!("goto {};", self.label(j));
            }
            Some(0x07) => {
                let Op::J(j) = &n.ops[0] else { unreachable!() };
                return format!("ifnot ({}) goto {};", self.expr(n.e(1), Slot::Value), self.label(j));
            }
            Some(0x04) => {
                let e = n.e(0);
                if e.is(0x0B) {
                    return "return;".into();
                }
                if e.is(0x3A) {
                    let ret = self.s.params(self.s.func).ret;
                    if ret.is_some() && self.s.reference(ret) == Ok(e.r(0)) {
                        return "return implicit;".into();
                    }
                }
                return format!("return {};", self.expr(e, Slot::Value));
            }
            Some(0x08) => return "stop;".into(),
            Some(0x31) => return "iternext;".into(),
            Some(0x30) => return "iterpop;".into(),
            Some(0x0A) => {
                let t = match &n.ops[0] {
                    Op::C(j, Some(e)) => format!("case ({}) next {};", self.expr(e, Slot::Plain), self.label(j)),
                    _ => "case default;".into(),
                };
                if self.check(&t, n, Slot::Stmt) {
                    return t;
                }
            }
            Some(0x47) => {
                let t = format!("defaultparm({});", self.expr(n.e(1), Slot::Value));
                if self.check(&t, n, Slot::Stmt) {
                    return t;
                }
            }
            Some(0x2F) => {
                let Op::J(j) = &n.ops[1] else { unreachable!() };
                let t = format!("foreach {} until {};", self.expr(n.e(0), Slot::Value), self.label(j));
                if self.check(&t, n, Slot::Stmt) {
                    return t;
                }
            }
            _ => {}
        }
        format!("{};", self.expr(n, Slot::Stmt))
    }

    /// Whether the text compiles to exactly the node's bytes.
    fn check(&self, text: &str, n: &Node, slot: Slot) -> bool {
        let compile = || -> Res<bool> {
            let mut p = Parser::new(&self.s, text)?;
            let e = if slot != Slot::Stmt {
                let e = p.expression()?;
                self.s.finish(e, slot)
            } else if text.ends_with(';') {
                p.statement()?
            } else {
                p.expression()?
            };
            if !p.at(K::Eof) {
                return Ok(false);
            }
            let mut a = Assembler::default();
            a.node(&e)?;
            for (pos, label) in std::mem::take(&mut a.patches) {
                let Some(&v) = self.by_label.get(label) else { return Ok(false) };
                a.patch(pos, v as usize)?;
            }
            Ok(a.out == self.script[n.disk as usize..n.disk_end as usize])
        };
        compile().unwrap_or(false)
    }

    fn expr(&mut self, n: &Node, slot: Slot) -> Rc<str> {
        let key = (n as *const Node as usize, slot);
        if let Some((t, s)) = self.memo.get(&key) {
            // Counted as often as it is asked for, so totals match the Python version.
            self.stats.nodes += s.nodes;
            self.stats.universal += s.universal;
            return t.clone();
        }
        let before = self.stats;
        let t: Rc<str> = self.expr_new(n, slot).into();
        let used = Stats {
            nodes: self.stats.nodes - before.nodes,
            universal: self.stats.universal - before.universal,
        };
        self.memo.insert(key, (t.clone(), used));
        t
    }

    fn expr_new(&mut self, n: &Node, slot: Slot) -> String {
        self.stats.nodes += 1;
        if n.is(0x5E) {
            let inner = n.e(0);
            let islot = if slot == Slot::LValue { slot } else { Slot::Plain };
            let t = self.expr(inner, islot);
            if slot == Slot::Value && self.s.chain_has_context(inner) {
                return t.to_string();
            }
            return format!("rv({t})");
        }
        if slot == Slot::Value && self.s.chain_has_context(n) {
            return format!("raw({})", self.expr(n, Slot::Plain));
        }
        if let Some(t) = self.sugar(n, slot, Some(slot)) {
            return t;
        }
        self.stats.universal += 1;
        let t = self.universal(n, true);
        if self.check(&t, n, slot) {
            return t;
        }
        self.universal(n, false)
    }

    // -------------------------------------------------- fallback syntax

    fn ref_text(&self, r: i32) -> String {
        if r == 0 {
            return "@None".into();
        }
        let path = self.cx.ref_path(self.s.pkg, r);
        let o = self.s.by_path(&path);
        if o.is_none() || self.s.reference(o) != Ok(r) {
            return format!("@#{r}");
        }
        if path.split('.').all(is_ident) {
            format!("@{path}")
        } else {
            format!("@{}", quote_name(&path))
        }
    }

    fn name_text(&self, n: NameRef) -> String {
        let s = quote_name(&self.entry(n).unwrap_or_default());
        if n.num != 0 {
            format!("{s}#{}", n.num)
        } else {
            s
        }
    }

    /// The name table entry, without a number.
    fn entry(&self, n: NameRef) -> Option<String> {
        self.cx.pkg(self.s.pkg).name_entry(&crate::upk::NO_EDITS, n.idx).map(|s| s.into_owned())
    }

    /// The name, if it can be written as a bare identifier.
    fn plain_name(&self, n: NameRef) -> Option<String> {
        self.entry(n).filter(|s| n.num == 0 && !s.is_empty())
    }

    fn list(&mut self, v: &[Node]) -> String {
        let v: Vec<_> = v.iter().map(|x| self.expr(x, Slot::Plain)).collect();
        v.join(", ")
    }

    fn universal(&mut self, n: &Node, auto: bool) -> String {
        if let Some(i) = n.native {
            return format!("#Native{i}({})", self.list(n.args(0)));
        }
        let mut t = format!("#{}", token(n.tok).unwrap().0);
        if let Some(s) = n.sub {
            let _ = write!(t, ".{}", array_op(s).unwrap().0);
        }
        let mut sep = '(';
        for o in &n.ops {
            if matches!(o, Op::T | Op::V) {
                continue;
            }
            t.push(sep);
            if sep == ',' {
                t.push(' ');
            }
            sep = ',';
            t += &self.operand(o, auto);
        }
        if sep == '(' {
            t.push('(');
        }
        t.push(')');
        t
    }

    fn operand(&mut self, o: &Op, auto: bool) -> String {
        match o {
            Op::E(n) => self.expr(n, Slot::Plain).to_string(),
            Op::R(r) => self.ref_text(*r),
            Op::N(n) => self.name_text(*n),
            Op::B(v) => v.to_string(),
            Op::W(v) => v.to_string(),
            Op::I(v) => v.to_string(),
            Op::Q(v) => v.to_string(),
            Op::S(Some(v)) if !auto => v.to_string(),
            Op::S(_) => "_".into(),
            Op::J(j) => self.label(j),
            Op::F(v) => fmt_float(*v),
            Op::Z(s) => ansi_text(s),
            Op::U(s) => wide_text(s),
            Op::P(v) => format!("[{}]", self.list(v)),
            Op::C(_, None) => "(default)".into(),
            Op::C(j, Some(e)) => format!("({}, {})", self.label(j), self.expr(e, Slot::Plain)),
            Op::L(v) => {
                let v: Vec<_> = v.iter().map(|(n, off)| format!("({}, {off})", self.name_text(*n))).collect();
                format!("[{}]", v.join(", "))
            }
            Op::T | Op::V => String::new(),
        }
    }

    // -------------------------------------------------- readable syntax

    fn args_text(&mut self, args: &[Node], params: &[ObjId]) -> String {
        let mut out = String::new();
        for (i, a) in args.iter().enumerate() {
            if i > 0 {
                out += ", ";
            }
            if a.is(0x48) {
                out.push('_');
            } else {
                out += &self.expr(a, self.s.arg_slot(params, i));
            }
        }
        out
    }

    fn call(&mut self, prefix: &str, args: &[Node], params: &[ObjId]) -> String {
        format!("{prefix}({})", self.args_text(args, params))
    }

    /// An operand of an operator, in parentheses if it needs them.
    fn paren(&mut self, n: &Node, slot: Slot) -> String {
        let t = self.expr(n, slot);
        let operator = n
            .native
            .and_then(|i| self.cx.w.native(i))
            .and_then(|f| self.cx.w.struct_info(f))
            .is_some_and(|s| s.func_flags & FUNC_OPERATOR != 0);
        if operator || t.starts_with('-') || (t.contains(' ') && !t.starts_with('#') && !t.starts_with('"')) {
            format!("({t})")
        } else {
            t.to_string()
        }
    }

    fn native_sugar(&mut self, n: &Node, idx: u32, check: Option<Slot>) -> Option<String> {
        let f = self.cx.w.native(idx)?;
        let st = self.cx.w.struct_info(f)?;
        let params = self.cx.params(f);
        let args = n.args(0);
        let name = self.cx.name(f);
        let sym = st.friendly.map(|s| self.cx.fname(f.pkg, s)).filter(|s| !s.is_empty() && !is_ident(s));
        if let Some(sym) = sym.filter(|_| st.func_flags & FUNC_OPERATOR != 0) {
            match args {
                [a, b] => {
                    let mut b = b;
                    if b.is(0x18) && matches!(&*name, "AndAnd_BoolBool" | "OrOr_BoolBool") {
                        b = b.e(1);
                    }
                    let (sa, sb) = (self.s.arg_slot(&params.list, 0), self.s.arg_slot(&params.list, 1));
                    offer!(self, n, check, format!("{} {sym} {}", self.paren(a, sa), self.paren(b, sb)));
                }
                [a] => {
                    let sa = self.s.arg_slot(&params.list, 0);
                    if st.func_flags & FUNC_PREOPERATOR != 0 {
                        offer!(self, n, check, format!("{sym}{}", self.paren(a, sa)));
                        offer!(self, n, check, format!("{sym}({})", self.expr(a, sa)));
                    } else {
                        offer!(self, n, check, format!("{}{sym}", self.paren(a, sa)));
                    }
                }
                _ => {}
            }
        }
        offer!(self, n, check, self.call(&name, args, &params.list));
        None
    }

    /// Readable text for a node. With `check` None the first candidate is
    /// returned untested.
    fn sugar(&mut self, n: &Node, slot: Slot, check: Option<Slot>) -> Option<String> {
        let Some(t) = n.token() else { return self.native_sugar(n, n.native.unwrap(), check) };
        let cx = self.cx;
        let text = match t {
            0x01 | 0x2B | 0x46 | 0x29 => cx.name(self.s.obj(n.r(0))?).into_owned(),
            0x02 => format!("default.{}", cx.name(self.s.obj(n.r(0))?)),
            0x2D => {
                if let Some(r) = self.raw_text(n.e(0), slot) {
                    offer!(self, n, check, r);
                }
                self.expr(n.e(0), Slot::Plain).to_string()
            }
            0x0F | 0x14 | 0x44 => {
                format!("{} = {}", self.expr(n.e(0), Slot::LValue), self.expr(n.e(1), Slot::Value))
            }
            0x52 => format!("{} += {}", self.expr(n.e(0), Slot::Value), self.expr(n.e(1), Slot::Value)),
            0x51 => format!("{} -= {}", self.expr(n.e(0), Slot::Value), self.expr(n.e(1), Slot::Value)),
            0x49 => self.plain_name(n.n(0))?,
            0x43 if n.r(1) == 0 => self.plain_name(n.n(0))?,
            0x42 => {
                let p = self.s.obj(n.r(1))?;
                let params = cx.delegate_func(p).map(|f| cx.params(f));
                self.call(&cx.name(p), n.args(3), params.as_ref().map_or(&[], |p| &p.list))
            }
            0x25 => "0".into(),
            0x26 => "1".into(),
            0x2C => n.b(0).to_string(),
            0x1D => {
                let Op::I(v) = n.ops[0] else { unreachable!() };
                offer!(self, n, check, v.to_string());
                format!("{v}i")
            }
            0x24 => format!("{}b", n.b(0)),
            0x59 | 0x60 => {
                let Op::Q(v) = n.ops[0] else { unreachable!() };
                format!("{v}{}", if t == 0x59 { 'q' } else { 's' })
            }
            0x1E | 0x1F | 0x34 | 0x21 => self.operand(&n.ops[0], true),
            0x27 => "true".into(),
            0x28 => "false".into(),
            0x2A => "None".into(),
            0x17 => "self".into(),
            0x0B => "nothing".into(),
            0x3F => "emptydelegate".into(),
            0x23 | 0x22 => {
                let v: Vec<_> = n.ops.iter().map(|o| self.operand(o, true)).collect();
                format!("{}({})", if t == 0x23 { "vect" } else { "rot" }, v.join(", "))
            }
            0x20 => {
                let o = self.s.obj(n.r(0))?;
                format!("{}{}", cx.cls_name(o), quote_name(&cx.ref_path(self.s.pkg, n.r(0))))
            }
            0x1C => {
                let f = self.s.obj(n.r(0))?;
                let params = self.s.func_params(Some(f));
                offer!(self, n, check, self.call(&cx.name(f), n.args(1), &params.list));
                self.call(&self.ref_text(n.r(0)), n.args(1), &params.list)
            }
            0x1B => {
                let nm = self.plain_name(n.n(0))?;
                let params = self.s.func_params(self.s.lookup(&nm));
                offer!(self, n, check, self.call(&nm, n.args(1), &params.list));
                self.call(&format!("virtual {nm}"), n.args(1), &params.list)
            }
            0x37 => {
                let nm = self.entry(n.n(0))?;
                self.call(&format!("global.{nm}"), n.args(1), &[])
            }
            0x19 | 0x12 => {
                let (obj, field) = (n.e(1), n.e(5));
                let mut base = self.expr(if obj.is(0x4A) { obj.e(0) } else { obj }, Slot::Plain).to_string();
                let bare = matches!(
                    obj.token(),
                    Some(
                        0x01 | 0x2B | 0x46 | 0x29 | 0x17 | 0x19 | 0x12 | 0x20 | 0x5E | 0x35 | 0x57 | 0x1A | 0x2D | 0x02
                            | 0x1C | 0x1B
                    )
                );
                if !bare {
                    base = format!("({base})");
                }
                base += if n.b(0) != 0 { "?." } else { "." };
                if let Some(f) = self.field_text(field, obj) {
                    offer!(self, n, check, format!("{base}{f}"));
                }
                format!("{base}{}", self.qualified_field(field)?)
            }
            0x35 => {
                let base = self.expr(n.e(4), if slot == Slot::LValue { slot } else { Slot::Plain });
                format!("{base}.{}", cx.name(self.s.obj(n.r(0))?))
            }
            0x57 if n.sub == Some(0) => {
                format!("{}[{}]", self.expr(n.e(2), Slot::Plain), self.expr(n.e(1), Slot::Value))
            }
            0x57 if n.sub == Some(1) => format!("{}.Length", self.expr(n.e(0), Slot::Plain)),
            0x1A => format!("{}[{}]", self.expr(n.e(1), Slot::Plain), self.expr(n.e(0), Slot::Value)),
            0x2E => {
                let o = self.s.obj(n.r(0))?;
                format!("{}({})", cx.name(o), self.expr(n.e(1), Slot::Value))
            }
            0x38 => format!("{}({})", cast(n.b(0))?.1, self.expr(n.e(1), Slot::Value)),
            0x45 => format!(
                "({}) ? {} : {}",
                self.expr(n.e(0), Slot::Value),
                self.paren(n.e(2), Slot::Value),
                self.paren(n.e(4), Slot::Value)
            ),
            0x04 => format!("return {}", self.expr(n.e(0), Slot::Value)),
            _ => return None,
        };
        offer!(self, n, check, text);
        None
    }

    /// Text of a variable under a BoolVariable token, which the compiler adds back.
    fn raw_text(&mut self, n: &Node, slot: Slot) -> Option<String> {
        match n.token()? {
            0x01 | 0x2B | 0x46 | 0x29 | 0x02 | 0x35 | 0x19 | 0x12 => self.sugar(n, slot, None),
            _ => None,
        }
    }

    fn qualified_field(&mut self, field: &Node) -> Option<String> {
        let field = if field.is(0x2D) { field.e(0) } else { field };
        match field.token()? {
            0x01 => Some(self.ref_text(field.r(0))),
            0x1C => {
                let params = self.s.func_params(self.s.obj(field.r(0)));
                Some(self.call(&self.ref_text(field.r(0)), field.args(1), &params.list))
            }
            _ => None,
        }
    }

    fn field_text(&mut self, field: &Node, obj: &Node) -> Option<String> {
        let cx = self.cx;
        let Some(t) = field.token() else {
            let f = cx.w.native(field.native.unwrap())?;
            return Some(self.call(&cx.name(f), field.args(0), &cx.params(f).list));
        };
        match t {
            0x01 | 0x02 => Some(cx.name(self.s.obj(field.r(0))?).into_owned()),
            0x2D => self.field_text(field.e(0), obj),
            0x1B => {
                let nm = self.entry(field.n(0))?;
                let bt = self.s.type_of(obj);
                let cls = bt.obj.filter(|_| matches!(bt.kind, Kind::Object | Kind::Interface | Kind::Class));
                let params = self.s.func_params(cx.member(cls, &nm));
                Some(self.call(&nm, field.args(1), &params.list))
            }
            0x1C => {
                let f = self.s.obj(field.r(0))?;
                Some(self.call(&cx.name(f), field.args(1), &cx.params(f).list))
            }
            _ => None,
        }
    }
}

fn ansi_text(s: &[u8]) -> String {
    format!("\"{}\"", escape(s.iter().map(|&b| b as u16), b'"'))
}

fn wide_text(s: &[u16]) -> String {
    format!("u\"{}\"", escape(s.iter().copied(), b'"'))
}
