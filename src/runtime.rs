use std::io::{BufWriter, Stdout, Write};
use std::sync::Mutex;

// Not std's stdout: it is line-buffered even when piped, so every `puts`
// would be a write syscall. The generated `main` never goes through Rust's
// runtime, so nothing flushes this on exit except `pleon_rt_shutdown`.
static STDOUT: Mutex<Option<BufWriter<Stdout>>> = Mutex::new(None);

fn with_stdout(f: impl FnOnce(&mut BufWriter<Stdout>)) {
    let mut guard = STDOUT.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(|| BufWriter::new(std::io::stdout())));
}

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_init() {}

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_shutdown() {
    with_stdout(|out| {
        let _ = out.flush();
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_puts_i64(value: i64) {
    let mut buf = itoa::Buffer::new();
    let digits = buf.format(value).as_bytes();
    let mut line = [0u8; 21];
    line[..digits.len()].copy_from_slice(digits);
    line[digits.len()] = b'\n';
    let line = &line[..=digits.len()];
    with_stdout(|out| {
        let _ = out.write_all(line);
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_puts_bool(value: u8) {
    with_stdout(|out| {
        let _ = out.write_all(if value != 0 { b"true\n" } else { b"false\n" });
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_zero_division() -> ! {
    pleon_rt_shutdown();
    eprintln!("ZeroDivisionError: divided by 0");
    std::process::exit(1);
}

#[unsafe(no_mangle)]
pub extern "C" fn pleon_rt_integer_overflow() -> ! {
    pleon_rt_shutdown();
    eprintln!("RangeError: integer overflow");
    std::process::exit(1);
}
