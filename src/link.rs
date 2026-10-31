use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone)]
pub struct LinkJob {
    pub objects: Vec<PathBuf>,
    pub runtime: PathBuf,
    pub output: PathBuf,
}

pub trait Linker {
    fn link(&self, job: &LinkJob) -> io::Result<()>;
}

#[derive(Debug, Default)]
pub struct SystemCcLinker;

impl SystemCcLinker {
    fn cc() -> Vec<String> {
        split_cc(&std::env::var("CC").unwrap_or_default())
    }

    pub fn command(job: &LinkJob) -> Command {
        let cc = Self::cc();
        let mut cmd = Command::new(&cc[0]);
        cmd.args(&cc[1..]);
        cmd.args(&job.objects)
            .arg(&job.runtime)
            .arg("-o")
            .arg(&job.output);
        if cfg!(target_os = "macos") {
            // Not -lSystem: cc already passes it, and ld warns about the duplicate.
            cmd.args(["-lc", "-lm", "-Wl,-dead_strip"]);
        } else if cfg!(target_os = "linux") {
            if cfg!(target_env = "gnu") {
                cmd.args(["-lgcc_s", "-lutil", "-lrt"]);
            }
            cmd.args(["-lpthread", "-lm", "-ldl", "-lc", "-Wl,--gc-sections"]);
        }
        cmd
    }
}

fn split_cc(cc: &str) -> Vec<String> {
    let words: Vec<String> = cc.split_whitespace().map(str::to_string).collect();
    if words.is_empty() {
        vec!["cc".to_string()]
    } else {
        words
    }
}

impl Linker for SystemCcLinker {
    fn link(&self, job: &LinkJob) -> io::Result<()> {
        let mut cmd = Self::command(job);
        let output = cmd.output().map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("cannot run {}: {e}", cmd.get_program().to_string_lossy()),
            )
        })?;
        if output.status.success() {
            // Not stdout: it would mix into the output of the program pleon runs.
            eprint!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "linker exited with {}\n{}{}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            )))
        }
    }
}

const RUNTIME_LIB: &str = if cfg!(windows) {
    "pleon_runtime.lib"
} else {
    "libpleon_runtime.a"
};

pub fn find_runtime() -> io::Result<PathBuf> {
    find_runtime_from(std::env::var_os("PLEON_RUNTIME"), std::env::current_exe()?)
}

fn find_runtime_from(
    override_path: Option<std::ffi::OsString>,
    exe: PathBuf,
) -> io::Result<PathBuf> {
    if let Some(p) = override_path {
        let p = PathBuf::from(p);
        return if p.is_file() {
            Ok(p)
        } else {
            Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("PLEON_RUNTIME={} is not a file", p.display()),
            ))
        };
    }
    // Not the symlink itself: package managers link bin/ into a versioned prefix.
    let exe = exe.canonicalize().unwrap_or(exe);
    let prefix_lib = exe.ancestors().nth(2).map(|prefix| prefix.join("lib"));
    exe.ancestors()
        .skip(1)
        .take(2)
        .map(Path::to_path_buf)
        .chain(prefix_lib)
        .map(|dir| dir.join(RUNTIME_LIB))
        .find(|p| p.is_file())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "{RUNTIME_LIB} not found next to {}; set PLEON_RUNTIME",
                    exe.display()
                ),
            )
        })
}

pub fn glue_object(build_dir: &Path) -> PathBuf {
    build_dir.join("glue.o")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codegen::{self, OptLevel};
    use crate::mir::tests::puts_sum;
    use crate::mir::{BlockId, Function, Inst, RuntimeFn, Value};
    use crate::types::Repr;
    use smallvec::smallvec;

    // Not find_runtime() alone: `cargo test` never builds the staticlib.
    // Not a path guessed from the test binary: `build.target` and `--profile`
    // move the staticlib into another directory, so ask cargo where it went.
    pub fn test_runtime() -> PathBuf {
        static BUILT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
        BUILT
            .get_or_init(|| {
                let exe = std::env::current_exe().unwrap();
                // Not the nearest: with `build.target`, cargo may tag the
                // per-triple directory too, and building there redoes every dependency.
                let target_dir = exe
                    .ancestors()
                    .filter(|d| d.join("CACHEDIR.TAG").is_file())
                    .last()
                    .expect("test binary is not inside a cargo target directory");
                let mut cmd = Command::new(env!("CARGO"));
                cmd.args([
                    "build",
                    "--lib",
                    "--quiet",
                    "--message-format=json-render-diagnostics",
                    "--target-dir",
                ])
                .arg(target_dir)
                .stderr(std::process::Stdio::inherit());
                if !cfg!(debug_assertions) {
                    cmd.arg("--release");
                }
                let out = cmd.output().unwrap();
                assert!(out.status.success(), "cargo build --lib failed");
                String::from_utf8(out.stdout)
                    .unwrap()
                    .lines()
                    .filter(|line| line.contains("\"compiler-artifact\""))
                    .flat_map(json_strings)
                    .find(|s| s.ends_with(RUNTIME_LIB) && Path::new(s).is_file())
                    .map(PathBuf::from)
                    .expect("cargo did not report the runtime staticlib")
            })
            .clone()
    }

    // Not split on `"`: cargo escapes backslashes in Windows paths.
    fn json_strings(line: &str) -> Vec<String> {
        let mut strings = Vec::new();
        let mut chars = line.chars();
        while let Some(c) = chars.next() {
            if c != '"' {
                continue;
            }
            let mut s = String::new();
            while let Some(c) = chars.next() {
                match c {
                    '"' => break,
                    '\\' => s.extend(chars.next()),
                    c => s.push(c),
                }
            }
            strings.push(s);
        }
        strings
    }

    #[test]
    fn json_strings_unescape_paths() {
        let line = r#"{"filenames":["C:\\t\\a\"b.lib"],"n":1}"#;
        assert_eq!(json_strings(line), ["filenames", "C:\\t\\a\"b.lib", "n"]);
    }

    #[test]
    fn cc_with_arguments_is_split_into_program_and_args() {
        assert_eq!(split_cc("ccache cc"), ["ccache", "cc"]);
        assert_eq!(split_cc("  zig   cc "), ["zig", "cc"]);
        assert_eq!(split_cc(""), ["cc"]);
    }

    fn runtime_layout(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("pleon-layout-{name}-{}", std::process::id()));
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::create_dir_all(root.join("lib")).unwrap();
        root
    }

    #[test]
    fn runtime_is_found_beside_the_executable_or_in_prefix_lib() {
        let root = runtime_layout("found");
        let exe = root.join("bin").join("pleon");
        std::fs::write(&exe, "").unwrap();
        assert!(find_runtime_from(None, exe.clone()).is_err());

        let in_lib = root.join("lib").join(RUNTIME_LIB);
        std::fs::write(&in_lib, "").unwrap();
        assert_eq!(
            find_runtime_from(None, exe.clone())
                .unwrap()
                .canonicalize()
                .unwrap(),
            in_lib.canonicalize().unwrap()
        );

        let beside = root.join("bin").join(RUNTIME_LIB);
        std::fs::write(&beside, "").unwrap();
        assert_eq!(
            find_runtime_from(None, exe)
                .unwrap()
                .canonicalize()
                .unwrap(),
            beside.canonicalize().unwrap()
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn runtime_override_must_be_a_file() {
        let root = runtime_layout("override");
        let exe = root.join("bin").join("pleon");
        let lib = root.join("custom.a");
        std::fs::write(&lib, "").unwrap();
        assert_eq!(
            find_runtime_from(Some(lib.clone().into()), exe.clone()).unwrap(),
            lib
        );
        let err = find_runtime_from(Some(root.join("missing.a").into()), exe).unwrap_err();
        assert!(err.to_string().contains("PLEON_RUNTIME"), "{err}");
        std::fs::remove_dir_all(root).unwrap();
    }

    fn build_and_run(make: impl Fn(&str) -> Function, opt: OptLevel) -> std::process::Output {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("pleon-spike-{n}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let init = codegen::unit_symbol("spike.rb");
        let f = make(&init);
        f.validate().unwrap();
        let unit = dir.join("spike.o");
        let backend = codegen::Codegen::new(opt).unwrap();
        backend.emit_unit(&[f], &unit).unwrap();
        let glue = glue_object(&dir);
        backend.emit_glue(&[init], &glue).unwrap();
        let job = LinkJob {
            objects: vec![unit, glue],
            runtime: test_runtime(),
            output: dir.join("spike"),
        };
        SystemCcLinker.link(&job).unwrap();
        let out = Command::new(&job.output).output().unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        out
    }

    fn puts_op(
        op: fn(Value, Value, Value, BlockId) -> Inst,
        a: i64,
        b: i64,
    ) -> impl Fn(&str) -> Function {
        move |name| {
            let mut f = puts_sum(name, a, b);
            let Inst::IAddOvf { dst, a, b, on_ovf } = f.blocks[0].insts[2].clone() else {
                unreachable!()
            };
            f.blocks[0].insts[2] = op(dst, a, b, on_ovf);
            f
        }
    }

    fn sub(dst: Value, a: Value, b: Value, on_ovf: BlockId) -> Inst {
        Inst::ISubOvf { dst, a, b, on_ovf }
    }

    fn mul(dst: Value, a: Value, b: Value, on_ovf: BlockId) -> Inst {
        Inst::IMulOvf { dst, a, b, on_ovf }
    }

    fn add(dst: Value, a: Value, b: Value, on_ovf: BlockId) -> Inst {
        Inst::IAddOvf { dst, a, b, on_ovf }
    }

    // Sums n + (n-1) + ... + 1 through a loop whose header carries two phis.
    fn puts_countdown_sum(name: &str, n: i64) -> Function {
        let mut f = Function::new(name);
        let (head, done, ovf) = (f.new_block(), f.new_block(), f.new_block());
        let [start, zero, one] = [n, 0, 1].map(|_| f.new_value(Repr::I64));
        let [i, acc, acc2, i2, result] = [(); 5].map(|_| f.new_value(Repr::I64));
        f.block_mut(head).params = smallvec![i, acc];
        f.block_mut(done).params = smallvec![result];
        f.blocks[0].insts = vec![
            Inst::ConstInt { dst: start, val: n },
            Inst::ConstInt { dst: zero, val: 0 },
            Inst::ConstInt { dst: one, val: 1 },
            Inst::Jump {
                target: head,
                args: smallvec![start, zero],
            },
        ];
        f.block_mut(head).insts = vec![
            Inst::IAddOvf {
                dst: acc2,
                a: acc,
                b: i,
                on_ovf: ovf,
            },
            Inst::ISubOvf {
                dst: i2,
                a: i,
                b: one,
                on_ovf: ovf,
            },
            Inst::Branch {
                cond: i2,
                then_: Box::new((head, smallvec![i2, acc2])),
                else_: Box::new((done, smallvec![acc2])),
            },
        ];
        f.block_mut(done).insts = vec![
            Inst::CallRuntime {
                dst: None,
                func: RuntimeFn::PutsI64,
                args: smallvec![result],
            },
            Inst::Return { value: None },
        ];
        f.block_mut(ovf).insts = vec![
            Inst::CallRuntime {
                dst: None,
                func: RuntimeFn::IntegerOverflow,
                args: smallvec![],
            },
            Inst::Unreachable,
        ];
        f
    }

    const BOTH: [OptLevel; 2] = [OptLevel::Debug, OptLevel::Release];

    fn assert_prints(make: impl Fn(&str) -> Function, expected: &str) {
        for opt in BOTH {
            let out = build_and_run(&make, opt);
            assert!(out.status.success(), "{opt:?}: {out:?}");
            assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{opt:?}");
        }
    }

    fn assert_overflows(make: impl Fn(&str) -> Function) {
        for opt in BOTH {
            let out = build_and_run(&make, opt);
            assert_eq!(out.status.code(), Some(1), "{opt:?}: {out:?}");
            assert_eq!(out.stdout, b"", "{opt:?}");
            assert_eq!(
                String::from_utf8_lossy(&out.stderr),
                "RangeError: integer overflow\n",
                "{opt:?}"
            );
        }
    }

    #[test]
    fn puts_sum_prints() {
        assert_prints(puts_op(add, 1, 2), "3\n");
    }

    #[test]
    fn sub_and_mul_print() {
        assert_prints(puts_op(sub, 1, 3), "-2\n");
        assert_prints(puts_op(mul, -4, 5), "-20\n");
    }

    #[test]
    fn overflow_raises() {
        assert_overflows(puts_op(add, i64::MAX, 1));
    }

    #[test]
    fn sub_and_mul_overflow_raise() {
        assert_overflows(puts_op(sub, i64::MIN, 1));
        assert_overflows(puts_op(mul, i64::MAX, 2));
    }

    #[test]
    fn loop_carries_values_through_block_params() {
        assert_prints(|name| puts_countdown_sum(name, 5), "15\n");
    }

    #[test]
    fn overflow_inside_a_loop_raises() {
        assert_overflows(|name| {
            let mut f = puts_countdown_sum(name, 5);
            let Inst::ConstInt { dst, .. } = f.blocks[0].insts[1] else {
                unreachable!()
            };
            f.blocks[0].insts[1] = Inst::ConstInt {
                dst,
                val: i64::MAX - 10,
            };
            f
        });
    }

    #[test]
    fn programs_print_what_their_snapshots_say() {
        use crate::{check, expect, front, mir};
        for ext in ["stdout", "stderr"] {
            expect::assert_no_orphans("tests/programs", ext);
        }
        for rb in expect::files("tests/programs", "rb") {
            let path = expect::rel(&rb);
            let src = std::fs::read(&rb).unwrap();
            let unit = front::parse(&path, &src).unwrap();
            let checked = check::check_unit(&unit).unwrap_or_else(|d| panic!("{path}: {d:?}"));
            let stdout = std::fs::read_to_string(rb.with_extension("stdout")).unwrap();
            let stderr = std::fs::read_to_string(rb.with_extension("stderr")).ok();
            for opt in BOTH {
                let out = build_and_run(|name| mir::lower_unit(&unit, &checked, name), opt);
                let what = format!("{path} {opt:?}");
                assert_eq!(String::from_utf8_lossy(&out.stdout), stdout, "{what}");
                assert_eq!(
                    String::from_utf8_lossy(&out.stderr),
                    stderr.as_deref().unwrap_or(""),
                    "{what}"
                );
                assert_eq!(out.status.code(), Some(stderr.is_some().into()), "{what}");
            }
        }
    }
}
