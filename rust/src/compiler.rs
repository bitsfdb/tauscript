//! Parser, scope and type resolution for `.tas` source.
//!
//! Lookups that can add a name or import happen in the order the source reads,
//! because that order decides the layout of the package tables.

use std::borrow::Cow;
use std::rc::Rc;

use rustc_hash::FxHashMap;

use crate::bytecode::*;
use crate::lexer::{tokenize, Tok, Val, K};
use crate::model::*;
use crate::opcodes::*;
use crate::upk::{lower, NameRef, Res};

/// How a finished expression is used, which decides implicit wrapping.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Slot {
    Value,
    LValue,
    Stmt,
    /// Containers, fallback operands and unwrapped reads.
    Plain,
}

/// What one function or state can see.
pub struct Scope<'c, 'w> {
    pub cx: &'c Ctx<'w>,
    pub func: ObjId,
    pub pkg: u8,
    state: Option<ObjId>,
    pub cls: Option<ObjId>,
    locals: FxHashMap<String, ObjId>,
    is_native: bool,
    allow_add: bool,
    ops: Rc<FxHashMap<String, Vec<Operator>>>,
}

const NO_FUNC: Params = Params { list: Vec::new(), ret: None };

impl<'c, 'w> Scope<'c, 'w> {
    pub fn new(cx: &'c Ctx<'w>, func: ObjId, allow_add: bool) -> Self {
        let mut s = Scope {
            cx,
            func,
            pkg: func.pkg,
            state: None,
            cls: None,
            locals: FxHashMap::default(),
            is_native: cx.w.struct_info(func).is_some_and(|s| s.func_flags & FUNC_NATIVE != 0),
            allow_add,
            ops: cx.operators(),
        };
        let mut o = cx.outer(func);
        for _ in 0..64 {
            let Some(at) = o else { break };
            match cx.cls(at) {
                Cls::State if s.state.is_none() => s.state = Some(at),
                Cls::Class => {
                    s.cls = Some(at);
                    break;
                }
                _ => {}
            }
            o = cx.outer(at);
        }
        for c in cx.children(func) {
            if cx.cls(c).is_prop() {
                s.locals.entry(lower(&cx.name(c))).or_insert(c);
            }
        }
        s
    }

    pub fn obj(&self, r: i32) -> Option<ObjId> {
        self.cx.resolve(self.pkg, r)
    }

    pub fn reference(&self, o: Option<ObjId>) -> Res<i32> {
        let Some(o) = o else { return Ok(0) };
        match self.cx.find_ref(self.pkg, o) {
            Some(r) => Ok(r),
            None if self.allow_add => Ok(self.cx.add_import_chain(self.pkg, o)),
            None => Err(format!("object {} is not imported by this package", self.cx.path(o))),
        }
    }

    pub fn by_path(&self, path: &str) -> Option<ObjId> {
        if let Some(n) = path.strip_prefix('#') {
            return self.obj(n.parse().ok()?);
        }
        if let Some(index) = self.cx.pkg(self.pkg).find_export(path) {
            return Some(ObjId { pkg: self.pkg, index });
        }
        if let Some(r) = self.cx.find_import(self.pkg, path) {
            return self.obj(r);
        }
        self.cx.find_qualified(path)
    }

    pub fn lookup(&self, name: &str) -> Option<ObjId> {
        self.locals
            .get(&lower(name))
            .copied()
            .or_else(|| self.cx.member(self.state, name))
            .or_else(|| self.cx.member(self.cls, name))
    }

    pub fn params(&self, f: ObjId) -> Rc<Params> {
        self.cx.params(f)
    }

    /// Parameters if this is a function, otherwise none.
    pub fn func_params(&self, f: Option<ObjId>) -> Rc<Params> {
        match f {
            Some(f) if self.cx.cls(f) == Cls::Function => self.params(f),
            _ => Rc::new(NO_FUNC),
        }
    }

    pub fn is_out(&self, p: ObjId) -> bool {
        self.cx.prop(p).is_some_and(|i| i.flags & CPF_OUT != 0)
    }

    pub fn arg_slot(&self, params: &[ObjId], i: usize) -> Slot {
        if params.get(i).is_some_and(|&p| self.is_out(p)) {
            Slot::LValue
        } else {
            Slot::Value
        }
    }

    fn describe(&self, t: Type) -> String {
        match t.obj {
            Some(o) => format!("{}<{}>", t.kind.text(), self.cx.name(o)),
            None => t.kind.text().into(),
        }
    }

    // ------------------------------------------------------------ types

    pub fn type_of(&self, n: &Node) -> Type {
        let cx = self.cx;
        let obj_type = |kind, obj| Type { kind, obj };
        let Some(t) = n.token() else { return cx.return_type(cx.w.native(n.native.unwrap())) };
        match t {
            0x01 | 0x02 | 0x03 | 0x29 | 0x2B | 0x46 | 0x35 => cx.prop_type(self.obj(n.r(0))),
            0x2D => ty(Kind::Bool),
            0x5E | 0x4A | 0x58 => self.type_of(n.e(0)),
            0x19 | 0x12 => self.type_of(n.e(5)),
            0x1D | 0x25 | 0x26 | 0x2C | 0x55 => ty(Kind::Int),
            0x24 => ty(Kind::Byte),
            0x1E => ty(Kind::Float),
            0x1F | 0x34 | 0x5C => ty(Kind::Str),
            0x21 => ty(Kind::Name),
            0x27 | 0x28 | 0x32 | 0x33 | 0x3B..=0x3E => ty(Kind::Bool),
            0x59 => ty(Kind::QWord),
            0x60 => ty(Kind::SQWord),
            0x23 => obj_type(Kind::Struct, cx.core_struct("Vector")),
            0x22 => obj_type(Kind::Struct, cx.core_struct("Rotator")),
            0x17 => obj_type(Kind::Object, self.cls),
            0x2A => ty(Kind::Object),
            0x20 => match self.obj(n.r(0)) {
                Some(o) if cx.cls(o) == Cls::Class => obj_type(Kind::Class, Some(o)),
                o => obj_type(Kind::Object, o.and_then(|o| cx.w.find(&cx.cls_name(o)))),
            },
            0x2E => obj_type(Kind::Object, self.obj(n.r(0))),
            0x4B => obj_type(Kind::Interface, self.obj(n.r(0))),
            0x13 => obj_type(Kind::Class, self.obj(n.r(0))),
            0x1C => cx.return_type(self.obj(n.r(0))),
            0x1B | 0x37 => {
                let f = self.lookup(&cx.fname(self.pkg, n.n(0)));
                cx.return_type(f.filter(|&f| cx.cls(f) == Cls::Function))
            }
            0x1A => cx.prop_type(self.base_prop(n.e(1))),
            0x57 => match n.sub {
                Some(0) => match self.type_of(n.e(2)) {
                    Type { kind: Kind::Array, obj } => cx.prop_type(obj),
                    _ => UNKNOWN,
                },
                Some(1) => ty(Kind::Int),
                _ => UNKNOWN,
            },
            0x45 => self.type_of(n.e(2)),
            0x38 => match cast(n.b(0)).map(|c| c.1) {
                Some("vector") => obj_type(Kind::Struct, cx.core_struct("Vector")),
                Some("rotator") => obj_type(Kind::Struct, cx.core_struct("Rotator")),
                Some("byte") => ty(Kind::Byte),
                Some("int") => ty(Kind::Int),
                Some("bool") => ty(Kind::Bool),
                Some("float") => ty(Kind::Float),
                Some("string") => ty(Kind::Str),
                Some("name") => ty(Kind::Name),
                Some("qword") => ty(Kind::QWord),
                Some("sqword") => ty(Kind::SQWord),
                Some("object") => ty(Kind::Object),
                _ => UNKNOWN,
            },
            0x49 | 0x43 => ty(Kind::Delegate),
            0x11 => obj_type(Kind::Object, if n.e(3).is(0x20) { self.obj(n.e(3).r(0)) } else { None }),
            0x56 => self.type_of(n.e(1)),
            _ => UNKNOWN,
        }
    }

    fn base_prop(&self, n: &Node) -> Option<ObjId> {
        match n.token()? {
            0x5E | 0x2D => self.base_prop(n.e(0)),
            0x01 | 0x02 | 0x03 | 0x2B | 0x46 | 0x29 | 0x35 => self.obj(n.r(0)),
            0x19 | 0x12 => self.base_prop(n.e(5)),
            _ => None,
        }
    }

    fn matches(&self, arg: Type, param: Type) -> bool {
        if param.kind == Kind::Unknown || arg.kind == Kind::Unknown {
            return false;
        }
        if param.kind != arg.kind {
            return param.kind == Kind::Object && arg.kind == Kind::Class;
        }
        match (param.kind, param.obj, arg.obj) {
            (Kind::Struct, Some(p), Some(a)) => p == a || lower(&self.cx.name(p)) == lower(&self.cx.name(a)),
            _ => true,
        }
    }

    // ------------------------------------------------- implicit wrapping

    /// Members of compiler-generated `__` objects hold captured variables.
    fn is_generated(&self, member: ObjId) -> bool {
        self.cx.outer(member).is_some_and(|o| self.cx.name(o).starts_with("__"))
    }

    fn is_closure_context(&self, n: &Node) -> bool {
        let f = unwrap_bool(n.e(5));
        f.is(0x01) && self.obj(f.r(0)).is_some_and(|o| self.is_generated(o))
    }

    /// Whether reading this chain goes through an object, which needs an RValue token.
    pub fn chain_has_context(&self, n: &Node) -> bool {
        match (n.token(), n.sub) {
            (Some(0x19 | 0x12), _) => !self.is_closure_context(n),
            (Some(0x35), _) => self.chain_has_context(n.e(4)),
            (Some(0x2D), _) | (Some(0x57), Some(1)) => self.chain_has_context(n.e(0)),
            (Some(0x1A), _) => self.chain_has_context(n.e(1)),
            (Some(0x57), Some(0)) => self.chain_has_context(n.e(2)),
            _ => false,
        }
    }

    pub fn finish(&self, mut n: Node, slot: Slot) -> Node {
        if n.is(0x5E) {
            return n;
        }
        if slot == Slot::LValue {
            mark_modify(&mut n);
        }
        let wrap = match n.force {
            Force::Rv => true,
            Force::Raw => false,
            Force::None => slot == Slot::Value && self.chain_has_context(&n),
        };
        if wrap {
            mk(0x5E, vec![Op::E(n)])
        } else {
            n
        }
    }
}

fn unwrap_bool(mut n: &Node) -> &Node {
    while n.is(0x2D) {
        n = n.e(0);
    }
    n
}

/// Mark a chain as written to.
fn mark_modify(mut n: &mut Node) {
    loop {
        match n.token() {
            Some(0x5E | 0x2D) => n = n.e_mut(0),
            Some(0x35) => {
                n.ops[3] = Op::B(1);
                n = n.e_mut(4);
            }
            Some(0x19 | 0x12) => {
                let f = unwrap_bool(n.e(5));
                if f.is(0x01) || f.is(0x02) {
                    n.ops[3] = Op::R(0);
                }
                return;
            }
            _ => return,
        }
    }
}

fn context(tok: u8, safe: bool, obj: Node, r: i32, field: Node) -> Node {
    mk(tok, vec![Op::B(safe as u8), Op::E(obj), Op::S(None), Op::R(r), Op::B(0), Op::E(field)])
}

fn to_i32(v: i128) -> Res<i32> {
    i32::try_from(v).map_err(|_| format!("number {v} does not fit in 32 bits"))
}

fn to_i64(v: i128) -> Res<i64> {
    i64::try_from(v).map_err(|_| format!("number {v} does not fit in 64 bits"))
}

fn to_f32_bits(v: f64) -> Res<u32> {
    let f = v as f32;
    if f.is_infinite() && v.is_finite() {
        return Err(format!("number {v:e} does not fit in a float"));
    }
    Ok(f.to_bits())
}

const MAX_DEPTH: u32 = 5_000;

pub struct Parser<'s, 'c, 'w, 'a> {
    s: &'s Scope<'c, 'w>,
    toks: Vec<Tok<'a>>,
    i: usize,
    depth: u32,
}

impl<'s, 'c, 'w, 'a> Parser<'s, 'c, 'w, 'a> {
    pub fn new(s: &'s Scope<'c, 'w>, src: &'a str) -> Res<Self> {
        Ok(Parser { s, toks: tokenize(src)?, i: 0, depth: 0 })
    }

    /// The end-of-input token is last, and stays current once reached.
    fn peek_at(&self, k: usize) -> &Tok<'a> {
        &self.toks[(self.i + k).min(self.toks.len() - 1)]
    }

    fn peek(&self) -> &Tok<'a> {
        self.peek_at(0)
    }

    fn next(&mut self) -> Tok<'a> {
        let i = self.i.min(self.toks.len() - 1);
        self.i = i + 1;
        let val = std::mem::replace(&mut self.toks[i].val, Val::None);
        let t = &self.toks[i];
        Tok { kind: t.kind, val, pos: t.pos, suffix: t.suffix }
    }

    fn skip(&mut self, n: usize) {
        self.i += n;
    }

    pub fn at(&self, k: K) -> bool {
        self.peek().kind == k
    }

    fn at_op_k(&self, op: &str, k: usize) -> bool {
        let t = self.peek_at(k);
        t.kind == K::Op && t.text() == op
    }

    fn at_op(&self, op: &str) -> bool {
        self.at_op_k(op, 0)
    }

    /// Case-sensitive identifier.
    fn at_id(&self, id: &str) -> bool {
        self.at(K::Id) && self.peek().text() == id
    }

    fn at_kw(&self, kw: &str) -> bool {
        self.at(K::Id) && self.peek().text().eq_ignore_ascii_case(kw)
    }

    fn eat_op(&mut self, op: &str) -> bool {
        let hit = self.at_op(op);
        self.i += hit as usize;
        hit
    }

    fn eat_kw(&mut self, kw: &str) -> bool {
        let hit = self.at_kw(kw);
        self.i += hit as usize;
        hit
    }

    pub fn err<T>(&self, msg: impl std::fmt::Display) -> Res<T> {
        let t = self.peek();
        Err(format!("{msg} (at offset {}, near {})", t.pos, t.describe()))
    }

    fn expect_op(&mut self, op: &str) -> Res<()> {
        if self.eat_op(op) {
            return Ok(());
        }
        self.err(format_args!("expected '{op}'"))
    }

    fn expect_kw(&mut self, kw: &str) -> Res<()> {
        if self.eat_kw(kw) {
            return Ok(());
        }
        self.err(format_args!("expected {kw}"))
    }

    fn expect_id(&mut self) -> Res<Cow<'a, str>> {
        if !self.at(K::Id) {
            return self.err("expected identifier");
        }
        self.any_text()
    }

    /// The text of any token that has one.
    fn any_text(&mut self) -> Res<Cow<'a, str>> {
        if !matches!(self.peek().val, Val::S(_)) {
            return self.err("unexpected token");
        }
        match self.next().val {
            Val::S(s) => Ok(s),
            _ => unreachable!(),
        }
    }

    fn label(&mut self) -> Res<Jump> {
        Ok(Jump::Label(self.any_text()?.into()))
    }

    fn int(&mut self) -> Res<i128> {
        match self.peek().val {
            Val::I(v) => {
                self.skip(1);
                Ok(v)
            }
            _ => self.err("expected integer"),
        }
    }

    fn enter(&mut self) -> Res<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return self.err("expression nested too deeply");
        }
        Ok(())
    }

    // ------------------------------------------------------- statements

    pub fn parse_body(&mut self) -> Res<(Vec<Node>, FxHashMap<Box<str>, usize>)> {
        let mut stmts = Vec::new();
        let mut labels = FxHashMap::default();
        while !self.at(K::Eof) && !self.at_op("}") {
            if self.at(K::Id) && self.at_op_k(":", 1) {
                let l = self.any_text()?;
                self.skip(1);
                labels.insert(l.into(), stmts.len());
                continue;
            }
            stmts.push(self.statement()?);
        }
        Ok((stmts, labels))
    }

    pub fn statement(&mut self) -> Res<Node> {
        let word = if self.at(K::Id) { self.peek().text().to_ascii_lowercase() } else { String::new() };
        let simple = match word.as_str() {
            "stop" => Some(0x08),
            "iternext" => Some(0x31),
            "iterpop" => Some(0x30),
            _ => None,
        };
        if let Some(tok) = simple.filter(|_| self.at_op_k(";", 1)) {
            self.skip(2);
            return Ok(mk(tok, vec![]));
        }
        let n = match word.as_str() {
            "goto" if self.peek_at(1).kind == K::Id => {
                self.skip(1);
                mk(0x06, vec![Op::J(self.label()?)])
            }
            "ifnot" => {
                self.skip(1);
                self.expect_op("(")?;
                let cond = self.value()?;
                self.expect_op(")")?;
                self.expect_kw("goto")?;
                mk(0x07, vec![Op::J(self.label()?), Op::E(cond)])
            }
            "return" => {
                self.skip(1);
                let e = if self.at_op(";") {
                    mk(0x0B, vec![])
                } else if self.eat_kw("implicit") {
                    let ret = self.s.params(self.s.func).ret;
                    mk(0x3A, vec![Op::R(self.s.reference(ret)?)])
                } else {
                    self.value()?
                };
                mk(0x04, vec![Op::E(e)])
            }
            "case" => {
                self.skip(1);
                if self.eat_kw("default") {
                    mk(0x0A, vec![Op::C(Jump::Abs(0xFFFF), None)])
                } else {
                    self.expect_op("(")?;
                    let e = self.plain()?;
                    self.expect_op(")")?;
                    self.expect_kw("next")?;
                    mk(0x0A, vec![Op::C(self.label()?, Some(Box::new(e)))])
                }
            }
            "defaultparm" => {
                self.skip(1);
                self.expect_op("(")?;
                let e = self.value()?;
                self.expect_op(")")?;
                mk(0x47, vec![Op::S(None), Op::E(e), Op::V])
            }
            "foreach" => {
                self.skip(1);
                let e = self.value()?;
                self.expect_kw("until")?;
                mk(0x2F, vec![Op::E(e), Op::J(self.label()?)])
            }
            _ => self.expression()?,
        };
        self.expect_op(";")?;
        Ok(n)
    }

    // ------------------------------------------------------ expressions

    fn value(&mut self) -> Res<Node> {
        let e = self.expression()?;
        Ok(self.s.finish(e, Slot::Value))
    }

    fn plain(&mut self) -> Res<Node> {
        let e = self.expression()?;
        Ok(self.s.finish(e, Slot::Plain))
    }

    pub fn expression(&mut self) -> Res<Node> {
        self.enter()?;
        let mut lhs = self.binary(0)?;
        if self.eat_op("?") {
            let a = self.expression()?;
            self.expect_op(":")?;
            let b = self.expression()?;
            let [c, a, b] = [lhs, a, b].map(|n| Op::E(self.s.finish(n, Slot::Value)));
            lhs = mk(0x45, vec![c, Op::S(None), a, Op::S(None), b]);
        }
        if self.eat_op("=") {
            let rhs = self.expression()?;
            let tok = match self.s.type_of(&lhs).kind {
                Kind::Bool => 0x14,
                Kind::Delegate => 0x44,
                _ => 0x0F,
            };
            let (l, r) = (self.s.finish(lhs, Slot::LValue), self.s.finish(rhs, Slot::Value));
            lhs = mk(tok, vec![Op::E(l), Op::E(r)]);
        }
        self.depth -= 1;
        Ok(lhs)
    }

    fn binary(&mut self, min_prec: u32) -> Res<Node> {
        let mut lhs = self.unary()?;
        loop {
            let t = self.peek();
            let Some(prec) = Some(t).filter(|t| t.kind == K::Op).and_then(|t| binary_prec(t.text())) else { break };
            if prec < min_prec {
                break;
            }
            let sym = self.any_text()?;
            let rhs = self.binary(prec + 1)?;
            lhs = self.make_binop(&sym, lhs, rhs)?;
        }
        Ok(lhs)
    }

    /// Resolve an operator overload from its operand types.
    fn overload(&self, sym: &str, prefix: Option<bool>, args: &[Type]) -> Result<&'s Operator, usize> {
        let cands = self.s.ops.get(sym).map_or(&[][..], |v| v);
        let fits = |o: &&'s Operator| {
            o.params.len() == args.len()
                && prefix.map_or(true, |p| p == o.prefix)
                && o.params.iter().zip(args).all(|(&p, &a)| self.s.matches(a, p))
        };
        let mut best: Vec<&'s Operator> = cands.iter().filter(fits).collect();
        if best.len() > 1 {
            let same = |o: &&Operator| o.params.iter().zip(args).all(|(p, a)| p.kind == a.kind);
            if best.iter().any(|o| same(o)) {
                best.retain(same);
            }
        }
        match best[..] {
            [one] => Ok(one),
            _ => Err(best.len()),
        }
    }

    fn make_binop(&self, sym: &str, a: Node, mut b: Node) -> Res<Node> {
        let (ta, tb) = (self.s.type_of(&a), self.s.type_of(&b));
        if matches!(sym, "+=" | "-=") && ta.kind == Kind::Delegate {
            if b.is(0x43) && b.r(1) == 0 {
                b = mk(0x49, vec![Op::N(b.n(0))]);
            }
            let tok = if sym == "+=" { 0x52 } else { 0x51 };
            return Ok(mk(tok, vec![Op::E(self.s.finish(a, Slot::Value)), Op::E(self.s.finish(b, Slot::Value))]));
        }
        let op = self.overload(sym, None, &[ta, tb]).map_err(|n| {
            let (ta, tb) = (self.s.describe(ta), self.s.describe(tb));
            format!("cannot resolve operator {sym} for ({ta}, {tb}); {n} candidates")
        })?;
        Ok(self.native_call(op.index, op.func, vec![a, b]))
    }

    fn make_unop(&self, sym: &str, a: Node, prefix: bool) -> Res<Node> {
        let ta = self.s.type_of(&a);
        let op = self
            .overload(sym, Some(prefix), &[ta])
            .map_err(|_| format!("cannot resolve unary operator {sym} for {}", self.s.describe(ta)))?;
        Ok(self.native_call(op.index, op.func, vec![a]))
    }

    fn native_call(&self, idx: u16, f: ObjId, args: Vec<Node>) -> Node {
        let mut args = self.finish_args(args, &self.s.params(f).list);
        // The right side of && and || is skippable.
        if args.len() == 2
            && !args[1].is(0x18)
            && matches!(&*self.s.cx.name(f), "AndAnd_BoolBool" | "OrOr_BoolBool")
        {
            let b = args.pop().unwrap();
            args.push(mk(0x18, vec![Op::S(None), Op::E(b)]));
        }
        mk_native(idx as u32, args)
    }

    fn finish_args(&self, args: Vec<Node>, params: &[ObjId]) -> Vec<Node> {
        args.into_iter().enumerate().map(|(i, a)| self.s.finish(a, self.s.arg_slot(params, i))).collect()
    }

    fn unary(&mut self) -> Res<Node> {
        let t = self.peek();
        if t.kind == K::Op && matches!(t.text(), "!" | "-" | "~" | "++" | "--") {
            self.enter()?;
            let sym = self.any_text()?;
            let a = self.unary()?;
            self.depth -= 1;
            return self.make_unop(&sym, a, true);
        }
        let e = self.primary()?;
        let mut e = self.postfix(e)?;
        while self.at_op("++") || self.at_op("--") {
            let sym = self.any_text()?;
            e = self.make_unop(&sym, e, false)?;
        }
        Ok(e)
    }

    fn args(&mut self) -> Res<Vec<Node>> {
        self.expect_op("(")?;
        let mut out = Vec::new();
        if self.eat_op(")") {
            return Ok(out);
        }
        loop {
            if self.at_id("_") && (self.at_op_k(",", 1) || self.at_op_k(")", 1)) {
                self.skip(1);
                out.push(mk(0x48, vec![]));
            } else {
                out.push(self.expression()?);
            }
            if !self.eat_op(",") {
                self.expect_op(")")?;
                return Ok(out);
            }
        }
    }

    fn path_ref(&self, path: &str) -> Res<i32> {
        let o = self.s.by_path(path).ok_or_else(|| format!("unknown object path {path}"))?;
        self.s.reference(Some(o))
    }

    /// `@Path`, `@'Path'`, `@#index` or `@None`.
    fn at_ref(&mut self) -> Res<i32> {
        self.expect_op("@")?;
        if self.eat_op("#") {
            let r = to_i32(self.int()?)?;
            if r != 0 && self.s.obj(r).is_none() {
                return self.err(format_args!("package index {r} does not exist"));
            }
            return Ok(r);
        }
        if self.at_id("None") {
            self.skip(1);
            return Ok(0);
        }
        if self.at(K::Name) {
            let path = self.any_text()?;
            return self.path_ref(&path);
        }
        let mut path = self.expect_id()?.into_owned();
        while self.at_op(".") && self.peek_at(1).kind == K::Id {
            self.skip(1);
            path.push('.');
            path.push_str(&self.any_text()?);
        }
        self.path_ref(&path)
    }

    fn name_ref(&self, s: &str) -> Res<NameRef> {
        let idx = match self.s.cx.find_name(self.s.pkg, s) {
            Some(i) => i,
            None if self.s.allow_add => self.s.cx.add_name(self.s.pkg, s),
            None => return Err(format!("name '{s}' is not in the package name table")),
        };
        Ok(NameRef { idx, num: 0 })
    }

    fn name_lit(&mut self) -> Res<NameRef> {
        if !self.at(K::Name) {
            return self.err("expected name literal");
        }
        let s = self.any_text()?;
        let num = if self.eat_op("#") { to_i32(self.int()?)? } else { 0 };
        Ok(NameRef { num, ..self.name_ref(&s)? })
    }

    fn primary(&mut self) -> Res<Node> {
        let t = self.peek();
        let suffix = t.suffix;
        match t.kind {
            K::Int => {
                let v = self.int()?;
                return Ok(match suffix {
                    b'b' => mk(0x24, vec![Op::B(v as u8)]),
                    b'q' => mk(0x59, vec![Op::Q(to_i64(v)?)]),
                    b's' => mk(0x60, vec![Op::Q(to_i64(v)?)]),
                    b'i' => mk(0x1D, vec![Op::I(to_i32(v)?)]),
                    _ if v == 0 => mk(0x25, vec![]),
                    _ if v == 1 => mk(0x26, vec![]),
                    _ if (0..=255).contains(&v) => mk(0x2C, vec![Op::B(v as u8)]),
                    _ => mk(0x1D, vec![Op::I(to_i32(v)?)]),
                });
            }
            K::Float => return Ok(mk(0x1E, vec![Op::F(self.float()?)])),
            K::Str => return Ok(mk(0x1F, vec![self.ansi()?])),
            K::UStr => return Ok(mk(0x34, vec![self.wide()?])),
            K::Name => return Ok(mk(0x21, vec![Op::N(self.name_lit()?)])),
            K::Op if t.text() == "(" => {
                self.skip(1);
                let e = self.expression()?;
                self.expect_op(")")?;
                return Ok(e);
            }
            K::Op if t.text() == "#" => return self.universal(),
            K::Op if t.text() == "@" => {
                let r = self.at_ref()?;
                if self.at_op("(") {
                    let a = self.args()?;
                    let p = self.s.func_params(self.s.obj(r));
                    return Ok(mk(0x1C, vec![Op::R(r), Op::P(self.finish_args(a, &p.list))]));
                }
                return Ok(mk(0x20, vec![Op::R(r)]));
            }
            K::Id => {}
            _ => return self.err("unexpected token"),
        }
        let name = self.any_text()?;
        if self.at(K::Name) {
            let path = self.any_text()?;
            return Ok(mk(0x20, vec![Op::R(self.path_ref(&path)?)]));
        }
        let call = self.at_op("(");
        let dot = self.at_op(".");
        let low = name.to_ascii_lowercase();
        let simple = match low.as_str() {
            "true" => 0x27,
            "false" => 0x28,
            "none" => 0x2A,
            "self" => 0x17,
            "nothing" => 0x0B,
            "emptydelegate" => 0x3F,
            _ => 0,
        };
        if simple != 0 {
            return Ok(mk(simple, vec![]));
        }
        match low.as_str() {
            "vect" if call => {
                let mut ops = Vec::with_capacity(3);
                self.const_list(3, |p| Ok(ops.push(Op::F(p.float()?))))?;
                Ok(mk(0x23, ops))
            }
            "rot" if call => {
                let mut ops = Vec::with_capacity(3);
                self.const_list(3, |p| Ok(ops.push(Op::I(to_i32(p.truncated()?)?))))?;
                Ok(mk(0x22, ops))
            }
            "asfloat" if call => Ok(mk(0x1E, vec![Op::F(self.float_bits()?)])),
            "rv" | "raw" if call => {
                self.skip(1);
                let mut e = self.expression()?;
                self.expect_op(")")?;
                e.force = if low == "rv" { Force::Rv } else { Force::Raw };
                Ok(e)
            }
            "default" if dot => {
                self.skip(1);
                let nm = self.expect_id()?;
                match self.s.lookup(&nm) {
                    Some(p) => self.var_node(0x02, p),
                    None => self.err(format_args!("unknown default property {nm}")),
                }
            }
            "global" if dot => {
                self.skip(1);
                let nm = self.expect_id()?;
                let a = self.args()?;
                Ok(mk(0x37, vec![Op::N(self.name_ref(&nm)?), Op::P(self.finish_args(a, &[]))]))
            }
            "virtual" if self.at(K::Id) => {
                let nm = self.expect_id()?;
                let a = self.args()?;
                let p = self.s.func_params(self.s.lookup(&nm));
                Ok(mk(0x1B, vec![Op::N(self.name_ref(&nm)?), Op::P(self.finish_args(a, &p.list))]))
            }
            _ if call => self.call_by_name(&name),
            _ => self.ident(&name),
        }
    }

    fn const_list(&mut self, n: usize, mut f: impl FnMut(&mut Self) -> Res<()>) -> Res<()> {
        self.expect_op("(")?;
        for i in 0..n {
            if i > 0 {
                self.expect_op(",")?;
            }
            f(self)?;
        }
        self.expect_op(")")
    }

    fn float(&mut self) -> Res<u32> {
        let v = match self.peek().val {
            Val::F(v) => v,
            Val::I(v) => v as f64,
            _ => return self.err("expected number"),
        };
        self.skip(1);
        to_f32_bits(v)
    }

    fn truncated(&mut self) -> Res<i128> {
        if let Val::F(v) = self.peek().val {
            self.skip(1);
            return Ok(v as i128);
        }
        self.int()
    }

    /// `(0x...)` after `asfloat`.
    fn float_bits(&mut self) -> Res<u32> {
        let mut bits = 0;
        self.const_list(1, |p| Ok(bits = p.truncated()? as u32))?;
        Ok(bits)
    }

    fn ansi(&mut self) -> Res<Op> {
        let s = self.any_text()?;
        let bytes: Option<Vec<u8>> = s.chars().map(|c| u8::try_from(c as u32).ok()).collect();
        bytes.map(Op::Z).ok_or_else(|| format!("\"{s}\" has characters that need a u\"...\" string"))
    }

    fn wide(&mut self) -> Res<Op> {
        if self.at(K::UStr) {
            if let Val::W(w) = self.next().val {
                return Ok(Op::U(w));
            }
        }
        Ok(Op::U(self.any_text()?.encode_utf16().collect()))
    }

    fn var_node(&self, tok: u8, p: ObjId) -> Res<Node> {
        let n = mk(tok, vec![Op::R(self.s.reference(Some(p))?)]);
        Ok(self.wrap_bool(p, n, tok != 0x29))
    }

    fn wrap_bool(&self, p: ObjId, n: Node, allowed: bool) -> Node {
        if allowed && self.s.cx.cls(p) == Cls::Prop(Kind::Bool) {
            mk(0x2D, vec![Op::E(n)])
        } else {
            n
        }
    }

    fn ident(&self, name: &str) -> Res<Node> {
        let cx = self.s.cx;
        let p = self.s.lookup(name).ok_or_else(|| format!("unknown identifier {name}"))?;
        match cx.cls(p) {
            Cls::Prop(_) => {
                let flags = cx.prop(p).map_or(0, |i| i.flags);
                let local = self.s.locals.get(&lower(&cx.name(p))) == Some(&p);
                let tok = if !local {
                    0x01
                } else if self.s.is_native && flags & CPF_PARM != 0 {
                    0x29
                } else if flags & CPF_OUT != 0 && flags & CPF_PARM != 0 && flags & CPF_RETURN == 0 {
                    0x46
                } else {
                    0x2B
                };
                self.var_node(tok, p)
            }
            Cls::Function => Ok(mk(0x43, vec![Op::N(self.name_ref(&cx.name(p))?), Op::R(0)])),
            Cls::Const => Err(format!("const {name} needs an explicit value")),
            _ => Err(format!("{name} is a {}, not a variable", cx.cls_name(p))),
        }
    }

    fn cast_call(&self, low: &str, a: Node) -> Res<Node> {
        let t = self.s.type_of(&a);
        let src = match t.kind {
            Kind::Class => "object".into(),
            Kind::Interface if low != "object" => "object".into(),
            Kind::Struct => t.obj.map_or("struct".into(), |o| lower(&self.s.cx.name(o))),
            k => k.text().to_string(),
        };
        let code = cast_code(&src, low)
            .or_else(|| cast_code("struct", low).filter(|_| t.kind == Kind::Struct))
            .ok_or_else(|| format!("no cast {src} -> {low}"))?;
        Ok(mk(0x38, vec![Op::B(code), Op::E(self.s.finish(a, Slot::Value))]))
    }

    fn call_by_name(&mut self, name: &str) -> Res<Node> {
        let cx = self.s.cx;
        let mut a = self.args()?;
        let mut f = self.s.lookup(name);
        let callable = f.is_some_and(|f| matches!(cx.cls(f), Cls::Function | Cls::Prop(_)));
        if !callable && a.len() == 1 {
            let low = lower(name);
            if is_cast_dst(&low) {
                return self.cast_call(&low, a.pop().unwrap());
            }
            let c = f.filter(|&f| cx.cls(f) == Cls::Class).or_else(|| cx.w.find(name));
            if let Some(c) = c.filter(|&c| cx.cls(c) == Cls::Class) {
                let r = self.s.reference(Some(c))?;
                return Ok(mk(0x2E, vec![Op::R(r), Op::E(self.s.finish(a.pop().unwrap(), Slot::Value))]));
            }
        }
        if f.is_none() {
            f = cx.w.find(&format!("Object.{name}")).filter(|&f| cx.cls(f) == Cls::Function);
        }
        let Some(f) = f else { return self.virtual_call(name, a, &[]) };
        match cx.cls(f) {
            Cls::Prop(Kind::Delegate) => {
                let func = cx.delegate_func(f);
                let params = func.map(|f| cx.params(f));
                let r = self.s.reference(Some(f))?;
                let nm = match func {
                    Some(f) => self.name_ref(&cx.name(f))?,
                    None => self.name_ref(name)?,
                };
                let a = self.finish_args(a, params.as_ref().map_or(&[], |p| &p.list));
                Ok(mk(0x42, vec![Op::B(0), Op::R(r), Op::N(nm), Op::P(a)]))
            }
            Cls::Function => self.func_call(f, a),
            _ => self.virtual_call(name, a, &[]),
        }
    }

    fn virtual_call(&self, name: &str, args: Vec<Node>, params: &[ObjId]) -> Res<Node> {
        Ok(mk(0x1B, vec![Op::N(self.name_ref(name)?), Op::P(self.finish_args(args, params))]))
    }

    /// Call a known function the way the game does: by native index, reference or name.
    fn func_call(&self, f: ObjId, args: Vec<Node>) -> Res<Node> {
        let cx = self.s.cx;
        let st = cx.w.struct_info(f).ok_or_else(|| format!("{} cannot be read", cx.path(f)))?;
        let params = cx.params(f);
        if st.func_flags & FUNC_FINAL == 0 {
            self.virtual_call(&cx.name(f), args, &params.list)
        } else if st.native != 0 {
            Ok(self.native_call(st.native, f, args))
        } else {
            let r = self.s.reference(Some(f))?;
            Ok(mk(0x1C, vec![Op::R(r), Op::P(self.finish_args(args, &params.list))]))
        }
    }

    fn postfix(&mut self, mut e: Node) -> Res<Node> {
        let s = self.s;
        loop {
            if self.at_op(".") || self.at_op("?.") {
                let safe = self.any_text()? == "?.";
                if self.at_op("@") {
                    e = self.context_ref(e, safe)?;
                    continue;
                }
                let nm = self.expect_id()?;
                let bt = s.type_of(&e);
                if bt.kind == Kind::Array && nm.eq_ignore_ascii_case("length") && !safe {
                    e = mk_array(0x01, vec![Op::E(s.finish(e, Slot::Plain))]);
                } else if bt.kind == Kind::Struct && !safe {
                    let p = s
                        .cx
                        .member(bt.obj, &nm)
                        .ok_or_else(|| format!("unknown struct member {nm} of {}", s.describe(bt)))?;
                    let (field, owner) = (s.reference(Some(p))?, s.reference(s.cx.outer(p))?);
                    let base = Op::E(s.finish(e, Slot::Plain));
                    e = mk(0x35, vec![Op::R(field), Op::R(owner), Op::B(0), Op::B(0), base]);
                    e = self.wrap_bool(p, e, true);
                } else {
                    e = self.context(e, &nm, bt, safe)?;
                }
            } else if self.eat_op("[") {
                let idx = self.value()?;
                self.expect_op("]")?;
                let array = s.type_of(&e).kind == Kind::Array;
                let base = Op::E(s.finish(e, Slot::Plain));
                e = if array {
                    mk_array(0x00, vec![Op::B(0), Op::E(idx), base])
                } else {
                    mk(0x1A, vec![Op::E(idx), base])
                };
            } else {
                return Ok(e);
            }
        }
    }

    /// The object side of a member access.
    fn context_base(&self, obj: Node, kind: Kind) -> Node {
        let obj = if kind == Kind::Interface && !obj.is(0x4A) { mk(0x4A, vec![Op::E(obj)]) } else { obj };
        self.s.finish(obj, Slot::Plain)
    }

    /// `obj.@Path.To.Field`
    fn context_ref(&mut self, obj: Node, safe: bool) -> Res<Node> {
        let r = self.at_ref()?;
        let m = self.s.obj(r);
        let kind = self.s.type_of(&obj).kind;
        let tok = if kind == Kind::Class { 0x12 } else { 0x19 };
        let (field, rref) = if self.at_op("(") {
            let a = self.args()?;
            let p = self.s.func_params(m);
            let field = mk(0x1C, vec![Op::R(r), Op::P(self.finish_args(a, &p.list))]);
            (field, self.s.reference(p.ret)?)
        } else {
            let Some(m) = m else { return self.err("expected a property reference") };
            (self.var_node(0x01, m)?, r)
        };
        Ok(context(tok, safe, self.context_base(obj, kind), rref, field))
    }

    /// `obj.Field` or `obj.Func(...)`
    fn context(&mut self, obj: Node, nm: &str, bt: Type, safe: bool) -> Res<Node> {
        let cx = self.s.cx;
        let tok = if bt.kind == Kind::Class { 0x12 } else { 0x19 };
        let cls = bt.obj.filter(|_| matches!(bt.kind, Kind::Object | Kind::Interface | Kind::Class));
        let m = cx.member(cls, nm);
        let (field, rref) = if self.at_op("(") {
            let a = self.args()?;
            match m.filter(|&m| cx.cls(m) == Cls::Function) {
                Some(m) => {
                    let field = self.func_call(m, a)?;
                    (field, self.s.reference(cx.params(m).ret)?)
                }
                None => (self.virtual_call(nm, a, &[])?, 0),
            }
        } else {
            let m = m
                .filter(|&m| cx.cls(m).is_prop())
                .ok_or_else(|| format!("unknown member {nm} of {}", self.s.describe(bt)))?;
            let field = self.var_node(0x01, m)?;
            (field, if self.s.is_generated(m) { 0 } else { self.s.reference(Some(m))? })
        };
        Ok(context(tok, safe, self.context_base(obj, bt.kind), rref, field))
    }

    // --------------------------------------------------- fallback syntax

    /// `#TokenName(...)`, `#DynArray.Op(...)` or `#Native<index>(...)`
    fn universal(&mut self) -> Res<Node> {
        self.expect_op("#")?;
        let nm = self.expect_id()?;
        let digits = nm.get(..6).filter(|p| p.eq_ignore_ascii_case("native")).map_or("", |_| &nm[6..]);
        if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
            let idx = digits.parse::<u16>().map_err(|_| format!("bad native index {digits}"))?;
            let a = self.args()?;
            let a = a.into_iter().map(|x| self.s.finish(x, Slot::Plain)).collect();
            return Ok(mk_native(idx as u32, a));
        }
        let (tok, sub, lay) = if self.eat_op(".") {
            let op = self.expect_id()?;
            match array_op_by_name(&op) {
                Some(s) => (0x57, Some(s), array_op(s).unwrap().1),
                None => return self.err(format_args!("unknown array op {op}")),
            }
        } else {
            match token_by_name(&nm) {
                Some(t) if t != 0x57 => (t, None, token(t).unwrap().1),
                Some(_) => return self.err("expected #DynArray.<operation>"),
                None => return self.err(format_args!("unknown token {nm}")),
            }
        };
        self.expect_op("(")?;
        let mut ops = Vec::with_capacity(lay.len());
        let mut first = true;
        for c in lay.bytes() {
            match c {
                b'T' => ops.push(Op::T),
                b'V' => ops.push(Op::V),
                _ => {
                    if !first {
                        self.expect_op(",")?;
                    }
                    first = false;
                    ops.push(self.operand(c)?);
                }
            }
        }
        self.expect_op(")")?;
        Ok(match sub {
            Some(s) => mk_array(s, ops),
            None => mk(tok, ops),
        })
    }

    fn jump_target(&mut self) -> Res<Jump> {
        if let Val::I(v) = self.peek().val {
            self.skip(1);
            return Ok(Jump::Abs(v as u16));
        }
        self.label()
    }

    fn operand(&mut self, c: u8) -> Res<Op> {
        Ok(match c {
            b'E' => Op::E(self.plain()?),
            b'R' if self.at_op("@") => Op::R(self.at_ref()?),
            b'R' => {
                let r = to_i32(self.int()?)?;
                if r != 0 && self.s.obj(r).is_none() {
                    return self.err(format_args!("package index {r} does not exist"));
                }
                Op::R(r)
            }
            b'N' => Op::N(self.name_lit()?),
            b'B' => Op::B(self.int()? as u8),
            b'W' => Op::W(self.int()? as u16),
            b'I' => Op::I(to_i32(self.int()?)?),
            b'Q' => Op::Q(to_i64(self.int()?)?),
            b'S' if self.at_id("_") => {
                self.skip(1);
                Op::S(None)
            }
            b'S' => Op::S(Some(self.int()? as u16)),
            b'J' => Op::J(self.jump_target()?),
            b'F' if self.eat_kw("asfloat") => Op::F(self.float_bits()?),
            b'F' => Op::F(self.float()?),
            b'Z' => self.ansi()?,
            b'U' => self.wide()?,
            b'P' => {
                self.expect_op("[")?;
                let mut out = Vec::new();
                while !self.eat_op("]") {
                    out.push(self.plain()?);
                    self.eat_op(",");
                }
                Op::P(out)
            }
            b'C' => {
                self.expect_op("(")?;
                let op = if self.at_id("default") {
                    self.skip(1);
                    Op::C(Jump::Abs(0xFFFF), None)
                } else {
                    let j = self.jump_target()?;
                    self.expect_op(",")?;
                    Op::C(j, Some(Box::new(self.plain()?)))
                };
                self.expect_op(")")?;
                op
            }
            b'L' => {
                self.expect_op("[")?;
                let mut out = Vec::new();
                while !self.eat_op("]") {
                    self.expect_op("(")?;
                    let nm = self.name_lit()?;
                    self.expect_op(",")?;
                    let off = self.int()?;
                    let off = u32::try_from(off).map_err(|_| format!("bad label offset {off}"))?;
                    self.expect_op(")")?;
                    out.push((nm, off));
                    self.eat_op(",");
                }
                Op::L(out)
            }
            _ => unreachable!("bad layout letter"),
        })
    }
}

/// Compile a function body to (bytecode, size in memory).
pub fn compile_body(cx: &Ctx, func: ObjId, src: &str, allow_add: bool) -> Res<(Vec<u8>, usize)> {
    let scope = Scope::new(cx, func, allow_add);
    let mut p = Parser::new(&scope, src)?;
    let (stmts, labels) = p.parse_body()?;
    if !p.at(K::Eof) {
        return p.err("trailing input");
    }
    let mut stmts: Vec<Node> = stmts.into_iter().map(|s| scope.finish(s, Slot::Stmt)).collect();
    stmts.push(mk(END_OF_SCRIPT, vec![]));
    let mut a = Assembler::default();
    let mut starts = Vec::with_capacity(stmts.len());
    for s in &stmts {
        starts.push(a.mem);
        a.node(s)?;
    }
    for (pos, label) in std::mem::take(&mut a.patches) {
        // The end-of-script node is always there, so a trailing label has a target.
        let k = labels.get(label).ok_or_else(|| format!("undefined label {label}"))?;
        a.patch(pos, starts[*k])?;
    }
    Ok((a.out, a.mem))
}
