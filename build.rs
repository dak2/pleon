use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

// Not the crate version alone: object caches written by one compiler build
// must miss for any other, and the version stays the same across edits.
fn main() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    println!("cargo:rustc-env=PLEON_BUILD_ID={version}+{nanos}");
    // Not all of vendor/rbs: Cargo would stat the whole ruby/rbs checkout.
    for path in [
        "build.rs",
        "src",
        "abi",
        "runtime",
        "vendor/rbs/core",
        "Cargo.toml",
        "Cargo.lock",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
    rbs_core();
}

// Not parsed by the compiler at load: the index holds each declaration's
// text and superclass, found by name.
fn rbs_core() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("vendor/rbs/core");
    assert!(
        root.is_dir(),
        "vendor/rbs is empty; run `git submodule update --init`"
    );
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let mut files = Vec::new();
    collect(&root, &mut files);
    files.sort();
    let mut out = String::from("pub static FILES: &[(&str, &str)] = &[\n");
    let mut decls = Vec::new();
    for (i, path) in files.iter().enumerate() {
        let rel = (path.strip_prefix(&root).unwrap().components())
            .map(|c| c.as_os_str().to_str().unwrap())
            .collect::<Vec<_>>()
            .join("/");
        let rel = rel.as_str();
        let text = without_comments(&std::fs::read_to_string(path).unwrap());
        let dest = out_dir.join("rbs-core").join(rel);
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::write(&dest, &text).unwrap();
        writeln!(
            out,
            "    ({rel:?}, include_str!({:?})),",
            dest.to_str().unwrap()
        )
        .unwrap();
        index(&text, i, &mut decls);
    }
    out.push_str("];\n\n");
    decls.sort_by(|a, b| (&a.name, a.file, a.start).cmp(&(&b.name, b.file, b.start)));
    out.push_str("// (name, file, start, end, line, superclass), by name.\n");
    out.push_str("pub static DECLS: &[(&str, u16, u32, u32, u32, &str)] = &[\n");
    for d in decls {
        let Decl {
            name,
            file,
            start,
            end,
            line,
            superclass,
        } = d;
        writeln!(
            out,
            "    ({name:?}, {file}, {start}, {end}, {line}, {superclass:?}),"
        )
        .unwrap();
    }
    out.push_str("];\n");
    let dest = out_dir.join("rbs_core.rs");
    std::fs::write(dest, out).unwrap();
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(&path, out);
        } else if path.extension().is_some_and(|e| e == "rbs") {
            out.push(path);
        }
    }
}

struct Decl {
    name: String,
    file: usize,
    start: usize,
    end: usize,
    line: usize,
    superclass: String,
}

// Not an RBS parse: a class, module or interface starts at the indent its
// `end` closes at, and declarations nest two spaces deep.
fn index(text: &str, file: usize, decls: &mut Vec<Decl>) {
    let mut open: Vec<(usize, Decl)> = Vec::new();
    let mut at = 0;
    for (n, line) in text.split_inclusive('\n').enumerate() {
        let start = at;
        at += line.len();
        let indent = line.len() - line.trim_start().len();
        let plain = without_params(line);
        let words: Vec<&str> = plain.split_whitespace().collect();
        match words[..] {
            ["end"] if open.last().is_some_and(|(i, _)| *i == indent) => {
                let (_, mut d) = open.pop().unwrap();
                d.end = at;
                decls.push(d);
            }
            ["class" | "module" | "interface", name, ref rest @ ..] if indent <= 2 => {
                let outer = open.iter().map(|(_, d)| d.name.as_str());
                let own = name;
                let name = outer.chain([own]).collect::<Vec<_>>().join("::");
                let decl = Decl {
                    name,
                    file,
                    start,
                    end: at,
                    line: n + 1,
                    superclass: match rest {
                        ["<", sup, ..] => sup.to_string(),
                        _ => String::new(),
                    },
                };
                match rest.first() {
                    Some(&"=") => decls.push(decl),
                    _ => open.push((indent, decl)),
                }
            }
            _ => {}
        }
    }
    assert!(
        open.is_empty(),
        "unclosed declaration in rbs-core file {file}"
    );
}

// Not split on spaces as is: `KeyError[K, R]` holds one.
fn without_params(line: &str) -> String {
    let mut depth = 0;
    line.chars()
        .filter(|&c| {
            match c {
                '[' => depth += 1,
                ']' => depth -= 1,
                _ => return depth == 0,
            }
            false
        })
        .collect()
}

// Not deleted: comment lines become empty, so line numbers match upstream,
// and the CRuby rdoc text stays out of the binary.
fn without_comments(text: &str) -> String {
    text.split_inclusive('\n')
        .map(|line| match line.trim_start().starts_with('#') {
            true => {
                if line.ends_with('\n') {
                    "\n"
                } else {
                    ""
                }
            }
            false => line,
        })
        .collect()
}
