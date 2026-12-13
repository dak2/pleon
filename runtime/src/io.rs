use core::cell::UnsafeCell;

use pleon_abi::IO_STATE_OFFSET;
use pleon_abi::exc::{
    KIND_ARGUMENT, KIND_EACCES, KIND_EISDIR, KIND_ENOENT, KIND_IO, KIND_SYSTEM_CALL,
};

use crate::exc::raise_kind;
use crate::prelude::*;
use crate::{Header, NativeFrame, RString, Site, StringObj};

const BUF_CAP: usize = 8192;
const READ: u8 = 1;
const WRITE: u8 = 2;

struct IoState {
    fd: libc::c_int,
    mode: u8,
    wbuf: Vec<u8>,
    rbuf: Vec<u8>,
    rpos: usize,
    eof: bool,
}

impl IoState {
    fn flush(&mut self) {
        if !self.wbuf.is_empty() {
            crate::write_fd(self.fd, &self.wbuf);
            self.wbuf.clear();
        }
    }

    // Not CRuby's read buffer kept: a write lands where the program has read to.
    fn drop_read_ahead(&mut self) {
        let unread = self.rbuf.len() - self.rpos;
        if unread > 0 {
            // SAFETY: `lseek` only moves the offset of an fd this state owns.
            unsafe { libc::lseek(self.fd, -(unread as libc::off_t), libc::SEEK_CUR) };
        }
        self.rbuf.clear();
        self.rpos = 0;
        self.eof = false;
    }

    fn write(&mut self, bytes: &[u8]) {
        if self.mode & READ != 0 && self.rpos < self.rbuf.len() {
            self.drop_read_ahead();
        }
        if bytes.len() > BUF_CAP - self.wbuf.len() {
            self.flush();
            if bytes.len() >= BUF_CAP {
                crate::write_fd(self.fd, bytes);
                return;
            }
        }
        self.wbuf.extend_from_slice(bytes);
    }

    fn fill(&mut self) -> bool {
        if self.eof {
            return false;
        }
        self.rbuf.drain(..self.rpos);
        self.rpos = 0;
        self.rbuf.reserve(BUF_CAP);
        let start = self.rbuf.len();
        let n = loop {
            // SAFETY: the spare tail of `rbuf` is valid for `BUF_CAP` bytes.
            let n =
                unsafe { libc::read(self.fd, self.rbuf.as_mut_ptr().add(start).cast(), BUF_CAP) };
            if n >= 0 || crate::errno() != libc::EINTR {
                break n;
            }
        };
        let n = usize::try_from(n).unwrap_or(0);
        // SAFETY: `read` initialized `n` bytes past `start`.
        unsafe { self.rbuf.set_len(start + n) };
        self.eof = n == 0;
        n > 0
    }

    fn line(&mut self) -> Option<&[u8]> {
        let mut scanned = 0;
        loop {
            let pending = &self.rbuf[self.rpos + scanned..];
            if let Some(i) = memchr(b'\n', pending) {
                let start = self.rpos;
                self.rpos += scanned + i + 1;
                return Some(&self.rbuf[start..self.rpos]);
            }
            scanned = self.rbuf.len() - self.rpos;
            if !self.fill() {
                break;
            }
        }
        if self.rpos == self.rbuf.len() {
            return None;
        }
        let start = self.rpos;
        self.rpos = self.rbuf.len();
        Some(&self.rbuf[start..])
    }
}

fn memchr(byte: u8, hay: &[u8]) -> Option<usize> {
    hay.iter().position(|&b| b == byte)
}

struct OpenList(UnsafeCell<Vec<*mut IoState>>);

// Not a lock: generated programs are single-threaded.
unsafe impl Sync for OpenList {}

// Not closed by the collector: a File opened without a block may never be
// closed, and CRuby still flushes it at exit.
static OPEN: OpenList = OpenList(UnsafeCell::new(Vec::new()));

fn open_list() -> &'static mut Vec<*mut IoState> {
    // SAFETY: single-threaded, and no caller holds the list across a call.
    unsafe { &mut *OPEN.0.get() }
}

pub(crate) fn flush_open_files() {
    for &state in open_list().iter() {
        // SAFETY: the list holds only states not yet closed.
        unsafe { (*state).flush() };
    }
}

unsafe fn state_slot(io: *mut Header) -> *mut *mut IoState {
    unsafe { io.cast::<u8>().add(IO_STATE_OFFSET as usize).cast() }
}

/// # Safety
/// `io` must be a live File, `path` and `mode` live strings; `site` and
/// `frame` as for `crate::raise_at`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_file_open(
    io: *mut Header,
    path: *const RString,
    mode: *const RString,
    site: *const Site,
    frame: *const NativeFrame,
) {
    let (path, mode) = unsafe { (RString::bytes(path), RString::bytes(mode)) };
    let (flags, access) = match mode {
        b"r" | b"rb" => (libc::O_RDONLY, READ),
        b"w" | b"wb" => (libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC, WRITE),
        b"a" | b"ab" => (libc::O_WRONLY | libc::O_CREAT | libc::O_APPEND, WRITE),
        b"r+" | b"rb+" | b"r+b" => (libc::O_RDWR, READ | WRITE),
        b"w+" | b"wb+" | b"w+b" => (libc::O_RDWR | libc::O_CREAT | libc::O_TRUNC, READ | WRITE),
        b"a+" | b"ab+" | b"a+b" => (libc::O_RDWR | libc::O_CREAT | libc::O_APPEND, READ | WRITE),
        _ => {
            let shown = String::from_utf8_lossy(mode);
            let msg = format_args!("invalid access mode {shown}");
            return unsafe { raise_kind(site, frame, KIND_ARGUMENT, msg) };
        }
    };
    let Some(c_path) = c_string(path) else {
        let msg = format_args!("string contains null byte");
        return unsafe { raise_kind(site, frame, KIND_ARGUMENT, msg) };
    };
    let fd = loop {
        // SAFETY: `c_path` is NUL-terminated.
        let fd = unsafe { libc::open(c_path.as_ptr().cast(), flags | libc::O_CLOEXEC, 0o666) };
        if fd >= 0 || crate::errno() != libc::EINTR {
            break fd;
        }
    };
    if fd < 0 {
        return unsafe { raise_errno(site, frame, "rb_sysopen", path) };
    }
    let state = Box::into_raw(Box::new(IoState {
        fd,
        mode: access,
        wbuf: Vec::with_capacity(if access & WRITE != 0 { BUF_CAP } else { 0 }),
        rbuf: Vec::with_capacity(if access & READ != 0 { BUF_CAP } else { 0 }),
        rpos: 0,
        eof: false,
    }));
    open_list().push(state);
    unsafe { *state_slot(io) = state };
}

fn c_string(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.contains(&0) {
        return None;
    }
    let mut c = Vec::with_capacity(bytes.len() + 1);
    c.extend_from_slice(bytes);
    c.push(0);
    Some(c)
}

// Not every errno's class: the rest raise SystemCallError with the same message.
unsafe fn raise_errno(site: *const Site, frame: *const NativeFrame, func: &str, path: &[u8]) {
    let path = String::from_utf8_lossy(path);
    let detail = format!("@ {func} - {path}");
    unsafe { raise_errno_kind(site, frame, crate::errno(), &detail) }
}

unsafe fn raise_errno_kind(
    site: *const Site,
    frame: *const NativeFrame,
    errno: libc::c_int,
    detail: &str,
) {
    let kind = match errno {
        libc::ENOENT => KIND_ENOENT,
        libc::EACCES => KIND_EACCES,
        libc::EISDIR => KIND_EISDIR,
        _ => KIND_SYSTEM_CALL,
    };
    // SAFETY: `strerror` returns a NUL-terminated message.
    let reason = unsafe { core::ffi::CStr::from_ptr(libc::strerror(errno)) };
    let reason = reason.to_string_lossy();
    let msg = format_args!("{reason} {detail}");
    unsafe { raise_kind(site, frame, kind, msg) }
}

unsafe fn open_state(
    io: *mut Header,
    need: u8,
    site: *const Site,
    frame: *const NativeFrame,
) -> Option<&'static mut IoState> {
    let state = unsafe { *state_slot(io) };
    let msg = if state.is_null() {
        "closed stream"
    } else if unsafe { (*state).mode } & need == 0 {
        if need == WRITE {
            "not opened for writing"
        } else {
            "not opened for reading"
        }
    } else {
        return Some(unsafe { &mut *state });
    };
    unsafe { raise_kind(site, frame, KIND_IO, format_args!("{msg}")) };
    None
}

/// # Safety
/// `io` must be a live IO and `s` a live string; `site` and `frame` as for
/// `crate::raise_at`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_io_write(
    io: *mut Header,
    s: *const RString,
    line: u8,
    site: *const Site,
    frame: *const NativeFrame,
) {
    let Some(state) = (unsafe { open_state(io, WRITE, site, frame) }) else {
        return;
    };
    let bytes = unsafe { RString::bytes(s) };
    state.write(bytes);
    if line != 0 && bytes.last() != Some(&b'\n') {
        state.write(b"\n");
    }
}

/// # Safety
/// `io` must be a live IO; `site` and `frame` as for `crate::raise_at`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_io_gets(
    io: *mut Header,
    site: *const Site,
    frame: *const NativeFrame,
) -> *mut RString {
    let Some(state) = (unsafe { open_state(io, READ, site, frame) }) else {
        return core::ptr::null_mut();
    };
    state.flush();
    match state.line() {
        Some(line) => RString::new(&[line], &[]),
        None => core::ptr::null_mut(),
    }
}

/// # Safety
/// `io` must be a live IO.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_io_close(io: *mut Header) {
    let slot = unsafe { state_slot(io) };
    let state = unsafe { *slot };
    if state.is_null() {
        return;
    }
    unsafe {
        *slot = core::ptr::null_mut();
        let mut state = Box::from_raw(state);
        state.flush();
        libc::close(state.fd);
        let list = open_list();
        if let Some(i) = list.iter().position(|&s| core::ptr::eq(s, &*state)) {
            list.swap_remove(i);
        }
    }
}

unsafe fn open_path(
    path: &[u8],
    flags: libc::c_int,
    site: *const Site,
    frame: *const NativeFrame,
) -> Option<libc::c_int> {
    let Some(c_path) = c_string(path) else {
        let msg = format_args!("string contains null byte");
        unsafe { raise_kind(site, frame, KIND_ARGUMENT, msg) };
        return None;
    };
    loop {
        let fd = unsafe { libc::open(c_path.as_ptr().cast(), flags | libc::O_CLOEXEC, 0o666) };
        if fd >= 0 {
            return Some(fd);
        }
        if crate::errno() != libc::EINTR {
            unsafe { raise_errno(site, frame, "rb_sysopen", path) };
            return None;
        }
    }
}

/// # Safety
/// `path` must be a live String.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_file_binread(
    path: *const RString,
    site: *const Site,
    frame: *const NativeFrame,
) -> *const RString {
    let path_bytes = unsafe { RString::bytes(path) };
    let mut buf: Vec<u8> = Vec::new();
    if let Some(fd) = unsafe { open_path(path_bytes, libc::O_RDONLY, site, frame) } {
        loop {
            buf.reserve(BUF_CAP);
            let at = buf.len();
            let n = unsafe { libc::read(fd, buf.as_mut_ptr().add(at).cast(), BUF_CAP) };
            if n > 0 {
                unsafe { buf.set_len(at + n as usize) };
            } else if n == 0 {
                break;
            } else if crate::errno() != libc::EINTR {
                unsafe { raise_errno(site, frame, "io_fread", path_bytes) };
                break;
            }
        }
        unsafe { libc::close(fd) };
    }
    crate::string::new_as(&[&buf], &[], crate::FLAG_BINARY)
}

/// # Safety
/// `path` and `data` must be live Strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_file_binwrite(
    path: *const RString,
    data: *const RString,
    site: *const Site,
    frame: *const NativeFrame,
) -> i64 {
    let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC;
    let path = unsafe { RString::bytes(path) };
    let Some(fd) = (unsafe { open_path(path, flags, site, frame) }) else {
        return 0;
    };
    let bytes = unsafe { RString::bytes(data) };
    let mut rest = bytes;
    let mut failed = false;
    while !rest.is_empty() {
        let n = unsafe { libc::write(fd, rest.as_ptr().cast(), rest.len()) };
        if n > 0 {
            rest = &rest[n as usize..];
        } else if n == 0 || crate::errno() != libc::EINTR {
            failed = true;
            break;
        }
    }
    // Not after close: it may clobber the errno the write left.
    if failed {
        unsafe { raise_errno(site, frame, "fptr_finalize_flush", path) };
    }
    unsafe { libc::close(fd) };
    if failed {
        return 0;
    }
    bytes.len() as i64
}

/// # Safety
/// `path` must be a live String.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_file_readable(
    path: *const RString,
    site: *const Site,
    frame: *const NativeFrame,
) -> u8 {
    let Some(c_path) = c_string(unsafe { RString::bytes(path) }) else {
        let msg = format_args!("string contains null byte");
        unsafe { raise_kind(site, frame, KIND_ARGUMENT, msg) };
        return 0;
    };
    u8::from(unsafe { libc::access(c_path.as_ptr().cast(), libc::R_OK) } == 0)
}

/// # Safety
/// `path` must be a live String.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_file_basename(path: *const RString) -> *const RString {
    let bytes = unsafe { RString::bytes(path) };
    let trimmed = match bytes.iter().rposition(|&b| b != b'/') {
        Some(end) => &bytes[..=end],
        None => &bytes[..bytes.len().min(1)],
    };
    let base = match trimmed.iter().rposition(|&b| b == b'/') {
        Some(at) if trimmed.len() > 1 => &trimmed[at + 1..],
        _ => trimmed,
    };
    let flags = unsafe { (*path).header.flags };
    crate::string::new_as(&[base], &[path.cast()], flags & crate::FLAG_BINARY)
}

/// # Safety
/// `path` must be a live string; `site` and `frame` as for `crate::raise_at`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_file_delete(
    path: *const RString,
    site: *const Site,
    frame: *const NativeFrame,
) -> i64 {
    let path = unsafe { RString::bytes(path) };
    let Some(c_path) = c_string(path) else {
        let msg = format_args!("string contains null byte");
        unsafe { raise_kind(site, frame, KIND_ARGUMENT, msg) };
        return 0;
    };
    // SAFETY: `c_path` is NUL-terminated.
    if unsafe { libc::unlink(c_path.as_ptr().cast()) } != 0 {
        unsafe { raise_errno(site, frame, "apply2files", path) };
        return 0;
    }
    1
}

/// `File.expand_path(path, dir)`.
///
/// # Safety
/// `path` and `dir` must be live Strings; `site` and `frame` as for `raise_kind`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pleon_rt_file_expand_path(
    path: *const RString,
    dir: *const RString,
    site: *const Site,
    frame: *const NativeFrame,
) -> *const RString {
    // SAFETY: the caller passes live strings.
    let (bytes, dir_bytes, path_flags, dir_flags) = unsafe {
        let (p, d) = (&(*path).header, &(*dir).header);
        (RString::bytes(path), RString::bytes(dir), p.flags, d.flags)
    };
    match expand_path(bytes, Some(dir_bytes)) {
        Ok(out) => {
            // Not always the path's: a relative path joins `dir`, which wins
            // unless it is ASCII and the path is not.
            let binary = match bytes.first() {
                Some(b'~') => 0,
                Some(b'/') => path_flags,
                _ if dir_bytes.is_ascii() && !bytes.is_ascii() => path_flags,
                _ => dir_flags,
            } & crate::FLAG_BINARY;
            let ascii = if out.is_ascii() { crate::FLAG_ASCII } else { 0 };
            crate::string::new_as(&[&out], &[], binary | ascii)
        }
        Err(fail) => {
            // SAFETY: the caller passes its site and frame.
            unsafe {
                match fail {
                    Fail::Argument(msg) => {
                        raise_kind(site, frame, KIND_ARGUMENT, format_args!("{msg}"))
                    }
                    Fail::Errno(errno) => raise_errno_kind(site, frame, errno, "- getcwd"),
                }
            };
            crate::string::new_as(&[], &[], crate::FLAG_ASCII)
        }
    }
}

enum Fail {
    Argument(String),
    Errno(libc::c_int),
}

// Not `~user` by name only: a real user's home comes from the passwd database.
// Not a `//` collapse: CRuby on Linux keeps a leading run of slashes as it is.
fn expand_path(path: &[u8], dir: Option<&[u8]>) -> Result<Vec<u8>, Fail> {
    // Not only when `dir` is used: CRuby checks it for an absolute path too.
    if path.contains(&0) || dir.is_some_and(|d| d.contains(&0)) {
        return Err(Fail::Argument("path name contains null byte".into()));
    }
    let (mut out, rest) = if path.first() == Some(&b'~') {
        let end = path.iter().position(|&b| b == b'/').unwrap_or(path.len());
        (home(&path[1..end])?, &path[end..])
    } else if path.first() == Some(&b'/') {
        let end = path.iter().position(|&b| b != b'/').unwrap_or(path.len());
        let mut v = Vec::with_capacity(path.len() + 1);
        v.extend_from_slice(&path[..end]);
        (v, &path[end..])
    } else {
        let mut base = match dir {
            Some(d) => expand_path(d, None)?,
            None => cwd()?,
        };
        base.reserve(path.len() + 1);
        (base, path)
    };
    let slashes = |s: &[u8]| s.iter().take_while(|&&b| b == b'/').count();
    let mut root = slashes(&out);
    for seg in rest.split(|&b| b == b'/') {
        match seg {
            b"" | b"." => {}
            b".." => {
                if out.len() > root {
                    let at = out.iter().rposition(|&b| b == b'/').unwrap_or(0);
                    out.truncate(at);
                    if out.iter().all(|&b| b == b'/') {
                        out.clear();
                        out.push(b'/');
                        root = 1;
                    }
                }
            }
            s => {
                if out.last() != Some(&b'/') {
                    out.push(b'/');
                }
                out.extend_from_slice(s);
            }
        }
    }
    if out.is_empty() {
        out.push(b'/');
    }
    Ok(out)
}

fn home(user: &[u8]) -> Result<Vec<u8>, Fail> {
    let dir = if user.is_empty() {
        let Some(home) = env_bytes(c"HOME") else {
            let msg = "couldn't find login name -- expanding '~'";
            return Err(Fail::Argument(msg.into()));
        };
        home
    } else {
        let mut name = user.to_vec();
        name.push(0);
        // SAFETY: `name` is NUL-terminated; a non-null result is a passwd entry.
        let entry = unsafe { libc::getpwnam(name.as_ptr().cast()) };
        if entry.is_null() {
            let user = String::from_utf8_lossy(user);
            return Err(Fail::Argument(format!("user {user} doesn't exist")));
        }
        // SAFETY: `pw_dir` of a passwd entry is a C string.
        unsafe { core::ffi::CStr::from_ptr((*entry).pw_dir) }
            .to_bytes()
            .to_vec()
    };
    if dir.first() != Some(&b'/') {
        return Err(Fail::Argument("non-absolute home".into()));
    }
    Ok(dir)
}

fn env_bytes(name: &core::ffi::CStr) -> Option<Vec<u8>> {
    // SAFETY: `name` is NUL-terminated; the result is null or a C string.
    let v = unsafe { libc::getenv(name.as_ptr()) };
    (!v.is_null()).then(|| unsafe { core::ffi::CStr::from_ptr(v) }.to_bytes().to_vec())
}

fn cwd() -> Result<Vec<u8>, Fail> {
    let mut buf = vec![0u8; 4096];
    loop {
        // SAFETY: `buf` holds `buf.len()` bytes.
        let p = unsafe { libc::getcwd(buf.as_mut_ptr().cast(), buf.len()) };
        if !p.is_null() {
            break;
        }
        match crate::errno() {
            libc::ERANGE => buf.resize(buf.len() * 2, 0),
            errno => return Err(Fail::Errno(errno)),
        }
    }
    let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    buf.truncate(len);
    Ok(buf)
}
