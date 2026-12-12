use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

// Not relying on the runtime next to `pleon`: `cargo test` never copies the
// staticlib into `target/<profile>/`.
fn pleon() -> Command {
    static RUNTIME: OnceLock<()> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        let mut cmd = Command::new(env!("CARGO"));
        cmd.args(["build", "-p", "pleon-runtime", "--quiet"]);
        if !cfg!(debug_assertions) {
            cmd.arg("--release");
        }
        assert!(
            cmd.status().unwrap().success(),
            "cargo build -p pleon-runtime failed"
        );
    });
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_pleon"));
    cmd.current_dir(root());
    cmd
}

fn files(dir: &str, ext: &str) -> Vec<PathBuf> {
    let mut v: Vec<_> = std::fs::read_dir(root().join(dir))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == ext))
        .collect();
    v.sort();
    assert!(!v.is_empty(), "no .{ext} files in {dir}");
    v
}

// Not in tests/programs: a new class in its shared sig/ renumbers the core
// classes in every snapshot there.
fn snapshot_programs() -> Vec<PathBuf> {
    let mut v = files("tests/programs", "rb");
    v.extend(files("tests/class_body", "rb"));
    v.extend(files("tests/namespaces", "rb"));
    v.extend(files("tests/classes", "rb"));
    v
}

fn rel(path: &Path) -> String {
    path.strip_prefix(root()).unwrap().display().to_string()
}

// Not only 0 or 1: a `.status` file holds the code a program passes to `exit`.
fn exit_code(rb: &Path, failed: bool) -> i32 {
    match std::fs::read_to_string(rb.with_extension("status")) {
        Ok(s) => s.trim().parse().unwrap(),
        Err(_) => i32::from(failed),
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn read(path: PathBuf) -> String {
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

// Not a snapshot per platform: only this line differs where `/dev/full` is
// missing, as the write then fails already at open.
fn expected_stdout(rb: &Path) -> String {
    let stdout = read(rb.with_extension("stdout"));
    if Path::new("/dev/full").exists() {
        return stdout;
    }
    stdout.replace(
        "No space left on device @ fptr_finalize_flush - /dev/full",
        "Operation not permitted @ rb_sysopen - /dev/full",
    )
}

#[derive(Debug, Clone, Copy)]
struct Mode {
    release: bool,
    gc_stress: bool,
}

// Not stress in every mode: collecting on each allocation is slow, and one
// mode per build profile is enough to catch a missing root.
const MODES: [Mode; 3] = [
    Mode {
        release: false,
        gc_stress: false,
    },
    Mode {
        release: true,
        gc_stress: false,
    },
    Mode {
        release: true,
        gc_stress: true,
    },
];

fn pleon_run(rb: &Path, mode: Mode) -> Output {
    let mut cmd = pleon();
    cmd.arg("run");
    if mode.release {
        cmd.arg("--release");
    }
    if mode.gc_stress {
        cmd.env("PLEON_GC_STRESS", "1");
    }
    cmd.arg(rel(rb)).output().unwrap()
}

fn assert_no_orphans(dir: &str, ext: &str) {
    let orphans: Vec<_> = files(dir, ext)
        .into_iter()
        .filter(|p| !p.with_extension("rb").is_file())
        .map(|p| rel(&p))
        .collect();
    assert!(orphans.is_empty(), "no .rb for {orphans:?}");
}

#[test]
fn every_expected_file_has_a_source() {
    for ext in ["stdout", "stderr", "mir", "status"] {
        assert_no_orphans("tests/programs", ext);
    }
    assert_no_orphans("tests/diagnostics", "stderr");
    assert_no_orphans("tests/class_body", "stdout");
    assert_no_orphans("tests/namespaces", "stdout");
    assert_no_orphans("tests/classes", "stdout");
}

// Not compared past stdout: these raise where Ruby goes on, since an index
// out of bounds raises instead of giving nil, a nil element raises where a
// block takes the element type, and a nil where RBS says Integer raises
// instead of flowing on. Also the NoMethodError or TypeError whose report
// Ruby follows with the source line and a caret.
const DIVERGES: [&str; 35] = [
    "array_hole_each",
    "array_prelude_raise",
    "array_range_raise",
    "array_range_raise_negative",
    "array_update_missing",
    "bt_hash_op_write",
    "bt_hash_op_write_nil_key",
    "bt_index_op_write",
    "bt_index_op_write_nil_index",
    "elem_read_missing",
    "elem_read_padded",
    "element_fetch_missing",
    "element_bit_op",
    "float_array_bounds",
    "float_array_negative_bounds",
    "float_block_param_missing",
    "index_nested_write",
    "late_ivar_type_bool",
    "late_ivar_type_branch",
    "late_ivar_type_compare",
    "late_ivar_type_float",
    "late_ivar_type_interp",
    "late_ivar_type_reader",
    "index_write_missing",
    "nil_arg",
    "nil_return",
    "nil_return_branches",
    "nil_return_case_covered",
    "nil_return_case_open",
    "nil_return_index",
    "typed_constants_unset",
    "typed_constants_unset_masgn",
    "nil_reads_raise",
    "nil_reads_first_raise",
    "nil_reads_hole",
];

const RUBY: &str = "ruby 4.0";

// Not every Ruby: backtrace labels and error messages follow the version.
#[test]
fn snapshots_match_ruby() {
    let version = Command::new("ruby").arg("--version").output();
    let matches = version.is_ok_and(|v| text(&v.stdout).starts_with(RUBY));
    if !matches {
        assert!(std::env::var_os("CI").is_none(), "{RUBY} is required in CI");
        eprintln!("skipping: {RUBY} not found");
        return;
    }
    let root_prefix = format!("{}/", root().display());
    let mut failures = Vec::new();
    for rb in snapshot_programs() {
        let out = Command::new("ruby")
            .current_dir(root())
            .arg(rel(&rb))
            .output()
            .unwrap();
        let ruby_stdout = text(&out.stdout);
        let stdout = expected_stdout(&rb);
        let stderr = std::fs::read_to_string(rb.with_extension("stderr")).unwrap_or_default();
        let name = rb.file_stem().unwrap().to_str().unwrap();
        let ok = if DIVERGES.contains(&name) {
            ruby_stdout.starts_with(&stdout)
        } else {
            let ruby_stderr = text(&out.stderr).replace(&root_prefix, "");
            let code = Some(exit_code(&rb, !stderr.is_empty()));
            (out.status.code(), &ruby_stdout, &ruby_stderr) == (code, &stdout, &stderr)
        };
        if !ok {
            failures.push(format!(
                "{}:\n{}{}",
                rel(&rb),
                ruby_stdout,
                text(&out.stderr)
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn run_prints_what_snapshots_say() {
    let root_prefix = format!("{}/", root().display());
    for rb in snapshot_programs() {
        let stdout = expected_stdout(&rb);
        let stderr = std::fs::read_to_string(rb.with_extension("stderr")).ok();
        for mode in MODES {
            let out = pleon_run(&rb, mode);
            let err = text(&out.stderr).replace(&root_prefix, "");
            assert_eq!(
                (text(&out.stdout), err, out.status.code()),
                (
                    stdout.clone(),
                    stderr.clone().unwrap_or_default(),
                    Some(exit_code(&rb, stderr.is_some()))
                ),
                "{} {mode:?}",
                rel(&rb)
            );
        }
    }
}

// Not a snapshot: how deep the stack gets, and so the elided frame count,
// depends on the machine.
#[test]
fn deep_recursion_reports_stack_level_too_deep() {
    let rb = root().join("tests/overflow/stack_overflow.rb");
    let first = "tests/overflow/stack_overflow.rb:2:in 'Object#so_deep': stack level too deep (SystemStackError)";
    for mode in MODES.iter().filter(|m| !m.gc_stress) {
        let out = pleon_run(&rb, *mode);
        let err = text(&out.stderr);
        assert_eq!(
            (text(&out.stdout), err.lines().next(), out.status.code()),
            ("start\n".to_string(), Some(first), Some(1)),
            "{mode:?}\n{err}"
        );
        assert!(
            err.ends_with("from tests/overflow/stack_overflow.rb:6:in '<main>'\n"),
            "{err}"
        );
        let lines: Vec<_> = err.lines().collect();
        assert_eq!(lines.len(), 14, "{err}");
        assert!(
            lines[9].starts_with("\t ... ") && lines[9].ends_with(" levels..."),
            "{err}"
        );
    }
}

// Not a snapshot: CRuby also shows `Array#[]=` and `Method#call` frames
// above the caller's line.
#[test]
fn a_raise_in_an_array_set_method_object_starts_at_the_caller() {
    let src = "class M\n  def initialize\n    @ram = [0, 0]\n  end\n\n  def run(i)\n    \
        poke = @ram.method(:[]=)\n    poke.call(i, 1)\n  end\nend\n\nM.new.run(-9)\n";
    let sig = "class M\n  @ram: Array[Integer]\n  def initialize: () -> void\n  \
        def run: (Integer i) -> void\nend\n";
    let (status, stderr) = pleon_in_dir("poke-trace", src, sig, &["run", "t.rb"]);
    let want = "t.rb:8:in 'M#run': index -9 too small for array; minimum: -2 (IndexError)\n\
        \tfrom t.rb:12:in '<main>'\n";
    assert_eq!((status, stderr.as_str()), (Some(1), want));
    let big = src.replace("run(-9)", "run(2**70)");
    let (status, stderr) = pleon_in_dir("poke-trace-big", &big, sig, &["run", "t.rb"]);
    assert_eq!(status, Some(1), "{stderr}");
    assert!(stderr.starts_with("t.rb:8:in 'M#run': "), "{stderr}");
}

fn write_files(dir: &Path, files: &[(&str, &str)]) {
    std::fs::create_dir_all(dir.join("sig")).unwrap();
    for (name, src) in files {
        std::fs::write(dir.join(name), src).unwrap();
    }
}

// Not `check` alone: what matters is also what the binary built beside the
// warnings does.
fn assert_runs(name: &str, files: &[(&str, &str)], stdout: &str, warnings: &str) {
    let dir = std::env::temp_dir().join(format!("pleon-{name}-{}", std::process::id()));
    write_files(&dir, files);
    let check = pleon()
        .current_dir(&dir)
        .args(["check", "t.rb"])
        .output()
        .unwrap();
    assert_eq!(
        (check.status.code(), text(&check.stderr)),
        (Some(0), warnings.to_string()),
        "check"
    );
    for mode in MODES {
        let mut cmd = pleon();
        cmd.current_dir(&dir).arg("run");
        if mode.release {
            cmd.arg("--release");
        }
        if mode.gc_stress {
            cmd.env("PLEON_GC_STRESS", "1");
        }
        let out = cmd.arg("t.rb").output().unwrap();
        assert_eq!(
            (out.status.code(), text(&out.stdout), text(&out.stderr)),
            (Some(0), stdout.to_string(), warnings.to_string()),
            "{mode:?}"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

const PRELUDE_CALLS_NIL_P: &str = "class V\ndef initialize(n)\n@n = n\nend\n\
    def ==(o)\ntrue\nend\ndef nil?\neval(\"1\")\nfalse\nend\nend\n\
    xs = [V.new(1)]\nputs xs.include?(V.new(2))\n";

#[test]
fn a_def_only_the_prelude_calls_is_reached() {
    let sig = "class V\n@n: Integer\ndef initialize: (Integer) -> void\n\
               def ==: (V) -> bool\ndef nil?: () -> bool\nend\n";
    assert_eq!(
        pleon_in_dir(
            "reach-prelude",
            PRELUDE_CALLS_NIL_P,
            sig,
            &["check", "t.rb"]
        ),
        (
            Some(1),
            "t.rb:9:1: error: C2: `eval` is not allowed\n".to_string()
        )
    );
}

#[test]
fn a_call_in_the_receiver_of_a_multiple_assignment_is_reached() {
    let src = "class A\ndef initialize\n@v = 0\nend\ndef v=(x)\n@v = x\nend\nend\n\
               def holder\neval(\"1\")\nA.new\nend\n\
               holder.v, y = 1, 2\nputs y\n";
    let sig = "class A\n@v: Integer\ndef initialize: () -> void\n\
               def v=: (Integer) -> Integer\nend\n\
               class Object\ndef holder: () -> A\nend\n";
    assert_eq!(
        pleon_in_dir("reach-target", src, sig, &["check", "t.rb"]),
        (
            Some(1),
            "t.rb:10:1: error: C2: `eval` is not allowed\n".to_string()
        )
    );
}

#[test]
fn a_def_compiled_out_lowers_to_an_abort() {
    let dir = std::env::temp_dir().join(format!("pleon-stub-mir-{}", std::process::id()));
    write_files(
        &dir,
        &[
            ("t.rb", "def dead\n1.nope\nend\nputs 1\n"),
            ("sig/t.rbs", "class Object\ndef dead: () -> void\nend\n"),
        ],
    );
    let out = pleon()
        .current_dir(&dir)
        .args(["build", "t.rb", "--emit", "mir", "-o", "t.mir"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let mir = read(dir.join("t.mir"));
    std::fs::remove_dir_all(&dir).unwrap();
    let dead = &mir[mir.find("Object.I.dead").unwrap()..];
    let dead = &dead[..dead.find("\n}").unwrap()];
    assert!(
        dead.contains("`Object#dead` (t.rb:1) was compiled out"),
        "{dead}"
    );
    assert!(dead.contains("compiled_out("), "{dead}");
}

#[test]
fn an_unreached_def_may_pass_a_block_to_one_that_does_not_check() {
    let src = "def run_blk\n1.nope\nyield\nend\n\
               def caller_\nrun_blk { puts 2 }\nend\nputs 1\n";
    let sig = "class Object\ndef run_blk: () { () -> void } -> void\n\
               def caller_: () -> void\nend\n";
    assert_runs(
        "reach-block",
        &[("t.rb", src), ("sig/t.rbs", sig)],
        "1\n",
        "t.rb:2:1: warning: undefined method `nope` for Integer (nothing calls `run_blk`)\n",
    );
}

#[test]
fn errors_instances_find_in_unreached_defs_are_warnings() {
    let src = "def gen(x)\n1.nope\nx\nend\n\
               def user\ngen(\"s\")\nend\n\
               puts 1\n";
    let sig = "class Object\ndef gen: [T] (T) -> T\ndef user: () -> String\nend\n";
    assert_runs(
        "reach-instance",
        &[("t.rb", src), ("sig/t.rbs", sig)],
        "1\n",
        "t.rb:2:1: warning: undefined method `nope` for Integer (nothing calls `gen`)\n",
    );
    let src = "class V\nend\ndef joined(xs)\nxs.join(\",\")\nend\nputs 1\n";
    let sig = "class V\nend\n\
               class Object\ndef joined: (Array[V]) -> String\nend\n";
    assert_runs(
        "reach-prelude-instance",
        &[("t.rb", src), ("sig/t.rbs", sig)],
        "1\n",
        "t.rb:4:1: warning: in `Array#join`: undefined method `to_s` for V \
         (nothing calls `joined`)\n",
    );
}

// Not compared with Ruby: CRuby has `RubyVM::YJIT`, and a native binary has
// not, which is what `exe/rubyboy-bench` asks to choose its message.
#[test]
fn a_native_binary_has_no_rubyvm() {
    let src = "if defined?(RubyVM::YJIT)\n  puts \"YJIT: #{RubyVM::YJIT.enabled?}\"\nelse\n  \
               puts 'YJIT is not available...'\nend\n\
               RubyVM::YJIT.enable if defined?(RubyVM::YJIT)\n\
               unless defined?(RubyVM::YJIT)\n  puts 'no'\nelse\n  RubyVM::YJIT.enable\nend\n\
               puts 'on' if defined?(RubyVM::YJIT) && RubyVM::YJIT.respond_to?(:enable)\n\
               def probe\n  defined?(::RubyVM)\nend\n\
               p probe\np defined?(RubyVM)\n";
    let sig = "class Object\ndef probe: () -> String?\nend\n";
    let dir = std::env::temp_dir().join(format!("pleon-rubyvm-{}", std::process::id()));
    write_files(&dir, &[("t.rb", src), ("sig/t.rbs", sig)]);
    let check = pleon()
        .current_dir(&dir)
        .args(["check", "t.rb"])
        .output()
        .unwrap();
    let notes = "t.rb:2:3: note: body never runs (condition is nil); not checked\n\
                 t.rb:6:1: note: body never runs (condition is nil); not checked\n\
                 t.rb:10:3: note: body never runs (condition is nil); not checked\n";
    assert_eq!(
        (check.status.code(), text(&check.stderr)),
        (Some(0), notes.to_string())
    );
    for mode in MODES.iter().filter(|m| !m.gc_stress) {
        let mut cmd = pleon();
        cmd.current_dir(&dir).arg("run");
        if mode.release {
            cmd.arg("--release");
        }
        let out = cmd.arg("t.rb").output().unwrap();
        assert_eq!(
            (out.status.code(), text(&out.stdout)),
            (
                Some(0),
                "YJIT is not available...\nno\nnil\nnil\n".to_string()
            ),
            "{mode:?}"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

// Not compared with Ruby: the path is the temp dir's, which differs per run.
#[test]
fn dir_in_a_required_file_follows_an_entry_symlink() {
    let dir = std::env::temp_dir().join(format!("pleon-dirlink-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("proj/lib")).unwrap();
    std::fs::write(
        dir.join("proj/main.rb"),
        "require_relative \"lib/a\"\nputs a_dir\n",
    )
    .unwrap();
    std::fs::write(dir.join("proj/lib/a.rb"), "def a_dir = __dir__\n").unwrap();
    std::fs::create_dir_all(dir.join("proj/sig")).unwrap();
    std::fs::write(
        dir.join("proj/sig/a.rbs"),
        "class Object\ndef a_dir: () -> String\nend\n",
    )
    .unwrap();
    std::os::unix::fs::symlink("proj/main.rb", dir.join("mainlink.rb")).unwrap();
    let real = dir.canonicalize().unwrap().join("proj/lib");
    let out = pleon()
        .current_dir(&dir)
        .args(["run", "mainlink.rb"])
        .output()
        .unwrap();
    assert_eq!(
        (out.status.code(), text(&out.stdout), text(&out.stderr)),
        (Some(0), format!("{}\n", real.display()), String::new())
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

// Not nil: the other file's constants are not shared, so `defined?` cannot see them.
#[test]
fn defined_of_what_another_file_assigns_is_an_error() {
    let lib = "class DefLib\n  LIM = 3\nend\nDEF_LIB_TOP = 1\n";
    let src = "require_relative \"lib\"\np defined?(DefLib)\np defined?(DefLib::LIM)\n\
               p defined?(DefLib::Nope)\np defined?(DEF_LIB_TOP)\np defined?(DefLibNope)\n";
    let sig = "class DefLib\n  LIM: Integer\nend\n";
    let dir = std::env::temp_dir().join(format!("pleon-defined-files-{}", std::process::id()));
    write_files(&dir, &[("t.rb", src), ("lib.rb", lib), ("sig/t.rbs", sig)]);
    let out = pleon()
        .current_dir(&dir)
        .args(["check", "t.rb"])
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let want = "t.rb:3:3: error: `defined?(DefLib::LIM)`: `DefLib::LIM` is declared in RBS, \
                and Pleon cannot see where it is assigned\n\
                t.rb:4:3: error: `defined?(DefLib::Nope)`: Pleon cannot see the constants \
                that `DefLib`, defined in another file, assigns\n\
                t.rb:5:3: error: `defined?(DEF_LIB_TOP)`: `DEF_LIB_TOP` is assigned in another \
                file; constants are not shared between files yet\n";
    assert_eq!(
        (out.status.code(), text(&out.stderr)),
        (Some(1), want.to_string())
    );
}

// Not a warning: the def checks once ivar reads narrow, as it did before
// errors in unreached defs became warnings.
#[test]
fn an_unreached_def_that_checks_on_a_later_pass_does_not_warn() {
    let rb = read(root().join("tests/classes/stale_raise_widen.rb"));
    let rb = rb.replace("puts box.stale\n", "");
    let sig = read(root().join("tests/classes/sig/stale_raise_widen.rbs"));
    assert_runs(
        "reach-later-pass",
        &[("t.rb", &rb), ("sig/t.rbs", &sig)],
        ":end\n",
        "",
    );
}

#[test]
fn programs_with_defs_compiled_out_run() {
    let rb = read(root().join("tests/classes/stale_raise_widen.rb"));
    let kit = "class Kit\ndef twice\nyield + yield\nend\n\
               def broken\n-> { 1.nope }\nyield\nend\nend\n";
    let rb = format!(
        "require_relative \"lib\"\n{rb}{kit}puts Util.used(1)\nputs Kit.new.twice {{ 2 }}\n\
         def dead_caller\nputs dead_generic(\"s\") + Kit.new.broken {{ 1 }}\nend\n\
         def healthy_dead\n[1].map {{ |x| -> {{ x }} }}\nUtil.broken\nKit.new.twice {{ 3 }}\nend\n"
    );
    let lib = "module Util\ndef self.used(x)\nx + 1\nend\n\
               def self.broken\n1.nope\nend\nend\n\
               def dead_generic(x)\nx.nope\nx\nend\n";
    let sig = read(root().join("tests/classes/sig/stale_raise_widen.rbs"));
    let sig = format!(
        "{sig}module Util\ndef self.used: (Integer) -> Integer\n\
         def self.broken: () -> void\nend\n\
         class Kit\ndef twice: () {{ () -> Integer }} -> Integer\n\
         def broken: () {{ () -> Integer }} -> Integer\nend\n\
         class Object\ndef dead_generic: [T] (T) -> T\ndef dead_caller: () -> void\n\
         def healthy_dead: () -> void\nend\n"
    );
    assert_runs(
        "reach-kinds",
        &[("t.rb", &rb), ("lib.rb", lib), ("sig/t.rbs", &sig)],
        "stale\n:end\n2\n4\n",
        "lib.rb:6:1: warning: undefined method `nope` for Integer (nothing calls `broken`)\n\
         lib.rb:10:1: warning: undefined method `nope` for T (nothing calls `dead_generic`)\n\
         t.rb:52:6: warning: undefined method `nope` for Integer (nothing calls `broken`)\n\
         t.rb:59:26: warning: type mismatch: `+` expects String, got Integer \
         (nothing calls `dead_caller`)\n",
    );
}

// Not reused from a build that compiled it out: the unit's source is the same.
#[test]
fn a_cached_unit_is_rebuilt_when_a_def_stops_being_compiled_out() {
    let dir = std::env::temp_dir().join(format!("pleon-stub-cache-{}", std::process::id()));
    let lib = "def helper\n1\nend\ndef entry\nhelper\nend\ndef broken\n1.nope\nend\n";
    let sig = "class Object\ndef helper: () -> Integer\ndef entry: () -> Integer\n\
               def broken: () -> void\nend\n";
    write_files(&dir, &[("lib.rb", lib), ("sig/t.rbs", sig)]);
    for (main, stdout) in [
        ("puts 0\n", "0\n"),
        ("puts entry\n", "1\n"),
        ("puts 0\n", "0\n"),
    ] {
        let src = format!("require_relative \"lib\"\n{main}");
        write_files(&dir, &[("t.rb", &src)]);
        for mode in MODES {
            let mut cmd = pleon();
            cmd.current_dir(&dir).arg("run");
            if mode.release {
                cmd.arg("--release");
            }
            let out = cmd.arg("t.rb").output().unwrap();
            assert_eq!(
                (out.status.code(), text(&out.stdout)),
                (Some(0), stdout.to_string()),
                "{main} {mode:?} {}",
                text(&out.stderr)
            );
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_programs_own_complex_replaces_the_core_one() {
    let rb = "class Complex\ndef initialize(n)\n@n = n\nend\nattr_reader :n\nend\n\
              puts Complex.new(1).n\nputs ::Complex.new(2).n\n";
    let sig = "class Complex\n@n: Integer\ndef initialize: (Integer) -> void\n\
               attr_reader n: Integer\nend\n";
    assert_runs(
        "complex-own",
        &[("t.rb", rb), ("sig/t.rbs", sig)],
        "1\n2\n",
        "",
    );
    assert_eq!(
        pleon_in_dir(
            "complex-own-rb",
            "class Complex\nend\n",
            "",
            &["check", "t.rb"]
        ),
        (
            Some(1),
            "t.rb:1:1: error: `Complex` has no RBS declaration; \
             declare `class Complex` in an RBS file\n"
                .to_string()
        )
    );
}

#[test]
fn a_signature_declaring_complex_leaves_the_core_one_out() {
    let (status, stderr) = pleon_in_dir(
        "complex-own-sig",
        "p Complex.polar(1.0, 0.0)\n",
        "class Complex\nend\n",
        &["check", "t.rb"],
    );
    assert_eq!(status, Some(1), "{stderr}");
    assert!(!stderr.contains("declared"), "{stderr}");
}

#[test]
fn files_naming_complex_share_one_definition() {
    assert_runs(
        "complex-files",
        &[
            (
                "t.rb",
                "require_relative \"a\"\nrequire_relative \"c\"\n\
                 puts((from_a + from_c).real)\n",
            ),
            (
                "a.rb",
                "puts Complex.polar(2.0, 0.0).real\n\
                 def from_a\nComplex.polar(1.0, 0.0)\nend\n",
            ),
            ("c.rb", "def from_c\nComplex.polar(3.0, 0.0)\nend\n"),
            (
                "sig/t.rbs",
                "class Object\ndef from_a: () -> Complex\n\
                 def from_c: () -> Complex\nend\n",
            ),
        ],
        "2.0\n4.0\n",
        "",
    );
    assert_runs(
        "complex-later-file",
        &[
            (
                "t.rb",
                "require_relative \"a\"\nrequire_relative \"c\"\n\
                 puts Complex.polar(1.0, 0.0).real\n",
            ),
            ("a.rb", "puts 1\n"),
            ("c.rb", "puts Complex.polar(3.0, 0.0).real\n"),
        ],
        "1\n3.0\n1.0\n",
        "",
    );
}

#[test]
fn a_top_level_complex_path_names_the_core_class() {
    assert_runs(
        "complex-path",
        &[("t.rb", "puts ::Complex.polar(2.0, 0.0).real\n")],
        "2.0\n",
        "",
    );
}

#[test]
fn core_complex_methods_do_not_wait_for_same_named_program_methods() {
    let rb = "z = Complex.polar(1.0, 0.0)\nputs z.to_s\nputs z.abs\n\
              class V\ndef abs\n1\nend\ndef to_s\n\"v\"\nend\nend\nputs V.new.abs\n";
    let sig = "class V\ndef abs: () -> Integer\ndef to_s: () -> String\nend\n";
    assert_runs(
        "complex-order",
        &[("t.rb", rb), ("sig/t.rbs", sig)],
        "1.0+0.0i\n1.0\n1\n",
        "",
    );
}

#[test]
fn an_integer_complex_magnitude_on_an_axis_raises() {
    for (name, call) in [
        ("complex-int-axis", "Complex.polar(1, 0.0)"),
        ("complex-int-zero", "Complex.polar(0, 1.0)"),
    ] {
        let (status, stderr) = pleon_in_dir(name, &format!("p {call}\n"), "", &["run", "t.rb"]);
        assert_eq!(status, Some(1), "{stderr}");
        assert!(
            stderr.contains(
                "Complex.polar of an Integer magnitude on an axis is not supported yet \
                 (NotImplementedError)"
            ),
            "{stderr}"
        );
    }
}

#[test]
fn core_complex_polar_tests_its_magnitude_type_once_and_builds_one_object() {
    let mir = complex_mir();
    let polar = function_body(&mir, "_PLEONComplex.S.polar");
    assert_eq!(polar.matches("= is.int v1\n").count(), 1, "{polar}");
    assert_eq!(polar.matches("call f2(").count(), 1, "{polar}");
}

#[test]
fn core_complex_to_s_finds_a_non_finite_part_without_comparing_strings() {
    let mir = complex_mir();
    let to_s = function_body(&mir, "_PLEONComplex.I.to_s");
    assert!(!to_s.contains("str_eq"), "{to_s}");
}

fn complex_mir() -> String {
    let out = pleon()
        .args(["build", "tests/programs/complex_polar.rb", "--emit", "mir"])
        .args(["-o", "/dev/stdout"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    text(&out.stdout)
}

fn function_body<'a>(mir: &'a str, name: &str) -> &'a str {
    let body = mir.split_once(&format!("fn {name} {{")).expect(name).1;
    body.split("\n}").next().unwrap()
}

#[test]
fn complex_in_a_tuple_is_not_inspected_by_default() {
    for (name, print) in [
        ("complex-p-two", "p z, z"),
        ("complex-p-tuple", "p [z, 1]"),
        ("complex-tuple-inspect", "puts [z, 1].inspect"),
    ] {
        let src = format!("z = Complex.polar(1.0, 0.5)\n{print}\n");
        let (status, stderr) = pleon_in_dir(name, &src, "", &["check", "t.rb"]);
        assert_eq!(status, Some(1), "{print}: {stderr}");
        assert!(stderr.contains("is not supported yet"), "{print}: {stderr}");
    }
}

#[test]
fn diagnostics() {
    let exe = std::env::temp_dir().join(format!("pleon-diag-{}", std::process::id()));
    for rb in files("tests/diagnostics", "rb") {
        let stderr = read(rb.with_extension("stderr"));
        let status = if stderr.contains(": error: ") { 1 } else { 0 };
        for cmd in [&["check"][..], &["build", "-o", exe.to_str().unwrap()]] {
            let out = pleon().args(cmd).arg(rel(&rb)).output().unwrap();
            let what = format!("{cmd:?} {}", rel(&rb));
            assert_eq!(out.status.code(), Some(status), "{what}");
            assert_eq!(text(&out.stderr), stderr, "{what}");
            assert_eq!(out.stdout, b"");
        }
    }
    let _ = std::fs::remove_file(&exe);
}

#[test]
fn annotated_locals_and_ivars_are_never_widened() {
    let src = "class A\ndef initialize\n@x = 1\nend\n\
               def go\n@x = \"s\"\n@x = :a\nend\nend\n\
               def f(v)\nx = 1 #: Integer\nx = \"s\"\nx = :a\nv\nend\n\
               x = 1 #: Integer\nx = \"s\"\nx = :a\nx += 1.5\n\
               x, y = \"s\", 2\nx, y = :a, 3\n\
               l = 1 #: Integer\ng = -> { l = \"s\"; l = :a }\n\
               e = 1 #: Integer\nbegin\ny = 1\nrescue => e\ny = 2\nend\n\
               n = 1 #: Integer\n[1].each do\nn = \"s\"\nn = nil\nend\n\
               A.new.go\nf(1)\n";
    let sig = "class A\n@x: Integer\n\
               def initialize: () -> void\ndef go: () -> void\nend\n\
               class Object\ndef f: [T] (T) -> T\nend\n";
    let expected: String = [
        (6, 1, "@x", "String"),
        (7, 1, "@x", "Symbol"),
        (12, 1, "x", "String"),
        (13, 1, "x", "Symbol"),
        (17, 1, "x", "String"),
        (18, 1, "x", "Symbol"),
        (19, 1, "x", "Float"),
        (20, 1, "x", "String"),
        (21, 1, "x", "Symbol"),
        (23, 10, "l", "String"),
        (23, 19, "l", "Symbol"),
        (27, 11, "e", "StandardError"),
        (32, 1, "n", "String"),
        (33, 1, "n", "nil"),
    ]
    .iter()
    .map(|(line, col, name, got)| {
        format!("t.rb:{line}:{col}: error: `{name}` holds Integer; cannot assign {got}\n")
    })
    .collect();
    assert_eq!(
        pleon_in_dir("declared-local", src, sig, &["check", "t.rb"]),
        (Some(1), expected)
    );
}

#[test]
fn widening_ends_on_types_that_nest_without_end() {
    let src = "def f(a)\nx = a\n2.times do\nx = [x]\nend\nend\n\
               def g(a, b)\nx = a\nx = b\nx = [x]\nx = a\nx = [x]\nend\n\
               f(1)\ng(1, 2)\n";
    let sig = "class Object\ndef f: [T] (T) -> void\n\
               def g: [T, U] (T, U) -> void\nend\n";
    let (status, stderr) = pleon_in_dir("widen-nest", src, sig, &["check", "t.rb"]);
    assert_eq!(status, Some(1), "{stderr}");
    assert!(
        stderr.contains("t.rb:4:1: error: `x` holds Array[T] | T; cannot assign"),
        "{stderr}"
    );
    assert!(stderr.contains("t.rb:10:1: error: `x` holds"), "{stderr}");
}

#[test]
fn only_the_dead_body_whose_widening_conflicts_is_dropped() {
    let src = "def f(opt)\n\
               if opt.is_a?(String)\nopt = { a: opt }\nend\n\
               v = nil\n\
               if v\np 1\nend\n\
               opt = { b: opt.size }\n\
               p opt\nend\n\
               f([\"x\"])\n";
    let sig = "class Object\ndef f: (Array[String]) -> void\nend\n";
    assert_eq!(
        pleon_in_dir("dead-conflict", src, sig, &["check", "t.rb"]),
        (
            Some(0),
            "t.rb:3:1: note: body never runs (condition is never true); not checked\n".to_string()
        )
    );
}

fn pleon_in_dir(name: &str, src: &str, sig: &str, args: &[&str]) -> (Option<i32>, String) {
    let dir = std::env::temp_dir().join(format!("pleon-{name}-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sig")).unwrap();
    std::fs::write(dir.join("t.rb"), src).unwrap();
    std::fs::write(dir.join("sig/t.rbs"), sig).unwrap();
    let out = pleon().current_dir(&dir).args(args).output().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    (out.status.code(), text(&out.stderr))
}

// Not in tests/diagnostics: its unit test checks once, and these tests are
// about what a retry reports.
#[test]
fn failed_retries_report_the_first_errors() {
    let src = "class A\n\
               def initialize\n@m = nil\nend\n\
               def run\n\
               p [1, 2].map { |v| @m ? v.missing : nil }\n\
               end\nend\n\
               A.new.run\n";
    let sig = "class A\n@m: nil\n\
               def initialize: () -> void\ndef run: () -> void\nend\n";
    assert_eq!(
        pleon_in_dir("dead-first", src, sig, &["check", "t.rb"]),
        (
            Some(1),
            "t.rb:6:25: error: undefined method `missing` for Integer\n".to_string()
        )
    );
}

#[test]
fn failed_retries_keep_dead_body_errors() {
    let src = "class A\n\
               def initialize\n@m = nil\nend\n\
               def run\n\
               if @m\nMissing.start\nend\n\
               p [1, 2].map { |v| @m ? v : nil }\n\
               end\nend\n\
               A.new.run\n\
               p 1 + \"x\"\n";
    let sig = "class A\n@m: nil\n\
               def initialize: () -> void\ndef run: () -> void\nend\n";
    assert_eq!(
        pleon_in_dir("dead-keep", src, sig, &["check", "t.rb"]),
        (
            Some(1),
            "t.rb:7:1: error: uninitialized constant `Missing`; assign it in top-level code above\n\
             t.rb:13:7: error: type mismatch: `+` expects Integer, got String\n"
                .to_string()
        )
    );
}

#[test]
fn dropped_bodies_are_noted() {
    let src = "class A\n\
               def initialize\n@m = nil\nend\n\
               def run(s)\n\
               if @m\nlgo(\"typo\")\nend\n\
               if s.is_a?(Integer)\ns.missing\nend\n\
               end\nend\n\
               A.new.run(\"s\")\n";
    let sig = "class A\n@m: nil\n\
               def initialize: () -> void\ndef run: (String s) -> void\nend\n";
    let notes = "t.rb:7:1: note: body never runs (condition is nil); not checked\n\
                 t.rb:10:1: note: body never runs (condition is never true); not checked\n";
    for (args, stderr) in [
        (&["check", "t.rb"][..], notes),
        (&["build", "t.rb"], notes),
        (&["run", "t.rb"], ""),
    ] {
        assert_eq!(
            pleon_in_dir("dead-note", src, sig, args),
            (Some(0), stderr.to_string()),
            "{args:?}"
        );
    }
}

#[test]
fn instance_retries_do_not_drop_bodies_that_check_once_widened() {
    let src = "def g(x, f)\n\
               y = 1\nv = nil\n\
               while f\n\
               if v\nq = [y]\nq << \"s\"\nend\n\
               y = \"s\"\nf = false\n\
               end\nend\n\
               def h(x)\n\
               v = nil\n\
               if v\nz = x\nz = \"s\"\nend\n\
               end\n\
               g(1, true)\nh(1.5)\n";
    let sig = "class Object\n\
               def g: [T] (T, bool) -> void\ndef h: [T] (T) -> void\nend\n";
    assert_eq!(
        pleon_in_dir("dead-widen", src, sig, &["check", "t.rb"]),
        (
            Some(0),
            "t.rb:16:1: note: body never runs (condition is nil); not checked\n".to_string()
        )
    );
}

#[test]
fn is_a_on_an_open_receiver_keeps_the_body() {
    let generic = (
        "class A\n\
         def pick(v)\n\
         if v.is_a?(Integer)\nMissing.start\nend\n\
         end\nend\n\
         A.new.pick(\"s\")\n",
        "class A\ndef pick: [T] (T v) -> void\nend\n",
    );
    let interface = (
        "class C\ndef to_s\n\"c\"\nend\nend\n\
         class A\n\
         def pick(v)\n\
         if v.is_a?(Integer)\nMissing.start\nend\n\
         end\nend\n\
         A.new.pick(C.new)\n",
        "interface _Str\ndef to_s: () -> String\nend\n\
         class C\ndef to_s: () -> String\nend\n\
         class A\ndef pick: (_Str v) -> void\nend\n",
    );
    let mixin = (
        "module M\nend\n\
         class B\nend\n\
         class C < B\ninclude M\nend\n\
         class A\n\
         def pick(v)\n\
         if v.is_a?(B)\nMissing.start\nend\n\
         end\nend\n\
         A.new.pick(C.new)\n",
        "module M\nend\n\
         class B\nend\n\
         class C < B\ninclude M\nend\n\
         class A\ndef pick: (M v) -> void\nend\n",
    );
    for (name, (src, sig), line) in [
        ("interface", interface, 9),
        ("generic", generic, 4),
        ("mixin", mixin, 11),
    ] {
        let error = format!(
            "t.rb:{line}:1: error: uninitialized constant `Missing`; \
             assign it in top-level code above\n"
        );
        assert_eq!(
            pleon_in_dir(name, src, sig, &["check", "t.rb"]),
            (Some(1), error),
            "{name}"
        );
    }
}

#[test]
fn constant_conditions_do_not_branch() {
    let out = std::env::temp_dir().join(format!("pleon-const-{}.mir", std::process::id()));
    let status = pleon()
        .args([
            "build",
            "--emit",
            "mir",
            "tests/classes/const_branches.rb",
            "-o",
        ])
        .arg(&out)
        .status()
        .unwrap();
    assert!(status.success());
    let mir = read(out.clone());
    std::fs::remove_file(out).unwrap();
    for name in ["never", "always", "negated", "no_else", "chain"] {
        let head = format!(".I.{name} {{\n");
        let (_, rest) = mir.split_once(&head).unwrap_or_else(|| panic!("no {name}"));
        let (body, _) = rest.split_once("\n}").unwrap();
        assert!(!body.contains("\nb1"), "{name}:\n{body}");
    }
}

#[test]
fn build_writes_executable() {
    let dir = std::env::temp_dir().join(format!("pleon-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rb = dir.join("sum.rb");
    std::fs::write(&rb, "puts 1 + 2\n").unwrap();
    for release in [false, true] {
        let mut cmd = pleon();
        cmd.current_dir(&dir).arg("build").arg("sum.rb");
        if release {
            cmd.arg("--release");
        }
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "{}", text(&out.stderr));
        let run = Command::new(dir.join("sum")).output().unwrap();
        assert_eq!(text(&run.stdout), "3\n");
    }
    assert!(dir.join(".pleon-cache/debug/obj/sum.rb.o").is_file());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn argv_holds_the_program_arguments() {
    let dir = std::env::temp_dir().join(format!("pleon-argv-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = "puts ARGV.size\n\
               puts Integer(ARGV[0] || 5) * 2\n\
               puts ARGV[2] || \"none\"\n\
               puts (ARGV[1] || 7).to_i + 1\n\
               puts (ARGV[3] || 7).to_i + 1\n\
               ARGV.each { |a| puts a }\n";
    std::fs::write(dir.join("t.rb"), src).unwrap();
    let out = pleon()
        .current_dir(&dir)
        .args(["run", "t.rb", "--", " 0x10 ", "b"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "2\n32\nnone\n1\n8\n 0x10 \nb\n");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn pleon_time_reports_each_stage() {
    let dir = std::env::temp_dir().join(format!("pleon-time-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.rb"), "puts 1\n").unwrap();
    let out = pleon()
        .current_dir(&dir)
        .env("PLEON_TIME", "1")
        .args(["build", "t.rb"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let err = text(&out.stderr);
    let stages = [
        "load",
        "env",
        "collect",
        "check_top",
        "instantiate",
        "finish",
        "resolve",
        "lower",
        "codegen",
        "glue",
        "link",
        "total",
    ];
    for stage in stages {
        assert!(
            err.lines().any(|l| l.ends_with(&format!("  {stage}"))),
            "{stage}: {err}"
        );
    }
    assert!(err.contains("  codegen t.rb"), "{err}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn build_writes_one_object_per_file() {
    let dir = std::env::temp_dir().join(format!("pleon-multi-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    std::fs::create_dir_all(dir.join("sig")).unwrap();
    std::fs::write(dir.join("pleon.toml"), "").unwrap();
    std::fs::write(
        dir.join("sig/lib.rbs"),
        "class Object\n  def add: (Integer a, Integer b) -> Integer\nend\n",
    )
    .unwrap();
    std::fs::write(dir.join("lib/add.rb"), "def add(a, b)\n  a + b\nend\n").unwrap();
    std::fs::write(
        dir.join("main.rb"),
        "require_relative \"lib/add\"\nputs add(1, 2)\n",
    )
    .unwrap();
    let out = pleon()
        .current_dir(&dir)
        .args(["run", "main.rb"])
        .output()
        .unwrap();
    assert_eq!(text(&out.stdout), "3\n", "{}", text(&out.stderr));
    for obj in ["main.rb.o", "lib/add.rb.o", "main.rb.glue.o"] {
        assert!(
            dir.join(".pleon-cache/debug/obj").join(obj).is_file(),
            "{obj}"
        );
    }
    let symbol = |obj: &str| {
        use object::{Object, ObjectSymbol};
        let bytes = std::fs::read(dir.join(".pleon-cache/debug/obj").join(obj)).unwrap();
        let file = object::File::parse(&*bytes).unwrap();
        file.symbols()
            .find(|s| s.name().is_ok_and(|n| n.ends_with("I.add")))
            .map(|s| (s.is_global(), s.is_undefined()))
    };
    assert_eq!(symbol("lib/add.rb.o"), Some((true, false)));
    assert_eq!(symbol("main.rb.o"), Some((true, true)));
    let out = pleon()
        .current_dir(&dir)
        .args(["build", "main.rb", "--emit", "mir"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(read(dir.join("main.mir")).contains("extern fn"));
    let out = pleon()
        .current_dir(&dir)
        .args(["build", "main.rb", "--emit", "llvm-ir"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let ir = read(dir.join("main.ll"));
    assert!(ir.contains("define"), "{ir}");
    assert!(!ir.contains("declare i64 @add"), "{ir}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn build_refuses_to_overwrite_a_required_source() {
    let dir = std::env::temp_dir().join(format!("pleon-clobber-req-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.rb"), "puts 1\n").unwrap();
    std::fs::write(dir.join("main.rb"), "require_relative \"lib\"\n").unwrap();
    let out = pleon()
        .current_dir(&dir)
        .args(["build", "main.rb", "-o", "lib.rb"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("would overwrite the source"));
    assert_eq!(read(dir.join("lib.rb")), "puts 1\n");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn require_outside_the_project_root_is_a_user_error() {
    let dir = std::env::temp_dir().join(format!("pleon-outside-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("proj")).unwrap();
    std::fs::create_dir_all(dir.join("shared")).unwrap();
    std::fs::write(dir.join("proj/pleon.toml"), "").unwrap();
    std::fs::write(dir.join("shared/util.rb"), "puts 1\n").unwrap();
    std::fs::write(
        dir.join("proj/a.rb"),
        "require_relative \"../shared/util\"\n",
    )
    .unwrap();
    let out = pleon()
        .current_dir(dir.join("proj"))
        .args(["run", "a.rb"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stderr = text(&out.stderr);
    assert!(
        stderr.contains("a.rb:1:1: error: ") && stderr.contains("is outside the project root"),
        "{stderr}"
    );
    assert!(!dir.join("shared/util.rb.o").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

// Not resolved like `require_relative`: `require` searches the manifest's
// require paths in order, and a file found through two names loads once.
#[test]
fn require_searches_the_manifest_require_paths() {
    let dir = std::env::temp_dir().join(format!("pleon-reqpath-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("exe")).unwrap();
    std::fs::create_dir_all(dir.join("lib/app")).unwrap();
    std::fs::create_dir_all(dir.join("vendor")).unwrap();
    std::fs::create_dir_all(dir.join("sig")).unwrap();
    std::fs::write(
        dir.join("pleon.toml"),
        "[package]\nentry = \"exe/main.rb\"\nrequire-paths = [\"lib\", \"vendor\"]\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("exe/main.rb"),
        "require 'app'\nrequire 'app/util'\nrequire 'extra'\nputs App.twice(21)\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("lib/app.rb"),
        "require_relative 'app/util'\nputs 'app'\n\nmodule App\n  def self.twice(n) = Util.double(n)\nend\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("lib/app/util.rb"),
        "puts 'util'\n\nmodule App\n  module Util\n    def self.double(n) = n * 2\n  end\nend\n",
    )
    .unwrap();
    std::fs::write(dir.join("vendor/extra.rb"), "puts 'extra'\n").unwrap();
    std::fs::write(
        dir.join("sig/app.rbs"),
        "module App\n  def self.twice: (Integer) -> Integer\n  module Util\n    def self.double: (Integer) -> Integer\n  end\nend\n",
    )
    .unwrap();
    let out = pleon().current_dir(&dir).arg("run").output().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "util\napp\nextra\n42\n");
    std::fs::write(dir.join("exe/main.rb"), "require 'missing'\n").unwrap();
    let out = pleon().current_dir(&dir).arg("run").output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        text(&out.stderr),
        "exe/main.rb:1:1: error: cannot load `missing`: not in the require paths (lib, vendor), and the standard library is not supported yet\n"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

fn require_project(name: &str, toml: &str, main: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("pleon-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("exe")).unwrap();
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    std::fs::create_dir_all(dir.join("sig")).unwrap();
    std::fs::write(dir.join("pleon.toml"), toml).unwrap();
    std::fs::write(dir.join("exe/main.rb"), main).unwrap();
    dir
}

const REQUIRE_LIB: &str = "[package]\nentry = \"exe/main.rb\"\nrequire-paths = [\"lib\"]\n";

// Not searched through the require paths: Ruby never does for `./`, `../`
// or `~`, so a project must not compile what Ruby rejects.
#[test]
fn require_of_an_explicit_relative_path_is_rejected() {
    let dir = require_project("req-dot", REQUIRE_LIB, "require \"../lib/x\"\n");
    std::fs::write(dir.join("lib/x.rb"), "puts 'x'\n").unwrap();
    let out = pleon().current_dir(&dir).arg("check").output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        text(&out.stderr),
        "exe/main.rb:1:1: error: `require \"../lib/x\"` is relative to the working directory in Ruby; use `require_relative`\n"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

// Not loaded from the project: CRuby has these loaded at boot.
#[test]
fn require_of_a_preloaded_feature_is_a_no_op() {
    let dir = require_project(
        "req-preloaded",
        REQUIRE_LIB,
        "require 'set'\nrequire 'thread.rb'\nrequire 'ruby2_keywords'\nputs 1\n",
    );
    for f in ["set", "thread", "ruby2_keywords"] {
        std::fs::write(dir.join(format!("lib/{f}.rb")), "puts 'mine'\n").unwrap();
    }
    let out = pleon().current_dir(&dir).arg("run").output().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "1\n");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn require_skips_a_directory_named_like_the_file() {
    let dir = require_project(
        "req-dir",
        "[package]\nentry = \"exe/main.rb\"\nrequire-paths = [\"lib\", \"vendor\"]\n",
        "require 'x'\n",
    );
    std::fs::create_dir_all(dir.join("lib/x.rb")).unwrap();
    std::fs::create_dir_all(dir.join("vendor")).unwrap();
    std::fs::write(dir.join("vendor/x.rb"), "puts 'vendor'\n").unwrap();
    let out = pleon().current_dir(&dir).arg("run").output().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "vendor\n");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn require_miss_names_a_root_path_as_dot() {
    let dir = require_project(
        "req-dot-path",
        "[package]\nentry = \"exe/main.rb\"\nrequire-paths = [\".\"]\n",
        "require 'nope'\n",
    );
    let out = pleon().current_dir(&dir).arg("check").output().unwrap();
    assert!(
        text(&out.stderr).contains("not in the require paths (.),"),
        "{}",
        text(&out.stderr)
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn diagnostics_in_a_required_file_name_it_from_the_cwd() {
    let dir = require_project(
        "req-subdir",
        REQUIRE_LIB,
        "require 'x'\nrequire_relative '../lib/y'\n",
    );
    std::fs::write(dir.join("lib/x.rb"), "puts undeclared\n").unwrap();
    std::fs::write(dir.join("lib/y.rb"), "puts undeclared2\n").unwrap();
    let out = pleon()
        .current_dir(dir.join("exe"))
        .arg("check")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stderr = text(&out.stderr);
    assert!(stderr.contains("../lib/x.rb:1:"), "{stderr}");
    assert!(stderr.contains("../lib/y.rb:1:"), "{stderr}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn manifest_names_entry_sig_and_executable() {
    let dir = std::env::temp_dir().join(format!("pleon-manifest-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::create_dir_all(dir.join("types")).unwrap();
    std::fs::write(
        dir.join("pleon.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nentry = \"bin/main.rb\"\nsig = \"types\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("types/app.rbs"),
        "class Object\n  def seven: () -> Integer\nend\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("bin/main.rb"),
        "def seven\n  7\nend\n\nputs seven\n",
    )
    .unwrap();
    for cwd in [dir.clone(), dir.join("bin")] {
        let out = pleon().current_dir(&cwd).arg("run").output().unwrap();
        assert_eq!(text(&out.stdout), "7\n", "{}", text(&out.stderr));
    }
    let out = pleon().current_dir(&dir).arg("build").output().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let run = Command::new(dir.join("app")).output().unwrap();
    assert_eq!(text(&run.stdout), "7\n");
    std::fs::write(
        dir.join("pleon.toml"),
        "[package]\nentyr = \"bin/main.rb\"\n",
    )
    .unwrap();
    let out = pleon().current_dir(&dir).arg("check").output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr).contains("pleon.toml"),
        "{}",
        text(&out.stderr)
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn diagnostics_from_a_subdirectory_name_files_relatively() {
    let dir = std::env::temp_dir().join(format!("pleon-subdir-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::create_dir_all(dir.join("sig")).unwrap();
    std::fs::write(
        dir.join("pleon.toml"),
        "[package]\nentry = \"bin/main.rb\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("bin/main.rb"), "puts undeclared\n").unwrap();
    let out = pleon()
        .current_dir(dir.join("bin"))
        .arg("check")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stderr = text(&out.stderr);
    assert!(stderr.starts_with("../bin/main.rb:1:"), "{stderr}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn manifest_syntax_error_names_the_line() {
    let dir = std::env::temp_dir().join(format!("pleon-bad-toml-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("pleon.toml"), "[package]\nname = \n").unwrap();
    let out = pleon().current_dir(&dir).arg("check").output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr).contains("pleon.toml:2:"),
        "{}",
        text(&out.stderr)
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn missing_entry_without_manifest_is_a_user_error() {
    let dir = std::env::temp_dir().join(format!("pleon-no-manifest-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = pleon().current_dir(&dir).arg("check").output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr).contains("no ENTRY given"),
        "{}",
        text(&out.stderr)
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn missing_file_is_a_user_error() {
    let out = pleon().args(["check", "no/such/file.rb"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("no/such/file.rb"));
}

#[test]
fn build_refuses_to_overwrite_the_source() {
    let dir = std::env::temp_dir().join(format!("pleon-clobber-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("foo");
    std::fs::write(&src, "puts 1\n").unwrap();
    let out = pleon()
        .current_dir(&dir)
        .args(["build", "foo"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(read(src), "puts 1\n");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn cache_location_does_not_depend_on_cwd() {
    let dir = std::env::temp_dir().join(format!("pleon-root-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(dir.join("pleon.toml"), "").unwrap();
    std::fs::write(dir.join("sub/x.rb"), "puts 2\n").unwrap();
    for (cwd, entry) in [(&dir, "sub/x.rb"), (&dir.join("sub"), "x.rb")] {
        let out = pleon()
            .current_dir(cwd)
            .args(["run", entry])
            .output()
            .unwrap();
        assert_eq!(text(&out.stdout), "2\n", "{}", text(&out.stderr));
    }
    assert!(dir.join(".pleon-cache/debug/obj/sub/x.rb.o").is_file());
    assert!(!dir.join("sub/.pleon-cache").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn build_emits_mir_and_llvm_ir() {
    let dir = std::env::temp_dir().join(format!("pleon-emit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("sum.rb"), "puts 1 + 2\n").unwrap();
    for (kind, file, needle) in [
        ("mir", "sum.mir", "iadd.nsw"),
        ("llvm-ir", "sum.ll", "define"),
    ] {
        let out = pleon()
            .current_dir(&dir)
            .args(["build", "sum.rb", "--emit", kind])
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert!(read(dir.join(file)).contains(needle), "{kind}");
    }
    assert!(!dir.join("sum").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn value_conversions_avoid_needless_calls() {
    let dir = std::env::temp_dir().join(format!("pleon-conv-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sig")).unwrap();
    std::fs::write(
        dir.join("t.rb"),
        "def cv_bool(b)\n  s = b.to_s\n  s << \"!\"\n  puts s\n  puts \"<#{b}>\"\nend\n\
         def cv_union(v)\n  puts \"#{v}\"\n  puts \"<#{v}>\"\nend\n\
         def cv_int(v)\n  p v.to_i\nend\n\
         def cv_str(v)\n  puts v.to_s\nend\n\
         cv_bool(true)\ncv_union(1)\ncv_union(\"s\")\ncv_int(1)\ncv_int(\"2\")\n\
         cv_str(1)\ncv_str(\"s\")\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("sig/t.rbs"),
        "class Object\n  def cv_bool: (bool) -> void\n  \
         def cv_union: ((Integer | String)?) -> void\n  \
         def cv_int: ((Integer | String)?) -> void\n  \
         def cv_str: ((Integer | String)?) -> void\nend\n",
    )
    .unwrap();
    for kind in ["mir", "llvm-ir"] {
        let out = pleon()
            .current_dir(&dir)
            .args(["build", "t.rb", "--emit", kind])
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", text(&out.stderr));
    }
    let mir = read(dir.join("t.mir"));
    let ir = read(dir.join("t.ll"));
    std::fs::remove_dir_all(&dir).unwrap();

    let bools = mir_fn(&mir, "_PLEONObject.I.cv_bool");
    assert!(!bools.contains("to_s_tagged"), "{bools}");
    assert!(!bools.contains("strbuf_push_tagged"), "{bools}");
    assert_eq!(bools.matches("str_lit").count(), 1, "{bools}");

    let union = mir_fn(&mir, "_PLEONObject.I.cv_union");
    assert!(!union.contains("to_s_tagged"), "{union}");
    assert!(!union.contains("str_dup"), "{union}");
    assert_eq!(union.matches("strbuf_push_tagged").count(), 2, "{union}");

    let int = mir_fn(&mir, "_PLEONObject.I.cv_int");
    let test = int.find("is.int").expect("a fixnum test");
    let call = int.find("to_i_tagged").expect("the slow path");
    assert!(test < call, "{int}");

    let decl = ir
        .lines()
        .find(|l| l.starts_with("declare") && l.contains("@pleon_rt_to_s_tagged("))
        .expect("a to_s_tagged declaration");
    assert!(
        decl.contains("nonnull") && !decl.contains("noalias"),
        "{decl}"
    );
}

fn emit_union_arithmetic(test: &str, kind: &str) -> String {
    let dir = std::env::temp_dir().join(format!("pleon-{test}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("t.rb"),
        "y = ARGV.size == 5 ? 0.5 : 3\np(((y * 2) + (y * 3)) * 2)\n",
    )
    .unwrap();
    let out = pleon()
        .current_dir(&dir)
        .args(["build", "t.rb", "--emit", kind])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let ext = if kind == "mir" { "mir" } else { "ll" };
    let emitted = read(dir.join(format!("t.{ext}")));
    std::fs::remove_dir_all(&dir).unwrap();
    emitted
}

fn operands<'a>(mir: &'a str, op: &str) -> BTreeSet<&'a str> {
    mir.lines()
        .filter_map(|l| Some(l.split_once(op)?.1))
        .collect()
}

#[test]
fn union_arithmetic_results_are_not_tested_for_integer_again() {
    let mir = emit_union_arithmetic("union-int", "mir");
    let tested = operands(&mir, "= is.int ");
    assert_eq!(tested.len(), 1, "only `y` is tested: {tested:?}\n{mir}");
}

#[test]
fn union_arithmetic_float_results_are_not_unboxed_again() {
    let mir = emit_union_arithmetic("union-float", "mir");
    let unboxed = operands(&mir, "= unbox.float ");
    assert_eq!(unboxed, operands(&mir, "= is.int "), "{mir}");
}

#[test]
fn integer_test_reads_a_header_only_past_the_fixnum_check() {
    let ir = emit_union_arithmetic("union-header", "llvm-ir");
    let (head, slow) = ir.split_once("\nboxed_int:").expect("a slow block");
    assert!(head.contains("label %boxed_int"), "{head}");
    assert!(!head.contains("%object"), "{head}");
    assert!(slow.contains("label %object"), "{slow}");
}

fn fixnum_loads_mir() -> &'static str {
    static MIR: OnceLock<String> = OnceLock::new();
    MIR.get_or_init(build_fixnum_loads_mir)
}

fn build_fixnum_loads_mir() -> String {
    promote_mir("fixnum_loads", "loads")
}

fn speculate_defs_mir() -> &'static str {
    static MIR: OnceLock<String> = OnceLock::new();
    MIR.get_or_init(|| promote_mir("speculate_defs", "defs"))
}

fn promote_mir(test: &str, entry: &str) -> String {
    promote_emit(test, entry, "mir")
}

fn promote_emit(test: &str, entry: &str, kind: &str) -> String {
    let dir = std::env::temp_dir().join(format!("pleon-{test}-{kind}-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sig")).unwrap();
    std::fs::copy(
        format!("tests/programs/{test}.rb"),
        dir.join(format!("{entry}.rb")),
    )
    .unwrap();
    for rbs in files("tests/programs/sig", "rbs") {
        std::fs::copy(&rbs, dir.join("sig").join(rbs.file_name().unwrap())).unwrap();
    }
    let out = pleon()
        .current_dir(&dir)
        .args(["build", &format!("{entry}.rb"), "--release", "--emit", kind])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let ext = if kind == "mir" { "mir" } else { "ll" };
    let emitted = read(dir.join(format!("{entry}.{ext}")));
    std::fs::remove_dir_all(&dir).unwrap();
    emitted
}

// Not the wrapper that tests the hole flag: its body is `<name>$fast`.
#[test]
fn fetch_target_raises_on_the_miss_path() {
    let dir = std::env::temp_dir().join(format!("pleon-fetch-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sig")).unwrap();
    for (from, to) in [
        ("element_fetch_missing.rb", "main.rb"),
        ("sig/element_fetch_missing.rbs", "sig/main.rbs"),
    ] {
        std::fs::copy(root().join("tests/classes").join(from), dir.join(to)).unwrap();
    }
    let out = pleon()
        .current_dir(&dir)
        .args(["build", "main.rb", "--emit", "mir"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let mir = read(dir.join("main.mir"));
    let body = mir_fn(&mir, "_PLEONPair.I.split");
    assert!(!body.contains("isnil"), "{body}");
    std::fs::remove_dir_all(&dir).unwrap();
}

// Not the cont$ copies: they run only after a slow path.
fn overflow_hot_ir() -> &'static str {
    static HOT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HOT.get_or_init(|| {
        let ir = promote_emit("overflow_remat", "t", "llvm-ir");
        let at = ir.find("define internal fastcc i64 @\"_PLEONcont$");
        ir[..at.unwrap_or(ir.len())].to_string()
    })
}

#[test]
fn release_overflow_exits_rebuild_the_dying_operand() {
    let hot = overflow_hot_ir();
    let lines = || hot.lines().map(str::trim);
    assert!(
        lines().any(|l| l.contains("= sub i64 %") && l.contains(", %")),
        "no sum operand rebuilt:\n{hot}"
    );
    assert!(
        lines().any(|l| l.contains("= add i64 %") && l.contains(", %")),
        "no difference operand rebuilt:\n{hot}"
    );
}

// Not an affine accumulator: LSR rebuilds that induction variable anyway.
#[test]
fn release_overflow_rebuilds_a_non_affine_operand() {
    let hot = overflow_hot_ir();
    assert!(
        hot.contains("sadd.with.overflow.i64(i64 %") && hot.contains(", i64 2000006)"),
        "no tagged sum with the constant:\n{hot}"
    );
    assert!(
        hot.lines()
            .any(|l| l.contains("= add i64 %") && l.ends_with(", -2000006")),
        "xor result not rebuilt from the sum:\n{hot}"
    );
}

#[test]
fn release_overflow_keeps_the_invariant_operand() {
    let hot = overflow_hot_ir();
    let rebuilt: Vec<&str> = (hot.lines().map(str::trim))
        .filter_map(|l| l.split_once(" = sub i64 ").map(|(d, _)| d))
        .collect();
    let calls: Vec<&str> = (hot.lines())
        .filter(|l| l.contains("@\"_PLEONcont$Object.I.or_add_rev\"("))
        .collect();
    assert!(!calls.is_empty(), "no slow call of or_add_rev:\n{hot}");
    for call in calls {
        let args = call.split_once('(').unwrap().1;
        for d in &rebuilt {
            let arg = format!(" {d},");
            let last = format!(" {d})");
            assert!(
                !args.contains(&arg) && !args.contains(&last),
                "invariant operand rebuilt in `{call}`"
            );
        }
    }
}

fn mir_fn<'a>(mir: &'a str, name: &str) -> &'a str {
    let fast = format!("fn {name}$fast ");
    let at = match mir.contains(&fast) {
        true => fast,
        false => format!("fn {name} "),
    };
    let body = mir.split(&at).nth(1).unwrap();
    body.split("\nfn ").next().unwrap()
}

fn fixnum_arrays_mir() -> &'static str {
    static MIR: OnceLock<String> = OnceLock::new();
    MIR.get_or_init(|| promote_mir("fixnum_arrays", "arrays"))
}

#[test]
fn array_header_cache_rewrites_loop_accesses() {
    let mir = promote_mir("array_header_cache", "main");
    for name in ["hc_alias", "hc_nested", "hc_negative", "hc_nil"] {
        let body = mir_fn(&mir, &format!("_PLEONObject.I.{name}"));
        assert!(body.contains(" cached("), "{name}: {body}");
    }
    let body = mir_fn(&mir, "_PLEONObject.I.hc_nil");
    assert!(body.contains(" nil_safe"), "{body}");
}

#[test]
fn self_ivar_reads_leave_loops_that_cannot_write_them() {
    let rb = read(root().join("tests/classes/ivar_hoist.rb"));
    let rbs = read(root().join("tests/classes/sig/ivar_hoist.rbs"));
    let mir = emit_release("ivar-hoist", &rb, &rbs, "mir");
    let body = |name: &str| mir_fn(&mir, &format!("_PLEONIvarHoist.I.{name}"));
    let preheader = |name: &str| {
        let b = body(name);
        b.split("\nb1(").next().unwrap().contains("ivar.get v0,")
    };
    for name in ["scan", "nested"] {
        assert!(body(name).contains(" cached("), "{name}: {}", body(name));
    }
    // Not hoisted: the loop assigns the ivar, or calls a method that may.
    for name in ["grow", "through_call"] {
        assert!(!preheader(name), "{name}: {}", body(name));
    }
}

// Not an ivar load: the frozen check would make the loop watch the slow flag.
#[test]
fn hash_store_in_a_loop_leaves_the_slow_flag_unwatched() {
    let mir = promote_mir("hash_store_loop", "main");
    let body = mir_fn(&mir, "_PLEONObject.I.hsl_fill");
    assert!(body.contains("= frozen "), "{body}");
    assert!(!body.contains("slow.ran"), "{body}");
}

// Not left to LLVM: it cannot move the flags load past an insert's call.
#[test]
fn hash_frozen_check_is_hoisted_only_out_of_loops_that_cannot_freeze() {
    let mir = promote_mir("hash_frozen_loop", "main");
    let checks = |name: &str| {
        let body = mir_fn(&mir, &format!("_PLEONObject.I.{name}"));
        let lines: Vec<_> = body.lines().collect();
        let found: Vec<_> = (lines.windows(2))
            .filter(|w| w[0].contains(" = frozen "))
            .map(|w| (w[0].ends_with(" nil_safe"), w[1].starts_with("  jump ")))
            .collect();
        assert!(!found.is_empty(), "{name}: {body}");
        found
    };
    // Not `nil_safe` for a Hash its function allocated, as in `hfl_nested`.
    for name in [
        "hfl_fill",
        "hfl_print",
        "hfl_late",
        "hfl_maybe",
        "hfl_delete",
        "hfl_big",
    ] {
        assert_eq!(checks(name), [(true, true)], "{name}");
    }
    assert_eq!(checks("hfl_nested"), [(false, true)]);
    for name in [
        "hfl_direct",
        "hfl_alias",
        "hfl_callee",
        "hfl_each",
        "hfl_yield",
        "hfl_lambda",
        "hfl_fiber",
        "hfl_rescued",
    ] {
        assert!(checks(name).iter().all(|c| !c.1), "{name}");
    }
}

#[test]
fn freeze_is_inline_and_the_flags_have_a_tag_of_their_own() {
    let ll = promote_emit("hash_frozen_loop", "main", "llvm-ir");
    assert!(!ll.contains("@pleon_rt_str_freeze("), "{ll}");
    assert!(ll.contains("!\"header.flags\""), "{ll}");
}

#[test]
fn array_update_reads_back_the_element_it_wrote_without_loading_it() {
    let mir = promote_mir("array_update", "main");
    for name in ["au_bump", "au_min"] {
        let body = mir_fn(&mir, &format!("_PLEONObject.I.{name}"));
        let gets = body.lines().filter(|l| l.contains("= array.get "));
        assert_eq!(gets.count(), 1, "{name}: {body}");
    }
}

#[test]
fn promote_bounds_a_floor_remainder_by_its_divisor() {
    let mir = promote_mir("index_in_size_loop", "main");
    let body = mir_fn(&mir, "_PLEONObject.I.iis_sum");
    let rem = body.lines().find(|l| l.contains("imod.floor")).unwrap();
    assert!(rem.ends_with(" below"), "{body}");
}

fn fixnum_gets(mir: &str, name: &str) -> usize {
    (mir_fn(mir, name).lines())
        .filter(|l| l.contains("= array.get ") && l.contains(" fixnum"))
        .count()
}

fn accumulator_bounds_mir() -> &'static str {
    static MIR: OnceLock<String> = OnceLock::new();
    MIR.get_or_init(|| promote_mir("accumulator_bounds", "acc"))
}

fn overflow_checks(mir: &str, name: &str) -> usize {
    (mir_fn(mir, &format!("_PLEONObject.I.{name}")).lines())
        .filter(|l| l.contains(".ovf "))
        .count()
}

#[test]
fn pure_recursion_gets_a_kernel_only_without_side_effects() {
    let mir = promote_mir("pure_recursion", "main");
    for name in [
        "pr_pow2", "pr_fib", "pr_grow", "pr_neg", "pr_tak", "pr_fact", "pr_ack", "pr_odd",
        "pr_paths",
    ] {
        assert!(
            mir.contains(&format!("fn _PLEONpure$Object.I.{name} ")),
            "{name}"
        );
    }
    for name in ["pr_loud", "pr_q"] {
        assert!(
            !mir.contains(&format!("fn _PLEONpure$Object.I.{name} ")),
            "{name}"
        );
    }
    // Not `slow$` or `fix$`: a call made after the handoff must not rerun the kernel.
    assert!(mir.contains("fn _PLEONstay$Object.I.pr_fib_big "), "{mir}");
    let thresholds = |name: &str| {
        let body = mir_fn(&mir, &format!("_PLEONpure$Object.I.{name}"));
        body.matches("= icmp.sge ").count()
    };
    assert_eq!(thresholds("pr_fib"), 1, "{mir}");
    assert!(mir.contains("fn _PLEONbig$Object.I.pr_fib "), "{mir}");
    // Not one `and` of two I8 tests: the validator wants I64 operands.
    assert_eq!(thresholds("pr_paths"), 2, "{mir}");
    // Not a threshold when a test stays in every copy: a param that does not
    // shrink, another call's result or `n & 1` is not folded by it.
    // Not one for a single self call either (pow2, fact): nothing to merge.
    for name in [
        "pr_tak", "pr_grow", "pr_ack", "pr_odd", "pr_pow2", "pr_fact",
    ] {
        assert_eq!(thresholds(name), 0, "{name}: {mir}");
        assert!(
            !mir.contains(&format!("fn _PLEONsmall$Object.I.{name} ")),
            "{name}"
        );
    }
    assert!(mir.contains("fn _PLEONsmall$Object.I.pr_fib "), "{mir}");
}

#[test]
fn promote_drops_the_overflow_check_of_an_accumulator_bounded_by_trip_counts() {
    let mir = accumulator_bounds_mir();
    for name in ["ab_nested", "ab_sum_of_counter", "ab_down"] {
        assert_eq!(overflow_checks(mir, name), 0, "{name}");
    }
    assert!(!mir.contains("fn _PLEONcont$Object.I.ab_nested "), "{mir}");
}

fn op_lines<'a>(mir: &'a str, name: &str, op: &str) -> Vec<&'a str> {
    (mir_fn(mir, &format!("_PLEONObject.I.{name}")).lines())
        .filter(|l| l.contains(op))
        .collect()
}

#[test]
fn promote_bounds_an_accumulator_next_to_an_unrelated_live_slow_path() {
    let mir = accumulator_bounds_mir();
    let name = "ab_unrelated_slow";
    assert!(op_lines(mir, name, "iadd.ovf").is_empty(), "{mir}");
    assert_eq!(op_lines(mir, name, "imul.ovf").len(), 1, "{mir}");
}

#[test]
fn promote_keeps_the_overflow_check_of_an_accumulator_with_an_unknown_or_large_bound() {
    let mir = accumulator_bounds_mir();
    for name in ["ab_counted_by", "ab_near_limit"] {
        assert_eq!(overflow_checks(mir, name), 1, "{name}");
    }
}

fn fixnum_ivars_mir() -> &'static str {
    static MIR: OnceLock<String> = OnceLock::new();
    MIR.get_or_init(|| promote_mir("fixnum_ivars", "ivars"))
}

fn ivar_lines<'a>(mir: &'a str, name: &str, needle: &str) -> Vec<&'a str> {
    (mir_fn(mir, &format!("_PLEON{name}")).lines())
        .filter(|l| l.contains(needle))
        .collect()
}

#[test]
fn promote_treats_ivars_only_fixnum_literals_reach_as_fixnums() {
    let mir = fixnum_ivars_mir();
    for name in ["FiVec.I.length_sq", "FiVec.I.dot"] {
        let gets = ivar_lines(mir, name, "ivar.get ");
        assert!(
            !gets.is_empty() && gets.iter().all(|l| l.contains(" fixnum")),
            "{name}"
        );
        assert!(ivar_lines(mir, name, ".ovf ").is_empty(), "{name}");
    }
    let step = ivar_lines(mir, "FiCounter.I.increment", "ivar.get ");
    assert_eq!(
        step.iter().filter(|l| l.contains(" fixnum")).count(),
        1,
        "{step:?}"
    );
}

#[test]
fn promote_keeps_ivars_tagged_when_a_write_may_store_more_than_a_fixnum_literal() {
    let mir = fixnum_ivars_mir();
    for name in ["FiOpen.I.square", "FiAccessor.I.twice"] {
        let gets = ivar_lines(mir, name, "ivar.get ");
        assert!(
            gets.iter().all(|l| !l.contains(" fixnum")),
            "{name}: {gets:?}"
        );
    }
    assert_eq!(ivar_lines(mir, "FiBig.I.square", ".ovf ").len(), 1);
}

#[test]
fn promote_treats_loads_from_a_local_fixnum_array_as_fixnums() {
    let mir = fixnum_arrays_mir();
    let body = mir_fn(mir, "_PLEONObject.I.fa_const");
    assert_eq!(fixnum_gets(mir, "_PLEONObject.I.fa_const"), 1, "{body}");
    let load = body.split("array.get").nth(1).unwrap();
    let tested = load.split("\nb").next().unwrap();
    assert!(
        tested.contains("\n  jump ") && !tested.contains("\n  br "),
        "{tested}"
    );
}

#[test]
fn promote_treats_loads_in_nested_times_loops_as_fixnums_despite_the_hand_off() {
    let mir = fixnum_arrays_mir();
    let name = "_PLEONunit$arrays$2e$rb";
    assert!(fixnum_gets(mir, name) > 0, "{}", mir_fn(mir, name));
}

#[test]
fn promote_drops_the_tag_test_of_a_loaded_fixnum_in_an_inner_times_loop() {
    let mir = promote_mir("fixnum_times", "times");
    let body = mir_fn(&mir, "_PLEONObject.I.ft_sum");
    let slow: Vec<&str> = (body.split("\nb").skip(1))
        .filter(|b| b.contains("= call f"))
        .filter_map(|b| b.split([':', '(']).next())
        .collect();
    assert!(!slow.is_empty(), "{body}");
    // Not the hand-off to `f$holes`: a store past the end raises that flag.
    let holes: Vec<String> = (body.lines())
        .filter_map(|l| l.trim_start().strip_suffix(" = holes.seen"))
        .map(|v| format!("br {v},"))
        .collect();
    let branches_to_slow = body.lines().any(|l| {
        l.trim_start().starts_with("br ")
            && !holes.iter().any(|h| l.trim_start().starts_with(h.as_str()))
            && slow
                .iter()
                .any(|s| l.ends_with(&format!(", b{s}")) || l.contains(&format!(", b{s},")))
    });
    assert!(!branches_to_slow, "{body}");
}

#[test]
fn promote_keeps_loads_from_arrays_that_may_hold_more_than_fixnums_tagged() {
    let mir = fixnum_arrays_mir();
    for name in [
        "mixed", "passed", "aliased", "closure", "padded", "nilable", "returned",
    ] {
        let name = format!("_PLEONObject.I.fa_{name}");
        let body = mir_fn(mir, &name);
        assert_eq!(fixnum_gets(mir, &name), 0, "{body}");
    }
}

#[test]
fn promote_folds_the_fixnum_test_of_a_loaded_ivar() {
    let mir = fixnum_loads_mir();
    for class in ["Fl", "Fr"] {
        let body = mir
            .split(&format!("fn _PLEON{class}.I.total"))
            .nth(1)
            .unwrap();
        let load = body.split(" = ivar.get").next().unwrap();
        let dst = load.rsplit(' ').next().unwrap();
        let read = body.split(&format!("retag {dst}\n")).nth(1).unwrap();
        let tested = read.split("iadd.ovf").next().unwrap();
        let masks = tested
            .lines()
            .filter_map(|l| l.split_once("= iand ")?.1.split_once(", "))
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(masks, 1, "{class}: {tested}");
        assert!(!tested.contains("call "), "{class}: {tested}");
    }
}

#[test]
fn promote_hands_the_later_slow_blocks_over_through_one_continuation_call() {
    let mir = fixnum_loads_mir();
    let cont = mir
        .lines()
        .filter(|l| l.starts_with("fn "))
        .position(|l| l.starts_with("fn _PLEONcont$Fx.I.attr "))
        .unwrap();
    let body = mir_fn(mir, "_PLEONFx.I.attr");
    let calls = body.matches(&format!("call f{cont}(")).count();
    assert_eq!(calls, 2, "{body}");
}

fn slow_copies_mir() -> &'static str {
    static MIR: OnceLock<String> = OnceLock::new();
    MIR.get_or_init(|| promote_mir("slow_copies", "copies"))
}

#[test]
fn promote_calls_no_fast_function_from_a_continuation_or_a_slow_copy() {
    let mir = slow_copies_mir();
    let names: Vec<&str> = (mir.lines())
        .filter_map(|l| l.strip_prefix("fn "))
        .map(|l| l.split(' ').next().unwrap())
        .collect();
    let slow = |n: &str| n.starts_with("_PLEONcont$") || n.starts_with("_PLEONslow$");
    let copied = |n: &str| names.contains(&format!("_PLEONslow${n}").as_str());
    for name in ["Object.I.sc_work", "Object.I.sc_fib", "Object.I.sc_leaf"] {
        assert!(copied(name), "{name}: {names:?}");
    }
    assert!(!copied("fix$Object.I.sc_fib"), "{names:?}");
    for name in names.iter().filter(|n| slow(n)) {
        let body = mir_fn(mir, name);
        for target in body.split("call f").skip(1) {
            let id: usize = target.split('(').next().unwrap().parse().unwrap();
            let callee = names[id];
            // Not a fast function: a recursive def's fixnum copy hands its slow
            // paths to a continuation.
            assert!(
                slow(callee)
                    || ["_PLEONfix$", "_PLEONstay$"]
                        .iter()
                        .any(|p| callee.starts_with(p)),
                "{name} calls {callee}: {body}"
            );
        }
    }
}

fn function_names(mir: &str) -> Vec<&str> {
    (mir.lines())
        .filter_map(|l| l.strip_prefix("fn "))
        .map(|l| l.split(' ').next().unwrap())
        .collect()
}

#[test]
fn promote_copies_only_callees_with_one_fast_caller_that_are_neither_recursive_nor_exported() {
    let mir = promote_mir("slow_copies_kept", "kept");
    let names = function_names(&mir);
    let copied = |n: &str| names.contains(&format!("_PLEONslow${n}").as_str());
    for name in [
        "Object.I.sck_a",
        "Object.I.sck_b",
        "Object.I.sck_use_halve",
        "Object.I.sck_direct",
    ] {
        assert!(copied(name), "{name}: {names:?}");
    }
    for name in [
        "Object.I.sck_shared",
        "Object.I.sck_halve",
        "WhenSquare.I.area",
    ] {
        assert!(!copied(name), "{name}: {names:?}");
    }
}

#[test]
fn promote_keeps_a_callee_inlined_that_a_continuation_also_calls() {
    let ll = promote_emit("slow_copies_inlined", "inlined", "llvm-ir");
    let defined: Vec<&str> = ll.lines().filter(|l| l.starts_with("define ")).collect();
    for name in ["sci_neighbors", "sci_cell"] {
        let fast = [
            format!("@_PLEONObject.I.{name}("),
            format!("@\"_PLEONObject.I.{name}$fast\"("),
        ];
        let slow = [
            format!("@\"_PLEONslow$Object.I.{name}\"("),
            format!("@\"_PLEONslow$Object.I.{name}$fast\"("),
        ];
        let has = |s: &[String]| {
            defined
                .iter()
                .any(|l| s.iter().any(|s| l.contains(s.as_str())))
        };
        assert!(!has(&fast), "{name}");
        assert!(has(&slow), "{name}");
    }
}

#[test]
fn promote_roots_nothing_in_a_slow_copy_of_a_quiet_callee() {
    let ll = promote_emit("slow_copies_quiet", "quiet", "llvm-ir");
    let header = "define internal fastcc double @\"_PLEONslow$Object.I.q_f\"(";
    let body = ll.split_once(header).expect("slow q_f").1;
    let body = body.split("\n}").next().unwrap();
    assert!(!body.contains("gc_frame"), "{body}");
}

#[test]
fn promote_optimizes_a_slow_copy_unlike_a_continuation() {
    let ll = promote_emit("slow_copies", "copies", "llvm-ir");
    let groups: HashMap<&str, &str> = ll
        .lines()
        .filter_map(|l| l.strip_prefix("attributes #")?.split_once(' '))
        .collect();
    let attrs = |header: &str| {
        let group = header
            .rsplit_once(" #")
            .unwrap()
            .1
            .split(' ')
            .next()
            .unwrap();
        groups[group]
    };
    let mut seen = [0, 0];
    for header in ll.lines().filter(|l| l.starts_with("define ")) {
        if header.contains("@\"_PLEONslow$") {
            seen[0] += 1;
            assert!(!attrs(header).contains("optnone"), "{header}");
        } else if header.contains("@\"_PLEONcont$") {
            seen[1] += 1;
            assert!(attrs(header).contains("optnone"), "{header}");
        }
    }
    assert!(seen[0] >= 3 && seen[1] >= 3, "{seen:?}");
}

#[test]
fn promote_calls_the_continuation_directly_from_the_loop_condition() {
    let mir = fixnum_loads_mir();
    let cont = mir
        .lines()
        .filter(|l| l.starts_with("fn "))
        .position(|l| l.starts_with("fn _PLEONcont$unit$loads$2e$rb "))
        .unwrap();
    let body = mir_fn(mir, "_PLEONunit$loads$2e$rb");
    let lines: Vec<&str> = body.lines().map(str::trim).collect();
    let direct = lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| Some((i, l.strip_suffix(" = const 0")?)))
        .filter(|&(i, v)| {
            let rest = &lines[i + 1..];
            let call = (rest.iter())
                .take_while(|l| !l.starts_with("ret"))
                .filter(|l| **l != "slow.mark")
                .last();
            call.is_some_and(|l| l.starts_with(&format!("call f{cont}({v},")))
        })
        .count();
    assert_eq!(direct, 1, "{body}");
}

fn fn_index(mir: &str, name: &str) -> usize {
    (mir.lines().filter(|l| l.starts_with("fn ")))
        .position(|l| l.starts_with(&format!("fn {name} ")))
        .unwrap()
}

fn handoff_exit_mir() -> &'static str {
    static MIR: OnceLock<String> = OnceLock::new();
    MIR.get_or_init(|| promote_mir("handoff_exit", "hx"))
}

#[test]
fn promote_hands_off_a_loop_caller_right_after_a_callee_s_slow_path() {
    let mir = handoff_exit_mir();
    let cont = fn_index(mir, "_PLEONcont$unit$hx$2e$rb");
    let body = mir_fn(mir, "_PLEONunit$hx$2e$rb");
    let lines: Vec<&str> = body.lines().map(str::trim).collect();
    let checks = lines.iter().filter(|l| l.ends_with("= slow.ran")).count();
    assert_eq!(checks, 2, "{body}");
    let handoffs = (lines.windows(2))
        .filter(|w| w[0].contains(&format!("call f{cont}(")) && w[1] == "slow.mark")
        .count();
    assert!(handoffs >= 1, "{body}");
}

#[test]
fn promote_restores_the_flag_unconditionally_on_the_fast_path() {
    let body = mir_fn(handoff_exit_mir(), "_PLEONunit$hx$2e$rb");
    let lines: Vec<&str> = body.lines().map(str::trim).collect();
    let checks = lines.iter().filter(|l| l.ends_with("= slow.ran")).count();
    let sets = lines.iter().filter(|l| l.starts_with("slow.set ")).count();
    assert_eq!(sets, checks / 2, "{body}");
    let branch_on_saved =
        (lines.windows(2)).any(|w| w[0].ends_with("= slow.ran") && w[1].starts_with("br "));
    assert!(!branch_on_saved, "{body}");
}

#[test]
fn promote_leaves_a_loop_free_callee_s_slow_path_inline() {
    let sq = mir_fn(handoff_exit_mir(), "_PLEONHxCell.I.sq");
    assert!(!sq.contains("slow.mark"), "{sq}");
}

fn handoff_scope_mir() -> &'static str {
    static MIR: OnceLock<String> = OnceLock::new();
    MIR.get_or_init(|| promote_mir("handoff_scope", "hs"))
}

#[test]
fn promote_adds_no_slow_check_around_a_callee_that_overflows_inline() {
    let run = mir_fn(handoff_scope_mir(), "_PLEONHsSim.I.run");
    assert!(!run.contains("slow.ran"), "{run}");
}

#[test]
fn promote_adds_no_slow_check_in_a_loop_that_touches_no_heap() {
    let outer = mir_fn(handoff_exit_mir(), "_PLEONObject.I.hx_outer");
    assert!(!outer.contains("slow.ran"), "{outer}");
}

#[test]
fn promote_checks_a_heap_loop_after_a_callee_that_touches_no_heap() {
    let run = mir_fn(handoff_scope_mir(), "_PLEONHsLevar.I.run");
    assert!(run.contains("slow.ran"), "{run}");
}

#[test]
fn promote_saves_the_flag_per_call_when_a_callee_has_not_been_seen() {
    for method in ["ping", "pong"] {
        let body = mir_fn(handoff_scope_mir(), &format!("_PLEONHsPing.I.{method}"));
        assert!(body.contains("slow.clear"), "{body}");
        let entry = body.split("\nb1").next().unwrap();
        assert!(!entry.contains("slow.clear"), "{method}\n{body}");
    }
}

// Not only `v = ...` lines: an inlined callee's result reaches the caller
// as a block parameter, so follow the one jump that passes it.
fn mir_def<'a>(body: &'a str, v: &str) -> Option<&'a str> {
    let prefix = format!("{v} = ");
    let lines = || body.lines().map(str::trim);
    if let Some(d) = lines().find_map(|l| l.strip_prefix(prefix.as_str())) {
        return Some(d);
    }
    let param = format!("{v}: ");
    let (block, params) = lines().find_map(|l| {
        let (block, rest) = l.split_once('(')?;
        (block.starts_with('b') && rest.contains(&param)).then_some((block, rest))
    })?;
    let at = params.split(", ").position(|p| p.starts_with(&param))?;
    let jump = format!("jump {block}(");
    let mut args = lines().filter_map(|l| l.strip_prefix(jump.as_str()));
    let arg = args.next()?.trim_end_matches(')').split(", ").nth(at)?;
    if args.next().is_some() {
        return None;
    }
    mir_def(body, arg)
}

#[test]
fn promote_keeps_the_xor_off_the_accumulator() {
    let mir = fixnum_loads_mir();
    for method in ["pre", "attr", "call"] {
        let body = mir_fn(mir, &format!("_PLEONFx.I.{method}"));
        let def =
            |v: &str| mir_def(body, v).unwrap_or_else(|| panic!("{method}: no def of {v}\n{body}"));
        let add = body
            .lines()
            .find_map(|l| {
                l.split_once("iadd.ovf ")?
                    .1
                    .split_once(" else")?
                    .0
                    .split_once(", ")
            })
            .unwrap();
        let xor = def(add.1);
        let flipped = xor
            .strip_prefix("ixor ")
            .unwrap()
            .split(", ")
            .next()
            .unwrap();
        let source = def(flipped)
            .strip_prefix("retag ")
            .unwrap()
            .split(' ')
            .next()
            .unwrap();
        let origin = def(source);
        assert!(
            origin.starts_with("ivar.get") || origin.contains("call"),
            "{method}: xor operand comes from `{origin}`\n{body}"
        );
    }
}

#[test]
fn promote_bounds_a_step_written_with_the_constant_first() {
    let mir = fixnum_loads_mir();
    let body = mir_fn(mir, "_PLEONObject.I.step_first");
    assert!(body.contains("iadd.nsw"), "{body}");
}

#[test]
fn removed_int_overflow_key_is_an_error() {
    let dir = std::env::temp_dir().join(format!("pleon-int-overflow-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("big.rb"), "puts 4611686018427387903 * 4\n").unwrap();
    let run = || {
        let out = pleon()
            .current_dir(&dir)
            .args(["run", "big.rb"])
            .output()
            .unwrap();
        (text(&out.stdout), text(&out.stderr), out.status.code())
    };
    assert_eq!(
        run(),
        ("18446744073709551612\n".to_string(), String::new(), Some(0))
    );
    std::fs::write(
        dir.join("pleon.toml"),
        "[package]\nint-overflow = \"raise\"\n",
    )
    .unwrap();
    let (stdout, stderr, code) = run();
    assert_eq!((stdout.as_str(), code), ("", Some(1)));
    assert!(
        stderr.contains("pleon.toml:2:16: `int-overflow` was removed"),
        "{stderr}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn emit_default_name_keeps_dotted_stem() {
    let dir = std::env::temp_dir().join(format!("pleon-emit-dotted-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("app.v2.rb"), "puts 1\n").unwrap();
    let out = pleon()
        .current_dir(&dir)
        .args(["build", "app.v2.rb", "--emit", "mir"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(dir.join("app.v2.mir").is_file());
    assert!(!dir.join("app.mir").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn point_example_runs() {
    for mode in MODES {
        let out = pleon_run(&root().join("examples/point/lib/point.rb"), mode);
        assert_eq!(text(&out.stdout), "25\n", "{mode:?} {}", text(&out.stderr));
    }
}

#[test]
fn explicit_entry_ignores_manifest_name_and_run_caches_by_relative_path() {
    let dir = std::env::temp_dir().join(format!("pleon-explicit-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(dir.join("pleon.toml"), "[package]\nname = \"app\"\n").unwrap();
    std::fs::write(dir.join("sub/x.rb"), "puts 3\n").unwrap();
    let out = pleon()
        .current_dir(&dir)
        .args(["build", "sub/x.rb"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(dir.join("x").is_file());
    assert!(!dir.join("app").exists());
    let out = pleon()
        .current_dir(&dir)
        .args(["run", "sub/x.rb"])
        .output()
        .unwrap();
    assert_eq!(text(&out.stdout), "3\n", "{}", text(&out.stderr));
    assert!(dir.join(".pleon-cache/debug/bin/sub/x").is_file());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn emit_llvm_ir_defines_vtables() {
    let dir = std::env::temp_dir().join(format!("pleon-emit-vt-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ll = dir.join("inheritance.ll");
    let out = pleon()
        .args([
            "build",
            "tests/programs/inheritance.rb",
            "--emit",
            "llvm-ir",
            "-o",
        ])
        .arg(&ll)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(read(ll).contains("@_PLEONvt"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn same_unit_generic_instances_are_internal() {
    let dir = std::env::temp_dir().join(format!("pleon-emit-gen-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ll = dir.join("generics.ll");
    let out = pleon()
        .args([
            "build",
            "tests/programs/generics.rb",
            "--emit",
            "llvm-ir",
            "-o",
        ])
        .arg(&ll)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let ir = read(ll);
    let instances: Vec<_> = ir
        .lines()
        .filter(|l| l.starts_with("define") && l.contains("$5b$"))
        .collect();
    assert!(!instances.is_empty());
    for line in instances {
        assert!(line.starts_with("define internal"), "{line}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

fn self_calls(mir: &str, name: &str) -> usize {
    let index = mir
        .lines()
        .filter(|l| l.starts_with("fn ") || l.starts_with("extern fn "))
        .position(|l| l.starts_with(&format!("fn {name} ")))
        .unwrap();
    let call = format!("= call f{index}(");
    (mir_fn(mir, name).lines())
        .filter(|l| l.contains(&call))
        .count()
}

#[test]
fn release_rotates_self_tail_calls_into_loops() {
    let mir = promote_mir("tail_rotate", "main");
    // Not `fix$` for a pure body: that is the kernel's wrapper, and the rotated body is `plain$`.
    let fix = |name: &str| match mir.contains(&format!("fn _PLEONplain$Object.I.{name} ")) {
        true => format!("_PLEONplain$Object.I.{name}"),
        false => format!("_PLEONfix$Object.I.{name}"),
    };
    assert_eq!(self_calls(&mir, &fix("tr_tarai")), 3, "{mir}");
    for name in ["tr_swap", "tr_two", "tr_header_sites"] {
        assert_eq!(self_calls(&mir, &fix(name)), 0, "{name}");
    }
    for name in ["tr_raise", "tr_wide"] {
        assert_eq!(self_calls(&mir, &fix(name)), 1, "{name}");
    }
}

#[test]
fn release_drops_objects_nothing_reads() {
    let dir = std::env::temp_dir().join(format!("pleon-dead-alloc-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rb = dir.join("dead.rb");
    std::fs::write(
        &rb,
        "class Foo\n  def initialize(n)\n    @n = n\n  end\nend\n\ni = 0\nwhile i < 10\n  Foo.new(i)\n  i += 1\nend\n",
    )
    .unwrap();
    std::fs::create_dir_all(dir.join("sig")).unwrap();
    std::fs::write(
        dir.join("sig/dead.rbs"),
        "class Foo\n  @n: Integer\n  def initialize: (Integer n) -> void\nend\n",
    )
    .unwrap();
    let ll = dir.join("dead.ll");
    let out = pleon()
        .args(["build", "--release", "--emit", "llvm-ir", "-o"])
        .arg(&ll)
        .arg(&rb)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let ir = read(ll);
    assert!(!ir.contains("call ptr @pleon_rt_alloc"), "{ir}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_reused_slot_reads_its_unset_ivar_as_nil() {
    let dir = std::env::temp_dir().join(format!("pleon-alloc-clear-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sig")).unwrap();
    let rb = dir.join("cleared.rb");
    std::fs::write(
        &rb,
        r#"class Slotted
  def initialize(tag)
    @tag = tag
  end

  def tag
    @tag
  end

  def link?
    !@link.nil?
  end

  def chain(other)
    @link = other
    self
  end
end

def spin(n)
  i = 0
  while i < n
    a = Slotted.new("a#{i}")
    b = Slotted.new("b#{i}")
    a.chain(b).chain(a)
    i += 1
  end
end

spin(2000)
linked = 0
i = 0
while i < 2000
  linked += 1 if Slotted.new("c#{i}").link?
  i += 1
end
puts linked
"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("sig/cleared.rbs"),
        "class Slotted\n  @tag: String\n  @link: Slotted?\n  def initialize: (String tag) -> void\n  def tag: () -> String\n  def link?: () -> bool\n  def chain: (Slotted other) -> Slotted\nend\n\nclass Object\n  def spin: (Integer n) -> void\nend\n",
    )
    .unwrap();
    for mode in MODES {
        let mut cmd = pleon();
        cmd.arg("run");
        if mode.release {
            cmd.arg("--release");
        }
        if mode.gc_stress {
            cmd.env("PLEON_GC_STRESS", "1");
        }
        let out = cmd.arg(&rb).output().unwrap();
        assert_eq!(text(&out.stdout), "0\n", "{mode:?} {}", text(&out.stderr));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn release_drops_overflow_checks_an_ivar_reader_range_rules_out() {
    let dir = std::env::temp_dir().join(format!("pleon-ivar-range-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sig")).unwrap();
    let rb = dir.join("scaled.rb");
    std::fs::write(
        &rb,
        "class Acc\n  def initialize\n    @step = 3\n  end\n\n  def bump\n    @step = 5\n  end\n\n  def scaled(i)\n    (i * @step) >> 1\n  end\nend\n\nacc = Acc.new\nacc.bump\ni = 0\ns = 0\nwhile i < 1000\n  s += acc.scaled(i)\n  i += 1\nend\np s\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("sig/scaled.rbs"),
        "class Acc\n  @step: Integer\n  def initialize: () -> void\n  def bump: () -> void\n  def scaled: (Integer i) -> Integer\nend\n",
    )
    .unwrap();
    let ll = dir.join("scaled.ll");
    let out = pleon()
        .args(["build", "--release", "--emit", "llvm-ir", "-o"])
        .arg(&ll)
        .arg(&rb)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let ir = read(ll);
    let entry = ir.split_once("define void @\"_PLEONunit").expect("unit").1;
    let entry = entry.split("\n}").next().unwrap();
    for needle in [
        "smul.with.overflow",
        "pleon_rt_int_mul",
        "pleon_rt_int_shift",
    ] {
        assert!(!entry.contains(needle), "{needle}: {entry}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

// Not in tests/programs: a new class in its shared sig/ renumbers the core
// classes in every snapshot.
#[test]
fn record_fields_must_match_their_kind() {
    let dir = std::env::temp_dir().join(format!("pleon-record-sig-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sig")).unwrap();
    let rb = dir.join("kinds.rb");
    std::fs::write(&rb, "Pair = Struct.new(:a)\nCoord = Data.define(:x)\n").unwrap();
    std::fs::write(
        dir.join("sig/kinds.rbs"),
        "class Pair < Struct[Integer]\n  attr_reader a: Integer\nend\n\n\
         class Coord < Data\n  attr_accessor x: Integer\nend\n",
    )
    .unwrap();
    let out = pleon().arg("check").arg(&rb).output().unwrap();
    let err = text(&out.stderr);
    assert!(!out.status.success());
    assert!(
        err.contains("`a`: a `Struct` field must be declared as `attr_accessor`"),
        "{err}"
    );
    assert!(
        err.contains("`x`: a `Data` field must be declared as `attr_reader`"),
        "{err}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_inlined_callee_ivar_does_not_take_the_callers_fixnum_range() {
    let dir = std::env::temp_dir().join(format!("pleon-ivar-inline-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sig")).unwrap();
    let rb = dir.join("callee_class.rb");
    std::fs::write(
        &rb,
        "class Holder\n  def initialize(b)\n    @b = b\n  end\n\n  def each_b\n    yield @b\n  end\nend\n\n\
         class User\n  def initialize\n    @a = 1\n  end\n\n  def run(h)\n    r = 0\n    h.each_b { |v| r = v + @a }\n    r\n  end\nend\n\n\
         n = \"4611686018427387903\".to_i\np User.new.run(Holder.new(n))\np User.new.run(Holder.new(41))\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("sig/callee_class.rbs"),
        "class Holder\n  @b: Integer\n  def initialize: (Integer b) -> void\n  def each_b: () { (Integer) -> void } -> void\nend\n\n\
         class User\n  @a: Integer\n  def initialize: () -> void\n  def run: (Holder h) -> Integer\nend\n",
    )
    .unwrap();
    for release in [false, true] {
        let mut cmd = pleon();
        cmd.arg("run");
        if release {
            cmd.arg("--release");
        }
        let out = cmd.arg(&rb).output().unwrap();
        assert_eq!(
            (text(&out.stdout), text(&out.stderr)),
            ("4611686018427387904\n42\n".to_string(), String::new())
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

// Not in tests/programs: a new class in its shared sig/ renumbers the core
// classes in every snapshot.
#[test]
fn a_message_override_that_pads_an_array_is_a_pad_point() {
    let dir = std::env::temp_dir().join(format!("pleon-message-pads-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sig")).unwrap();
    let rb = dir.join("message_pads.rb");
    std::fs::write(
        &rb,
        "class PadErr < StandardError\n  def initialize(xs)\n    @xs = xs\n    super(\"pad\")\n  end\n\n\
         \x20 def message\n    @xs[@xs.size + 1] = true\n    \"padded\"\n  end\nend\n\n\
         vs = [true]\nbegin\n  raise PadErr.new(vs)\nrescue => e\n\
         \x20 puts e.full_message(highlight: false).size > 0\n  p vs[1]\n  p vs[2]\n  p vs\n\
         \x20 x = vs[1]\n  puts x.nil?\nend\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("sig/message_pads.rbs"),
        "class PadErr < StandardError\n  @xs: Array[bool]\n  def initialize: (Array[bool] xs) -> void\n  def message: () -> String\nend\n",
    )
    .unwrap();
    for mode in MODES {
        let mut cmd = pleon();
        cmd.arg("run");
        if mode.release {
            cmd.arg("--release");
        }
        if mode.gc_stress {
            cmd.env("PLEON_GC_STRESS", "1");
        }
        let out = cmd.arg(&rb).output().unwrap();
        assert_eq!(
            (text(&out.stdout), text(&out.stderr)),
            (
                "true\nnil\ntrue\n[true, nil, true]\ntrue\n".to_string(),
                String::new()
            ),
            "{mode:?}"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

fn emit_release(tag: &str, rb: &str, rbs: &str, kind: &str) -> String {
    let dir = std::env::temp_dir().join(format!("pleon-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sig")).unwrap();
    std::fs::write(dir.join("main.rb"), rb).unwrap();
    std::fs::write(dir.join("sig/main.rbs"), rbs).unwrap();
    let out = pleon()
        .current_dir(&dir)
        .args(["build", "main.rb", "--release", "--emit", kind])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let ext = if kind == "mir" { "mir" } else { "ll" };
    let emitted = read(dir.join(format!("main.{ext}")));
    std::fs::remove_dir_all(&dir).unwrap();
    emitted
}

#[test]
fn a_hole_free_loop_reads_its_index_array_without_bound_or_nil_tests() {
    let rb = "def h_pad(xs, i)\n  xs[i] = 7\nend\n\n\
              def h_count(bins, counts)\n  j = 0\n  while j < bins.length\n    counts[bins[j]] += 1\n    j += 1\n  end\n  counts\nend\n\n\
              counts = Array.new(4, 0)\nh_pad(counts, 1)\np h_count([0, 1, 3, 1], counts)\n";
    let rbs = "class Object\n  def h_pad: (Array[Integer] xs, Integer i) -> Integer\n  \
               def h_count: (Array[Integer] bins, Array[Integer] counts) -> Array[Integer]\nend\n";
    let ll = emit_release("hole-free-index", rb, rbs, "llvm-ir");
    let unit = ll.split("define void @\"_PLEONunit$main").nth(1).unwrap();
    let unit = unit.split("\n}\n").next().unwrap();
    assert!(!unit.contains("@pleon_rt_raise_kind("), "{unit}");
    assert_eq!(
        unit.matches("call void @pleon_rt_index_error(").count(),
        1,
        "{unit}"
    );
}

#[test]
fn a_loop_bounded_by_length_minus_one_reads_its_index_array_without_a_bound_test() {
    let rb = "def h_pad(xs, i)\n  xs[i] = 7\nend\n\n\
              def h_le(bins, counts)\n  last = bins.length - 1\n  j = 0\n  while j <= last\n    counts[bins[j]] += 1\n    j += 1\n  end\n  counts\nend\n\n\
              counts = Array.new(4, 0)\nh_pad(counts, 1)\np h_le([0, 1, 3, 1], counts)\n";
    let rbs = "class Object\n  def h_pad: (Array[Integer] xs, Integer i) -> Integer\n  \
               def h_le: (Array[Integer] bins, Array[Integer] counts) -> Array[Integer]\nend\n";
    let dir = std::env::temp_dir().join(format!("pleon-hole-free-le-run-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sig")).unwrap();
    std::fs::write(dir.join("main.rb"), rb).unwrap();
    std::fs::write(dir.join("sig/main.rbs"), rbs).unwrap();
    let out = pleon()
        .current_dir(&dir)
        .args(["run", "--release", "main.rb"])
        .output()
        .unwrap();
    assert_eq!(text(&out.stdout), "[1, 9, 0, 1]\n", "{}", text(&out.stderr));
    std::fs::remove_dir_all(&dir).unwrap();
    let ll = emit_release("hole-free-le", rb, rbs, "llvm-ir");
    let unit = ll.split("define void @\"_PLEONunit$main").nth(1).unwrap();
    let unit = unit.split("\n}\n").next().unwrap();
    assert!(!unit.contains("@pleon_rt_raise_kind("), "{unit}");
    assert_eq!(
        unit.matches("call void @pleon_rt_index_error(").count(),
        1,
        "{unit}"
    );
}

#[test]
fn a_hole_free_loop_over_strings_or_bools_marks_its_loads_present() {
    let rb = "def s_pad(xs, i)\n  xs[i] = \"z\"\nend\n\n\
              def s_len(xs)\n  t = 0\n  j = 0\n  while j < xs.length\n    t += xs[j].length\n    j += 1\n  end\n  t\nend\n\n\
              def b_pad(xs, i)\n  xs[i] = true\nend\n\n\
              def b_count(xs)\n  t = 0\n  j = 0\n  while j < xs.length\n    t += 1 if xs[j]\n    j += 1\n  end\n  t\nend\n\n\
              ss = [\"a\", \"bc\"]\ns_pad(ss, 2)\nputs s_len(ss)\n\
              bs = [true, false, true]\nb_pad(bs, 3)\nputs b_count(bs)\n";
    let rbs = "class Object\n  def s_pad: (Array[String] xs, Integer i) -> String\n  \
               def s_len: (Array[String] xs) -> Integer\n  \
               def b_pad: (Array[bool] xs, Integer i) -> bool\n  \
               def b_count: (Array[bool] xs) -> Integer\nend\n";
    let mir = emit_release("present-loads", rb, rbs, "mir");
    for name in ["s_len", "b_count"] {
        let fast = mir
            .split("\nfn ")
            .find(|f| f.starts_with(&format!("_PLEONObject.I.{name}$fast ")))
            .unwrap();
        let load = fast.lines().find(|l| l.contains("array.get")).unwrap();
        assert!(load.ends_with(" present"), "{name}: {fast}");
    }
    let dir = std::env::temp_dir().join(format!("pleon-present-run-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sig")).unwrap();
    std::fs::write(dir.join("main.rb"), rb).unwrap();
    std::fs::write(dir.join("sig/main.rbs"), rbs).unwrap();
    let out = pleon()
        .current_dir(&dir)
        .args(["run", "--release", "main.rb"])
        .output()
        .unwrap();
    assert_eq!(text(&out.stdout), "4\n3\n", "{}", text(&out.stderr));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn every_top_level_call_to_a_wrapper_tests_the_hole_flag() {
    let rb = "def w_pad(xs, i)\n  xs[i] = 7\nend\n\n\
              def w_total(xs)\n  t = 0\n  i = 0\n  while i < xs.size\n    v = xs[i]\n    t += v if v\n    i += 1\n  end\n  t\nend\n\n\
              xs = [1, 2, 3]\nputs w_total(xs)\nw_pad(xs, 5)\n\
              if xs.size > 3\n  puts w_total(xs)\nend\nputs w_total(xs)\n";
    let rbs = "class Object\n  def w_pad: (Array[Integer] xs, Integer i) -> Integer\n  \
               def w_total: (Array[Integer] xs) -> Integer\nend\n";
    let mir = emit_release("wrapper-calls", rb, rbs, "mir");
    let order: Vec<&str> = mir.lines().filter(|l| l.starts_with("fn ")).collect();
    let wrapper = order
        .iter()
        .position(|l| l.starts_with("fn _PLEONObject.I.w_total {"))
        .unwrap();
    let top = mir.split("\nfn ").next().unwrap();
    assert!(!top.contains(&format!("call f{wrapper}(")), "{top}");
}

#[test]
fn a_value_constant_on_every_path_stays_constant_at_the_hand_off() {
    let rb = "def matgen(n)\n  a = Array.new(n * n, 0.0)\n  i = 0\n  while i < n\n    j = 0\n    while j < n\n      \
              a[i * n + j] = (1.0 / n / n) * (i - j) * (i + j)\n      j = j + 1\n    end\n    i = i + 1\n  end\n  a\nend\n\n\
              def matmul(a, b, n)\n  c = Array.new(n * n, 0.0)\n  i = 0\n  while i < n\n    k = 0\n    while k < n\n      \
              aik = a[i * n + k]\n      j = 0\n      while j < n\n        \
              c[i * n + j] = c[i * n + j] + aik * b[k * n + j]\n        j = j + 1\n      end\n      k = k + 1\n    end\n    \
              i = i + 1\n  end\n  c\nend\n\n\
              n = 150\na = matgen(n)\nb = matgen(n)\nc = matmul(a, b, n)\n\
              puts (c[0] * 1000000).to_i\nputs (c[n * n - 1] * 1000000).to_i\nputs \"done\"\n";
    let rbs = "class Object\n  private\n\n  def matgen: (Integer n) -> Array[Float]\n  \
               def matmul: (Array[Float] a, Array[Float] b, Integer n) -> Array[Float]\nend\n";
    let ll = emit_release("hand-off-const", rb, rbs, "llvm-ir");
    assert!(ll.contains("@_PLEONObject.I.matgen()"), "{ll}");
}

#[test]
fn struct_and_data_classes() {
    let dir = std::env::temp_dir().join(format!("pleon-records-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sig")).unwrap();
    let rb = dir.join("records.rb");
    std::fs::write(
        &rb,
        "Pair = Struct.new(:left, :right)\nCoord = Data.define(:name, :x)\n\n\
         def total(pair)\n  pair.left + pair.right\nend\n\n\
         pair = Pair.new(1, 2)\npair.right = 40\nputs total(pair)\n\
         c = Coord.new(\"origin\", 1.5)\nputs c.name\nputs c.x * 2\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("sig/records.rbs"),
        "class Pair < Struct[Integer]\n  attr_accessor left: Integer\n  attr_accessor right: Integer\nend\n\n\
         class Coord < Data\n  attr_reader name: String\n  attr_reader x: Float\n\n  \
         def initialize: (String name, Float x) -> void\nend\n\n\
         class Object\n  def total: (Pair pair) -> Integer\nend\n",
    )
    .unwrap();
    for release in [false, true] {
        let mut cmd = pleon();
        cmd.arg("run");
        if release {
            cmd.arg("--release");
        }
        let out = cmd.arg(&rb).output().unwrap();
        assert_eq!(
            (text(&out.stdout), text(&out.stderr)),
            ("41\norigin\n3.0\n".to_string(), String::new())
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn promote_speculates_a_top_level_def_that_takes_an_array_without_a_loop() {
    let mir = speculate_defs_mir();
    for name in ["sd_next", "sd_sum"] {
        assert!(
            mir.contains(&format!("fn _PLEONcont$Object.I.{name} "))
                || mir.contains(&format!("fn _PLEONcont$Object.I.{name}$fast ")),
            "{name}: {mir}"
        );
    }
}

#[test]
fn promote_takes_an_ivar_only_fixnum_literals_reach_as_a_fixnum() {
    let mir = fixnum_ivars_mir();
    for (name, checks) in [
        ("FiVec.I.length_sq", 0),
        ("FiVec.I.dot", 0),
        ("FiOpen.I.square", 1),
        ("FiCounter.I.increment", 1),
        ("FiAccessor.I.twice", 1),
        ("FiBig.I.square", 1),
    ] {
        let body = mir_fn(mir, &format!("_PLEON{name}"));
        assert_eq!(body.matches(".ovf").count(), checks, "{name}: {body}");
    }
}

#[test]
fn promote_keeps_the_checks_when_an_ivar_can_be_rewritten() {
    let mir = promote_mir("fixnum_ivars_unsafe", "unsafe");
    for name in [
        "FiReinit.I.sq",
        "FiReinit.I.inc",
        "FiBlockParam.I.sq",
        "FiBlockParam.I.inc",
        "FiLambdaParam.I.sq",
        "FiLambdaParam.I.inc",
        "FiParent.I.inc",
        "FiBlockNew.I.inc",
    ] {
        let body = mir_fn(&mir, &format!("_PLEON{name}"));
        assert!(body.contains(".ovf"), "{name}: {body}");
    }
}

#[test]
fn scalar_replace_removes_allocs_across_blocks_and_unused_reads() {
    let mir = promote_mir("scalar_replace", "sr");
    for name in [
        "sr_accessor",
        "sr_unused",
        "sr_branch_write",
        "sr_loop_write",
        "sr_early_write",
        "sr_in_loop",
        "sr_local",
    ] {
        let body = mir_fn(&mir, &format!("_PLEONObject.I.{name}"));
        assert!(!body.contains("alloc"), "{name}: {body}");
    }
    let body = mir_fn(&mir, "_PLEONObject.I.sr_local");
    assert!(!body.contains("exc.pending"), "{body}");
}

#[test]
fn class_body_array_constant_reads_need_no_null_check() {
    let dir = std::env::temp_dir().join(format!("pleon-class-body-ir-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sig")).unwrap();
    std::fs::write(
        dir.join("a.rb"),
        // Not a one-line reader: release builds inline that into the caller,
        // where LLVM forwards the store and no load is left to check.
        "class CbiTable\n  T = [3, 1, 4, 1, 5, 9, 2, 6]\n  def self.sum(n)\n    s = 0\n    i = 0\n\
         \x20   while i < n\n      s += T[i & 7]\n      i += 1\n    end\n    s\n  end\nend\n\
         p CbiTable.sum(1000)\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("sig/a.rbs"),
        "class CbiTable\n  def self.sum: (Integer n) -> Integer\nend\n",
    )
    .unwrap();
    let out = pleon()
        .current_dir(&dir)
        .args(["build", "a.rb", "--release", "--emit", "llvm-ir"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let ll = read(dir.join("a.ll"));
    let load = ll
        .lines()
        .find(|l| l.contains("load ptr, ptr @\"_PLEONconst.CbiTable"));
    assert!(load.is_some_and(|l| l.contains("!nonnull")), "{ll}");
    assert!(!ll.contains("uninitialized constant"), "{ll}");
    std::fs::remove_dir_all(&dir).unwrap();
}

fn main_checks(name: &str, src: &str) -> (usize, usize) {
    let dir = std::env::temp_dir().join(format!("pleon-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.rb"), src).unwrap();
    let out = pleon()
        .current_dir(&dir)
        .args(["build", "t.rb", "--emit", "mir", "-o", "t.mir"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let mir = read(dir.join("t.mir"));
    let out = pleon()
        .current_dir(&dir)
        .args([
            "build",
            "t.rb",
            "--release",
            "--emit",
            "llvm-ir",
            "-o",
            "t.ll",
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let ir = read(dir.join("t.ll"));
    std::fs::remove_dir_all(&dir).unwrap();
    let unit = ir.split_once("define void @\"_PLEONunit").expect("unit").1;
    let unit = unit.split("\n}").next().unwrap();
    assert!(!unit.contains("with.overflow"), "{unit}");
    let main = function_body(&mir, "_PLEONunit$t$2e$rb");
    (
        main.matches("iadd.ovf").count(),
        main.matches("iadd.nsw").count(),
    )
}

#[test]
fn range_analysis_settles_a_main_of_many_sequential_loops() {
    let mut src = String::from("t = 0\n");
    for i in 0..100 {
        src += &format!(
            "i{i} = 0\nwhile i{i} < {}\n  t += i{i}\n  i{i} += 1\nend\n",
            i + 3
        );
    }
    src += "puts t\n";
    let (checked, plain) = main_checks("seq-loops", &src);
    assert_eq!(checked, 0, "main keeps overflow checks");
    assert!(plain >= 100, "{plain}");
}

#[test]
fn range_analysis_settles_a_loop_with_many_distinct_constants() {
    let mut src = String::from("t = 0\nn = 0\nwhile n < 3000\n");
    for i in 0..300 {
        src += &format!(
            "  if n == {}\n    t = (t + {}) & 1023\n  end\n",
            i * 7 + 1,
            i * 13 + 5
        );
    }
    src += "  n += 1\nend\nputs t\n";
    let (checked, plain) = main_checks("many-consts", &src);
    assert_eq!(checked, 0, "main keeps overflow checks");
    assert!(plain >= 300, "{plain}");
}

#[test]
fn range_analysis_settles_deeply_nested_loops() {
    let mut src = String::from("t = 0\n");
    for d in 0..10 {
        src += &format!("{}i{d} = 0\n{0}while i{d} < {}\n", "  ".repeat(d), 10 + d);
    }
    let inner = "  ".repeat(10);
    for d in 0..10 {
        src += &format!("{inner}t = (t + i{d} * 2 + {}) & 1023\n", d + 3);
    }
    for d in (0..10).rev() {
        src += &format!("{0}  i{d} += 1\n{0}end\n", "  ".repeat(d));
    }
    src += "puts t\n";
    let (checked, plain) = main_checks("nested-loops", &src);
    assert_eq!(checked, 0, "main keeps overflow checks");
    assert!(plain >= 10, "{plain}");
}

#[test]
fn a_masked_accumulator_is_never_negative() {
    let src = "t = 0\ni = 0\nwhile i < 100\n  t = (t + 37) & 1023\n  if t < 0\n    puts \"neg\"\n  end\n  i += 1\nend\nputs t\n";
    let dir = std::env::temp_dir().join(format!("pleon-masked-acc-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.rb"), src).unwrap();
    let out = pleon()
        .current_dir(&dir)
        .args(["build", "t.rb", "--emit", "mir", "-o", "t.mir"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let mir = read(dir.join("t.mir"));
    std::fs::remove_dir_all(&dir).unwrap();
    let main = function_body(&mir, "_PLEONunit$t$2e$rb");
    let branches = main
        .lines()
        .filter(|l| l.trim_start().starts_with("br "))
        .count();
    assert_eq!(branches, 2, "the `t < 0` test stays: {main}");
    assert!(main.contains("nuw"), "{main}");
}

fn late_ivar_mir(case: &str) -> String {
    let rb = read(root().join("tests/classes").join(format!("{case}.rb")));
    let rbs = read(root().join("tests/classes/sig").join(format!("{case}.rbs")));
    late_ivar_emit(case, &rb, &rbs, "mir")
}

fn late_ivar_emit(case: &str, rb: &str, rbs: &str, kind: &str) -> String {
    let dir = std::env::temp_dir().join(format!("pleon-{case}-{kind}-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sig")).unwrap();
    std::fs::write(dir.join("main.rb"), rb).unwrap();
    std::fs::write(dir.join("sig/main.rbs"), rbs).unwrap();
    let out = pleon()
        .current_dir(&dir)
        .args(["build", "main.rb", "--release", "--emit", kind])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let ext = if kind == "mir" { "mir" } else { "ll" };
    let emitted = read(dir.join(format!("main.{ext}")));
    std::fs::remove_dir_all(&dir).unwrap();
    emitted
}

fn unset_checks(mir: &str, name: &str) -> usize {
    mir_fn(mir, name).matches("is.unset").count()
}

#[test]
fn release_runs_a_loop_over_set_late_ivars_without_their_checks() {
    let mir = late_ivar_mir("late_ivar_loops");
    let settled = mir_fn(&mir, "_PLEONset$LateCounter.I.add");
    assert!(!settled.contains("is.unset"), "{settled}");
    let checked = mir_fn(&mir, "_PLEONunset$LateCounter.I.add");
    assert!(checked.contains("is.unset"), "{checked}");
    let gate = mir_fn(&mir, "_PLEONLateCounter.I.add");
    assert_eq!(gate.matches("is.unset").count(), 2, "{gate}");
}

#[test]
fn release_tests_the_late_ivars_a_loop_reads_on_any_iteration() {
    let mir = late_ivar_mir("late_ivar_gates");
    assert_eq!(
        unset_checks(&mir, "_PLEONLateExtra.I.run"),
        2,
        "the callee's ivar joins the gate"
    );
    assert_eq!(unset_checks(&mir, "_PLEONset$LateExtra.I.bump"), 0);
    assert_eq!(
        unset_checks(&mir, "_PLEONLateCond.I.run"),
        2,
        "a slot read on some iterations is tested too"
    );
    assert_eq!(unset_checks(&mir, "_PLEONset$LateCond.I.step"), 0);
    assert_eq!(unset_checks(&mir, "_PLEONLateMany.I.run"), 10);
    assert_eq!(unset_checks(&mir, "_PLEONset$LateMany.I.run"), 0);
}

#[test]
fn release_keeps_a_loop_that_finds_a_conditional_slot_unset_warm() {
    let mir = late_ivar_mir("late_ivar_gates");
    assert!(mir.contains("fn _PLEONcont$unset$LateCond.I.run "), "{mir}");
}

#[test]
fn release_keeps_a_loop_that_stores_a_slot_before_reading_it_warm() {
    let mir = late_ivar_mir("late_ivar_lazy");
    assert_eq!(unset_checks(&mir, "_PLEONLateLazy.I.run"), 3);
    assert_eq!(unset_checks(&mir, "_PLEONset$LateLazy.I.run"), 0);
    assert!(mir.contains("fn _PLEONcont$unset$LateLazy.I.run "), "{mir}");
    assert_eq!(unset_checks(&mir, "_PLEONLateLazy.I.sum"), 3);
}

fn late_ivars_source(count: usize, loop_body: &str) -> (String, String) {
    let slots = (0..count).map(|i| format!("@m{i}")).collect::<Vec<_>>();
    let sets = slots
        .iter()
        .map(|s| format!("    {s} = 1\n"))
        .collect::<String>();
    let sum = slots.join(" + ");
    let rb = format!(
        "class Wide\n  def start\n{sets}  end\n\n  def run(k)\n    i = 0\n    s = 0\n    \
         while i < k\n      s += {sum}\n{loop_body}      i += 1\n    end\n    s\n  end\nend\n\n\
         w = Wide.new\nw.start if ARGV.empty?\np w.run(ARGV.length + 3)\n"
    );
    let decls = slots
        .iter()
        .map(|s| format!("  {s}: Integer\n"))
        .collect::<String>();
    let rbs = format!(
        "class Wide\n{decls}  def start: () -> void\n  def run: (Integer k) -> Integer\nend\n"
    );
    (rb, rbs)
}

#[test]
fn release_stops_the_gate_at_its_cap() {
    let (rb, rbs) = late_ivars_source(66, "");
    let mir = late_ivar_emit("late_ivar_cap", &rb, &rbs, "mir");
    assert_eq!(unset_checks(&mir, "_PLEONWide.I.run"), 64);
    assert_eq!(unset_checks(&mir, "_PLEONset$Wide.I.run"), 2);
}

#[test]
fn release_runs_a_big_method_that_finds_a_slot_unset_cold_and_small() {
    let work = "      s = (s + i * 3) & 0xffff\n".repeat(400);
    let (rb, rbs) = late_ivars_source(2, &work);
    let mir = late_ivar_emit("late_ivar_big", &rb, &rbs, "mir");
    assert!(!mir.contains("fn _PLEONcont$unset$Wide.I.run "), "{mir}");
    let ll = late_ivar_emit("late_ivar_big", &rb, &rbs, "llvm-ir");
    let attrs = |ll: &str, name: &str| {
        let def = (ll.lines())
            .find(|l| l.starts_with("define") && l.contains(&format!("@\"{name}\"(")))?;
        let group = def.split(" #").nth(1)?.split(' ').next()?;
        let at = format!("attributes #{group} = ");
        Some(ll.split(&at).nth(1)?.lines().next()?.to_string())
    };
    let cold = attrs(&ll, "_PLEONunset$Wide.I.run").expect("the cold body stays");
    assert!(cold.contains("optsize"), "{cold}");
    let (rb, rbs) = late_ivars_source(2, "");
    let ll = late_ivar_emit("late_ivar_small", &rb, &rbs, "llvm-ir");
    let warm = attrs(&ll, "_PLEONunset$Wide.I.run");
    assert!(warm.is_none_or(|a| !a.contains("optsize")), "{ll}");
}

#[test]
fn release_drops_the_hole_from_the_range_of_a_tested_slot() {
    let mir = late_ivar_mir("late_ivar_range");
    let settled = mir_fn(&mir, "_PLEONset$LateRange.I.run");
    assert!(settled.contains("ivar.get"), "{settled}");
    assert!(!settled.contains("holey"), "{settled}");
    let checked = mir_fn(&mir, "_PLEONunset$LateRange.I.run");
    assert!(checked.contains("holey"), "{checked}");
}

#[test]
fn release_does_not_test_late_ivars_only_a_subclass_has() {
    let mir = late_ivar_mir("late_ivar_subclass_callee");
    assert_eq!(unset_checks(&mir, "_PLEONLateBase.I.run"), 0);
    assert!(!mir.contains("fn _PLEONset$LateDerived"), "{mir}");
}

// Not `promote_emit`: that reads tests/programs, and these live in tests/classes with a sig of their own.
fn class_mir(test: &str) -> String {
    let dir = std::env::temp_dir().join(format!("pleon-{test}-mir-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sig")).unwrap();
    std::fs::copy(format!("tests/classes/{test}.rb"), dir.join("main.rb")).unwrap();
    std::fs::copy(
        format!("tests/classes/sig/{test}.rbs"),
        dir.join("sig/main.rbs"),
    )
    .unwrap();
    let out = pleon()
        .current_dir(&dir)
        .args(["build", "main.rb", "--release", "--emit", "mir"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let mir = read(dir.join("main.mir"));
    std::fs::remove_dir_all(&dir).unwrap();
    mir
}

// Not reloaded after the call in the loop: no code writes a sealed ivar's Array, so its length and buffer stay.
#[test]
fn sealed_ivar_array_header_is_read_once() {
    let mir = class_mir("frozen_ivar_sealed");
    for name in [
        "_PLEONFrozenIvarSealed.I.show",
        "_PLEONFrozenIvarSealed.I.sum",
    ] {
        let body = mir_fn(&mir, name);
        assert_eq!(body.matches("array.len ").count(), 1, "{name}:\n{body}");
        assert_eq!(body.matches("array.data ").count(), 1, "{name}:\n{body}");
    }
}

// Not sealed: `@lut = x` stores an Array that the caller still holds and `<<` writes.
#[test]
fn unsealed_ivar_array_header_is_reloaded() {
    let mir = class_mir("frozen_ivar_alias_write");
    let body = mir_fn(&mir, "_PLEONFrozenIvarAliased.I.show");
    assert!(body.matches("array.len ").count() > 1, "{body}");
}
