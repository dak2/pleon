use std::sync::OnceLock;
use std::time::{Duration, Instant};

// Not a CLI flag: stage timings are for compiler work, not users.
pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("PLEON_TIME").is_some_and(|v| !v.is_empty() && v != "0"))
}

pub fn stage<T>(name: &str, f: impl FnOnce() -> T) -> T {
    if !enabled() {
        return f();
    }
    let start = Instant::now();
    let out = f();
    print(name, start.elapsed());
    out
}

// Not via `stage`: per-unit codegen runs on worker threads and is reported
// after they join, so lines do not interleave.
pub fn timed<T>(f: impl FnOnce() -> T) -> (T, Duration) {
    if !enabled() {
        return (f(), Duration::ZERO);
    }
    let start = Instant::now();
    let out = f();
    (out, start.elapsed())
}

pub fn print(name: &str, d: Duration) {
    eprintln!("pleon-time {:>9.3} ms  {name}", d.as_secs_f64() * 1e3);
}
