use std::path::{Path, PathBuf};

use serde::Deserialize;

pub const FILE: &str = "pleon.toml";

// Not every key of the design's manifest: `[dependencies]` waits for packages,
// and an unknown key is more likely a typo than something to ignore.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    #[serde(default)]
    package: Package,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Package {
    name: Option<String>,
    version: Option<String>,
    entry: Option<PathBuf>,
    sig: Option<PathBuf>,
    #[serde(rename = "int-overflow")]
    int_overflow: Option<IntOverflow>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum IntOverflow {
    #[default]
    Raise,
    Promote,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub name: Option<String>,
    pub entry: Option<PathBuf>,
    pub sig: PathBuf,
    pub int_overflow: IntOverflow,
}

impl Default for Manifest {
    fn default() -> Self {
        Manifest {
            name: None,
            entry: None,
            sig: PathBuf::from("sig"),
            int_overflow: IntOverflow::Raise,
        }
    }
}

pub fn read(root: &Path) -> Result<Manifest, String> {
    let path = root.join(FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Manifest::default()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    parse(&text).map_err(|e| match e.at {
        Some((line, col)) => format!("{}:{line}:{col}: {}", path.display(), e.message),
        None => format!("{}: {}", path.display(), e.message),
    })
}

#[derive(Debug)]
struct ParseError {
    at: Option<(usize, usize)>,
    message: String,
}

impl From<String> for ParseError {
    fn from(message: String) -> Self {
        ParseError { at: None, message }
    }
}

fn line_col(text: &str, offset: usize) -> (usize, usize) {
    let before = &text[..offset.min(text.len())];
    let line = before.matches('\n').count() + 1;
    let col = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
    (line, col)
}

fn parse(text: &str) -> Result<Manifest, ParseError> {
    let raw: Raw = toml::from_str(text).map_err(|e| ParseError {
        at: e.span().map(|r| line_col(text, r.start)),
        message: e.message().to_string(),
    })?;
    let Package {
        name,
        version: _,
        entry,
        sig,
        int_overflow,
    } = raw.package;
    if let Some(n) = name.as_deref().filter(|n| !is_name(n)) {
        return Err(format!("package name `{n}` must be letters, digits, `-` or `_`").into());
    }
    for p in entry.iter().chain(&sig) {
        // Not allowed outside the root: the cache keys files by their path in it.
        if p.is_absolute() || p.components().any(|c| c == std::path::Component::ParentDir) {
            return Err(format!("`{}` must be a path inside the project", p.display()).into());
        }
    }
    Ok(Manifest {
        name,
        entry,
        sig: sig.unwrap_or_else(|| PathBuf::from("sig")),
        int_overflow: int_overflow.unwrap_or_default(),
    })
}

fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

// Not the cwd alone: like Cargo, a command run in a subdirectory finds the
// project above it.
pub fn find_root(from: &Path) -> Option<PathBuf> {
    from.ancestors()
        .find(|d| d.join(FILE).is_file())
        .map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_manifest_uses_defaults() {
        assert_eq!(parse("").unwrap(), Manifest::default());
    }

    #[test]
    fn package_keys_are_read() {
        let m = parse(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nentry = \"bin/app.rb\"\nsig = \"types\"\n",
        )
        .unwrap();
        assert_eq!(m.name.as_deref(), Some("app"));
        assert_eq!(m.entry, Some(PathBuf::from("bin/app.rb")));
        assert_eq!(m.sig, PathBuf::from("types"));
        assert_eq!(m.int_overflow, IntOverflow::Raise);
        let m = parse("[package]\nint-overflow = \"promote\"\n").unwrap();
        assert_eq!(m.int_overflow, IntOverflow::Promote);
        assert!(parse("[package]\nint-overflow = \"wrap\"\n").is_err());
    }

    #[test]
    fn unknown_keys_and_bad_values_are_errors() {
        assert!(parse("[package]\nentyr = \"a.rb\"\n").is_err());
        assert!(parse("[dependencies]\nansi = \"1.0\"\n").is_err());
        assert!(parse("[package]\nname = \"my app\"\n").is_err());
        assert!(parse("[package]\nentry = \"../a.rb\"\n").is_err());
        assert!(parse("[package]\nsig = \"/etc\"\n").is_err());
    }
}
