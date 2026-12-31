//! Package reader and writer.
//!
//! Only the header is read when a package is opened. Export data is
//! decompressed one zlib block (128 KiB) at a time, when it is first needed,
//! and saving reuses the original compressed bytes of every unchanged block.

use std::borrow::Cow;
use std::fs::File;
use std::hash::{BuildHasherDefault, Hasher};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use aes::cipher::{generic_array::GenericArray, BlockDecrypt, BlockEncrypt, KeyInit};
use aes::Aes256;

use crate::par;

pub type Res<T> = Result<T, String>;

/// AES-256 key (ECB, no padding) of the cooked package headers.
const PACKAGE_KEY: [u8; 32] = [
    0xc7, 0xdf, 0x6b, 0x13, 0x25, 0x2a, 0xcc, 0x71, 0x47, 0xbb, 0x51, 0xc9, 0x8a, 0xd7, 0xe3, 0x4b, 0x7f, 0xe5, 0x00,
    0xb7, 0x7f, 0xa5, 0xfa, 0xb2, 0x93, 0xe2, 0xf2, 0x4e, 0x6b, 0x17, 0xe7, 0x79,
];
const TAG: u32 = 0x9E2A83C1;

/// Stop on damaged game data found after loading, where no caller can recover.
fn fatal(msg: String) -> ! {
    eprintln!("error: {msg}");
    std::process::exit(1)
}

// ---------------------------------------------------------------- reading

pub struct Reader<'a> {
    pub d: &'a [u8],
    pub p: usize,
}

macro_rules! num {
    ($name:ident, $t:ty, $n:expr) => {
        pub fn $name(&mut self) -> Option<$t> {
            let b = self.d.get(self.p..self.p.checked_add($n)?)?;
            self.p += $n;
            Some(<$t>::from_le_bytes(b.try_into().unwrap()))
        }
    };
}

impl<'a> Reader<'a> {
    pub fn new(d: &'a [u8], p: usize) -> Self {
        Reader { d, p }
    }
    num!(u8, u8, 1);
    num!(u16, u16, 2);
    num!(i32, i32, 4);
    num!(u32, u32, 4);
    num!(i64, i64, 8);
    num!(u64, u64, 8);

    pub fn raw(&mut self, n: usize) -> Option<&'a [u8]> {
        let b = self.d.get(self.p..self.p.checked_add(n)?)?;
        self.p += n;
        Some(b)
    }

    pub fn name(&mut self) -> Option<NameRef> {
        Some(NameRef { idx: self.i32()?, num: self.i32()? })
    }

    /// Append an FString to `out`.
    fn fstring(&mut self, out: &mut String) -> Option<()> {
        let n = self.i32()?;
        if n > 0 {
            let b = self.raw(n as usize)?;
            let b = &b[..b.len() - 1];
            match std::str::from_utf8(b) {
                Ok(s) if b.is_ascii() => out.push_str(s),
                _ => out.extend(b.iter().map(|&c| c as char)),
            }
        } else if n < 0 {
            let b = self.raw(n.unsigned_abs() as usize * 2)?;
            let units = b[..b.len() - 2].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]]));
            out.extend(char::decode_utf16(units).map(|c| c.unwrap_or('\u{FFFD}')));
        }
        Some(())
    }

    pub fn skip_fstring(&mut self) -> Option<()> {
        let n = self.i32()?;
        let len = if n >= 0 { n as usize } else { n.unsigned_abs() as usize * 2 };
        self.raw(len).map(|_| ())
    }

    fn count(&mut self) -> Option<usize> {
        self.i32().map(|n| n.max(0) as usize)
    }
}

// ------------------------------------------------- case-insensitive hashing

const HASH_SEED: u64 = 0xcbf2_9ce4_8422_2325;

fn hash_byte(h: u64, b: u8) -> u64 {
    (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3)
}

/// Continue a hash with the lower-case form of `s`.
fn hash_lower(mut h: u64, s: &str) -> u64 {
    if s.is_ascii() {
        for b in s.bytes() {
            h = hash_byte(h, b.to_ascii_lowercase());
        }
    } else {
        for b in s.to_lowercase().bytes() {
            h = hash_byte(h, b);
        }
    }
    h
}

pub fn eq_lower(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || (!(a.is_ascii() && b.is_ascii()) && a.to_lowercase() == b.to_lowercase())
}

pub fn lower(s: &str) -> String {
    if s.is_ascii() {
        s.to_ascii_lowercase()
    } else {
        s.to_lowercase()
    }
}

#[derive(Default)]
pub struct PreHashed(u64);

impl Hasher for PreHashed {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, _: &[u8]) {
        unreachable!("only u64 keys")
    }
    fn write_u64(&mut self, v: u64) {
        self.0 = (v ^ (v >> 32)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}

/// Hash of a string -> first position holding it.
type HashIndex = std::collections::HashMap<u64, u32, BuildHasherDefault<PreHashed>>;

// ---------------------------------------------------------------- tables

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct NameRef {
    pub idx: i32,
    pub num: i32,
}

#[derive(Clone, Copy)]
pub struct Import {
    pub class_package: NameRef,
    pub class_name: NameRef,
    pub outer: i32,
    pub name: NameRef,
}

#[derive(Clone, Copy)]
pub struct Export {
    pub class_index: i32,
    pub super_index: i32,
    pub outer: i32,
    pub name: NameRef,
    pub serial_size: i32,
    pub serial_offset: i64,
    table_pos: u32,
}

/// Names and imports added to a package by the compiler.
pub struct Edits {
    pub names: Vec<Arc<str>>,
    pub imports: Vec<Import>,
}

pub static NO_EDITS: Edits = Edits::new();

impl Edits {
    pub const fn new() -> Self {
        Edits { names: Vec::new(), imports: Vec::new() }
    }
}

struct Block {
    at: usize,
    csize: usize,
    uoff: usize,
    usize: usize,
    data: OnceLock<Vec<u8>>,
}

struct ChunkBlob {
    raw: Vec<u8>,
    block_size: usize,
    blocks: Vec<Block>,
}

struct Chunk {
    uo: usize,
    us: usize,
    co: u64,
    cs: usize,
    extra: Vec<u8>,
    blob: OnceLock<ChunkBlob>,
}

pub struct Package {
    pub path: PathBuf,
    pub short: String,
    pub file_len: u64,
    file: File,
    /// The first bytes of the file, up to the first compressed chunk.
    raw_header: Vec<u8>,
    /// The same with the encrypted part decrypted.
    header: Vec<u8>,
    dec_end: usize,
    total_header_size: usize,
    garbage_size: usize,
    name_offset: usize,
    import_offset: usize,
    export_offset: usize,
    p_counts: usize,
    p_last_gen: Option<usize>,
    p_garbage: usize,
    chunks: Vec<Chunk>,
    chunk_entry_size: usize,
    name_buf: String,
    name_ends: Vec<u32>,
    name_flags: Vec<u64>,
    name_index: OnceLock<HashIndex>,
    pub imports: Vec<Import>,
    pub exports: Vec<Export>,
    export_index: OnceLock<HashIndex>,
}

#[cfg(unix)]
fn read_at(f: &File, buf: &mut [u8], at: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(f, buf, at)
}

#[cfg(windows)]
fn read_at(f: &File, mut buf: &mut [u8], mut at: u64) -> std::io::Result<()> {
    while !buf.is_empty() {
        let n = std::os::windows::fs::FileExt::seek_read(f, buf, at)?;
        if n == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        buf = &mut buf[n..];
        at += n as u64;
    }
    Ok(())
}

fn crypt(data: &mut [u8], encrypt: bool) {
    let aes = Aes256::new(GenericArray::from_slice(&PACKAGE_KEY));
    // Batches let the cipher use its parallel AES-NI path.
    let mut batch = [GenericArray::default(); 64];
    for part in data.chunks_mut(64 * 16) {
        let n = part.len() / 16;
        for (b, src) in batch.iter_mut().zip(part.chunks_exact(16)) {
            b.copy_from_slice(src);
        }
        if encrypt {
            aes.encrypt_blocks(&mut batch[..n]);
        } else {
            aes.decrypt_blocks(&mut batch[..n]);
        }
        for (b, dst) in batch.iter().zip(part.chunks_exact_mut(16)) {
            dst.copy_from_slice(b);
        }
    }
}

struct Summary {
    total_header_size: usize,
    counts: [i32; 11],
    p_counts: usize,
    p_last_gen: Option<usize>,
    p_garbage: usize,
    garbage_size: usize,
    chunk_info_offset: usize,
}

fn parse_summary(d: &[u8]) -> Option<Summary> {
    let mut r = Reader::new(d, 8);
    let total_header_size = r.count()?;
    r.skip_fstring()?;
    r.u32()?;
    let p_counts = r.p;
    let mut counts = [0; 11];
    for c in &mut counts {
        *c = r.i32()?;
    }
    r.raw(16)?;
    let gens = r.count()?;
    let p_last_gen = if gens > 0 { Some(r.p + 12 * (gens - 1)) } else { None };
    r.raw(gens.checked_mul(12)?)?;
    r.raw(12)?;
    let n = r.count()?;
    r.raw(n.checked_mul(16)?)?;
    r.u32()?;
    for _ in 0..r.count()? {
        r.skip_fstring()?;
    }
    for _ in 0..r.count()? {
        r.raw(20)?;
        let n = r.count()?;
        r.raw(n.checked_mul(4)?)?;
    }
    let p_garbage = r.p;
    let garbage_size = r.count()?;
    let chunk_info_offset = r.count()?;
    r.i32()?;
    Some(Summary { total_header_size, counts, p_counts, p_last_gen, p_garbage, garbage_size, chunk_info_offset })
}

fn parse_chunks(s: &Summary, name_offset: usize, dec: &[u8], esize: usize, file_len: u64) -> Option<Vec<Chunk>> {
    let mut r = Reader::new(dec, s.chunk_info_offset);
    let n = r.count()?;
    if name_offset + s.chunk_info_offset + 4 + esize * n + s.garbage_size != s.total_header_size {
        return None;
    }
    let mut out: Vec<Chunk> = Vec::with_capacity(n);
    for _ in 0..n {
        let (uo, us, co, cs) = (r.i64()?, r.i32()?, r.i64()?, r.i32()?);
        let extra = r.raw(esize - 24)?.to_vec();
        if uo < 0 || us < 0 || co < 0 || cs <= 0 || co as u64 + cs as u64 > file_len {
            return None;
        }
        let c = Chunk { uo: uo as usize, us: us as usize, co: co as u64, cs: cs as usize, extra, blob: OnceLock::new() };
        if out.last().is_some_and(|p| p.uo + p.us != c.uo) {
            return None;
        }
        out.push(c);
    }
    Some(out)
}

impl Package {
    pub fn open(path: &Path) -> Res<Package> {
        Self::open_inner(path).map_err(|e| format!("{}: {e}", path.display()))
    }

    fn open_inner(path: &Path) -> Res<Package> {
        let mut file = File::open(path).map_err(|e| e.to_string())?;
        let file_len = file.metadata().map_err(|e| e.to_string())?.len();
        let io = |e: std::io::Error| e.to_string();
        let mut raw_header = Vec::new();
        (&mut file).take(12).read_to_end(&mut raw_header).map_err(io)?;
        let mut r = Reader::new(&raw_header, 0);
        if r.u32() != Some(TAG) {
            return Err("not a UE3 package".into());
        }
        r.p = 8;
        // The rounded-up encrypted region can run a few bytes past the header.
        let want = (r.count().ok_or("truncated package")? as u64 + 16).min(file_len);
        raw_header.resize((want as usize).max(12), 0);
        read_at(&file, &mut raw_header[12..], 12).map_err(io)?;

        let s = parse_summary(&raw_header).ok_or("truncated package summary")?;
        let [name_count, name_offset, export_count, export_offset, import_count, import_offset, ..] = s.counts;
        if name_offset < 0 || export_offset < 0 || import_offset < 0 {
            return Err("bad table offset".into());
        }
        let name_offset = name_offset as usize;
        let enc = s
            .total_header_size
            .checked_sub(s.garbage_size)
            .and_then(|n| n.checked_sub(name_offset))
            .ok_or("bad header sizes")?;
        let dec_end = (name_offset + ((enc + 15) & !15)).min(raw_header.len());
        let dec_end = name_offset + ((dec_end - name_offset.min(dec_end)) & !15);
        if dec_end > raw_header.len() {
            return Err("bad header sizes".into());
        }
        let mut header = raw_header.clone();
        crypt(&mut header[name_offset..dec_end], false);

        let dec = &header[name_offset..dec_end];
        let (chunk_entry_size, chunks) = [36, 24]
            .into_iter()
            .find_map(|e| parse_chunks(&s, name_offset, dec, e, file_len).map(|c| (e, c)))
            .ok_or("unrecognised compressed chunk table layout")?;

        let mut p = Package {
            path: path.to_path_buf(),
            short: path.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
            file_len,
            file,
            dec_end,
            total_header_size: s.total_header_size,
            garbage_size: s.garbage_size,
            name_offset,
            import_offset: import_offset as usize,
            export_offset: export_offset as usize,
            p_counts: s.p_counts,
            p_last_gen: s.p_last_gen,
            p_garbage: s.p_garbage,
            chunks,
            chunk_entry_size,
            name_buf: String::new(),
            name_ends: Vec::new(),
            name_flags: Vec::new(),
            name_index: OnceLock::new(),
            imports: Vec::new(),
            exports: Vec::new(),
            export_index: OnceLock::new(),
            raw_header,
            header,
        };
        p.parse_tables(name_count, import_count, export_count).ok_or("truncated package tables")?;
        Ok(p)
    }

    fn parse_tables(&mut self, names: i32, imports: i32, exports: i32) -> Option<()> {
        let mut r = Reader::new(&self.header, self.name_offset);
        for _ in 0..names {
            r.fstring(&mut self.name_buf)?;
            self.name_ends.push(self.name_buf.len() as u32);
            self.name_flags.push(r.u64()?);
        }
        r.p = self.import_offset;
        for _ in 0..imports {
            self.imports.push(Import {
                class_package: r.name()?,
                class_name: r.name()?,
                outer: r.i32()?,
                name: r.name()?,
            });
        }
        r.p = self.export_offset;
        for _ in 0..exports {
            let table_pos = r.p as u32;
            let (class_index, super_index, outer) = (r.i32()?, r.i32()?, r.i32()?);
            let name = r.name()?;
            r.raw(12)?; // archetype, object flags
            let (serial_size, serial_offset) = (r.i32()?, r.i64()?);
            r.u32()?; // export flags
            let net = r.count()?;
            r.raw(net.checked_mul(4)?)?;
            r.raw(20)?; // guid, package flags
            self.exports.push(Export {
                class_index,
                super_index,
                outer,
                name,
                serial_size,
                serial_offset,
                table_pos,
            });
        }
        Some(())
    }

    /// The plain-text start of the file. Changes with any rebuild of the package.
    pub fn summary_bytes(&self) -> &[u8] {
        &self.raw_header[..self.name_offset]
    }

    // ------------------------------------------------------------ names

    pub fn base_name(&self, idx: i32) -> Option<&str> {
        let i = usize::try_from(idx).ok()?;
        let end = *self.name_ends.get(i)? as usize;
        let start = if i == 0 { 0 } else { self.name_ends[i - 1] as usize };
        Some(&self.name_buf[start..end])
    }

    /// A name table entry without its number.
    pub fn name_entry<'a>(&'a self, ed: &Edits, idx: i32) -> Option<Cow<'a, str>> {
        if let Some(n) = self.base_name(idx) {
            return Some(Cow::Borrowed(n));
        }
        let i = usize::try_from(idx).ok()?.checked_sub(self.name_ends.len())?;
        ed.names.get(i).map(|n| Cow::Owned(n.to_string()))
    }

    pub fn fname<'a>(&'a self, ed: &Edits, r: NameRef) -> Cow<'a, str> {
        match self.name_entry(ed, r.idx) {
            None => Cow::Owned(format!("<badname:{}>", r.idx)),
            Some(n) if r.num == 0 => n,
            Some(n) => Cow::Owned(format!("{n}_{}", r.num as i64 - 1)),
        }
    }

    pub fn find_name(&self, ed: &Edits, s: &str) -> Option<i32> {
        let n = self.name_ends.len() as i32;
        let index = self.name_index.get_or_init(|| {
            let mut m = HashIndex::with_capacity_and_hasher(n as usize, Default::default());
            for i in 0..n {
                m.entry(hash_lower(HASH_SEED, self.base_name(i).unwrap())).or_insert(i as u32);
            }
            m
        });
        let hit = index.get(&hash_lower(HASH_SEED, s)).and_then(|&i| {
            let same = |i: &i32| eq_lower(self.base_name(*i).unwrap(), s);
            Some(i as i32).filter(same).or_else(|| (0..n).find(same))
        });
        hit.or_else(|| ed.names.iter().position(|x| eq_lower(x, s)).map(|i| n + i as i32))
    }

    pub fn add_name(&self, ed: &mut Edits, s: &str) -> i32 {
        self.find_name(ed, s).unwrap_or_else(|| {
            ed.names.push(s.into());
            (self.name_ends.len() + ed.names.len() - 1) as i32
        })
    }

    /// The most common name flags, which new names get too.
    fn common_name_flags(&self) -> u64 {
        let mut counts: Vec<(u64, usize)> = Vec::new();
        for &f in &self.name_flags {
            match counts.iter_mut().find(|c| c.0 == f) {
                Some(c) => c.1 += 1,
                None => counts.push((f, 1)),
            }
        }
        let mut best = (0, 0);
        for c in counts {
            if c.1 > best.1 {
                best = c;
            }
        }
        best.0
    }

    // ---------------------------------------------------------- objects

    pub fn export(&self, idx: i32) -> Option<&Export> {
        self.exports.get(usize::try_from(idx).ok()?.checked_sub(1)?)
    }

    pub fn import<'a>(&'a self, ed: &'a Edits, r: i32) -> Option<&'a Import> {
        let i = usize::try_from(-(r as i64)).ok()?.checked_sub(1)?;
        self.imports.get(i).or_else(|| ed.imports.get(i.checked_sub(self.imports.len())?))
    }

    /// (name, outer) of an object reference.
    fn obj_entry(&self, ed: &Edits, r: i32) -> Option<(NameRef, i32)> {
        if r > 0 {
            self.export(r).map(|e| (e.name, e.outer))
        } else {
            self.import(ed, r).map(|i| (i.name, i.outer))
        }
    }

    pub fn obj_name<'a>(&'a self, ed: &Edits, r: i32) -> Cow<'a, str> {
        self.obj_entry(ed, r).map_or(Cow::Borrowed("None"), |(n, _)| self.fname(ed, n))
    }

    pub fn obj_class<'a>(&'a self, ed: &Edits, r: i32) -> Cow<'a, str> {
        if r > 0 {
            match self.export(r).map_or(0, |e| e.class_index) {
                0 => Cow::Borrowed("Class"),
                c => self.obj_name(ed, c),
            }
        } else {
            self.import(ed, r).map_or(Cow::Borrowed("None"), |i| self.fname(ed, i.class_name))
        }
    }

    pub fn obj_path(&self, ed: &Edits, mut r: i32) -> String {
        let mut parts = Vec::with_capacity(4);
        while r != 0 && parts.len() < 64 {
            let Some((n, outer)) = self.obj_entry(ed, r) else { break };
            parts.push(self.fname(ed, n));
            r = outer;
        }
        let mut out = String::with_capacity(parts.iter().map(|p| p.len() + 1).sum());
        for (i, p) in parts.iter().rev().enumerate() {
            if i > 0 {
                out.push('.');
            }
            out.push_str(p);
        }
        out
    }

    fn path_state(&self, r: i32, memo: &mut [u64], depth: usize) -> u64 {
        if r > 0 && memo.get(r as usize - 1).is_some_and(|&m| m != 0) {
            return memo[r as usize - 1];
        }
        if depth >= 64 {
            return hash_lower(HASH_SEED, &self.obj_path(&NO_EDITS, r));
        }
        let Some((name, outer)) = self.obj_entry(&NO_EDITS, r) else { return HASH_SEED };
        let mut h = HASH_SEED;
        if outer != 0 {
            h = hash_byte(self.path_state(outer, memo, depth + 1), b'.');
        }
        h = hash_lower(h, &self.fname(&NO_EDITS, name));
        if r > 0 {
            memo[r as usize - 1] = h;
        }
        h
    }

    /// Build the path index now rather than on the first lookup.
    pub fn index_exports(&self) -> &HashIndex {
        self.export_index.get_or_init(|| {
            let n = self.exports.len();
            let mut memo = vec![0u64; n];
            let mut m = HashIndex::with_capacity_and_hasher(n, Default::default());
            for i in 1..=n {
                let h = self.path_state(i as i32, &mut memo, 0);
                m.entry(h).or_insert(i as u32);
            }
            m
        })
    }

    /// First export with this path, ignoring case.
    pub fn find_export(&self, path: &str) -> Option<i32> {
        let &i = self.index_exports().get(&hash_lower(HASH_SEED, path))?;
        let same = |i: &i32| eq_lower(&self.obj_path(&NO_EDITS, *i), path);
        Some(i as i32).filter(same).or_else(|| (1..=self.exports.len() as i32).find(same))
    }

    // ------------------------------------------------------------- data

    fn blob<'a>(&'a self, c: &'a Chunk) -> &'a ChunkBlob {
        c.blob.get_or_init(|| {
            self.read_blob(c).unwrap_or_else(|e| fatal(format!("{}: {e}", self.path.display())))
        })
    }

    fn read_blob(&self, c: &Chunk) -> Res<ChunkBlob> {
        let mut raw = vec![0; c.cs];
        read_at(&self.file, &mut raw, c.co).map_err(|e| e.to_string())?;
        let mut r = Reader::new(&raw, 0);
        let bad = || "damaged compressed chunk".to_string();
        if r.u32() != Some(TAG) {
            return Err("bad chunk tag".into());
        }
        let block_size = r.u32().ok_or_else(bad)? as usize;
        r.u32().ok_or_else(bad)?;
        let total = r.u32().ok_or_else(bad)? as usize;
        if total != c.us || block_size == 0 {
            return Err(bad());
        }
        let mut blocks = Vec::new();
        let mut uoff = 0;
        while uoff < total {
            let (csize, usize) = (r.u32().ok_or_else(bad)? as usize, r.u32().ok_or_else(bad)? as usize);
            if usize == 0 {
                return Err(bad());
            }
            blocks.push(Block { at: 0, csize, uoff, usize, data: OnceLock::new() });
            uoff += usize;
        }
        let mut at = r.p;
        for b in &mut blocks {
            b.at = at;
            at += b.csize;
        }
        if at > raw.len() || uoff != total {
            return Err(bad());
        }
        Ok(ChunkBlob { raw, block_size, blocks })
    }

    fn block<'a>(&self, blob: &'a ChunkBlob, b: &'a Block) -> &'a [u8] {
        b.data.get_or_init(|| {
            let mut out = Vec::with_capacity(b.usize);
            let mut z = flate2::Decompress::new(true);
            let src = &blob.raw[b.at..b.at + b.csize];
            let ok = z.decompress_vec(src, &mut out, flate2::FlushDecompress::Finish);
            if !matches!(ok, Ok(flate2::Status::StreamEnd)) || out.len() != b.usize {
                fatal(format!("{}: damaged compressed block", self.path.display()));
            }
            out
        })
    }

    /// Uncompressed bytes at an offset of the unpacked package.
    fn data(&self, off: usize, len: usize) -> Cow<'_, [u8]> {
        let ci = self.chunks.partition_point(|c| c.uo + c.us <= off);
        if let Some(c) = self.chunks.get(ci).filter(|c| c.uo <= off) {
            let blob = self.blob(c);
            let rel = off - c.uo;
            let b = &blob.blocks[blob.blocks.partition_point(|b| b.uoff + b.usize <= rel)];
            let s = rel - b.uoff;
            if s + len <= b.usize {
                return Cow::Borrowed(&self.block(blob, b)[s..s + len]);
            }
        }
        let mut out = Vec::with_capacity(len.min(1 << 24));
        let first = self.chunks.first().map_or(self.header.len(), |c| c.uo);
        let mut p = off;
        let end = off.saturating_add(len);
        if p < first {
            let e = end.min(first).min(self.header.len());
            out.extend_from_slice(self.header.get(p..e).unwrap_or(&[]));
            p = end.min(first);
        }
        for c in self.chunks.iter().skip(self.chunks.partition_point(|c| c.uo + c.us <= p)) {
            if p >= end {
                break;
            }
            let blob = self.blob(c);
            let from = blob.blocks.partition_point(|b| c.uo + b.uoff + b.usize <= p);
            for b in &blob.blocks[from..] {
                if p >= end {
                    break;
                }
                let s = p - c.uo - b.uoff;
                let e = b.usize.min(s + end - p);
                out.extend_from_slice(&self.block(blob, b)[s..e]);
                p += e - s;
            }
        }
        Cow::Owned(out)
    }

    pub fn export_data(&self, e: &Export) -> Cow<'_, [u8]> {
        match (usize::try_from(e.serial_offset), usize::try_from(e.serial_size)) {
            (Ok(off), Ok(len)) if len > 0 => self.data(off, len),
            _ => Cow::Borrowed(&[]),
        }
    }

    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    /// Decompress a whole chunk ahead of use.
    pub fn preload_chunk(&self, i: usize) {
        let blob = self.blob(&self.chunks[i]);
        for b in &blob.blocks {
            self.block(blob, b);
        }
    }

    // ---------------------------------------------------------- writing

    /// Write a copy of the package with some exports' data replaced and the
    /// edits' names and imports added.
    pub fn save(&self, ed: &Edits, out_path: &Path, repl: &[(i32, Vec<u8>)], level: u32) -> Res<()> {
        let bytes = self.build(ed, repl, level)?;
        // Write beside the target and rename, so a failure leaves no partial package.
        let mut tmp = out_path.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        let write = || -> std::io::Result<()> {
            let mut f = File::create(&tmp)?;
            for b in &bytes {
                f.write_all(b)?;
            }
            drop(f);
            std::fs::rename(&tmp, out_path)
        };
        write().map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("{}: {e}", out_path.display())
        })
    }

    fn build<'a>(&'a self, ed: &Edits, repl: &[(i32, Vec<u8>)], level: u32) -> Res<Vec<Cow<'a, [u8]>>> {
        let first_uo = self.chunks.first().ok_or("package has no compressed chunks")?.uo;
        let mut hdr = self.header.get(..first_uo).ok_or("bad header sizes")?.to_vec();

        let flags = if ed.names.is_empty() { 0 } else { self.common_name_flags() };
        let mut name_blob = Vec::new();
        for n in &ed.names {
            put_fstring(&mut name_blob, n);
            name_blob.extend(flags.to_le_bytes());
        }
        let mut imp_blob = Vec::new();
        for im in &ed.imports {
            let (p, c, n) = (im.class_package, im.class_name, im.name);
            for v in [p.idx, p.num, c.idx, c.num, im.outer, n.idx, n.num] {
                imp_blob.extend(v.to_le_bytes());
            }
        }
        let (dn, delta) = (name_blob.len(), name_blob.len() + imp_blob.len());
        if delta > 0 {
            if !(self.name_offset <= self.import_offset && self.import_offset <= self.export_offset) {
                return Err("unsupported header table order".into());
            }
            hdr.splice(self.export_offset..self.export_offset, imp_blob);
            hdr.splice(self.import_offset..self.import_offset, name_blob);
            let mut add = |k: usize, v: usize| add_i32(&mut hdr, self.p_counts + 4 * k, v);
            add(0, ed.names.len());
            add(3, delta);
            add(4, ed.imports.len());
            add(5, dn);
            add(6, delta);
            add(7, delta);
            if get_i32(&self.header, self.p_counts + 40) != 0 {
                add_i32(&mut hdr, self.p_counts + 40, delta);
            }
            if let Some(g) = self.p_last_gen {
                add_i32(&mut hdr, g + 4, ed.names.len());
            }
        }

        // Export entries, and which chunks each replacement lands in.
        let mut set_entry = |e: &Export, size: i32, off: i64| {
            let p = e.table_pos as usize + delta + 32;
            hdr[p..p + 4].copy_from_slice(&size.to_le_bytes());
            hdr[p + 4..p + 12].copy_from_slice(&off.to_le_bytes());
        };
        if delta > 0 {
            for e in &self.exports {
                set_entry(e, e.serial_size, e.serial_offset + delta as i64);
            }
        }
        let last = self.chunks.len() - 1;
        let mut end = self.chunks[last].uo + self.chunks[last].us;
        let mut writes: Vec<Vec<(usize, &[u8])>> = self.chunks.iter().map(|_| Vec::new()).collect();
        for (idx, blob) in repl {
            let e = self.export(*idx).ok_or("bad export index")?;
            let mut off = usize::try_from(e.serial_offset).map_err(|_| "bad export offset")?;
            if blob.len() > e.serial_size.max(0) as usize {
                off = end;
                end += blob.len();
            }
            set_entry(e, blob.len() as i32, (off + delta) as i64);
            for (i, c) in self.chunks.iter().enumerate() {
                let c_end = if i == last { end } else { c.uo + c.us };
                let (s, t) = (off.max(c.uo), (off + blob.len()).min(c_end));
                if s < t {
                    writes[i].push((s - c.uo, &blob[s - off..t - off]));
                }
            }
        }

        // Compressed data, in file order.
        let es = self.chunk_entry_size;
        let ths = first_uo + delta + 4 + es * self.chunks.len() + self.garbage_size;
        let mut order: Vec<usize> = (0..self.chunks.len()).collect();
        order.sort_by_key(|&i| self.chunks[i].co);
        let mut comp_off = ths;
        let mut place = vec![(0usize, 0usize, 0usize); self.chunks.len()];
        let mut body: Vec<Cow<[u8]>> = vec![Cow::Borrowed(&[])];
        for i in order {
            let c = &self.chunks[i];
            let us = if i == last { end - c.uo } else { c.us };
            let blob = if writes[i].is_empty() && us == c.us {
                match c.blob.get() {
                    Some(b) => Cow::Borrowed(&b.raw[..]),
                    None => {
                        let mut raw = vec![0; c.cs];
                        read_at(&self.file, &mut raw, c.co).map_err(|e| e.to_string())?;
                        Cow::Owned(raw)
                    }
                }
            } else {
                Cow::Owned(self.rebuild_chunk(c, us, &writes[i], level))
            };
            place[i] = (us, comp_off, blob.len());
            comp_off += blob.len();
            body.push(blob);
        }

        // Header: summary fields, chunk table, padding from the garbage block.
        let put = |h: &mut [u8], p: usize, v: usize| h[p..p + 4].copy_from_slice(&(v as i32).to_le_bytes());
        put(&mut hdr, 8, ths);
        put(&mut hdr, self.p_garbage + 4, first_uo + delta - self.name_offset);
        hdr.extend((self.chunks.len() as i32).to_le_bytes());
        for (c, &(us, co, cs)) in self.chunks.iter().zip(&place) {
            hdr.extend(((c.uo + delta) as i64).to_le_bytes());
            hdr.extend((us as i32).to_le_bytes());
            hdr.extend((co as i64).to_le_bytes());
            hdr.extend((cs as i32).to_le_bytes());
            hdr.extend(&c.extra);
        }
        let old_plain = first_uo + 4 + es * self.chunks.len();
        let mut garbage = self.header.get(old_plain..self.dec_end).unwrap_or(&[]).to_vec();
        garbage.extend(self.raw_header.get(self.dec_end..self.total_header_size).unwrap_or(&[]));
        let pad = (hdr.len() - self.name_offset).wrapping_neg() & 15;
        if garbage.len() < self.garbage_size.max(pad) || pad > self.garbage_size {
            return Err("garbage block is too small for the header padding".into());
        }
        hdr.extend(&garbage[..pad]);
        crypt(&mut hdr[self.name_offset..], true);
        hdr.extend(&garbage[pad..self.garbage_size]);
        if hdr.len() != ths {
            return Err(format!("header size mismatch {} != {ths}", hdr.len()));
        }
        body[0] = Cow::Owned(hdr);
        Ok(body)
    }

    /// Recompress a chunk, keeping the compressed bytes of untouched blocks.
    fn rebuild_chunk(&self, c: &Chunk, us: usize, writes: &[(usize, &[u8])], level: u32) -> Vec<u8> {
        let blob = self.blob(c);
        let bs = blob.block_size;
        let regular = blob.blocks.iter().enumerate().all(|(i, b)| b.uoff == i * bs && b.usize <= bs);
        let n = us.div_ceil(bs);
        let blocks = par::map(n, |i| {
            let (s, e) = (i * bs, ((i + 1) * bs).min(us));
            let touched = writes.iter().any(|(o, w)| *o < e && s < o + w.len());
            if let Some(b) = blob.blocks.get(i).filter(|b| regular && !touched && b.usize == e - s) {
                return Cow::Borrowed(&blob.raw[b.at..b.at + b.csize]);
            }
            let mut plain = if s < c.us { self.data(c.uo + s, e.min(c.us) - s).into_owned() } else { Vec::new() };
            plain.resize(e - s, 0);
            for (o, w) in writes {
                let (a, b) = ((*o).max(s), (o + w.len()).min(e));
                if a < b {
                    plain[a - s..b - s].copy_from_slice(&w[a - o..b - o]);
                }
            }
            let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::new(level));
            z.write_all(&plain).and_then(|_| z.finish()).map(Cow::Owned).expect("in-memory compression")
        });
        let total: usize = blocks.iter().map(|b| b.len()).sum();
        let mut out = Vec::with_capacity(16 + 8 * n + total);
        for v in [TAG, bs as u32, total as u32, us as u32] {
            out.extend(v.to_le_bytes());
        }
        for (i, b) in blocks.iter().enumerate() {
            out.extend((b.len() as u32).to_le_bytes());
            out.extend((bs.min(us - i * bs) as u32).to_le_bytes());
        }
        for b in &blocks {
            out.extend_from_slice(b);
        }
        out
    }
}

fn get_i32(h: &[u8], p: usize) -> i32 {
    i32::from_le_bytes(h[p..p + 4].try_into().unwrap())
}

fn add_i32(h: &mut [u8], p: usize, v: usize) {
    let n = get_i32(h, p) + v as i32;
    h[p..p + 4].copy_from_slice(&n.to_le_bytes());
}

fn put_fstring(out: &mut Vec<u8>, s: &str) {
    if s.chars().all(|c| (c as u32) < 0x100) {
        out.extend((s.chars().count() as i32 + 1).to_le_bytes());
        out.extend(s.chars().map(|c| c as u8));
        out.push(0);
    } else {
        let w: Vec<u16> = s.encode_utf16().collect();
        out.extend((-(w.len() as i32 + 1)).to_le_bytes());
        out.extend(w.iter().flat_map(|u| u.to_le_bytes()));
        out.extend([0, 0]);
    }
}
