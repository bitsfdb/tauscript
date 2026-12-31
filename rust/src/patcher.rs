//! Compiles `.tas` files into export data.

use std::borrow::Cow;

use crate::compiler::compile_body;
use crate::model::*;
use crate::upk::Res;

pub struct Unit<'a> {
    pub path: &'a str,
    pub body: &'a str,
}

/// `function|state Path {` at the start of `s`: the path and the brace's offset.
fn unit_header(s: &str) -> Option<(&str, usize)> {
    let rest = s.strip_prefix("function").or_else(|| s.strip_prefix("state"))?;
    let path = rest.trim_start();
    if path.len() == rest.len() {
        return None;
    }
    let len = path.bytes().take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.')).count();
    let brace = path[len..].trim_start();
    (len > 0 && brace.starts_with('{')).then(|| (&path[..len], s.len() - brace.len()))
}

/// End of the block opened by the brace at `i`.
fn block_end(src: &str, i: usize) -> usize {
    let b = src.as_bytes();
    let mut depth = 0;
    let mut quote = None;
    let mut j = i;
    while j < b.len() {
        match (quote, b[j]) {
            (Some(_), b'\\') => j += 1,
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, c @ (b'"' | b'\'')) => quote = Some(c),
            (None, b'/') if b.get(j + 1) == Some(&b'/') => {
                j = src[j..].find('\n').map_or(b.len(), |n| j + n);
                continue;
            }
            (None, b'{') => depth += 1,
            (None, b'}') => {
                depth -= 1;
                if depth == 0 {
                    return j;
                }
            }
            _ => {}
        }
        j += 1;
    }
    b.len()
}

/// Split a source file into its function and state blocks.
pub fn split_units(src: &str) -> Vec<Unit<'_>> {
    let mut units = Vec::new();
    let mut at = 0;
    while at < src.len() {
        if let Some((path, brace)) = unit_header(&src[at..]) {
            let open = at + brace;
            units.push(Unit { path, body: &src[open + 1..block_end(src, open)] });
            at = open;
        }
        at = src[at..].find('\n').map_or(src.len(), |n| at + n + 1);
    }
    units
}

pub struct Compiled {
    pub pkg: u8,
    /// (export index, new data) of each changed function.
    pub changed: Vec<(i32, Vec<u8>)>,
}

/// Compile every block in a source file, grouped by package.
pub fn compile_source(cx: &Ctx, src: &str) -> Res<Vec<Compiled>> {
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    let src = if src.contains('\r') {
        Cow::Owned(src.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        Cow::Borrowed(src)
    };
    let units = split_units(&src);
    if units.is_empty() {
        return Err("no function or state blocks found".into());
    }
    let mut out: Vec<Compiled> = Vec::new();
    for u in units {
        let f = cx.w.find(u.path).filter(|&f| matches!(cx.cls(f), Cls::Function | Cls::State));
        let f = f.ok_or_else(|| format!("{}: no such function/state", u.path))?;
        let st = cx.w.struct_info(f).ok_or_else(|| format!("{}: damaged function data", u.path))?;
        let (script, mem) = compile_body(cx, f, u.body, true).map_err(|e| format!("{}: {e}", u.path))?;

        let old = cx.w.data(f);
        let mut new = Vec::with_capacity(old.len() + script.len());
        new.extend_from_slice(&old[..st.script_off - 8]);
        new.extend((mem as i32).to_le_bytes());
        new.extend((script.len() as i32).to_le_bytes());
        new.extend(&script);
        new.extend_from_slice(&old[(st.script_off + st.script_disk).min(old.len())..]);

        let k = out.iter().position(|c| c.pkg == f.pkg).unwrap_or_else(|| {
            out.push(Compiled { pkg: f.pkg, changed: Vec::new() });
            out.len() - 1
        });
        let changed = &mut out[k].changed;
        changed.retain(|c| c.0 != f.index || new[..] != *old);
        match changed.iter_mut().find(|c| c.0 == f.index) {
            Some(c) => c.1 = new,
            None if new[..] != *old => changed.push((f.index, new)),
            None => {}
        }
    }
    Ok(out)
}
