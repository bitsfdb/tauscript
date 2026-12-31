//! Opcode map generator: token, array operation, cast and native usage.

use std::fmt::Write;

use crate::bytecode::{decode, Node};
use crate::decompiler::param_text;
use crate::model::*;
use crate::opcodes::*;
use crate::par;
use crate::upk::Res;

/// Stock UE3 opcode of each token that exists there.
static STOCK_UE3: &[(&str, Option<u8>)] = &[
    ("LocalVariable", Some(0x00)),
    ("InstanceVariable", Some(0x01)),
    ("DefaultVariable", Some(0x02)),
    ("StateVariable", Some(0x03)),
    ("Return", Some(0x04)),
    ("Switch", Some(0x05)),
    ("Jump", Some(0x06)),
    ("JumpIfNot", Some(0x07)),
    ("Stop", Some(0x08)),
    ("Assert", Some(0x09)),
    ("Case", Some(0x0A)),
    ("Nothing", Some(0x0B)),
    ("LabelTable", Some(0x0C)),
    ("GotoLabel", Some(0x0D)),
    ("EatReturnValue", Some(0x0E)),
    ("Let", Some(0x0F)),
    ("DynArrayElement", Some(0x10)),
    ("New", Some(0x11)),
    ("ClassContext", Some(0x12)),
    ("MetaCast", Some(0x13)),
    ("LetBool", Some(0x14)),
    ("EndParmValue", Some(0x15)),
    ("EndFunctionParms", Some(0x16)),
    ("Self", Some(0x17)),
    ("Skip", Some(0x18)),
    ("Context", Some(0x19)),
    ("ArrayElement", Some(0x1A)),
    ("VirtualFunction", Some(0x1B)),
    ("FinalFunction", Some(0x1C)),
    ("IntConst", Some(0x1D)),
    ("FloatConst", Some(0x1E)),
    ("StringConst", Some(0x1F)),
    ("ObjectConst", Some(0x20)),
    ("NameConst", Some(0x21)),
    ("RotationConst", Some(0x22)),
    ("VectorConst", Some(0x23)),
    ("ByteConst", Some(0x24)),
    ("IntZero", Some(0x25)),
    ("IntOne", Some(0x26)),
    ("True", Some(0x27)),
    ("False", Some(0x28)),
    ("NativeParm", Some(0x29)),
    ("NoObject", Some(0x2A)),
    ("IntConstByte", Some(0x2C)),
    ("BoolVariable", Some(0x2D)),
    ("DynamicCast", Some(0x2E)),
    ("Iterator", Some(0x2F)),
    ("IteratorPop", Some(0x30)),
    ("IteratorNext", Some(0x31)),
    ("StructCmpEq", Some(0x32)),
    ("StructCmpNe", Some(0x33)),
    ("UnicodeStringConst", Some(0x34)),
    ("StructMember", Some(0x35)),
    ("GlobalFunction", Some(0x37)),
    ("PrimitiveCast", Some(0x38)),
    ("ReturnNothing", Some(0x3A)),
    ("EqualEqual_DelDel", Some(0x3B)),
    ("NotEqual_DelDel", Some(0x3C)),
    ("EqualEqual_DelFunc", Some(0x3D)),
    ("NotEqual_DelFunc", Some(0x3E)),
    ("EmptyDelegate", Some(0x3F)),
    ("DelegateFunction", Some(0x42)),
    ("DelegateProperty", Some(0x43)),
    ("LetDelegate", Some(0x44)),
    ("Conditional", Some(0x45)),
    ("LocalOutVariable", Some(0x48)),
    ("DefaultParmValue", Some(0x49)),
    ("EmptyParmValue", Some(0x4A)),
    ("InstanceDelegate", Some(0x4B)),
    ("InterfaceContext", Some(0x51)),
    ("InterfaceCast", Some(0x52)),
    ("EndOfScript", Some(0x53)),
    ("DynArray", None),
];

static RL_NOTES: &[(&str, &str)] = &[
    ("Context", "RL adds a leading u8 flag (1 = printed as ?. safe access); R = field property on reads, 0 on writes/closure captures"),
    ("ClassContext", "same extra leading flag byte as Context"),
    ("RValue", "RL-only. Wraps a member-access chain that dereferences an object (Context) when its value is read"),
    ("StructMember", "second u8 is 1 when the member is written (assignment target / out arg)"),
    ("DynArray", "RL-only. All dynamic-array intrinsics moved under one token with a sub-op byte (see ARRAY_OPS)"),
    ("StructInit", "RL-only. Struct literal: init statements until 0x16, then the temp variable"),
    ("ObjectInit", "RL-only. new-with-initializer block: temp, new-expr, skip, statements..0x16"),
    ("LocalDecl", "RL-only. Inline local declaration: initializer (or Nothing), variable"),
    ("NoneCoalesce", "RL-only. a ?? b: temp local, a, skip, b"),
    ("TempResult", "RL-only. Stores a call result in a temp local so an array op can be applied to it"),
    ("StrLen", "RL-only intrinsic: string length"),
    ("StructSerialize", "RL-only: struct -> JSON/string serialization"),
    ("StateStub", "RL-only: class-level stub for a function that only exists in states"),
    ("EventAdd", "RL-only: multicast event subscribe (+=)"),
    ("EventRemove", "RL-only: multicast event unsubscribe (-=)"),
    ("EventAddOnce", "RL-only: event subscribe variant (inferred: one-shot)"),
    ("ForEachRef", "RL-only: foreach-by-reference wrapper around an array iterator"),
    ("QWordConst", "RL-only: 64-bit unsigned literal"),
    ("SQWordConst", "RL-only: 64-bit signed literal"),
];

fn operand_doc(c: char) -> &'static str {
    match c {
        'E' => "expr",
        'R' => "objref",
        'N' => "name",
        'B' => "u8",
        'W' => "u16",
        'S' => "u16 skip",
        'J' => "u16 target",
        'I' => "i32",
        'F' => "f32",
        'Q' => "i64",
        'Z' => "cstr",
        'U' => "wstr",
        'P' => "args..0x16",
        'T' => "0x16",
        'V' => "0x15",
        'C' => "u16 next [expr]",
        'L' => "labels",
        'D' => "u8 subop + ...",
        _ => "?",
    }
}

struct Counts {
    tok: [u64; 256],
    sub: [u64; 256],
    cast: [u64; 256],
    native: Vec<u64>,
    funcs: u64,
}

impl Counts {
    fn new() -> Self {
        Counts { tok: [0; 256], sub: [0; 256], cast: [0; 256], native: vec![0; 0x1000], funcs: 0 }
    }

    fn walk(&mut self, n: &Node) {
        if let Some(i) = n.native {
            self.native[i as usize] += 1;
        } else {
            self.tok[n.tok as usize] += 1;
            if let Some(s) = n.sub {
                self.sub[s as usize] += 1;
            }
            if n.tok == 0x38 {
                self.cast[n.b(0) as usize] += 1;
            }
        }
        n.for_children(&mut |c| self.walk(c));
    }

    fn add(&mut self, o: &Counts) {
        let pairs = [(&mut self.tok[..], &o.tok[..]), (&mut self.sub, &o.sub), (&mut self.cast, &o.cast)];
        for (a, b) in pairs.into_iter().chain([(&mut self.native[..], &o.native[..])]) {
            a.iter_mut().zip(b).for_each(|(a, b)| *a += b);
        }
        self.funcs += o.funcs;
    }
}

fn count(w: &World) -> Res<Counts> {
    w.preload(0..w.pkgs.len());
    let funcs: Vec<ObjId> = (0..w.pkgs.len()).flat_map(|p| w.scripts(p as u8, true)).collect();
    const STEP: usize = 512;
    let parts = par::map(funcs.len().div_ceil(STEP), |i| {
        let mut c = Counts::new();
        for &f in &funcs[i * STEP..((i + 1) * STEP).min(funcs.len())] {
            c.funcs += 1;
            for s in decode(&w.script(f)).map_err(|e| format!("{}: {e}", w.path(f)))? {
                c.walk(&s);
            }
        }
        Ok::<_, String>(c)
    });
    let mut total = Counts::new();
    for p in parts {
        total.add(&p?);
    }
    Ok(total)
}

// JSON laid out like Python's json.dump(indent=1)

enum Json {
    Null,
    Bool(bool),
    Int(i64),
    Str(String),
    List(Vec<Json>),
    Obj(Vec<(&'static str, Json)>),
}

fn js(s: impl Into<String>) -> Json {
    Json::Str(s.into())
}

fn json_str(out: &mut String, s: &str) {
    out.push('"');
    for u in s.encode_utf16() {
        let _ = match u {
            0x22 => out.write_str("\\\""),
            0x5c => out.write_str("\\\\"),
            10 => out.write_str("\\n"),
            13 => out.write_str("\\r"),
            9 => out.write_str("\\t"),
            0x20..=0x7e => out.write_char(u as u8 as char),
            _ => write!(out, "\\u{u:04x}"),
        };
    }
    out.push('"');
}

impl Json {
    fn write(&self, out: &mut String, depth: usize) {
        let line = |out: &mut String, d: usize| {
            out.push('\n');
            out.extend(std::iter::repeat(' ').take(d));
        };
        match self {
            Json::Null => *out += "null",
            Json::Bool(b) => *out += if *b { "true" } else { "false" },
            Json::Int(i) => *out += &i.to_string(),
            Json::Str(s) => json_str(out, s),
            Json::List(v) if v.is_empty() => *out += "[]",
            Json::List(v) => {
                out.push('[');
                for (i, x) in v.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    line(out, depth + 1);
                    x.write(out, depth + 1);
                }
                line(out, depth);
                out.push(']');
            }
            Json::Obj(v) => {
                out.push('{');
                for (i, (k, x)) in v.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    line(out, depth + 1);
                    json_str(out, k);
                    *out += ": ";
                    x.write(out, depth + 1);
                }
                line(out, depth);
                out.push('}');
            }
        }
    }
}

const ENGINE: &str = "UE3 build 868 / licensee 34 / EngineVersion 10897";
const ENCODING: &[(&str, &str)] = &[
    ("tokens", "0x00-0x6F"),
    ("extended_native", "0x70-0x7F + u8 => index ((op&0xF)<<8)|u8"),
    ("native", "0x80-0xFF => native index = op"),
    ("end_of_script", "0x4C"),
    ("objref_disk_bytes", "4"),
    ("objref_mem_bytes", "8"),
    ("jump_targets", "memory offsets (objrefs count 8)"),
];

pub struct OpcodeMap {
    pub json: String,
    pub markdown: String,
    pub summary: String,
}

pub fn build(w: &World) -> Res<OpcodeMap> {
    let c = count(w)?;
    let cx = Ctx::new(w);
    let uses = |n: u64| Json::Int(n as i64);
    let operands = |lay: &str| lay.chars().map(operand_doc).collect::<Vec<_>>();
    let op_list = |lay: &str| Json::List(operands(lay).into_iter().map(js).collect());

    let mut md = format!(
        "# Rocket League UnrealScript opcode map\n\nEngine: {ENGINE}. Generated from the installed packages; \
         {} functions/states decoded.\n\n## Encoding\n\n",
        c.funcs
    );
    let mut encoding = Vec::new();
    for &(k, v) in ENCODING {
        let _ = writeln!(md, "- **{k}**: {v}");
        encoding.push((k, if k.starts_with("objref") { Json::Int(v.parse().unwrap()) } else { js(v) }));
    }

    md += "\n## Expression tokens (0x00-0x6F)\n\n| Op | Name | Operands | Stock UE3 | Uses | Notes |\n|---|---|---|---|---|---|\n";
    let mut tokens = Vec::new();
    for k in 0..EXT_NATIVE_FIRST {
        let n = c.tok[k as usize];
        let Some((name, lay)) = token(k) else {
            let _ = writeln!(md, "| 0x{k:02X} | *(unused)* | | | {n} | not emitted by any shipped function |");
            tokens.push(Json::Obj(vec![("op", Json::Int(k as i64)), ("name", Json::Null), ("uses", uses(n))]));
            continue;
        };
        let entry = STOCK_UE3.iter().find(|s| s.0 == name);
        let stock = entry.and_then(|s| s.1);
        let moved = stock.is_some_and(|s| s != k);
        let note = RL_NOTES.iter().find(|x| x.0 == name).map_or("", |x| x.1);
        tokens.push(Json::Obj(vec![
            ("op", Json::Int(k as i64)),
            ("name", js(name)),
            ("layout", js(lay)),
            ("operands", op_list(lay)),
            ("stock_ue3", stock.map_or(Json::Null, |s| Json::Int(s as i64))),
            ("remapped", Json::Bool(moved)),
            ("rl_only", Json::Bool(entry.is_none())),
            ("uses", uses(n)),
            ("note", js(note)),
        ]));
        let mut stock_text = match stock {
            _ if entry.is_none() => "RL-only".to_string(),
            Some(s) => format!("0x{s:02X}"),
            None => String::new(),
        };
        if moved {
            stock_text += " (moved)";
        }
        let mut note = note.to_string();
        if n == 0 && !matches!(name, "EndParmValue" | "EndFunctionParms") {
            if !note.is_empty() {
                note += "; ";
            }
            note += "never emitted in shipped code - layout taken from stock UE3, unverified";
        }
        let _ = writeln!(md, "| 0x{k:02X} | {name} | {} | {stock_text} | {n} | {note} |", operands(lay).join(", "));
    }

    md += "\n## 0x57 dynamic-array sub-ops\n\n| Sub | Name | Operands | Uses |\n|---|---|---|---|\n";
    let mut array_ops = Vec::new();
    for &(k, name, lay) in ARRAY_OPS {
        let n = c.sub[k as usize];
        let _ = writeln!(md, "| 0x{k:02X} | {name} | {} | {n} |", operands(lay).join(", "));
        array_ops.push(Json::Obj(vec![
            ("sub", Json::Int(k as i64)),
            ("name", js(name)),
            ("layout", js(lay)),
            ("operands", op_list(lay)),
            ("uses", uses(n)),
        ]));
    }

    md += "\n## 0x38 primitive casts\n\n| Code | From | To | Uses |\n|---|---|---|---|\n";
    let mut casts = Vec::new();
    for &(k, from, to) in CASTS {
        let n = c.cast[k as usize];
        let _ = writeln!(md, "| 0x{k:02X} | {from} | {to} | {n} |");
        casts.push(Json::Obj(vec![("code", Json::Int(k as i64)), ("from", js(from)), ("to", js(to)), ("uses", uses(n))]));
    }

    md += "\n## Native functions\n\n| Index | Bytes | Function | Op | Prec | Signature | Uses |\n|---|---|---|---|---|---|---|\n";
    let mut list = w.natives().list.clone();
    list.sort_by_key(|n| n.0);
    let mut natives = Vec::new();
    for (idx, f) in list {
        let st = w.struct_info(f).ok_or("damaged native function")?;
        let params = cx.params(f);
        let sig: Vec<String> = params.list.iter().map(|&p| param_text(&cx, p, "optional ", "out ")).collect();
        let enc = if (0x80..0x100).contains(&idx) {
            format!("{idx:02X}")
        } else {
            format!("{:02X} {:02X}", 0x70 | (idx >> 8), idx & 0xFF)
        };
        let friendly = st.friendly.map_or_else(String::new, |n| cx.fname(f.pkg, n).into_owned());
        let operator = st.func_flags & FUNC_OPERATOR != 0;
        let ret = params.ret.map_or("void".to_string(), |r| cx.type_name(r));
        let n = c.native.get(idx as usize).copied().unwrap_or(0);
        let prec = if st.precedence != 0 { st.precedence.to_string() } else { String::new() };
        let _ = writeln!(
            md,
            "| {idx} (0x{idx:X}) | `{enc}` | {} | {} | {prec} | {ret} ({}) | {n} |",
            cx.path(f),
            if operator { &friendly } else { "" },
            sig.join(", ")
        );
        natives.push(Json::Obj(vec![
            ("index", Json::Int(idx as i64)),
            ("encoding", js(enc)),
            ("function", js(cx.path(f))),
            ("friendly", js(friendly)),
            ("operator", Json::Bool(operator)),
            ("preoperator", Json::Bool(st.func_flags & FUNC_PREOPERATOR != 0)),
            ("precedence", Json::Int(st.precedence as i64)),
            ("returns", js(ret)),
            ("params", Json::List(sig.into_iter().map(js).collect())),
            ("uses", uses(n)),
        ]));
    }

    let summary = format!(
        "{} tokens, {} array ops, {} casts, {} natives",
        TOKENS.len(),
        array_ops.len(),
        casts.len(),
        natives.len()
    );
    let root = Json::Obj(vec![
        ("game", js("Rocket League")),
        ("engine", js(ENGINE)),
        ("functions_scanned", uses(c.funcs)),
        ("encoding", Json::Obj(encoding)),
        ("tokens", Json::List(tokens)),
        ("array_ops", Json::List(array_ops)),
        ("casts", Json::List(casts)),
        ("natives", Json::List(natives)),
    ]);
    let mut json = String::new();
    root.write(&mut json, 0);
    Ok(OpcodeMap { json, markdown: md, summary })
}
