// Not removed yet: many design types have no caller until later milestones.
#![allow(dead_code)]

mod cache;
mod check;
mod codegen;
mod diag;
#[cfg(test)]
mod expect;
mod front;
mod link;
mod manifest;
mod mir;
mod reach;
mod timing;
mod types;

use std::cell::RefCell;
use std::io::{BufWriter, Write};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;

use clap::{Parser, Subcommand, ValueEnum};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::codegen::{Codegen, OptLevel};
use crate::diag::Diagnostic;
use crate::link::{LinkJob, Linker, SystemCcLinker};
use crate::manifest::Manifest;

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
        /// Defaults to `entry` in pleon.toml
        entry: Option<PathBuf>,
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(long)]
        release: bool,
        /// Write MIR or LLVM IR instead of an executable
        #[arg(long, value_name = "KIND")]
        emit: Option<Emit>,
    },
    Run {
        /// Defaults to `entry` in pleon.toml
        entry: Option<PathBuf>,
        #[arg(long)]
        release: bool,
        #[arg(last = true)]
        args: Vec<String>,
    },
    Check {
        /// Defaults to `entry` in pleon.toml
        entry: Option<PathBuf>,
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

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Build {
            entry,
            output,
            release,
            emit,
        } => resolve(entry).and_then(|target| {
            let opt = opt_level(release);
            let stem = target
                .manifest
                .name
                .clone()
                .unwrap_or_else(|| stem(&target.entry));
            match emit {
                None => {
                    let output = output.unwrap_or_else(|| PathBuf::from(&stem));
                    build(target, &output, opt, true)
                }
                Some(kind) => {
                    let output = output
                        .unwrap_or_else(|| PathBuf::from(format!("{stem}.{}", kind.extension())));
                    emit_ir(target, &output, opt, kind)
                }
            }
            .map(|()| ExitCode::SUCCESS)
        }),
        Command::Run {
            entry,
            release,
            args,
        } => resolve(entry).and_then(|target| run(target, opt_level(release), &args)),
        Command::Check { entry } => resolve(entry)
            .and_then(|t| timing::stage("load", || load(t)))
            .and_then(|mut program| {
                let analysis = check_program(&mut program)?;
                report_skipped(&program);
                // Not left to codegen: `check` never reaches it.
                lower_all(&program, &analysis, OptLevel::Debug)
                    .iter()
                    .try_for_each(|u| validate(u))?;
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

struct Target {
    entry: PathBuf,
    abs: PathBuf,
    root: PathBuf,
    rel: PathBuf,
    manifest: Manifest,
}

// Not an error to omit ENTRY in a project: like `cargo run`, the manifest
// names what to build, and the package name names the executable.
fn resolve(entry: Option<PathBuf>) -> Result<Target, Failure> {
    if let Some(entry) = entry {
        let (abs, root, rel) = locate(&entry)?;
        let mut manifest = manifest::read(&root).map_err(Failure::User)?;
        // Not the manifest's name: an explicit ENTRY builds that file, not the package.
        manifest.name = None;
        return Ok(Target {
            entry,
            abs,
            root,
            rel,
            manifest,
        });
    }
    let cwd = std::env::current_dir().map_err(internal("current directory"))?;
    let Some(root) = manifest::find_root(&cwd) else {
        return Err(Failure::User(format!(
            "no ENTRY given, and no {} in this directory or above",
            manifest::FILE
        )));
    };
    let mut manifest = manifest::read(&root).map_err(Failure::User)?;
    let from_cwd = relative(&root, &cwd);
    let Some(entry) = manifest.entry.take() else {
        return Err(Failure::User(format!(
            "no ENTRY given, and {} has no `entry`",
            from_cwd.join(manifest::FILE).display()
        )));
    };
    let entry = from_cwd.join(entry);
    let (abs, root, rel) = locate(&entry)?;
    Ok(Target {
        entry,
        abs,
        root,
        rel,
        manifest,
    })
}

// Not absolute: diagnostics name files as the user would type them.
fn relative(path: &Path, cwd: &Path) -> PathBuf {
    if let Ok(rest) = path.strip_prefix(cwd) {
        return rest.to_path_buf();
    }
    match cwd.strip_prefix(path) {
        Ok(down) => down.components().map(|_| "..").collect(),
        Err(_) => path.to_path_buf(),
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

fn validate(funcs: &[mir::Function]) -> Result<(), Failure> {
    mir::validate_unit(funcs).map_err(|e| Failure::Internal(format!("invalid MIR: {e}")))
}

struct Source {
    path: String,
    abs: PathBuf,
    rel: PathBuf,
    parent: Option<usize>,
    origin: mir::Origin,
    unit: front::SourceUnit<'static>,
    arrayed: bool,
}

// Not in require order: units are kept in initialization order, each
// after the files it requires, so the glue calls them as listed.
struct Program {
    root: PathBuf,
    manifest: Manifest,
    units: Vec<Source>,
    unit_of: Vec<usize>,
    only_reached: Option<RefCell<FxHashSet<Vec<u8>>>>,
}

fn load(target: Target) -> Result<Program, Failure> {
    let Target {
        entry,
        abs,
        root,
        manifest,
        ..
    } = target;
    let require_paths = (manifest.require_paths.iter())
        .map(|p| root.join(p))
        .collect();
    let from_cwd = std::env::current_dir()
        .and_then(|d| d.canonicalize())
        .map_or_else(|_| PathBuf::new(), |cwd| relative(&root, &cwd));
    let mut loader = Loader {
        root,
        from_cwd,
        require_paths,
        loading: FxHashMap::default(),
        unit_of: Vec::new(),
        units: Vec::new(),
        diags: Vec::new(),
    };
    let entry = path_str(&entry);
    let origin = mir::Origin::main(&entry);
    loader.visit(abs, entry, None, origin)?;
    report(&loader.diags)?;
    Ok(Program {
        root: loader.root,
        manifest,
        units: loader.units,
        unit_of: loader.unit_of,
        only_reached: None,
    })
}

const NOOP_FEATURES: [&str; 6] = [
    "set",
    "set.rb",
    "thread",
    "thread.rb",
    "ruby2_keywords",
    "ruby2_keywords.rb",
];

struct Loader {
    root: PathBuf,
    from_cwd: PathBuf,
    require_paths: Vec<PathBuf>,
    loading: FxHashMap<PathBuf, bool>,
    unit_of: Vec<usize>,
    units: Vec<Source>,
    diags: Vec<Diagnostic>,
}

impl Loader {
    fn require_miss(&self, lit: &str) -> String {
        if self.require_paths.is_empty() {
            return format!(
                "cannot load `{lit}`: no `require-paths` in pleon.toml, and the standard library is not supported yet"
            );
        }
        let dirs: Vec<_> = (self.require_paths.iter())
            .map(|d| {
                let d = d.strip_prefix(&self.root).unwrap_or(d);
                // Not an empty string: a root require path reads as `.`.
                path_str(if d.as_os_str().is_empty() {
                    Path::new(".")
                } else {
                    d
                })
            })
            .collect();
        format!(
            "cannot load `{lit}`: not in the require paths ({}), and the standard library is not supported yet",
            dirs.join(", ")
        )
    }

    fn find_relative(
        &self,
        dir: &Path,
        shown_dir: &Path,
        file: &str,
    ) -> Result<(PathBuf, PathBuf, String), String> {
        let shown = path_str(&lexical(&shown_dir.join(file)));
        match dir.join(file).canonicalize() {
            Ok(target) => Ok((target, lexical(&dir.join(file)), shown)),
            Err(_) => Err(shown),
        }
    }

    fn find_in_paths(&self, file: &str) -> Option<(PathBuf, PathBuf, String)> {
        // Not `canonicalize().ok()` alone: a directory named like the file
        // is skipped by Ruby, not an error.
        let (target, found) = self.require_paths.iter().find_map(|d| {
            let found = d.join(file);
            let target = found.canonicalize().ok().filter(|p| p.is_file())?;
            Some((target, lexical(&found)))
        })?;
        // Not root-relative: diagnostics name files from the cwd, as for the entry.
        let below = found.strip_prefix(&self.root).unwrap_or(&found);
        let shown = path_str(&lexical(&self.from_cwd.join(below)));
        Some((target, found, shown))
    }

    fn visit(
        &mut self,
        abs: PathBuf,
        path: String,
        parent: Option<usize>,
        origin: mir::Origin,
    ) -> Result<(), Failure> {
        self.loading.insert(abs.clone(), true);
        let id = self.unit_of.len();
        self.unit_of.push(usize::MAX);
        // Not freed: the AST borrows the source until the process exits.
        let source: &'static [u8] =
            Box::leak(std::fs::read(&abs).map_err(user(&path))?.into_boxed_slice());
        let unit = match front::parse(&path, source) {
            Ok(unit) => unit,
            Err(diags) => {
                self.diags.extend(diags);
                self.loading.insert(abs, false);
                return Ok(());
            }
        };
        let dir = abs.parent().unwrap_or(Path::new("/"));
        let shown_dir = Path::new(&path).parent().unwrap_or(Path::new(""));
        for req in front::requires(&unit) {
            let at = req.at;
            let lit = String::from_utf8_lossy(req.path);
            // Not the literal as is: Ruby appends `.rb` the same way.
            let file = if lit.ends_with(".rb") {
                lit.to_string()
            } else {
                format!("{lit}.rb")
            };
            let found = if req.relative {
                self.find_relative(dir, shown_dir, &file)
                    .map_err(|shown| format!("cannot load `{lit}`: {shown} does not exist"))
            } else if NOOP_FEATURES.contains(&lit.as_ref()) {
                // Not loaded from the project: CRuby preloads these, so
                // `require` of them is a no-op even when a require path has one.
                continue;
            } else if lit.starts_with("./") || lit.starts_with("../") || lit.starts_with('~') {
                // Not joined onto the require paths: Ruby never searches the
                // load path for these, so it would reject what we accept.
                Err(format!(
                    "`require \"{lit}\"` is relative to the working directory in Ruby; use `require_relative`"
                ))
            } else {
                // Not a fallback to the standard library: no file of it
                // compiles yet, so a miss is an error, not a gem to link.
                self.find_in_paths(&file)
                    .ok_or_else(|| self.require_miss(&lit))
            };
            let (target, found, shown) = match found {
                Ok(f) => f,
                Err(msg) => {
                    self.diags.push(unit.error_offset(at, msg));
                    continue;
                }
            };
            if !target.starts_with(&self.root) {
                let msg = format!(
                    "cannot load `{lit}`: {shown} is outside the project root {}",
                    self.root.display()
                );
                self.diags.push(unit.error_offset(at, msg));
                continue;
            }
            match self.loading.get(&target) {
                Some(true) => {
                    let msg =
                        format!("`{lit}` is still loading; circular requires are not supported");
                    self.diags.push(unit.error_offset(at, msg));
                }
                Some(false) => {}
                None => {
                    let origin = required(&origin, unit.line_of(at), &found, req.relative);
                    self.visit(target, shown, Some(id), origin)?;
                }
            }
        }
        self.loading.insert(abs.clone(), false);
        self.unit_of[id] = self.units.len();
        let rel = abs.strip_prefix(&self.root).unwrap_or(&abs).to_path_buf();
        self.units.push(Source {
            path,
            abs,
            rel,
            parent,
            origin,
            unit,
            arrayed: false,
        });
        Ok(())
    }
}

// Not the path as typed: CRuby reports a required file by its absolute path,
// below the `require` or `require_relative` that first loaded it.
fn required(parent: &mir::Origin, line: u32, abs: &Path, relative: bool) -> mir::Origin {
    let frame = |label: &str| mir::SiteFrame {
        file: std::sync::Arc::clone(&parent.file),
        line,
        label: label.into(),
    };
    let call = if relative {
        "Kernel#require_relative"
    } else {
        "Kernel#require"
    };
    let outer = [frame(call), frame(&parent.top)];
    mir::Origin {
        file: path_str(abs).into(),
        top: "<top (required)>".into(),
        outer: outer
            .into_iter()
            .chain(parent.outer.iter().cloned())
            .collect(),
    }
}

// Not `canonicalize`: diagnostics keep the path relative, as typed.
fn lexical(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir
                if matches!(out.components().next_back(), Some(Component::Normal(_))) =>
            {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

fn load_env(program: &Program) -> Result<(types::Env, cache::Key), Failure> {
    let cwd = std::env::current_dir().and_then(|d| d.canonicalize());
    let sig = match cwd {
        Ok(cwd) => relative(&program.root, &cwd).join(&program.manifest.sig),
        Err(_) => program.root.join(&program.manifest.sig),
    };
    let sources = types::read_sig_dir(&sig).map_err(user(sig.display()))?;
    let mut h = cache::Hasher::new();
    for (path, text) in &sources {
        // Not the path as shown: it depends on the cwd.
        let path = Path::new(path)
            .strip_prefix(&sig)
            .map_or(path.as_str(), |p| p.to_str().unwrap_or(path));
        h.str(path).str(text);
    }
    let units = || program.units.iter().map(|s| &s.unit);
    let uses_complex = units().any(front::names_complex) && !units().any(front::defines_complex);
    let (env, diags) = types::load_env_for(&sources, uses_complex);
    report(&diags)?;
    h.u64(u64::from(env.core_complex));
    Ok((env, h.finish()))
}

fn method_symbol(class: Option<&str>, method: &str) -> String {
    let class = class.unwrap_or("Object");
    match types::singleton_owner(class) {
        Some(owner) => codegen::method_symbol(owner, method, true),
        None => codegen::method_symbol(class, method, false),
    }
}

// Not lowered here: a unit's code depends only on its own `Checked` and the
// whole-program facts in `program`, so a build can skip unchanged units.
struct Analysis {
    checked: Vec<check::Checked>,
    program: codegen::Program,
    env_hash: cache::Key,
    shape_hash: cache::Key,
    typing: u64,
}

#[derive(Clone, Copy)]
enum Pass<'a> {
    Declared,
    NarrowIvars,
    // Not one set for the program: node ids repeat between units.
    Recheck(&'a [Rc<FxHashSet<check::NodeId>>]),
}

impl Pass<'_> {
    fn typing(self, unit: usize) -> check::Typing {
        match self {
            Pass::Declared => check::Typing::Declared,
            Pass::NarrowIvars => check::Typing::NarrowIvars,
            Pass::Recheck(declared) => check::Typing::Recheck(Rc::clone(&declared[unit])),
        }
    }
}

// Not skipping defs nothing reaches at first: a program that checks with every
// body is compiled whole. Only when that fails are those bodies left out, and
// their errors reported as warnings.
fn check_program(program: &mut Program) -> Result<Analysis, Failure> {
    // Not per check: the env depends on the manifest and signatures, which
    // re-parsing a unit does not change.
    let (env, env_hash) = timing::stage("env", || load_env(program))?;
    // Not in every unit naming it: the class is defined once, before any runs.
    if env.core_complex {
        let first = &mut program.units[0].unit;
        *first = front::with_complex(first).map_err(rejected)?;
    }
    let mut all = Vec::new();
    if let Some(analysis) = check_passes(program, &env, env_hash, &mut all)? {
        return Ok(analysis);
    }
    if unreached(program, &Default::default()).is_empty() {
        return Err(report(&all).err().unwrap_or(Failure::Compile));
    }
    program.only_reached = Some(Default::default());
    let mut remaining = Vec::new();
    let analysis = check_passes(program, &env, env_hash, &mut remaining)?;
    let called = program.only_reached.take().unwrap_or_default();
    let unreached = unreached(program, &called.into_inner());
    // Not the errors an earlier pass left behind when a later one succeeded.
    if analysis.is_some() {
        remaining.clear();
    }
    let units: Vec<_> = program.units.iter().map(|s| &s.unit).collect();
    let reported = report(&reach::demote(&units, &unreached, all, remaining));
    match analysis {
        Some(analysis) => reported.map(|()| analysis),
        None => Err(reported.err().unwrap_or(Failure::Compile)),
    }
}

fn unreached(program: &Program, called: &FxHashSet<Vec<u8>>) -> Vec<reach::Unreached> {
    let units: Vec<_> = program.units.iter().map(|s| &s.unit).collect();
    reach::reach(&units, called).unreached
}

// Not known before checking: whether a `+` or `*` on a local or a call is
// Array's, so a unit that finds one without its def is parsed again with it.
// Not known before checking either: whether a body that never runs passes it,
// so a failed check is repeated without such bodies.
fn check_passes(
    program: &mut Program,
    env: &types::Env,
    env_hash: cache::Key,
    errors: &mut Vec<Diagnostic>,
) -> Result<Option<Analysis>, Failure> {
    // Not narrowing ivars at first: a narrowed read has the narrower type,
    // which can fail code that checks with the declared one.
    match check_settled(program, env, env_hash, Pass::Declared, errors) {
        Ok(analysis) if lowers(program, &analysis) => return Ok(Some(analysis)),
        Ok(_) | Err(Failure::Compile) => {}
        Err(failure) => return Err(failure),
    }
    match check_settled(program, env, env_hash, Pass::NarrowIvars, errors) {
        Err(Failure::Compile) => {}
        result => return result.map(Some),
    }
    // Not before narrowing ivars: this pass adds run-time tests.
    recheck_stale(program, env, env_hash)
}

// Not every stale narrow relied on: a read that checks with its declared type
// must not raise on a value that type holds.
fn recheck_stale(
    program: &mut Program,
    env: &types::Env,
    env_hash: cache::Key,
) -> Result<Option<Analysis>, Failure> {
    let mut declared = vec![Rc::<FxHashSet<check::NodeId>>::default(); program.units.len()];
    let mut check = |declared: &[Rc<FxHashSet<check::NodeId>>]| {
        let pass = Pass::Recheck(declared);
        let mut notes = Vec::new();
        match check_settled(program, env, env_hash, pass, &mut notes) {
            Ok(analysis) => Ok(Some((analysis, notes)).filter(|(a, _)| lowers(program, a))),
            Err(Failure::Compile) => Ok(None),
            Err(failure) => Err(failure),
        }
    };
    let Some(mut best) = check(&declared)? else {
        return Ok(None);
    };
    let mut reads: Vec<(usize, check::NodeId)> = (best.0.checked.iter().enumerate())
        .flat_map(|(unit, c)| rechecked(c).into_iter().map(move |node| (unit, node)))
        .collect();
    let mut size = reads.len();
    while size > 0 {
        let mut at = 0;
        while at < reads.len() {
            let end = reads.len().min(at + size);
            let mut tried = declared.clone();
            for &(unit, node) in &reads[at..end] {
                Rc::make_mut(&mut tried[unit]).insert(node);
            }
            match check(&tried)? {
                Some(passed) => {
                    (best, declared) = (passed, tried);
                    reads.drain(at..end);
                }
                None => at = end,
            }
        }
        size /= 2;
    }
    let (analysis, notes) = best;
    report(&notes)?;
    Ok(Some(analysis))
}

// Not in table order: Fx iteration order differs between runs.
fn rechecked(checked: &check::Checked) -> Vec<check::NodeId> {
    let instances = (checked.shared.instances.iter()).filter_map(|i| Some(&*i.body.as_ref()?.1));
    let mut nodes: Vec<_> = std::iter::once(&checked.table)
        .chain(instances)
        .flat_map(|t| t.rechecks.keys().copied())
        .collect();
    nodes.sort_unstable_by_key(|n| (n.start, n.end));
    nodes.dedup();
    nodes
}

// Not lowered for every program: only such a write can make MIR invalid here.
fn lowers(program: &Program, analysis: &Analysis) -> bool {
    !analysis.checked.iter().any(|c| c.ivar_relayout)
        || lower_all(program, analysis, OptLevel::Debug)
            .iter()
            .all(|u| validate(u).is_ok())
}

fn check_settled(
    program: &mut Program,
    env: &types::Env,
    env_hash: cache::Key,
    pass: Pass<'_>,
    unprinted: &mut Vec<Diagnostic>,
) -> Result<Analysis, Failure> {
    for s in &mut program.units {
        s.unit.dead_arms = Default::default();
    }
    let mut first_errors = None;
    loop {
        let mut again = false;
        let result = check_once(
            program,
            env,
            env_hash,
            pass,
            &mut again,
            &mut first_errors,
            unprinted,
        );
        for s in program.units.iter_mut().filter(|s| !s.arrayed) {
            if s.unit.wants_array_ops.get() {
                s.arrayed = true;
                s.unit = front::with_array_ops(&s.unit).map_err(rejected)?;
                again = true;
            }
        }
        if !again {
            // Not in `check_once`: a pass that runs again rebuilds the units
            // and drops its result, so only the last one needs the names.
            return result.map(|mut analysis| {
                analysis.program.symbols =
                    front::symbol_names(program.units.iter().map(|s| &s.unit));
                analysis
            });
        }
    }
}

fn wants_array_ops(program: &Program) -> bool {
    program
        .units
        .iter()
        .any(|s| !s.arrayed && s.unit.wants_array_ops.get())
}

// Not only the names the source spells: a def the checker resolves a call to
// runs too, so its name is kept and the program checked again.
fn reaches_more(program: &Program, checking: &[check::Checking<'_, '_>]) -> bool {
    let Some(called) = &program.only_reached else {
        return false;
    };
    let mut called = called.borrow_mut();
    let before = called.len();
    called.extend(checking.iter().flat_map(|c| c.missed()));
    called.len() > before
}

fn check_once(
    program: &Program,
    env: &types::Env,
    env_hash: cache::Key,
    pass: Pass<'_>,
    again: &mut bool,
    first_errors: &mut Option<Vec<Diagnostic>>,
    unprinted: &mut Vec<Diagnostic>,
) -> Result<Analysis, Failure> {
    program.units.iter().for_each(|s| s.unit.dead_arms.reset());
    // Not printed when another check follows: it may not find them.
    let mut report_last = |diags: &[Diagnostic]| {
        if diag::has_errors(diags) {
            let arms: Vec<_> = program.units.iter().map(|s| &s.unit.dead_arms).collect();
            if front::DeadArms::drop_more(&arms) {
                *again = true;
                first_errors.get_or_insert_with(|| diags.to_vec());
                return Err(Failure::Compile);
            }
            // Not printed yet, and only these: a later pass may succeed.
            if let Pass::NarrowIvars = pass {
                // Not these errors: dropping a body can add ones the program
                // does not have, hiding the cause.
                *unprinted = first_errors.take().unwrap_or_else(|| diags.to_vec());
            }
            return Err(Failure::Compile);
        }
        match pass {
            // Not printed yet: this pass repeats once per read it tries to drop.
            Pass::Recheck(_) => {
                unprinted.extend_from_slice(diags);
                Ok(())
            }
            _ => report(diags),
        }
    };
    // Not the same set for every check: a unit parsed again holds more.
    let live = program.only_reached.as_ref().map(|called| {
        let units: Vec<_> = program.units.iter().map(|s| &s.unit).collect();
        Rc::new(reach::reach(&units, &called.borrow()).names)
    });
    let mut diags = Vec::new();
    let collected = timing::stage("collect", || {
        let mut collected = Vec::with_capacity(program.units.len());
        for (i, s) in program.units.iter().enumerate() {
            match check::collect(&s.unit, env, pass.typing(i)) {
                Ok(c) => collected.push(
                    match &live {
                        Some(live) => c.only(Rc::clone(live)),
                        None => c,
                    }
                    .in_dir(s.abs.parent().unwrap_or(Path::new("/"))),
                ),
                Err(d) => diags.extend(d),
            }
        }
        collected
    });
    report_last(&diags)?;
    let mut defined: FxHashSet<check::Key> = collected.iter().flat_map(|c| c.defines()).collect();
    defined.extend(check::core_defines(env));
    // Not every written name: only an ivar with a frozen key asks whether it is unsealed.
    let frozen_ivars: FxHashSet<&str> = (defined.iter())
        .filter_map(|k| match k {
            check::Key::Frozen(n) => n.split_once('#').map(|(_, ivar)| ivar),
            _ => None,
        })
        .collect();
    let dead: Vec<check::Key> = (defined.iter())
        .filter(|k| matches!(k, check::Key::Unsealed(n) if !frozen_ivars.contains(&**n)))
        .cloned()
        .collect();
    drop(frozen_ivars);
    for k in &dead {
        defined.remove(k);
    }
    let mut constants = FxHashMap::default();
    for (i, c) in collected.iter().enumerate() {
        for name in c.constants() {
            constants.entry(name).or_insert(i);
        }
    }
    let shape_hash = shape_hash(program, &defined, &constants);
    let mut checking = timing::stage("check_top", || {
        let mut checking = Vec::with_capacity(collected.len());
        for (i, c) in collected.into_iter().enumerate() {
            match c.check_top(&defined, &constants, i) {
                Ok(c) => checking.push(c),
                Err(d) => diags.extend(d),
            }
        }
        checking
    });
    if wants_array_ops(program) {
        return Err(Failure::Compile);
    }
    if reaches_more(program, &checking) {
        *again = true;
        return Err(Failure::Compile);
    }
    report_last(&diags)?;
    let instantiated = timing::stage("instantiate", || check::instantiate(&mut checking));
    if wants_array_ops(program) {
        return Err(Failure::Compile);
    }
    if reaches_more(program, &checking) {
        *again = true;
        return Err(Failure::Compile);
    }
    report_last(&instantiated.err().unwrap_or_default())?;
    let checked = timing::stage("finish", || {
        let mut checked = Vec::with_capacity(checking.len());
        for c in checking {
            match c.finish() {
                Ok(c) => checked.push(c),
                Err(d) => diags.extend(d),
            }
        }
        checked
    });
    if wants_array_ops(program) {
        return Err(Failure::Compile);
    }
    report_last(&diags)?;
    let mut checked = checked;
    let late_ivars = check::late_slots(env, checked.iter().map(|c| &c.shared));
    // Not per unit: a box is one layout, so every unit that passes a value
    // of the type must hold it the same way.
    let boxed_tuples: FxHashSet<types::Ty> = (checked.iter())
        .flat_map(|c| c.shared.boxed_tuples.iter().cloned())
        .collect();
    let fixnum_ivars = timing::stage("ivars", || {
        let units: Vec<_> = (program.units.iter().map(|s| &s.unit))
            .zip(&checked)
            .collect();
        check::fixnum_ivars(env, &units)
    });
    // Not every fact in every unit: one only a class's own methods read would
    // otherwise rebuild every unit when a `new` elsewhere changes it.
    for c in &mut checked {
        let shared = &c.shared;
        let owners: FxHashSet<types::ClassId> =
            (shared.defs.iter().filter_map(|d| d.class.as_ref()))
                .chain(shared.instances.iter().filter_map(|i| i.class.as_ref()))
                .map(|c| c.0)
                .collect();
        let facts = (fixnum_ivars.iter())
            .filter(|((class, _), _)| owners.contains(class))
            .map(|(&k, &v)| (k, v))
            .collect();
        c.shared.fixnum_ivars = facts;
        let allocated: FxHashSet<types::ClassId> = (std::iter::once(&c.table))
            .chain(
                c.shared
                    .instances
                    .iter()
                    .filter_map(|i| Some(&*i.body.as_ref()?.1)),
            )
            .flat_map(|t| t.news.values().map(|n| n.class))
            .collect();
        // Not only the unit's own classes: a read through a receiver typed as
        // a subclass or superclass defined elsewhere looks up its static class.
        let mut mine: FxHashSet<types::ClassId> = owners.union(&allocated).copied().collect();
        let mut ancestors = Vec::new();
        for &m in &mine {
            let mut at = env.class(m).superclass;
            while let Some(a) = at {
                ancestors.push(a);
                at = env.class(a).superclass;
            }
        }
        mine.extend(ancestors);
        let related = |mut at: Option<types::ClassId>| {
            while let Some(a) = at {
                if mine.contains(&a) {
                    return true;
                }
                at = env.class(a).superclass;
            }
            false
        };
        c.shared.boxed_tuples.clone_from(&boxed_tuples);
        c.shared.late_ivars = (late_ivars.iter())
            .filter(|(class, _)| related(Some(*class)))
            .copied()
            .collect();
    }
    let interfaces: Vec<_> = (program.units.iter().zip(&checked))
        .map(|(s, c)| (s.path.as_str(), &c.interface))
        .collect();
    let parent_of: Vec<Option<usize>> = (program.units.iter()).map(|s| s.parent).collect();
    let loaders: Vec<Vec<usize>> = (parent_of.iter())
        .map(|&p| {
            let mut chain = Vec::new();
            let mut at = p;
            while let Some(id) = at {
                let unit = program.unit_of[id];
                chain.push(unit);
                at = parent_of[unit];
            }
            chain.reverse();
            chain
        })
        .collect();
    report_last(&timing::stage("resolve", || {
        link::resolve(&interfaces, &loaders)
    }))?;
    let mut exported: FxHashSet<String> = (checked.iter())
        .flat_map(|c| &c.interface.imports)
        .filter_map(|i| match &i.key {
            check::Key::Method(class, name) => Some(method_symbol(class.as_deref(), name)),
            check::Key::Class(_) | check::Key::Frozen(_) | check::Key::Unsealed(_) => None,
        })
        .collect();
    exported.extend(
        (checked.iter())
            .flat_map(|c| &c.shared.instances)
            .filter(|i| i.body.is_none())
            .map(|i| method_symbol(i.class.as_ref().map(|c| &*c.1), &i.name)),
    );
    let abstracts: FxHashSet<(types::ClassId, std::rc::Rc<str>)> = (checked.iter())
        .flat_map(|c| c.shared.abstracts.iter().cloned())
        .collect();
    let vtables = vtables(env, &defined, &abstracts);
    exported.extend(vtables.iter().flat_map(|v| {
        let stubs: FxHashSet<&String> = v.stubs.iter().map(|(s, _)| s).collect();
        (v.entries.iter().flatten())
            .filter(move |e| !stubs.contains(e))
            .cloned()
    }));
    let message_overrides = message_overrides(env, &defined);
    exported.extend(
        (message_overrides.iter())
            .flat_map(|o| o.to_s.iter().chain(&o.message))
            .flatten()
            .cloned(),
    );
    let rescue = program.units.iter().any(|s| front::has_rescue(&s.unit));
    let class_names = class_names(env);
    let class_sizes = class_sizes(env);
    let class_subtrees = (env.classes.iter())
        .map(|c| match c.module {
            true => (0, 0),
            false => (c.runtime_id, c.subtree_end),
        })
        .collect();
    let exc_kinds = exc_kinds(env);
    let metas = metas(env);
    let slotted: FxHashSet<&str> = (checked.iter())
        .flat_map(|c| c.table.typed_consts.values())
        .map(|(name, ..)| &**name)
        .collect();
    let mut gvars: Vec<std::sync::Arc<str>> = (env.globals.keys())
        .map(|n| &**n)
        .chain(slotted.iter().copied())
        .map(std::sync::Arc::from)
        .collect();
    gvars.sort_unstable();
    gvars.dedup();
    Ok(Analysis {
        checked,
        env_hash,
        shape_hash,
        typing: match pass {
            Pass::Declared => 0,
            Pass::NarrowIvars => 1,
            Pass::Recheck(_) => 2,
        },
        program: codegen::Program {
            shared: codegen::Shared { rescue, vtables },
            exported,
            class_names,
            class_sizes,
            class_subtrees,
            message_overrides,
            exc_kinds,
            metas,
            gvars,
            symbols: Vec::new(),
        },
    })
}

// Not hashed in set order: Fx iteration order differs between runs.
fn shape_hash(
    program: &Program,
    defined: &FxHashSet<check::Key>,
    constants: &FxHashMap<std::rc::Rc<[u8]>, usize>,
) -> cache::Key {
    let mut h = cache::Hasher::new();
    let mut keys: Vec<(u8, Option<&str>, &str)> = (defined.iter())
        .map(|k| match k {
            check::Key::Method(class, name) => (0, class.as_deref(), &**name),
            check::Key::Class(name) => (1, None, &**name),
            check::Key::Frozen(name) => (2, None, &**name),
            check::Key::Unsealed(name) => (3, None, &**name),
        })
        .collect();
    keys.sort_unstable();
    h.u64(keys.len() as u64);
    for (kind, class, name) in keys {
        h.u64(u64::from(kind))
            .str(class.unwrap_or(""))
            .u64(u64::from(class.is_some()));
        h.str(name);
    }
    let mut consts: Vec<(&[u8], usize)> = constants.iter().map(|(n, &i)| (&**n, i)).collect();
    consts.sort_unstable();
    h.u64(consts.len() as u64);
    for (name, unit) in consts {
        h.bytes(name).u64(unit as u64);
    }
    for s in &program.units {
        h.str(&path_str(&s.rel));
    }
    h.finish()
}

fn vtables_hash(vtables: &[mir::Vtable]) -> cache::Key {
    let mut h = cache::Hasher::new();
    h.u64(vtables.len() as u64);
    for vt in vtables {
        h.str(&vt.symbol).u64(u64::from(vt.base));
        h.u64(vt.entries.len() as u64);
        for e in &vt.entries {
            h.str(e.as_deref().unwrap_or(""))
                .u64(u64::from(e.is_some()));
        }
        for (symbol, msg) in &vt.stubs {
            h.str(symbol).str(msg);
        }
    }
    h.finish()
}

// Not including what only the glue reads: class names and error kinds.
fn unit_key(
    base: &cache::Key,
    index: usize,
    source: &Source,
    checked: &check::Checked,
    exported: &FxHashSet<String>,
    boxed: &[String],
) -> cache::Key {
    let mut h = cache::Hasher::new();
    h.bytes(base).u64(index as u64).str(&path_str(&source.rel));
    let o = &source.origin;
    h.str(&o.file).str(&o.top).u64(o.outer.len() as u64);
    for f in o.outer.iter() {
        h.str(&f.file).u64(u64::from(f.line)).str(&f.label);
    }
    h.bytes(source.unit.source());
    // Not in the source: `__dir__` compiles to where the file is now.
    match &checked.table.dir {
        Some(dir) => h.u64(1).bytes(dir),
        None => h.u64(0),
    };
    // Not implied by the source: other units decide which names are reached.
    let mut stubs: Vec<_> = checked.shared.stubs.iter().map(|n| n.start).collect();
    stubs.sort_unstable();
    h.u64(stubs.len() as u64);
    for start in stubs {
        h.u64(u64::from(start));
    }
    let reads = rechecked(checked);
    h.u64(reads.len() as u64);
    for node in reads {
        h.u64(u64::from(node.start)).u64(u64::from(node.end));
    }
    let mut exports: Vec<&String> = exported.iter().collect();
    exports.sort_unstable();
    h.u64(exports.len() as u64);
    for e in exports {
        h.str(e);
    }
    let mut ivars: Vec<_> = (checked.shared.fixnum_ivars.iter())
        .map(|(&(c, offset), &range)| (c.0, offset, range))
        .collect();
    ivars.sort_unstable();
    h.u64(ivars.len() as u64);
    for (c, offset, (lo, hi)) in ivars {
        h.u64(u64::from(c)).u64(u64::from(offset));
        h.u64(lo as u64).u64(hi as u64);
    }
    h.u64(boxed.len() as u64);
    for t in boxed {
        h.str(t);
    }
    let mut late: Vec<_> = (checked.shared.late_ivars.iter())
        .map(|&(c, offset)| (c.0, offset))
        .collect();
    late.sort_unstable();
    h.u64(late.len() as u64);
    for (c, offset) in late {
        h.u64(u64::from(c)).u64(u64::from(offset));
    }
    // Not sorted: instance order is function order in the object.
    let instances = &checked.shared.instances;
    h.u64(instances.len() as u64);
    for i in instances {
        let class = i.class.as_ref().map_or("", |c| &*c.1);
        h.str(class).str(&i.name).u64(u64::from(i.body.is_some()));
    }
    h.finish()
}

fn lower(
    source: &Source,
    checked: &check::Checked,
    rescue: bool,
    exported: &FxHashSet<String>,
    class_subtrees: &[(u32, u32)],
    opt: OptLevel,
) -> Vec<mir::Function> {
    let name = codegen::unit_symbol(&path_str(&source.rel));
    let mut funcs = mir::lower_unit(
        &source.unit,
        checked,
        &name,
        &source.origin,
        rescue,
        opt == OptLevel::Release,
        method_symbol,
    );
    // Not in debug builds: a continuation doubles the code LLVM sees for little gain unoptimized.
    if opt == OptLevel::Release {
        mir::settle_ivars(&mut funcs, class_subtrees);
        mir::version_holes(&mut funcs, exported);
        mir::speculate(&mut funcs, exported);
        for f in &mut funcs {
            f.cache_array_headers();
        }
        mir::rotate_tail_calls(&mut funcs);
        mir::unroll_pure_recursion(&mut funcs);
    }
    funcs
}

fn lower_all(program: &Program, analysis: &Analysis, opt: OptLevel) -> Vec<Vec<mir::Function>> {
    let rescue = analysis.program.shared.rescue;
    timing::stage("lower", || {
        (program.units.iter().zip(&analysis.checked))
            .map(|(s, c)| {
                lower(
                    s,
                    c,
                    rescue,
                    &analysis.program.exported,
                    &analysis.program.class_subtrees,
                    opt,
                )
            })
            .collect()
    })
}

// Not the whole exported set: a unit's object then changes only when one of
// its own symbols starts or stops being reached from elsewhere.
fn unit_exports(funcs: &[mir::Function], exported: &FxHashSet<String>) -> FxHashSet<String> {
    (funcs.iter())
        .filter(|f| !f.external && exported.contains(&f.name))
        .map(|f| f.name.clone())
        .collect()
}

// Not from lowered functions: the key is needed before lowering, which a
// hit skips. `build` checks it covers what lowering exports.
fn key_exports(checked: &check::Checked, exported: &FxHashSet<String>) -> FxHashSet<String> {
    let shared = &checked.shared;
    let defs = (shared.defs.iter()).map(|d| (d.class.as_ref(), d.name.as_str()));
    let instances = (shared.instances.iter())
        .filter(|i| i.body.is_some())
        .map(|i| (i.class.as_ref(), i.name.as_str()));
    defs.chain(instances)
        .map(|(class, name)| method_symbol(class.map(|c| &*c.1), name))
        .filter(|s| exported.contains(s))
        .collect()
}

// What the runtime needs to build each error it raises itself.
fn exc_kinds(env: &types::Env) -> Vec<codegen::ExcKind> {
    (pleon_abi::EXC_KINDS.iter())
        .map(|name| {
            let c = env.class(env.class_named(name).expect("the core library declares it"));
            codegen::ExcKind {
                class_id: c.runtime_id,
                size: c.size,
                pointers: c.pointers.clone(),
            }
        })
        .collect()
}

fn message_overrides(
    env: &types::Env,
    defined: &FxHashSet<check::Key>,
) -> Option<codegen::MessageOverrides> {
    use std::rc::Rc;
    let exception = env
        .class_named("Exception")
        .expect("the core library declares it");
    let exceptions: Vec<_> = (0..env.classes.len() as u32)
        .map(types::ClassId)
        .filter(|&c| !env.class(c).module && env.is_subclass(c, exception))
        .collect();
    if !exceptions
        .iter()
        .any(|&c| env.defines_message(c, exception))
    {
        return None;
    }
    let table = |name: &str| {
        let name_rc: Rc<str> = Rc::from(name);
        let mut entries = vec![None; env.preorder.len()];
        for &c in &exceptions {
            let Some((owner, _)) = env.lookup(c, name).filter(|&(o, _)| o != exception) else {
                continue;
            };
            let owner = &env.class(owner).name;
            let key = check::Key::Method(Some(Rc::clone(owner)), Rc::clone(&name_rc));
            if defined.contains(&key) {
                let at = env.class(c).runtime_id - pleon_abi::FIRST_USER_CLASS;
                entries[at as usize] = Some(method_symbol(Some(owner), name));
            }
        }
        entries
    };
    Some(codegen::MessageOverrides {
        to_s: table("to_s"),
        message: table("message"),
    })
}

fn metas(env: &types::Env) -> Vec<codegen::Meta> {
    (env.classes.iter())
        .filter_map(|c| c.singleton_of.map(|o| (c, o)))
        .map(|(c, o)| codegen::Meta {
            class: std::sync::Arc::from(&*env.class(o).name),
            class_id: c.runtime_id,
            size: c.size,
            pointers: c.pointers.clone(),
        })
        .collect()
}

fn class_sizes(env: &types::Env) -> Vec<u32> {
    let mut sizes = vec![0; env.preorder.len()];
    for class in env.classes.iter().filter(|c| !c.module) {
        sizes[(class.runtime_id - pleon_abi::FIRST_USER_CLASS) as usize] = class.size;
    }
    sizes
}

fn class_names(env: &types::Env) -> Vec<std::sync::Arc<str>> {
    let mut names = vec![std::sync::Arc::<str>::from(""); env.preorder.len()];
    for class in env.classes.iter().filter(|c| !c.module) {
        let at = class.runtime_id - pleon_abi::FIRST_USER_CLASS;
        names[at as usize] = std::sync::Arc::from(&*class.name);
    }
    names
}

// Not only the entries calls may reach: a class no unit defines has none,
// and every other entry the checker made sure is defined.
fn vtables(
    env: &types::Env,
    defined: &FxHashSet<check::Key>,
    abstracts: &FxHashSet<(types::ClassId, std::rc::Rc<str>)>,
) -> Vec<mir::Vtable> {
    use std::rc::Rc;
    let vtables = env.vtables.iter().map(|vt| {
        let mut stubs = Vec::new();
        let entries = (env.table_classes(vt.class).iter())
            .map(|&d| {
                if !env.is_subclass(d, vt.class) {
                    return None;
                }
                let class = check::Key::Class(Rc::clone(&env.class(d).name));
                let (owner_id, _) = env.lookup(d, &vt.method)?;
                let owner = &env.class(owner_id).name;
                let method = check::Key::Method(Some(Rc::clone(owner)), Rc::clone(&vt.method));
                if !defined.contains(&method) {
                    if !abstracts.contains(&(owner_id, Rc::clone(&vt.method)))
                        || !defined.contains(&class)
                    {
                        return None;
                    }
                    let name = &env.class(d).name;
                    let symbol = format!(
                        "{}.missing.{}",
                        codegen::vtable_symbol(&env.class(vt.class).name, &vt.method),
                        stubs.len()
                    );
                    let msg = format!("undefined method '{}' for an instance of {name}", vt.method);
                    stubs.push((symbol.clone(), msg));
                    return Some(symbol);
                }
                // Not only defined classes: runtime errors build instances of
                // core classes the core Ruby never defines.
                (defined.contains(&class) || pleon_abi::EXC_KINDS.contains(&&*env.class(d).name))
                    .then(|| method_symbol(Some(owner), &vt.method))
            })
            .collect();
        let class = env.class(vt.class);
        mir::Vtable {
            symbol: codegen::vtable_symbol(&class.name, &vt.method),
            // Not `runtime_id`: a module has none, and its table covers every class.
            base: if class.module {
                pleon_abi::FIRST_USER_CLASS
            } else {
                class.runtime_id
            },
            entries,
            stubs,
        }
    });
    vtables.collect()
}

// Not the path as typed: the cache location and the unit symbol must not
// depend on the cwd.
fn locate(entry: &Path) -> Result<(PathBuf, PathBuf, PathBuf), Failure> {
    let abs = entry.canonicalize().map_err(user(entry.display()))?;
    let dir = abs.parent().unwrap_or(Path::new("/"));
    let root = manifest::find_root(dir).unwrap_or_else(|| dir.to_path_buf());
    let rel = abs.strip_prefix(&root).unwrap_or(&abs).to_path_buf();
    Ok((abs, root, rel))
}

fn cache_dir(root: &Path, opt: OptLevel) -> PathBuf {
    let profile = match opt {
        OptLevel::Debug => "debug",
        OptLevel::Release => "release",
    };
    root.join(".pleon-cache").join(profile)
}

fn report_skipped(program: &Program) {
    for s in &program.units {
        for note in s.unit.skipped_notes() {
            eprintln!("{note}");
        }
    }
}

fn check_entry(target: Target, output: &Path) -> Result<(Program, Analysis), Failure> {
    let mut program = timing::stage("load", || load(target))?;
    // Not a plain path comparison: `-o` may name a source through a symlink.
    let out = output.canonicalize().ok();
    if program.units.iter().any(|s| out.as_ref() == Some(&s.abs)) {
        return Err(Failure::User(format!(
            "{}: output would overwrite the source",
            output.display()
        )));
    }
    let analysis = check_program(&mut program)?;
    Ok((program, analysis))
}

fn emit_ir(target: Target, output: &Path, opt: OptLevel, kind: Emit) -> Result<(), Failure> {
    let (program, analysis) = check_entry(target, output)?;
    report_skipped(&program);
    let units = lower_all(&program, &analysis, opt);
    match kind {
        Emit::Mir => {
            units.iter().try_for_each(|u| validate(u))?;
            let file = std::fs::File::create(output).map_err(user(output.display()))?;
            let mut w = BufWriter::new(file);
            units
                .iter()
                .flatten()
                .try_for_each(|f| write!(w, "{f}"))
                .and_then(|()| w.flush())
                .map_err(user(output.display()))
        }
        Emit::LlvmIr => Codegen::new(opt)
            .map_err(internal("LLVM"))?
            .emit_program_ir(&units, &analysis.program, output)
            .map_err(internal(output.display())),
    }
}

fn build(target: Target, output: &Path, opt: OptLevel, notes: bool) -> Result<(), Failure> {
    timing::stage("total", || build_stages(target, output, opt, notes))
}

fn build_stages(target: Target, output: &Path, opt: OptLevel, notes: bool) -> Result<(), Failure> {
    let (program, analysis) = check_entry(target, output)?;
    if notes {
        report_skipped(&program);
    }
    let shared = &analysis.program.shared;
    let obj_dir = cache_dir(&program.root, opt).join("obj");
    let mut objects: Vec<PathBuf> = (program.units.iter())
        .map(|s| obj_dir.join(format!("{}.o", s.rel.display())))
        .collect();
    let base = {
        let mut h = cache::Hasher::new();
        h.str(env!("PLEON_BUILD_ID"))
            .str(&codegen::target_triple().map_err(internal("LLVM"))?)
            .u64(u64::from(opt == OptLevel::Release))
            .bytes(&analysis.env_hash)
            .bytes(&analysis.shape_hash)
            .u64(analysis.typing)
            .u64(u64::from(shared.rescue))
            .bytes(&vtables_hash(&shared.vtables));
        h.finish()
    };
    // Not per unit: every unit shares one boxed set.
    let mut boxed: Vec<String> = (analysis.checked.first())
        .map(|c| {
            c.shared
                .boxed_tuples
                .iter()
                .map(|t| format!("{t:?}"))
                .collect()
        })
        .unwrap_or_default();
    boxed.sort_unstable();
    let mut todo = Vec::new();
    let mut init_empty = vec![false; program.units.len()];
    for (i, (s, c)) in program.units.iter().zip(&analysis.checked).enumerate() {
        let exported = key_exports(c, &analysis.program.exported);
        let key = unit_key(&base, i, s, c, &exported, &boxed);
        match cache::lookup(&objects[i], &key) {
            Some(empty) => init_empty[i] = empty,
            None => todo.push((i, key, exported)),
        }
    }
    if cache_log() {
        let mut compiled = todo.iter().map(|t| t.0).peekable();
        for (i, s) in program.units.iter().enumerate() {
            let verb = match compiled.next_if_eq(&i) {
                Some(_) => "compile",
                None => "reuse",
            };
            eprintln!("{verb} {}", s.rel.display());
        }
    }
    let lowered: Vec<Vec<mir::Function>> = timing::stage("lower", || {
        (todo.iter())
            .map(|&(i, ..)| {
                lower(
                    &program.units[i],
                    &analysis.checked[i],
                    shared.rescue,
                    &analysis.program.exported,
                    &analysis.program.class_subtrees,
                    opt,
                )
            })
            .collect()
    });
    for (&(i, ..), funcs) in todo.iter().zip(&lowered) {
        init_empty[i] = funcs[0].only_returns();
    }
    // Not one shared Codegen: each thread needs its own target machine.
    let unit_times = timing::stage("codegen", || {
        std::thread::scope(|scope| {
            let handles: Vec<_> = (todo.iter().zip(&lowered))
                .map(|((i, key, keyed), funcs)| {
                    let (obj, empty) = (&objects[*i], init_empty[*i]);
                    let obj_dir = &obj_dir;
                    let all = &analysis.program.exported;
                    scope.spawn(move || {
                        timing::timed(|| -> Result<(), Failure> {
                            let exported = unit_exports(funcs, all);
                            if !exported.is_subset(keyed) {
                                return Err(Failure::Internal(format!(
                                    "{}: cache key misses an exported symbol",
                                    obj.display()
                                )));
                            }
                            let codegen = Codegen::new(opt).map_err(internal("LLVM"))?;
                            let bytes = codegen
                                .emit_unit_object(funcs, shared, &exported)
                                .map_err(internal(obj.display()))?;
                            let dir = obj.parent().unwrap_or(obj_dir);
                            std::fs::create_dir_all(dir).map_err(internal(dir.display()))?;
                            cache::store(obj, key, bytes.as_slice(), empty)
                                .map_err(internal(obj.display()))
                        })
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| {
                    let (result, took) = h.join().expect("codegen thread panicked");
                    result.map(|()| took)
                })
                .collect::<Result<Vec<_>, _>>()
        })
    })?;
    if timing::enabled() {
        for (&(i, ..), took) in todo.iter().zip(unit_times) {
            timing::print(
                &format!("  codegen {}", program.units[i].rel.display()),
                took,
            );
        }
    }
    let entry_rel = &program.units.last().expect("the entry is loaded").rel;
    // Not one glue.o per cache: concurrent builds of different entries would share it.
    let glue = obj_dir.join(format!("{}.glue.o", entry_rel.display()));
    // Not called: an init with nothing in it only costs a call at start-up.
    let inits: Vec<String> = (program.units.iter().zip(&init_empty))
        .filter(|&(_, &empty)| !empty)
        .map(|(s, _)| codegen::unit_symbol(&path_str(&s.rel)))
        .collect();
    timing::stage("glue", || {
        std::fs::create_dir_all(&obj_dir).map_err(internal(obj_dir.display()))?;
        Codegen::new(opt)
            .map_err(internal("LLVM"))?
            .emit_glue(&inits, &analysis.program, &glue)
            .map_err(internal(glue.display()))
    })?;
    objects.push(glue);
    let runtime = link::find_runtime().map_err(internal("runtime"))?;
    timing::stage("link", || {
        SystemCcLinker.link(&LinkJob {
            objects,
            runtime,
            output: output.to_path_buf(),
        })
    })
    .map_err(internal(output.display()))
}

// Not a CLI flag: tests assert on which units a build reuses.
fn cache_log() -> bool {
    std::env::var_os("PLEON_CACHE_LOG").is_some_and(|v| !v.is_empty() && v != "0")
}

fn opt_level(release: bool) -> OptLevel {
    if release {
        OptLevel::Release
    } else {
        OptLevel::Debug
    }
}

fn run(target: Target, opt: OptLevel, args: &[String]) -> Result<ExitCode, Failure> {
    let exe = cache_dir(&target.root, opt)
        .join("bin")
        .join(target.rel.with_extension(""));
    let dir = exe.parent().unwrap_or(&target.root);
    std::fs::create_dir_all(dir).map_err(internal(dir.display()))?;
    // Not the notes: `run` leaves stderr to the program, as `ruby` does.
    build(target, &exe, opt, false)?;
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
