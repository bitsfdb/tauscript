//! Exact bytecode decoder and assembler.

use crate::opcodes::*;
use crate::upk::{NameRef, Res};

/// Explicit `rv(...)` / `raw(...)` marks from source.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Force {
    None,
    Rv,
    Raw,
}

#[derive(Clone, Debug)]
pub enum Jump {
    Abs(u16),
    Label(Box<str>),
}

/// One operand. The variants are the layout letters in `opcodes`.
#[derive(Clone, Debug)]
pub enum Op {
    E(Node),
    R(i32),
    N(NameRef),
    B(u8),
    W(u16),
    /// None is computed when assembling.
    S(Option<u16>),
    J(Jump),
    I(i32),
    Q(i64),
    /// Raw bits, so NaN payloads survive.
    F(u32),
    Z(Vec<u8>),
    U(Vec<u16>),
    P(Vec<Node>),
    T,
    V,
    C(Jump, Option<Box<Node>>),
    L(Vec<(NameRef, u32)>),
}

#[derive(Clone, Debug)]
pub struct Node {
    pub tok: u8,
    pub sub: Option<u8>,
    pub native: Option<u32>,
    pub force: Force,
    pub ops: Vec<Op>,
    pub disk: u32,
    pub disk_end: u32,
    pub mem: u32,
}

pub fn mk(tok: u8, ops: Vec<Op>) -> Node {
    debug_assert_eq!(token(tok).unwrap().1.len(), ops.len());
    Node { tok, sub: None, native: None, force: Force::None, ops, disk: 0, disk_end: 0, mem: 0 }
}

pub fn mk_array(sub: u8, ops: Vec<Op>) -> Node {
    debug_assert_eq!(array_op(sub).unwrap().1.len(), ops.len());
    Node { tok: 0x57, sub: Some(sub), native: None, force: Force::None, ops, disk: 0, disk_end: 0, mem: 0 }
}

pub fn mk_native(idx: u32, args: Vec<Node>) -> Node {
    let tok = if idx < 0x100 { idx as u8 } else { 0x70 | (idx >> 8) as u8 };
    Node { tok, sub: None, native: Some(idx), force: Force::None, ops: vec![Op::P(args)], disk: 0, disk_end: 0, mem: 0 }
}

impl Node {
    /// The token, or None for a native call.
    pub fn token(&self) -> Option<u8> {
        if self.native.is_none() {
            Some(self.tok)
        } else {
            None
        }
    }

    pub fn is(&self, tok: u8) -> bool {
        self.native.is_none() && self.tok == tok
    }

    // Operand accessors. Layouts are fixed per token, so a mismatch is a bug.
    pub fn e(&self, i: usize) -> &Node {
        match &self.ops[i] {
            Op::E(n) => n,
            o => unreachable!("operand {i} of {:02X} is {o:?}", self.tok),
        }
    }

    pub fn e_mut(&mut self, i: usize) -> &mut Node {
        match &mut self.ops[i] {
            Op::E(n) => n,
            o => unreachable!("operand {i} is {o:?}"),
        }
    }

    pub fn r(&self, i: usize) -> i32 {
        match self.ops[i] {
            Op::R(r) => r,
            ref o => unreachable!("operand {i} of {:02X} is {o:?}", self.tok),
        }
    }

    pub fn n(&self, i: usize) -> NameRef {
        match self.ops[i] {
            Op::N(n) => n,
            ref o => unreachable!("operand {i} of {:02X} is {o:?}", self.tok),
        }
    }

    pub fn b(&self, i: usize) -> u8 {
        match self.ops[i] {
            Op::B(b) => b,
            ref o => unreachable!("operand {i} of {:02X} is {o:?}", self.tok),
        }
    }

    pub fn args(&self, i: usize) -> &[Node] {
        match &self.ops[i] {
            Op::P(p) => p,
            o => unreachable!("operand {i} of {:02X} is {o:?}", self.tok),
        }
    }

    pub fn for_children<'a>(&'a self, f: &mut dyn FnMut(&'a Node)) {
        for o in &self.ops {
            match o {
                Op::E(n) => f(n),
                Op::P(v) => v.iter().for_each(&mut *f),
                Op::C(_, Some(n)) => f(n),
                _ => {}
            }
        }
    }
}

struct Decoder<'a> {
    b: &'a [u8],
    p: usize,
    m: u32,
    depth: u32,
}

impl Decoder<'_> {
    fn take<const N: usize>(&mut self, mem: u32) -> Res<[u8; N]> {
        let v = self.b.get(self.p..self.p + N).ok_or_else(|| format!("read past end at {}", self.p))?;
        self.p += N;
        self.m += mem;
        Ok(v.try_into().unwrap())
    }
    fn u8(&mut self) -> Res<u8> {
        Ok(self.take::<1>(1)?[0])
    }
    fn u16(&mut self) -> Res<u16> {
        Ok(u16::from_le_bytes(self.take(2)?))
    }
    fn u32(&mut self) -> Res<u32> {
        Ok(u32::from_le_bytes(self.take(4)?))
    }
    fn name(&mut self) -> Res<NameRef> {
        Ok(NameRef { idx: self.u32()? as i32, num: self.u32()? as i32 })
    }

    fn expr(&mut self) -> Res<Node> {
        let (disk, mem) = (self.p as u32, self.m);
        self.depth += 1;
        if self.depth > 10_000 {
            return Err("expression nested too deeply".into());
        }
        let t = self.u8()?;
        let mut n = if t >= FIRST_NATIVE {
            mk_native(t as u32, self.params()?)
        } else if t >= EXT_NATIVE_FIRST {
            let idx = ((t as u32 & 0x0F) << 8) | self.u8()? as u32;
            let mut n = mk_native(idx, self.params()?);
            n.tok = t;
            n
        } else {
            let mut lay = token(t).ok_or_else(|| format!("unknown token 0x{t:02X} at {disk}"))?.1;
            let mut sub = None;
            if lay == "D" {
                let s = self.u8()?;
                lay = array_op(s).ok_or_else(|| format!("unknown dynarray op 0x{s:02X} at {disk}"))?.1;
                sub = Some(s);
            }
            let mut ops = Vec::with_capacity(lay.len());
            for c in lay.bytes() {
                ops.push(self.operand(c, disk)?);
            }
            Node { tok: t, sub, native: None, force: Force::None, ops, disk: 0, disk_end: 0, mem: 0 }
        };
        n.disk = disk;
        n.mem = mem;
        n.disk_end = self.p as u32;
        self.depth -= 1;
        Ok(n)
    }

    fn operand(&mut self, c: u8, at: u32) -> Res<Op> {
        Ok(match c {
            b'E' => Op::E(self.expr()?),
            b'R' => Op::R(i32::from_le_bytes(self.take(8)?)),
            b'N' => Op::N(self.name()?),
            b'B' => Op::B(self.u8()?),
            b'W' => Op::W(self.u16()?),
            b'S' => Op::S(Some(self.u16()?)),
            b'J' => Op::J(Jump::Abs(self.u16()?)),
            b'I' => Op::I(self.u32()? as i32),
            b'Q' => Op::Q(i64::from_le_bytes(self.take(8)?)),
            b'F' => Op::F(self.u32()?),
            b'Z' => {
                let mut s = Vec::new();
                loop {
                    match self.u8()? {
                        0 => break Op::Z(s),
                        b => s.push(b),
                    }
                }
            }
            b'U' => {
                let mut s = Vec::new();
                loop {
                    match self.u16()? {
                        0 => break Op::U(s),
                        u => s.push(u),
                    }
                }
            }
            b'P' => Op::P(self.params()?),
            b'T' | b'V' => {
                let (want, op) = if c == b'T' { (END_PARMS, Op::T) } else { (END_PARM_VALUE, Op::V) };
                if self.u8()? != want {
                    return Err(format!("expected 0x{want:02X} at {} (node at {at})", self.p - 1));
                }
                op
            }
            b'C' => {
                let j = self.u16()?;
                let e = if j == 0xFFFF { None } else { Some(Box::new(self.expr()?)) };
                Op::C(Jump::Abs(j), e)
            }
            b'L' => {
                let mut labels = Vec::new();
                loop {
                    let nm = self.name()?;
                    let off = self.u32()?;
                    labels.push((nm, off));
                    if off == 0xFFFF || labels.len() > 4096 {
                        break Op::L(labels);
                    }
                }
            }
            _ => unreachable!("bad layout letter"),
        })
    }

    fn params(&mut self) -> Res<Vec<Node>> {
        let mut out = Vec::new();
        loop {
            match self.b.get(self.p) {
                None => return Err("unexpected end of script".into()),
                Some(&END_PARMS) => {
                    self.u8()?;
                    return Ok(out);
                }
                Some(_) => out.push(self.expr()?),
            }
        }
    }
}

pub fn decode(script: &[u8]) -> Res<Vec<Node>> {
    let mut d = Decoder { b: script, p: 0, m: 0, depth: 0 };
    let mut out = Vec::new();
    while d.p < script.len() {
        let n = d.expr()?;
        let end = n.is(END_OF_SCRIPT);
        out.push(n);
        if end {
            break;
        }
    }
    Ok(out)
}

/// Encodes nodes, collecting label patches and filling in skip sizes.
#[derive(Default)]
pub struct Assembler<'n> {
    pub out: Vec<u8>,
    pub mem: usize,
    pub patches: Vec<(usize, &'n str)>,
}

impl<'n> Assembler<'n> {
    fn put(&mut self, b: &[u8]) {
        self.out.extend_from_slice(b);
        self.mem += b.len();
    }

    pub fn patch(&mut self, pos: usize, v: usize) -> Res<()> {
        let v = u16::try_from(v).map_err(|_| "script is too large: an offset does not fit in 16 bits")?;
        self.out[pos..pos + 2].copy_from_slice(&v.to_le_bytes());
        Ok(())
    }

    fn jump(&mut self, j: &'n Jump) {
        match j {
            Jump::Abs(v) => self.put(&v.to_le_bytes()),
            Jump::Label(l) => {
                self.patches.push((self.out.len(), l));
                self.put(&[0, 0]);
            }
        }
    }

    pub fn node(&mut self, n: &'n Node) -> Res<()> {
        if let Some(idx) = n.native {
            if (0x80..0x100).contains(&idx) {
                self.put(&[idx as u8]);
            } else {
                let hi = u8::try_from(0x70 | (idx >> 8)).map_err(|_| format!("bad native index {idx}"))?;
                self.put(&[hi, idx as u8]);
            }
        } else {
            self.put(&[n.tok]);
            if let Some(s) = n.sub {
                self.put(&[s]);
            }
        }
        // (output position, operand, memory offset after it) of skips to fill in
        let mut skips = [(0, 0, 0); 3];
        let mut n_skips = 0;
        let mut ends = [0usize; 8];
        for (i, o) in n.ops.iter().enumerate() {
            match o {
                Op::S(None) => {
                    skips[n_skips] = (self.out.len(), i, self.mem + 2);
                    n_skips += 1;
                    self.put(&[0, 0]);
                }
                o => self.operand(o)?,
            }
            ends[i] = self.mem;
        }
        for &(pos, i, after) in &skips[..n_skips] {
            let span = match n.tok {
                0x19 | 0x12 => ends[5] - ends[4],
                0x45 => ends[i + 1] - after,
                0x18 => self.mem - after + 1,
                _ => self.mem - after,
            };
            self.patch(pos, span)?;
        }
        Ok(())
    }

    fn name(&mut self, n: NameRef) {
        self.put(&n.idx.to_le_bytes());
        self.put(&n.num.to_le_bytes());
    }

    fn operand(&mut self, o: &'n Op) -> Res<()> {
        match o {
            Op::E(n) => self.node(n)?,
            Op::R(r) => {
                self.put(&r.to_le_bytes());
                self.mem += 4; // references are 8 bytes in memory
            }
            Op::N(n) => self.name(*n),
            Op::B(b) => self.put(&[*b]),
            Op::W(v) | Op::S(Some(v)) => self.put(&v.to_le_bytes()),
            Op::S(None) => unreachable!("handled by node()"),
            Op::J(j) => self.jump(j),
            Op::I(v) => self.put(&v.to_le_bytes()),
            Op::Q(v) => self.put(&v.to_le_bytes()),
            Op::F(v) => self.put(&v.to_le_bytes()),
            Op::Z(s) => {
                self.put(s);
                self.put(&[0]);
            }
            Op::U(s) => {
                for u in s {
                    self.put(&u.to_le_bytes());
                }
                self.put(&[0, 0]);
            }
            Op::P(v) => {
                for x in v {
                    self.node(x)?;
                }
                self.put(&[END_PARMS]);
            }
            Op::T => self.put(&[END_PARMS]),
            Op::V => self.put(&[END_PARM_VALUE]),
            Op::C(j, e) => {
                self.jump(j);
                if let Some(e) = e {
                    self.node(e)?;
                }
            }
            Op::L(v) => {
                for (n, off) in v {
                    self.name(*n);
                    self.put(&off.to_le_bytes());
                }
            }
        }
        Ok(())
    }
}
