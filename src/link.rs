use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Inputs to one link step.
#[derive(Debug, Clone)]
pub struct LinkJob {
    pub objects: Vec<PathBuf>,
    pub runtime: PathBuf,
    pub output: PathBuf,
}

pub trait Linker {
    fn link(&self, job: &LinkJob) -> io::Result<()>;
}

/// Links with whatever `cc` is on PATH (or `$CC`).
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

/// Path of the glue unit's object file inside a build directory.
pub fn glue_object(build_dir: &Path) -> PathBuf {
    build_dir.join("glue.o")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codegen::{self, OptLevel};
    use crate::mir::tests::puts_sum;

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

    fn build_and_run(a: i64, b: i64, opt: OptLevel) -> std::process::Output {
        let dir = std::env::temp_dir().join(format!(
            "pleon-spike-{a}-{b}-{opt:?}-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let init = codegen::unit_symbol("spike.rb");
        let f = puts_sum(&init, a, b);
        f.validate().unwrap();
        let unit = dir.join("spike.o");
        std::fs::write(&unit, codegen::emit_unit(&[f], opt).unwrap()).unwrap();
        let glue = glue_object(&dir);
        std::fs::write(&glue, codegen::emit_glue(&[init], opt).unwrap()).unwrap();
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

    #[test]
    fn puts_sum_prints() {
        for opt in [OptLevel::Debug, OptLevel::Release] {
            let out = build_and_run(1, 2, opt);
            assert!(out.status.success(), "{opt:?}: {out:?}");
            assert_eq!(String::from_utf8_lossy(&out.stdout), "3\n");
        }
    }

    #[test]
    fn overflow_raises() {
        for opt in [OptLevel::Debug, OptLevel::Release] {
            let out = build_and_run(i64::MAX, 1, opt);
            assert_eq!(out.status.code(), Some(1), "{opt:?}: {out:?}");
            assert_eq!(out.stdout, b"");
            assert_eq!(
                String::from_utf8_lossy(&out.stderr),
                "RangeError: integer overflow\n"
            );
        }
    }
}
