//! Number and string formatting that matches the original Python tool.

/// Shortest `%g`-style decimal that reads back as the same 32-bit float.
pub fn fmt_float(bits: u32) -> String {
    let f = f32::from_bits(bits);
    if !f.is_finite() || bits == 0x8000_0000 {
        return format!("asfloat(0x{bits:08x})");
    }
    let mut s = String::new();
    for p in 1..10 {
        s = fmt_g(f as f64, p);
        if s.parse::<f64>().is_ok_and(|v| (v as f32).to_bits() == bits) {
            break;
        }
    }
    match s.split_once('e') {
        Some((m, e)) if !m.contains('.') => format!("{m}.0e{e}"),
        None if !s.contains('.') => s + ".0",
        _ => s,
    }
}

/// C's `%.{p}g`.
fn fmt_g(v: f64, p: usize) -> String {
    let sci = format!("{v:.*e}", p - 1);
    let (m, e) = sci.split_once('e').unwrap();
    let e: i32 = e.parse().unwrap();
    let trim = |s: &str| if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s.to_string() };
    if e < -4 || e >= p as i32 {
        format!("{}e{}{:02}", trim(m), if e < 0 { '-' } else { '+' }, e.abs())
    } else {
        trim(&format!("{v:.*}", (p as i32 - 1 - e) as usize))
    }
}

/// Python's `repr` of a float.
pub fn repr_float(v: f64) -> String {
    if v.is_nan() {
        return "nan".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "inf" } else { "-inf" }.into();
    }
    let sci = format!("{v:e}");
    let (m, e) = sci.split_once('e').unwrap();
    let e: i32 = e.parse().unwrap();
    if v != 0.0 && !(-4..16).contains(&e) {
        return format!("{m}e{}{:02}", if e < 0 { '-' } else { '+' }, e.abs());
    }
    let s = v.to_string();
    if s.contains('.') {
        s
    } else {
        s + ".0"
    }
}

/// Python's `repr` of a string.
pub fn repr_str(s: impl Iterator<Item = char> + Clone) -> String {
    let q = if s.clone().any(|c| c == '\'') && !s.clone().any(|c| c == '"') { '"' } else { '\'' };
    let mut out = String::from(q);
    for c in s {
        match c {
            '\n' => out += "\\n",
            '\r' => out += "\\r",
            '\t' => out += "\\t",
            '\\' => out += "\\\\",
            c if c == q => {
                out.push('\\');
                out.push(c);
            }
            ' '..='~' => out.push(c),
            // escape_debug leaves printable characters alone
            c if c as u32 >= 0xa1 && c != '\u{ad}' && c.escape_debug().count() == 1 => out.push(c),
            c if (c as u32) < 0x100 => out += &format!("\\x{:02x}", c as u32),
            c if (c as u32) < 0x10000 => out += &format!("\\u{:04x}", c as u32),
            c => out += &format!("\\U{:08x}", c as u32),
        }
    }
    out.push(q);
    out
}
