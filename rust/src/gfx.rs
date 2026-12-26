//! Read and replace the Scaleform (GFx) movies inside packages.

use std::path::Path;

use crate::upk::{eq_lower, Export, Package, Res, NO_EDITS};

fn movies(p: &Package) -> Vec<i32> {
    (1..=p.exports.len() as i32).filter(|&i| p.obj_class(&NO_EDITS, i) == "SwfMovie").collect()
}

fn pick(p: &Package, name: Option<&str>) -> Res<i32> {
    let all = movies(p);
    let found: Vec<i32> =
        all.iter().copied().filter(|&i| name.map_or(true, |n| eq_lower(&p.obj_name(&NO_EDITS, i), n))).collect();
    if let [one] = found[..] {
        return Ok(one);
    }
    let names: Vec<_> = all.iter().map(|&i| p.obj_name(&NO_EDITS, i)).collect();
    let names = if names.is_empty() { "none".into() } else { names.join(", ") };
    Err(format!("choose one movie with --name (in this package: {names})"))
}

fn export(p: &Package, i: i32) -> &Export {
    p.export(i).expect("index comes from the export table")
}

/// The export's data, where its RawData property starts, and the movie's length.
fn raw_data(p: &Package, i: i32) -> Res<(Vec<u8>, usize, usize)> {
    let name = p.obj_name(&NO_EDITS, i);
    let missing = || format!("{name}: RawData property not found");
    let data = p.export_data(export(p, i)).into_owned();
    let mut tag = p.find_name(&NO_EDITS, "RawData").ok_or_else(missing)?.to_le_bytes().to_vec();
    tag.extend([0; 4]);
    let mut hits = data.windows(8).enumerate().filter(|(_, w)| *w == tag).map(|(i, _)| i);
    let at = hits.next().ok_or_else(missing)?;
    // Overlapping hits are one match, as in a plain substring count.
    if hits.any(|h| h >= at + 8) {
        return Err(missing());
    }
    // name, type, size (i64), element count, bytes
    let num = |o: usize| data.get(o..o + 4).map(|b| i32::from_le_bytes(b.try_into().unwrap()) as i64);
    match (num(at + 16), num(at + 24)) {
        (Some(size), Some(count)) if count >= 0 && size == count + 4 && at + 28 + count as usize <= data.len() => {
            Ok((data, at, count as usize))
        }
        _ => Err(format!("{name}: unexpected RawData layout")),
    }
}

fn movie_bytes(p: &Package, i: i32) -> Res<Vec<u8>> {
    let (data, at, count) = raw_data(p, i)?;
    Ok(data[at + 28..at + 28 + count].to_vec())
}

pub fn list(package: &Path) -> Res<()> {
    let p = Package::open(package)?;
    for i in movies(&p) {
        let m = movie_bytes(&p, i)?;
        let magic: String = m.iter().take(3).map(|&b| b as char).collect();
        println!("{}  {} bytes  {magic}", p.obj_name(&NO_EDITS, i), m.len());
    }
    Ok(())
}

pub fn extract(package: &Path, out: &Path, name: Option<&str>) -> Res<()> {
    let p = Package::open(package)?;
    let wanted = if name.is_some() { vec![pick(&p, name)?] } else { movies(&p) };
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    for i in wanted {
        // Object names come from the package, so keep them to plain file names.
        let keep = |c: char| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' };
        let safe: String = p.obj_name(&NO_EDITS, i).chars().map(keep).collect();
        let path = out.join(safe + ".gfx");
        std::fs::write(&path, movie_bytes(&p, i)?).map_err(|e| format!("{}: {e}", path.display()))?;
        println!("wrote {}", path.display());
    }
    Ok(())
}

pub fn replace(package: &Path, movie: &Path, out: &Path, name: Option<&str>, level: u32) -> Res<()> {
    let same = match (package.canonicalize(), out.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    if same {
        return Err("OUT must be a different file from PACKAGE, so the original is kept".into());
    }
    let p = Package::open(package)?;
    let i = pick(&p, name)?;
    let new = std::fs::read(movie).map_err(|e| format!("{}: {e}", movie.display()))?;
    if !matches!(new.get(..3), Some(b"GFX" | b"CFX" | b"FWS" | b"CWS")) {
        return Err(format!("{} is not a Flash or Scaleform movie", movie.display()));
    }
    let (mut data, at, count) = raw_data(&p, i)?;
    let len = i32::try_from(new.len()).ok().filter(|n| *n < i32::MAX - 4).ok_or("movie is too large")?;
    data.splice(at + 28..at + 28 + count, new.iter().copied());
    data[at + 16..at + 20].copy_from_slice(&(len + 4).to_le_bytes());
    data[at + 24..at + 28].copy_from_slice(&len.to_le_bytes());
    p.save(&NO_EDITS, out, &[(i, data)], level)?;
    let back = Package::open(out)?;
    if movie_bytes(&back, pick(&back, name)?)? != new {
        return Err("the written package does not read back correctly".into());
    }
    println!("wrote {}: {} {count} -> {len} bytes", out.display(), p.obj_name(&NO_EDITS, i));
    Ok(())
}
