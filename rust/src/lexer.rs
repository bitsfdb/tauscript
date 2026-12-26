//! Tokenizer for `.tas` source.

use std::borrow::Cow;

use crate::upk::Res;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum K {
    Int,
    Float,
    Str,
    UStr,
    Name,
    Id,
    Op,
    Eof,
}

#[derive(Clone, Debug)]
pub enum Val<'a> {
    S(Cow<'a, str>),
    W(Vec<u16>),
    I(i128),
    F(f64),
    None,
}

#[derive(Clone, Debug)]
pub struct Tok<'a> {
    pub kind: K,
    pub val: Val<'a>,
    /// Byte offset in the source.
    pub pos: usize,
    /// Lower-case number suffix, or 0.
    pub suffix: u8,
}

impl Tok<'_> {
    /// The text of an identifier, operator, name or string token.
    pub fn text(&self) -> &str {
        match &self.val {
            Val::S(s) => s,
            _ => "",
        }
    }

    pub fn describe(&self) -> String {
        match &self.val {
            Val::S(s) => format!("'{s}'"),
            Val::W(w) => format!("{:?}", String::from_utf16_lossy(w)),
            Val::I(i) => i.to_string(),
            Val::F(f) => f.to_string(),
            Val::None => "end of input".into(),
        }
    }
}

/// Undo backslash escapes as UTF-16 units.
fn unescape(s: &str) -> Res<Vec<u16>> {
    let mut out = Vec::with_capacity(s.len());
    let mut it = s.chars();
    let mut buf = [0; 2];
    while let Some(c) = it.next() {
        if c != '\\' {
            out.extend_from_slice(c.encode_utf16(&mut buf));
            continue;
        }
        match it.next() {
            None => out.push('\\' as u16),
            Some('n') => out.push(10),
            Some('t') => out.push(9),
            Some('r') => out.push(13),
            Some('0') => out.push(0),
            Some(k @ ('x' | 'u')) => {
                let len = if k == 'x' { 2 } else { 4 };
                let hex: String = it.by_ref().take(len).collect();
                let ok = hex.bytes().all(|b| b.is_ascii_hexdigit());
                out.push(u16::from_str_radix(&hex, 16).ok().filter(|_| ok).ok_or_else(|| format!("bad escape \\{k}{hex}"))?);
            }
            Some(c) => out.extend_from_slice(c.encode_utf16(&mut buf)),
        }
    }
    Ok(out)
}

fn unescape_str(s: &str) -> Res<Cow<'_, str>> {
    if !s.contains('\\') {
        return Ok(Cow::Borrowed(s));
    }
    String::from_utf16(&unescape(s)?).map(Cow::Owned).map_err(|_| "unpaired surrogate in string".into())
}

fn escape_unit(out: &mut String, u: u16, quote: u8) {
    use std::fmt::Write;
    let _ = match u {
        10 => out.write_str("\\n"),
        9 => out.write_str("\\t"),
        13 => out.write_str("\\r"),
        _ if u == b'\\' as u16 || u == quote as u16 => write!(out, "\\{}", u as u8 as char),
        0x20..=0x7e => out.write_char(u as u8 as char),
        0..=0xff => write!(out, "\\x{u:02x}"),
        _ => write!(out, "\\u{u:04x}"),
    };
}

pub fn escape(s: impl IntoIterator<Item = u16>, quote: u8) -> String {
    let mut out = String::new();
    for u in s {
        escape_unit(&mut out, u, quote);
    }
    out
}

const PUNCT: [&[&str]; 4] = [
    &[">>>="],
    &[">>>", "<<=", ">>=", "..."],
    &[
        "==", "!=", "<=", ">=", "&&", "||", "^^", "+=", "-=", "*=", "/=", "@=", "$=", "++", "--", "<<", ">>", "~=",
        "**", "?.", "::", "->",
    ],
    &[
        ",", ".", "(", ")", "[", "]", "{", "}", ";", ":", "#", "@", "<", ">", "+", "-", "*", "/", "%", "!", "~", "&",
        "|", "^", "=", "$", "?", "'",
    ],
];

fn punct(b: &[u8]) -> Option<&'static str> {
    // Most operators are one character; skip the longer lists when they cannot match.
    let long = b.get(1).is_some_and(|c| b"=>.<&|^+-*:".contains(c));
    let lists = if long { &PUNCT[..] } else { &PUNCT[3..] };
    lists.iter().flat_map(|l| l.iter()).find(|p| b.starts_with(p.as_bytes())).copied()
}

fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

fn digits(b: &[u8], mut i: usize) -> usize {
    while b.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    i
}

/// End of an exponent at `i`, or `i` if there is none.
fn exponent(b: &[u8], i: usize) -> usize {
    if !matches!(b.get(i), Some(b'e' | b'E')) {
        return i;
    }
    let s = i + 1 + matches!(b.get(i + 1), Some(b'+' | b'-')) as usize;
    let e = digits(b, s);
    if e > s {
        e
    } else {
        i
    }
}

/// A number starting at `start` (a digit or a minus sign): token and end offset.
fn number(src: &str, start: usize) -> Res<(Tok<'_>, usize)> {
    let b = src.as_bytes();
    let neg = b[start] == b'-';
    let i = start + neg as usize;
    let mut float = false;
    let mut end;
    let mut hex = false;
    if b[i] == b'0' && matches!(b.get(i + 1), Some(b'x' | b'X')) && b.get(i + 2).is_some_and(u8::is_ascii_hexdigit) {
        hex = true;
        end = i + 2;
        while b.get(end).is_some_and(u8::is_ascii_hexdigit) {
            end += 1;
        }
    } else {
        end = digits(b, i);
        if b.get(end) == Some(&b'.') {
            float = true;
            end = exponent(b, digits(b, end + 1));
        } else if exponent(b, end) > end {
            float = true;
            end = exponent(b, end);
        }
    }
    let body = &src[i..end];
    let mut suffix = 0;
    if let Some(c) = b.get(end).map(u8::to_ascii_lowercase).filter(|c| b"fqbis".contains(c)) {
        suffix = c;
        end += 1;
    }
    let (kind, val) = if float {
        let v: f64 = body.parse().map_err(|_| format!("bad number {body}"))?;
        (K::Float, Val::F(if neg { -v } else { v }))
    } else {
        let v = if hex { i128::from_str_radix(&body[2..], 16) } else { body.parse() };
        let v = v.map_err(|_| format!("number {body} is too large"))?;
        if suffix == b'f' {
            (K::Float, Val::F(if neg { -(v as f64) } else { v as f64 }))
        } else {
            (K::Int, Val::I(if neg { -v } else { v }))
        }
    };
    Ok((Tok { kind, val, pos: start, suffix }, end))
}

/// Whether a minus sign after these tokens starts a negative number.
fn allows_neg(toks: &[Tok]) -> bool {
    let Some(t) = toks.last() else { return true };
    match t.kind {
        K::Id => ["return", "until", "goto", "defaultparm"].iter().any(|k| t.text().eq_ignore_ascii_case(k)),
        K::Op => !matches!(t.text(), ")" | "]"),
        _ => false,
    }
}

pub fn tokenize(src: &str) -> Res<Vec<Tok<'_>>> {
    let b = src.as_bytes();
    let mut toks: Vec<Tok> = Vec::with_capacity(src.len() / 4 + 2);
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b' ' || c == b'\n' {
            i += 1;
            continue;
        }
        let tok = |kind, val| Tok { kind, val, pos: i, suffix: 0 };
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            i = src[i..].find('\n').map_or(b.len(), |n| i + n);
            continue;
        }
        if c == b'/' && b.get(i + 1) == Some(&b'*') {
            if let Some(n) = src[i + 2..].find("*/") {
                i += n + 4;
                continue;
            }
        }
        let wide = matches!(c, b'u' | b'U') && b.get(i + 1) == Some(&b'"');
        if c == b'"' || wide {
            let start = i + 1 + wide as usize;
            let mut j = start;
            while j < b.len() && b[j] != b'"' {
                j += if b[j] == b'\\' { 2 } else { 1 };
            }
            if j >= b.len() {
                return Err(format!("unterminated string at {i}"));
            }
            // A backslash before a multi-byte character can leave j inside it, never on a quote.
            let body = &src[start..j];
            toks.push(if wide { tok(K::UStr, Val::W(unescape(body)?)) } else { tok(K::Str, Val::S(unescape_str(body)?)) });
            i = j + 1;
            continue;
        }
        if c == b'\'' {
            let n = src[i + 1..].find('\'').ok_or_else(|| format!("unterminated name at {i}"))?;
            toks.push(tok(K::Name, Val::S(unescape_str(&src[i + 1..i + 1 + n])?)));
            i += n + 2;
            continue;
        }
        if c.is_ascii_digit() || (c == b'-' && b.get(i + 1).is_some_and(u8::is_ascii_digit) && allows_neg(&toks)) {
            let (t, end) = number(src, i)?;
            toks.push(t);
            i = end;
            continue;
        }
        if c.is_ascii_alphabetic() || c == b'_' {
            let mut j = i + 1;
            while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') {
                j += 1;
            }
            toks.push(tok(K::Id, Val::S(Cow::Borrowed(&src[i..j]))));
            i = j;
            continue;
        }
        if let Some(p) = punct(&b[i..]) {
            toks.push(tok(K::Op, Val::S(Cow::Borrowed(p))));
            i += p.len();
            continue;
        }
        let ch = src[i..].chars().next().unwrap();
        if !is_space(ch) {
            return Err(format!("bad character {ch:?} at {i}"));
        }
        i += ch.len_utf8();
    }
    toks.push(Tok { kind: K::Eof, val: Val::None, pos: b.len(), suffix: 0 });
    Ok(toks)
}
