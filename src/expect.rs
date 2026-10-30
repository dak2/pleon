use std::path::{Path, PathBuf};

pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

pub fn files(dir: &str, ext: &str) -> Vec<PathBuf> {
    let mut v: Vec<_> = std::fs::read_dir(root().join(dir))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == ext))
        .collect();
    v.sort();
    v
}

pub fn rel(path: &Path) -> String {
    path.strip_prefix(root())
        .unwrap()
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

pub fn assert_expect(path: &Path, actual: &str) -> Result<(), String> {
    if std::env::var_os("UPDATE_EXPECT").is_some() {
        std::fs::write(path, actual).unwrap();
        return Ok(());
    }
    let expected = std::fs::read_to_string(path)
        .map_err(|_| format!("missing {}; run with UPDATE_EXPECT=1", path.display()))?;
    if actual == expected {
        return Ok(());
    }
    Err(format!(
        "{} differs; run with UPDATE_EXPECT=1\n--- expected\n{expected}--- actual\n{actual}",
        path.display()
    ))
}

pub fn assert_no_orphans(dir: &str, ext: &str) {
    let orphans: Vec<_> = files(dir, ext)
        .into_iter()
        .filter(|p| !p.with_extension("rb").is_file())
        .map(|p| rel(&p))
        .collect();
    assert!(orphans.is_empty(), "no .rb for {orphans:?}");
}
