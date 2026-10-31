// Not removed yet: many design types have no caller until later milestones.
#![allow(dead_code)]

mod check;
mod codegen;
mod diag;
#[cfg(test)]
mod expect;
mod front;
mod link;
mod mir;
mod types;

use std::io::{BufWriter, Write};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};

use crate::codegen::{Artifact, Codegen, OptLevel};
use crate::diag::Diagnostic;
use crate::link::{LinkJob, Linker, SystemCcLinker};

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;
#[derive(Parser)]
#[command(
    name = "pleon",
    version,
    about = "Pleon — an ahead-of-time compiler for RBS-typed Ruby"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    Build {
        entry: PathBuf,
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(long)]
        release: bool,
        /// Write MIR or LLVM IR instead of an executable
        #[arg(long, value_name = "KIND")]
        emit: Option<Emit>,
    },
    Run {
        entry: PathBuf,
        #[arg(long)]
        release: bool,
        #[arg(last = true)]
        args: Vec<String>,
    },
    Check {
        entry: PathBuf,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Emit {
    Mir,
    LlvmIr,
}

impl Emit {
    fn extension(self) -> &'static str {
        match self {
            Emit::Mir => "mir",
            Emit::LlvmIr => "ll",
        }
    }
}

enum Failure {
    Compile,
    User(String),
    Internal(String),
}

fn internal<E: std::fmt::Display>(what: impl std::fmt::Display) -> impl FnOnce(E) -> Failure {
    move |e| Failure::Internal(format!("{what}: {e}"))
}

fn user<E: std::fmt::Display>(what: impl std::fmt::Display) -> impl FnOnce(E) -> Failure {
    move |e| Failure::User(format!("{what}: {e}"))
}

fn read_source(entry: &Path) -> Result<Vec<u8>, Failure> {
    std::fs::read(entry).map_err(user(entry.display()))
}

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Build {
            entry,
            output,
            release,
            emit,
        } => {
            let opt = opt_level(release);
            match emit {
                None => {
                    let output = output.unwrap_or_else(|| PathBuf::from(stem(&entry)));
                    build(&entry, &output, opt)
                }
                Some(kind) => {
                    let output = output.unwrap_or_else(|| {
                        PathBuf::from(format!("{}.{}", stem(&entry), kind.extension()))
                    });
                    emit_ir(&entry, &output, opt, kind)
                }
            }
            .map(|()| ExitCode::SUCCESS)
        }
        Command::Run {
            entry,
            release,
            args,
        } => run(&entry, opt_level(release), &args),
        Command::Check { entry } => read_source(&entry).and_then(|source| {
            let (root, _) = locate(&entry)?;
            let path = path_str(&entry);
            let funcs = check(&path, &root, &path, &source)?;
            // Not left to codegen: `check` never reaches it.
            mir::validate_unit(&funcs)
                .map_err(|e| Failure::Internal(format!("invalid MIR: {e}")))?;
            Ok(ExitCode::SUCCESS)
        }),
    };
    match result {
        Ok(code) => code,
        Err(Failure::Compile) => ExitCode::from(1),
        Err(Failure::User(msg)) => {
            eprintln!("pleon: {msg}");
            ExitCode::from(1)
        }
        Err(Failure::Internal(msg)) => {
            eprintln!("pleon: {msg}");
            ExitCode::from(2)
        }
    }
}

fn path_str(p: &Path) -> String {
    p.display().to_string()
}

fn stem(entry: &Path) -> String {
    entry
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "a.out".into())
}

fn report(diags: &[Diagnostic]) -> Result<(), Failure> {
    for d in diags {
        eprintln!("{d}");
    }
    if diag::has_errors(diags) {
        Err(Failure::Compile)
    } else {
        Ok(())
    }
}

fn rejected(diags: Vec<Diagnostic>) -> Failure {
    report(&diags).err().unwrap_or(Failure::Compile)
}

fn check(
    path: &str,
    root: &Path,
    unit_name: &str,
    source: &[u8],
) -> Result<Vec<mir::Function>, Failure> {
    let unit = front::parse(path, source).map_err(rejected)?;
    // Not the canonical path: diagnostics name files as the user would type them.
    let cwd = std::env::current_dir().and_then(|d| d.canonicalize());
    let sig = match cwd.as_deref().map(|cwd| root.strip_prefix(cwd)) {
        Ok(Ok(rel)) => rel.join("sig"),
        _ => root.join("sig"),
    };
    let (env, diags) = types::load_sig_dir(&sig).map_err(user(sig.display()))?;
    report(&diags)?;
    let checked = check::check_unit(&unit, &env).map_err(rejected)?;
    Ok(mir::lower_unit(
        &unit,
        &checked,
        &codegen::unit_symbol(unit_name),
        |c, m| codegen::method_symbol(c.unwrap_or("Object"), m, false),
    ))
}

// Not the path as typed: the cache location and the unit symbol must not
// depend on the cwd.
fn locate(entry: &Path) -> Result<(PathBuf, PathBuf), Failure> {
    let abs = entry.canonicalize().map_err(user(entry.display()))?;
    let dir = abs.parent().unwrap_or(Path::new("/"));
    let root = dir
        .ancestors()
        .find(|d| d.join("pleon.toml").is_file())
        .unwrap_or(dir)
        .to_path_buf();
    let rel = abs.strip_prefix(&root).unwrap_or(&abs).to_path_buf();
    Ok((root, rel))
}

fn cache_dir(root: &Path, opt: OptLevel) -> PathBuf {
    let profile = match opt {
        OptLevel::Debug => "debug",
        OptLevel::Release => "release",
    };
    root.join(".pleon-cache").join(profile)
}

fn check_entry(
    entry: &Path,
    output: &Path,
) -> Result<(PathBuf, PathBuf, Vec<mir::Function>), Failure> {
    let path = path_str(entry);
    let source = read_source(entry)?;
    let (root, rel) = locate(entry)?;
    // Not a plain path comparison: `-o` may name the source through a symlink.
    if output.canonicalize().ok() == entry.canonicalize().ok() {
        return Err(Failure::User(format!(
            "{}: output would overwrite the source",
            output.display()
        )));
    }
    let funcs = check(&path, &root, &path_str(&rel), &source)?;
    Ok((root, rel, funcs))
}

fn emit_ir(entry: &Path, output: &Path, opt: OptLevel, kind: Emit) -> Result<(), Failure> {
    let (_, _, funcs) = check_entry(entry, output)?;
    match kind {
        Emit::Mir => {
            mir::validate_unit(&funcs)
                .map_err(|e| Failure::Internal(format!("invalid MIR: {e}")))?;
            let file = std::fs::File::create(output).map_err(user(output.display()))?;
            let mut w = BufWriter::new(file);
            funcs
                .iter()
                .try_for_each(|f| write!(w, "{f}"))
                .and_then(|()| w.flush())
                .map_err(user(output.display()))
        }
        Emit::LlvmIr => Codegen::new(opt)
            .map_err(internal("LLVM"))?
            .emit_unit(&funcs, Artifact::Ir, output)
            .map_err(internal(output.display())),
    }
}

fn build(entry: &Path, output: &Path, opt: OptLevel) -> Result<(), Failure> {
    let (root, rel, funcs) = check_entry(entry, output)?;
    let cache = cache_dir(&root, opt);
    // Not skipping unchanged units yet: cache keys come in M3.
    let unit_obj = cache.join("obj").join(format!("{}.o", rel.display()));
    // Not one glue.o per cache: concurrent builds of different entries would share it.
    let glue = cache.join("obj").join(format!("{}.glue.o", rel.display()));
    let obj_dir = unit_obj.parent().unwrap_or(&cache);
    std::fs::create_dir_all(obj_dir).map_err(internal(obj_dir.display()))?;
    let cg = Codegen::new(opt).map_err(internal("LLVM"))?;
    cg.emit_unit(&funcs, Artifact::Object, &unit_obj)
        .map_err(internal(unit_obj.display()))?;
    cg.emit_glue(&[funcs[0].name.clone()], &glue)
        .map_err(internal(glue.display()))?;
    SystemCcLinker
        .link(&LinkJob {
            objects: vec![unit_obj, glue],
            runtime: link::find_runtime().map_err(internal("runtime"))?,
            output: output.to_path_buf(),
        })
        .map_err(internal(output.display()))?;
    Ok(())
}

fn opt_level(release: bool) -> OptLevel {
    if release {
        OptLevel::Release
    } else {
        OptLevel::Debug
    }
}

fn run(entry: &Path, opt: OptLevel, args: &[String]) -> Result<ExitCode, Failure> {
    let (root, rel) = locate(entry)?;
    let exe = cache_dir(&root, opt)
        .join("bin")
        .join(rel.with_extension(""));
    let dir = exe.parent().unwrap_or(&root);
    std::fs::create_dir_all(dir).map_err(internal(dir.display()))?;
    build(entry, &exe, opt)?;
    let status = std::process::Command::new(&exe)
        .args(args)
        .status()
        .map_err(internal(exe.display()))?;
    let code = status
        .code()
        .or_else(|| status.signal().map(|n| 128 + n))
        .unwrap_or(1);
    Ok(ExitCode::from(code as u8))
}
