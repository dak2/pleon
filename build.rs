use std::time::{SystemTime, UNIX_EPOCH};

// Not the crate version alone: object caches written by one compiler build
// must miss for any other, and the version stays the same across edits.
fn main() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    println!("cargo:rustc-env=PLEON_BUILD_ID={version}+{nanos}");
    for path in ["build.rs", "src", "core", "Cargo.toml", "Cargo.lock"] {
        println!("cargo:rerun-if-changed={path}");
    }
}
