use std::io;
use std::path::{Path, PathBuf};

const FORMAT: u8 = 1;
const KEY_FILE_LEN: usize = 1 + 32 + 32 + 1;

pub type Key = [u8; 32];

// Not plain `update`: every field is length-prefixed, so adjacent fields
// cannot trade bytes and collide.
pub struct Hasher(blake3::Hasher);

impl Hasher {
    pub fn new() -> Self {
        Hasher(blake3::Hasher::new())
    }

    pub fn bytes(&mut self, b: &[u8]) -> &mut Self {
        self.0.update(&(b.len() as u64).to_le_bytes());
        self.0.update(b);
        self
    }

    pub fn str(&mut self, s: &str) -> &mut Self {
        self.bytes(s.as_bytes())
    }

    pub fn u64(&mut self, n: u64) -> &mut Self {
        self.0.update(&n.to_le_bytes());
        self
    }

    pub fn finish(&self) -> Key {
        *self.0.finalize().as_bytes()
    }
}

pub fn key_path(obj: &Path) -> PathBuf {
    obj.with_extension("key")
}

// Not trusting the key file alone: it also holds the object's hash, so an
// object another build wrote after this key is never taken for this key's.
pub fn lookup(obj: &Path, key: &Key) -> Option<bool> {
    let k = std::fs::read(key_path(obj)).ok()?;
    if k.len() != KEY_FILE_LEN || k[0] != FORMAT || k[1..33] != key[..] {
        return None;
    }
    let o = std::fs::read(obj).ok()?;
    (blake3::hash(&o).as_bytes()[..] == k[33..65]).then_some(k[65] != 0)
}

pub fn store(obj: &Path, key: &Key, object: &[u8], init_empty: bool) -> io::Result<()> {
    let kp = key_path(obj);
    match std::fs::remove_file(&kp) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    write_atomic(obj, object)?;
    let mut k = Vec::with_capacity(KEY_FILE_LEN);
    k.push(FORMAT);
    k.extend_from_slice(key);
    k.extend_from_slice(blake3::hash(object).as_bytes());
    k.push(u8::from(init_empty));
    write_atomic(&kp, &k)
}

// Not written in place: a concurrent build or a crash would leave a torn file.
fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.tmp", std::process::id()));
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, bytes)
        .and_then(|()| std::fs::rename(&tmp, path))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_do_not_run_together() {
        let ab = Hasher::new().str("ab").str("c").finish();
        let a = Hasher::new().str("a").str("bc").finish();
        assert_ne!(ab, a);
    }

    #[test]
    fn lookup_hits_only_its_key_and_object() {
        let dir = std::env::temp_dir().join(format!("pleon-cache-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let obj = dir.join("a.rb.o");
        let key = Hasher::new().str("a").finish();
        assert_eq!(lookup(&obj, &key), None);
        store(&obj, &key, b"object", true).unwrap();
        assert_eq!(lookup(&obj, &key), Some(true));
        assert_eq!(lookup(&obj, &Hasher::new().str("b").finish()), None);
        std::fs::write(&obj, b"other").unwrap();
        assert_eq!(lookup(&obj, &key), None);
        store(&obj, &key, b"object", false).unwrap();
        assert_eq!(lookup(&obj, &key), Some(false));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
