//! Runtime linked into every executable Hercynite produces.
//!
//! Only the foundations live in Rust (GC, String/Array/Hash primitives,
//! exceptions, I/O). Most of the core library (`Enumerable`, `Comparable`, ...)
//! is written in RBS-typed Ruby and compiled by Hercynite itself.
//!
//! Every symbol called from generated code uses the C ABI.

use std::io::Write;

/// Called once before any unit initializer.
#[unsafe(no_mangle)]
pub extern "C" fn hercynite_rt_init() {}

/// `puts` for an Integer. Temporary helper for the M0 vertical slice.
#[unsafe(no_mangle)]
pub extern "C" fn hercynite_rt_puts_i64(value: i64) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{value}");
}

/// Raised when an Integer operation overflows 64 bits (soundness rule S5).
#[unsafe(no_mangle)]
pub extern "C" fn hercynite_rt_integer_overflow() -> ! {
    eprintln!("RangeError: integer overflow");
    std::process::exit(1);
}
