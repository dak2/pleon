use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

// Not relying on the runtime next to `pleon`: `cargo test` never copies the
// staticlib into `target/<profile>/`.
fn pleon(dir: &Path) -> Command {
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
    cmd.current_dir(dir);
    cmd
}

struct Project {
    dir: PathBuf,
    release: bool,
    stress: bool,
}

impl Project {
    fn new(name: &str, release: bool) -> Self {
        let dir = std::env::temp_dir().join(format!("pleon-inc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sig")).unwrap();
        let p = Project {
            dir,
            release,
            stress: false,
        };
        p.write("pleon.toml", "[package]\nentry = \"main.rb\"\n");
        p.write(
            "sig/app.rbs",
            "class Counter\n  @n: Integer\n  def initialize: (Integer n) -> void\n  \
             def value: () -> Integer\n  def double: () -> Integer\nend\n\n\
             class Object\n  def wrap: [T] (T value) -> Array[T]\nend\n",
        );
        p.write(
            "a.rb",
            "class Counter\n  def initialize(n)\n    @n = n\n  end\n\n  \
             def value\n    @n + 1\n  end\n\n  def double\n    @n * 2\n  end\nend\n",
        );
        p.write("b.rb", "def wrap(value)\n  [value]\nend\n");
        p.write(
            "main.rb",
            "require_relative \"a\"\nrequire_relative \"b\"\n\n\
             c = Counter.new(1)\nputs c.value\nputs wrap(1).size\n",
        );
        p
    }

    fn write(&self, rel: &str, text: &str) {
        std::fs::write(self.dir.join(rel), text).unwrap();
    }

    fn edit(&self, rel: &str, from: &str, to: &str) {
        let text = std::fs::read_to_string(self.dir.join(rel)).unwrap();
        assert!(text.contains(from), "{rel} has no {from:?}");
        self.write(rel, &text.replacen(from, to, 1));
    }

    fn obj_dir(&self) -> PathBuf {
        let profile = if self.release { "release" } else { "debug" };
        self.dir.join(".pleon-cache").join(profile).join("obj")
    }

    fn build(&self) -> Vec<String> {
        let mut cmd = pleon(&self.dir);
        cmd.args(["build", "-o", "app"]).env("PLEON_CACHE_LOG", "1");
        if self.release {
            cmd.arg("--release");
        }
        let out = cmd.output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        let mut compiled: Vec<String> = (err.lines())
            .filter_map(|l| l.strip_prefix("compile "))
            .map(String::from)
            .collect();
        compiled.sort();
        let logged = err.lines().filter(|l| l.starts_with("reuse ")).count();
        assert_eq!(compiled.len() + logged, self.units().len(), "{err}");
        compiled
    }

    fn units(&self) -> Vec<String> {
        let mut units: Vec<String> = std::fs::read_dir(&self.dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".rb"))
            .collect();
        units.sort();
        units
    }

    fn run(&self) -> String {
        let mut cmd = Command::new(self.dir.join("app"));
        if self.stress {
            cmd.env("PLEON_GC_STRESS", "1");
        }
        let out = cmd.output().unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap()
    }

    fn objects(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut out = BTreeMap::new();
        let root = self.obj_dir();
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(dir).unwrap() {
                let path = e.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "o") {
                    let rel = path.strip_prefix(&root).unwrap().to_path_buf();
                    out.insert(rel, std::fs::read(&path).unwrap());
                }
            }
        }
        out
    }

    // Not a separate copy of the project: required files' backtrace sites
    // name absolute paths, so a clean build must happen in the same place.
    fn assert_matches_clean_build(&self, expected: &str) {
        assert_eq!(self.run(), expected);
        let cached = self.objects();
        std::fs::remove_dir_all(self.dir.join(".pleon-cache")).unwrap();
        assert_eq!(self.build(), self.units());
        assert_eq!(self.run(), expected);
        let clean = self.objects();
        assert_eq!(
            cached.keys().collect::<Vec<_>>(),
            clean.keys().collect::<Vec<_>>()
        );
        for (rel, bytes) in &cached {
            assert!(
                *bytes == clean[rel],
                "{} differs from a clean build",
                rel.display()
            );
        }
    }

    fn step(&self, expect_compiled: &[&str], expected_output: &str) {
        let mut want: Vec<String> = expect_compiled.iter().map(|s| s.to_string()).collect();
        want.sort();
        assert_eq!(self.build(), want);
        self.assert_matches_clean_build(expected_output);
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn edits(release: bool) {
    let name = if release { "release" } else { "debug" };
    let p = Project::new(name, release);
    let all: Vec<String> = p.units();
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    p.step(&all, "2\n1\n");
    p.step(&[], "2\n1\n");

    p.edit("a.rb", "@n + 1", "@n + 5");
    p.step(&["a.rb"], "6\n1\n");

    p.edit("main.rb", "puts c.value\n", "puts c.value\nputs c.double\n");
    p.step(&["a.rb", "main.rb"], "6\n2\n1\n");

    p.edit(
        "main.rb",
        "puts wrap(1).size\n",
        "puts wrap(1).size\nputs wrap(\"s\").size\n",
    );
    p.step(&["b.rb", "main.rb"], "6\n2\n1\n1\n");

    p.edit(
        "sig/app.rbs",
        "class Object\n",
        "class Unused\nend\n\nclass Object\n",
    );
    p.step(&all, "6\n2\n1\n1\n");

    p.edit(
        "main.rb",
        "c = Counter.new(1)\n",
        "begin\n  raise ArgumentError, \"x\"\nrescue ArgumentError\n  puts 0\nend\n\
         c = Counter.new(1)\n",
    );
    p.step(&all, "0\n6\n2\n1\n1\n");
}

#[test]
fn rebuilds_only_units_whose_inputs_changed() {
    edits(false);
}

#[test]
fn rebuilds_only_units_whose_inputs_changed_in_release() {
    edits(true);
}

#[test]
fn reused_objects_survive_gc_stress() {
    let mut p = Project::new("stress", false);
    p.stress = true;
    p.build();
    p.edit("a.rb", "@n + 1", "@n + 3");
    assert_eq!(p.build(), ["a.rb"]);
    p.assert_matches_clean_build("4\n1\n");
}

#[test]
fn a_tampered_object_is_rebuilt() {
    let p = Project::new("tamper", false);
    p.build();
    std::fs::write(p.obj_dir().join("a.rb.o"), b"junk").unwrap();
    assert_eq!(p.build(), ["a.rb"]);
    p.assert_matches_clean_build("2\n1\n");
}

#[test]
fn a_new_in_another_unit_that_widens_an_ivar_rebuilds_its_class() {
    let p = Project::new("ivar", true);
    p.edit("main.rb", "puts c.value\n", "puts c.value\nputs c.double\n");
    p.build();
    p.edit(
        "main.rb",
        "Counter.new(1)",
        "Counter.new(4611686018427387903)",
    );
    assert_eq!(p.build(), ["a.rb", "main.rb"]);
    p.assert_matches_clean_build("4611686018427387904\n9223372036854775806\n1\n");
}

#[test]
fn an_edit_that_needs_ivar_narrowing_rebuilds_other_units() {
    let p = Project::new("narrow", false);
    for f in ["a.rb", "b.rb"] {
        std::fs::remove_file(p.dir.join(f)).unwrap();
    }
    p.write(
        "sig/app.rbs",
        "class Opt\n  @x: Integer?\n  def initialize: (Integer? x) -> void\n  \
         def peek: () -> Integer?\nend\n\n\
         class Mask\n  @m: Integer?\n  def initialize: (Integer? m) -> void\n  \
         def low: () -> Integer?\nend\n",
    );
    p.write(
        "lib.rb",
        "class Opt\n  def initialize(x)\n    @x = x\n  end\n\n  def peek\n    \
         if @x\n      y = @x\n      return y\n    end\n    nil\n  end\nend\n",
    );
    p.write(
        "main.rb",
        "require_relative \"lib\"\n\nclass Mask\n  def initialize(m)\n    @m = m\n  end\n\n  \
         def low\n    nil\n  end\nend\n\np Opt.new(3).peek\np Mask.new(3).low\n",
    );
    p.build();
    assert_eq!(p.run(), "3\nnil\n");
    p.edit(
        "main.rb",
        "    nil\n",
        "    if @m\n      return @m & 1\n    end\n    nil\n",
    );
    assert_eq!(p.build(), ["lib.rb", "main.rb"]);
    p.assert_matches_clean_build("3\n1\n");
}

#[test]
fn a_late_ivar_read_through_a_superclass_in_another_unit_raises() {
    let p = Project::new("late", false);
    for f in ["a.rb", "b.rb"] {
        std::fs::remove_file(p.dir.join(f)).unwrap();
    }
    p.write(
        "sig/app.rbs",
        "class P\n  @total: Integer\n  attr_accessor total: Integer\n  \
         def self.bump: (S s) -> void\nend\n\nclass S < P\nend\n",
    );
    p.write(
        "lib.rb",
        "class P\n  attr_accessor :total\n\n  def self.bump(s)\n    s.total += 1\n  end\nend\n",
    );
    p.write(
        "main.rb",
        "require_relative \"lib\"\n\nclass S < P\nend\n\ns = S.new\nbegin\n  P.bump(s)\n\
         rescue NoMethodError => e\n  puts e.message\nend\n",
    );
    p.build();
    assert_eq!(p.run(), "undefined method '+' for nil\n");
}
