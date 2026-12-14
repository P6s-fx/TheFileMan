//! File checksums for Properties: MD5, SHA-1, SHA-256, CRC32. Reads in 1 MB
//! blocks, reports progress, and stops when cancelled.

use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const ALGOS: [&str; 4] = ["md5", "sha1", "sha256", "crc32"];

enum State {
    Md5(Md5),
    Sha1(Sha1),
    Sha256(Sha256),
    Crc(crc32fast::Hasher),
}

impl State {
    fn new(algo: &str) -> Option<Self> {
        Some(match algo {
            "md5" => State::Md5(Md5::new()),
            "sha1" => State::Sha1(Sha1::new()),
            "sha256" => State::Sha256(Sha256::new()),
            "crc32" => State::Crc(crc32fast::Hasher::new()),
            _ => return None,
        })
    }

    fn update(&mut self, b: &[u8]) {
        match self {
            State::Md5(h) => h.update(b),
            State::Sha1(h) => h.update(b),
            State::Sha256(h) => h.update(b),
            State::Crc(h) => h.update(b),
        }
    }

    fn hex(self) -> String {
        let bytes: Vec<u8> = match self {
            State::Md5(h) => h.finalize().to_vec(),
            State::Sha1(h) => h.finalize().to_vec(),
            State::Sha256(h) => h.finalize().to_vec(),
            State::Crc(h) => h.finalize().to_be_bytes().to_vec(),
        };
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// Hash one file. `progress(done, total)` is called about 8 times a second.
pub fn file(path: &Path, algo: &str, cancel: &AtomicBool, progress: &dyn Fn(u64, u64)) -> Result<String, String> {
    let mut st = State::new(algo).ok_or_else(|| format!("Unknown checksum: {algo}"))?;
    let mut f = File::open(path).map_err(|e| crate::fsops::friendly(e, path))?;
    let total = f.metadata().map(|m| m.len()).unwrap_or(0);
    let mut buf = vec![0u8; 1 << 20];
    let mut done = 0u64;
    let mut last = Instant::now();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let n = f.read(&mut buf).map_err(|e| crate::fsops::friendly(e, path))?;
        if n == 0 {
            break;
        }
        st.update(&buf[..n]);
        done += n as u64;
        if last.elapsed() > Duration::from_millis(125) {
            last = Instant::now();
            progress(done, total);
        }
    }
    Ok(st.hex())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_values() {
        let p = std::env::temp_dir().join(format!("p6-hash-{}.txt", std::process::id()));
        std::fs::write(&p, "abc").unwrap();
        let c = AtomicBool::new(false);
        let h = |a| file(&p, a, &c, &|_, _| {}).unwrap();
        assert_eq!(h("md5"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(h("sha1"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(h("sha256"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(h("crc32"), "352441c2");
        let _ = std::fs::remove_file(&p);
    }
}
