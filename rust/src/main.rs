//! tauscript - Rocket League UnrealScript bytecode toolkit (TAGame & friends).

mod bytecode;
mod compiler;
mod decompiler;
mod gfx;
mod lexer;
mod model;
mod opcodes;
mod opmap;
mod par;
mod patcher;
mod pyfmt;
mod upk;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write;
use std::path::{Path, PathBuf};

use clap::{Parser, Subcommand};

use bytecode::{Jump, Node, Op};
use model::{Cls, Ctx, ObjId, World};
use upk::{Package, Res, NO_EDITS};

const COMMON_INSTALLS: [&str; 2] = [
    r"C:\Program Files\Epic Games\rocketleague\TAGame\CookedPCConsole",
    r"C:\Program Files (x86)\Steam\steamapps\common\rocketleague\TAGame\CookedPCConsole",
];

/// Rocket League UnrealScript bytecode toolkit (TAGame & friends)
#[derive(Parser)]
#[command(name = "tas", version)]
struct Cli {
    /// TAGame/CookedPCConsole directory [default: $RL_COOKED, then the usual install folders]
    #[arg(long, global = true, value_name = "PATH")]
    game: Option<PathBuf>,
    /// Worker threads [default: one per CPU]
    #[arg(long, global = true, value_name = "N", default_value_t = 0, hide_default_value = true)]
    jobs: usize,
    /// Do not read or write the cached list of native functions
    #[arg(long, global = true)]
    no_cache: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Decompile functions/states (Class.Func or Class), or a whole package
    Decompile {
        #[arg(required_unless_present = "package")]
        paths: Vec<String>,
        /// Decompile a whole package, one .tas file per class (needs -o)
        #[arg(long, requires = "output")]
        package: Option<String>,
        /// Output file, or directory with --package
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Raw token listing with memory and disk offsets
    Disasm {
        #[arg(required = true)]
        paths: Vec<String>,
    },
    /// Compile a .tas file and write patched package copies
    Compile {
        file: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[command(flatten)]
        level: Level,
    },
    /// Write opcode_map.md and opcode_map.json
    Opcodes {
        #[arg(short, long, default_value = ".")]
        output: PathBuf,
    },
    /// Decompile and recompile every function in a package and compare bytes
    Verify {
        package: String,
        /// Check only the first N functions
        #[arg(long, default_value_t = 0, hide_default_value = true)]
        limit: usize,
        /// Print one line per function
        #[arg(long)]
        detailed: bool,
    },
    /// Read and replace Scaleform (GFx) movies in a package
    #[command(subcommand)]
    Gfx(GfxCmd),
}

#[derive(clap::Args)]
struct Level {
    /// zlib level for the blocks that changed: 1 is fastest, 9 is smallest
    #[arg(long, value_name = "1-9", default_value_t = 9, value_parser = clap::value_parser!(u32).range(1..=9))]
    level: u32,
}

#[derive(Subcommand)]
enum GfxCmd {
    /// List the movies in a package
    List { package: PathBuf },
    /// Write movies as .gfx files
    Extract {
        package: PathBuf,
        outdir: PathBuf,
        #[arg(long)]
        name: Option<String>,
    },
    /// Write a copy of a package with one movie swapped
    Replace {
        package: PathBuf,
        movie: PathBuf,
        out: PathBuf,
        /// Needed when a package holds more than one movie
        #[arg(long)]
        name: Option<String>,
        #[command(flatten)]
        level: Level,
    },
}

fn game_dir(cli: &Cli) -> Res<PathBuf> {
    let env = || std::env::var_os("RL_COOKED").filter(|v| !v.is_empty()).map(PathBuf::from);
    let installed = || COMMON_INSTALLS.iter().map(PathBuf::from).find(|p| p.is_dir());
    let dir = cli
        .game
        .clone()
        .or_else(env)
        .or_else(installed)
        .ok_or("game directory not found: pass --game PATH or set RL_COOKED to TAGame/CookedPCConsole")?;
    if !dir.is_dir() {
        return Err(format!("not a directory: {}", dir.display()));
    }
    Ok(dir)
}

fn resolve_targets(cx: &Ctx, names: &[String]) -> Res<Vec<ObjId>> {
    let mut out = Vec::new();
    for n in names {
        let o = cx.w.find(n).ok_or_else(|| format!("not found: {n}"))?;
        match cx.cls(o) {
            Cls::Class => {
                for c in cx.children(o) {
                    match cx.cls(c) {
                        Cls::Function => out.push(c),
                        Cls::State => {
                            out.push(c);
                            out.extend(cx.children(c).into_iter().filter(|&x| cx.cls(x) == Cls::Function));
                        }
                        _ => {}
                    }
                }
            }
            Cls::Function | Cls::State => out.push(o),
            _ => return Err(format!("not found: {n}")),
        }
    }
    out.retain(|&f| cx.w.has_script(f));
    Ok(out)
}

fn io_err(path: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |e| format!("{}: {e}", path.display())
}

/// Print to stdout; a closed pipe ends the program quietly.
fn print(s: &str) {
    if std::io::stdout().write_all(s.as_bytes()).is_err() {
        std::process::exit(0);
    }
}

fn package_index(w: &World, name: &str) -> Res<u8> {
    w.package(name).ok_or_else(|| {
        let known: Vec<&str> = w.pkgs.iter().map(|p| p.short.as_str()).collect();
        format!("unknown package {name} (loaded: {})", known.join(", "))
    })
}

fn decompile_package(w: &World, name: &str, out: &Path) -> Res<()> {
    let p = package_index(w, name)?;
    std::fs::create_dir_all(out).map_err(io_err(out))?;
    w.preload(std::iter::once(p as usize));
    let mut by_class: BTreeMap<String, Vec<ObjId>> = BTreeMap::new();
    for f in w.scripts(p, true) {
        let path = w.path(f);
        by_class.entry(path.split('.').next().unwrap().to_string()).or_default().push(f);
    }
    if let Some(bad) = by_class.keys().find(|c| c.is_empty() || c.contains(['/', '\\', ':'])) {
        return Err(format!("class name {bad:?} cannot be used as a file name"));
    }
    let funcs: Vec<ObjId> = by_class.values().flatten().copied().collect();
    // Functions finish in order, so each class file is written once it is complete.
    let mut classes = by_class.iter();
    let mut current = classes.next();
    let mut text = String::new();
    let mut done = 0;
    let mut result = Ok(());
    par::ordered(
        funcs.len(),
        || Ctx::new(w),
        |cx, i| decompiler::decompile(cx, funcs[i]).map(|d| d.text),
        |_, t| {
            if result.is_err() {
                return;
            }
            match t {
                Ok(t) => {
                    text += &t;
                    text.push('\n');
                }
                Err(e) => {
                    result = Err(e);
                    return;
                }
            }
            done += 1;
            if let Some((cls, _)) = current.filter(|(_, fs)| fs.len() == done) {
                let path = out.join(format!("{cls}.tas"));
                result = std::fs::write(&path, &text).map_err(io_err(&path));
                text.clear();
                done = 0;
                current = classes.next();
            }
        },
    );
    result?;
    println!("wrote {} files to {}", by_class.len(), out.display());
    Ok(())
}

fn decompile_paths(w: &World, paths: &[String], out: Option<&Path>) -> Res<()> {
    let funcs = resolve_targets(&Ctx::new(w), paths)?;
    let texts = par_decompile(w, &funcs)?;
    let text = texts.join("\n");
    match out {
        Some(p) => {
            std::fs::write(p, text).map_err(io_err(p))?;
            println!("wrote {}", p.display());
        }
        None => print(&(text + "\n")),
    }
    Ok(())
}

fn par_decompile(w: &World, funcs: &[ObjId]) -> Res<Vec<String>> {
    let mut out = Vec::with_capacity(funcs.len());
    par::ordered(
        funcs.len(),
        || Ctx::new(w),
        |cx, i| decompiler::decompile(cx, funcs[i]).map(|d| d.text),
        |_, t| out.push(t),
    );
    out.into_iter().collect()
}

fn dump_node(pk: &Package, n: &Node, depth: usize, out: &mut String) {
    let _ = write!(out, "{:04X}/{:04X} {}", n.mem, n.disk, "  ".repeat(depth));
    let _ = match (n.native, n.sub) {
        (Some(i), _) => write!(out, "native {i}"),
        (None, Some(s)) => write!(out, "57 DynArray.{}", opcodes::array_op(s).unwrap().0),
        (None, None) => write!(out, "{:02X} {}", n.tok, opcodes::token(n.tok).unwrap().0),
    };
    for o in &n.ops {
        let _ = match o {
            Op::E(_) | Op::P(_) | Op::T | Op::V | Op::S(None) => Ok(()),
            Op::R(0) => write!(out, " @None"),
            Op::R(r) => write!(out, " @{}", pk.obj_path(&NO_EDITS, *r)),
            Op::N(nm) => write!(out, " '{}'", pk.fname(&NO_EDITS, *nm)),
            Op::S(Some(v)) | Op::W(v) | Op::J(Jump::Abs(v)) => write!(out, " 0x{v:04X}"),
            Op::C(_, None) => write!(out, " default"),
            Op::C(Jump::Abs(v), _) => write!(out, " next=0x{v:04X}"),
            Op::J(Jump::Label(l)) | Op::C(Jump::Label(l), _) => write!(out, " {l}"),
            Op::B(v) => write!(out, " {v}"),
            Op::I(v) => write!(out, " {v}"),
            Op::Q(v) => write!(out, " {v}"),
            Op::F(v) => write!(out, " {}", pyfmt::repr_float(f32::from_bits(*v) as f64)),
            Op::Z(s) => write!(out, " {}", pyfmt::repr_str(s.iter().map(|&b| b as char))),
            Op::U(s) => write!(out, " {}", pyfmt::repr_str(String::from_utf16_lossy(s).chars())),
            Op::L(v) => {
                let v: Vec<_> = v.iter().map(|(n, off)| format!("(({}, {}), {off})", n.idx, n.num)).collect();
                write!(out, " [{}]", v.join(", "))
            }
        };
    }
    out.push('\n');
    n.for_children(&mut |c| dump_node(pk, c, depth + 1, out));
}

fn disasm(w: &World, paths: &[String]) -> Res<()> {
    for f in resolve_targets(&Ctx::new(w), paths)? {
        let st = w.struct_info(f).unwrap();
        let path = w.path(f);
        let mut out = format!("; {path}  mem={} disk={}\n", st.script_mem, st.script_disk);
        for s in bytecode::decode(&w.script(f)).map_err(|e| format!("{path}: {e}"))? {
            dump_node(&w.pkgs[f.pkg as usize], &s, 0, &mut out);
        }
        out.push('\n');
        print(&out);
    }
    Ok(())
}

fn compile(w: &World, game: &Path, file: &Path, out: &Path, level: u32) -> Res<()> {
    let src = std::fs::read_to_string(file).map_err(io_err(file))?;
    let same = out.canonicalize().is_ok_and(|o| game.canonicalize().is_ok_and(|g| g == o));
    if same {
        return Err("refusing to overwrite the game directory; write to another folder and copy deliberately".into());
    }
    let cx = Ctx::new(w);
    let compiled = patcher::compile_source(&cx, &src)?;
    std::fs::create_dir_all(out).map_err(io_err(out))?;
    let out = out.canonicalize().map_err(io_err(out))?;
    for c in compiled {
        let pk = cx.pkg(c.pkg);
        let path = out.join(pk.path.file_name().unwrap_or_default());
        pk.save(&cx.edits(c.pkg), &path, &c.changed, level)?;
        println!("wrote {} ({} function(s) changed)", path.display(), c.changed.len());
    }
    Ok(())
}

struct Check {
    good: bool,
    error: Option<String>,
    stats: decompiler::Stats,
}

fn check(cx: &Ctx, f: ObjId) -> Check {
    let d = match decompiler::decompile(cx, f) {
        Ok(d) => d,
        Err(e) => return Check { good: false, error: Some(e), stats: Default::default() },
    };
    let (good, error) = match compiler::compile_body(cx, f, &d.text[d.body], false) {
        Ok((b, m)) => {
            (b == cx.w.script(f) && cx.w.struct_info(f).is_some_and(|s| s.script_mem as usize == m), None)
        }
        Err(e) => (false, Some(e)),
    };
    Check { good, error, stats: d.stats }
}

fn verify(w: &World, package: &str, limit: usize, detailed: bool) -> Res<()> {
    let p = package_index(w, package)?;
    w.preload(std::iter::once(p as usize));
    let mut funcs = w.scripts(p, false);
    if limit > 0 {
        funcs.truncate(limit);
    }
    let total = funcs.len();
    let width = total.to_string().len();
    let (mut ok, mut nodes, mut fallback) = (0, 0, 0);
    par::ordered(
        total,
        || Ctx::new(w),
        |cx, i| check(cx, funcs[i]),
        |i, c| {
            ok += c.good as usize;
            nodes += c.stats.nodes;
            fallback += c.stats.universal;
            let path = w.path(funcs[i]);
            if detailed {
                let status = if c.good { "ok      " } else { "MISMATCH" };
                let disk = w.struct_info(funcs[i]).map_or(0, |s| s.script_disk);
                let error = c.error.map_or(String::new(), |e| format!("  ({e})"));
                print(&format!(
                    "[{:>width$}/{total}] {status} {path}  nodes={} fallback={} disk={disk}{error}\n",
                    i + 1,
                    c.stats.nodes,
                    c.stats.universal
                ));
            } else if !c.good {
                print(&format!("MISMATCH {path}\n"));
            }
        },
    );
    println!("{package}: {ok}/{total} byte-exact; fallback nodes {fallback}/{nodes}");
    Ok(())
}

fn opcodes_cmd(w: &World, out: &Path) -> Res<()> {
    std::fs::create_dir_all(out).map_err(io_err(out))?;
    let m = opmap::build(w)?;
    for (name, text) in [("opcode_map.json", &m.json), ("opcode_map.md", &m.markdown)] {
        let path = out.join(name);
        std::fs::write(&path, text).map_err(io_err(&path))?;
    }
    println!("wrote opcode_map.md/json to {}: {}", out.display(), m.summary);
    Ok(())
}

fn run(cli: Cli) -> Res<()> {
    par::set_jobs(cli.jobs);
    if let Cmd::Gfx(g) = &cli.cmd {
        return match g {
            GfxCmd::List { package } => gfx::list(package),
            GfxCmd::Extract { package, outdir, name } => gfx::extract(package, outdir, name.as_deref()),
            GfxCmd::Replace { package, movie, out, name, level } => {
                gfx::replace(package, movie, out, name.as_deref(), level.level)
            }
        };
    }
    let game = game_dir(&cli)?;
    let w = World::load(&game, !cli.no_cache)?;
    match &cli.cmd {
        Cmd::Decompile { package: Some(p), output: Some(o), .. } => decompile_package(&w, p, o),
        Cmd::Decompile { paths, output, .. } => decompile_paths(&w, paths, output.as_deref()),
        Cmd::Disasm { paths } => disasm(&w, paths),
        Cmd::Compile { file, output, level } => compile(&w, &game, file, output, level.level),
        Cmd::Opcodes { output } => opcodes_cmd(&w, output),
        Cmd::Verify { package, limit, detailed } => verify(&w, package, *limit, *detailed),
        Cmd::Gfx(_) => unreachable!("handled above"),
    }
}

fn main() {
    let cli = Cli::parse();
    // Expression trees recurse, and the main thread's stack is only 1 MB on Windows.
    let worker = std::thread::Builder::new().stack_size(par::STACK).spawn(move || run(cli)).expect("cannot start a thread");
    match worker.join() {
        // Skip freeing everything on the way out.
        Ok(Ok(())) => std::process::exit(0),
        Ok(Err(e)) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
        Err(_) => std::process::exit(101),
    }
}
