//! Read-only ISO 9660 disc images, with Joliet (long Unicode names) when the
//! image has it. Used to browse and extract `.iso` files like an archive
//! (docs/02-FEATURES.md A13.1). UDF-only images are reported as unsupported.
//!
//! Hostile images are expected: directory loops, records that run past their
//! sector, huge counts and absurd extents are all bounded.

use std::collections::HashSet;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const SECTOR: u64 = 2048;
const MAX_ENTRIES: usize = 1_000_000;
const MAX_DEPTH: usize = 64;
/// A directory larger than this is not a real ISO directory.
const MAX_DIR_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct IsoEntry {
    /// Path inside the image, `/`-separated, no leading slash.
    pub path: String,
    pub size: u64,
    pub is_dir: bool,
    pub mtime: Option<SystemTime>,
    /// (byte offset, length) of each piece of the file's data.
    extents: Vec<(u64, u64)>,
}

struct Record {
    lba: u64,
    len: u64,
    is_dir: bool,
    multi: bool,
    name: Vec<u8>,
    mtime: Option<SystemTime>,
}

fn u32_le(b: &[u8]) -> u64 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as u64
}

fn parse_record(r: &[u8]) -> Option<Record> {
    let len = *r.first()? as usize;
    if len < 34 || len > r.len() {
        return None;
    }
    let nlen = r[32] as usize;
    if 33 + nlen > len {
        return None;
    }
    let d = &r[18..25];
    let mtime = (|| {
        let date = chrono::NaiveDate::from_ymd_opt(1900 + d[0] as i32, d[1] as u32, d[2] as u32)?;
        let dt = date.and_hms_opt(d[3] as u32, d[4] as u32, d[5] as u32)?;
        let offset_min = (d[6] as i8) as i64 * 15;
        let secs = dt.and_utc().timestamp() - offset_min * 60;
        (secs >= 0).then(|| UNIX_EPOCH + Duration::from_secs(secs as u64))
    })();
    Some(Record { lba: u32_le(&r[2..6]), len: u32_le(&r[10..14]), is_dir: r[25] & 2 != 0, multi: r[25] & 0x80 != 0, name: r[33..33 + nlen].to_vec(), mtime })
}

fn name_of(raw: &[u8], joliet: bool) -> String {
    let s = if joliet {
        let units: Vec<u16> = raw.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(raw).into_owned()
    };
    // "NAME.EXT;1" → "NAME.EXT"; a name with no extension may keep a trailing dot.
    let s = s.split(';').next().unwrap_or("").to_string();
    s.strip_suffix('.').map(str::to_string).unwrap_or(s)
}

/// The root directory record of the best volume: Joliet if present, else primary.
fn root(f: &mut File) -> Result<(Record, bool), String> {
    let mut primary = None;
    let mut joliet = None;
    let mut udf = false;
    let mut buf = [0u8; SECTOR as usize];
    for i in 16..64u64 {
        f.seek(SeekFrom::Start(i * SECTOR)).map_err(|e| e.to_string())?;
        if f.read_exact(&mut buf).is_err() {
            break;
        }
        let id = &buf[1..6];
        if id == b"BEA01" || id == b"NSR02" || id == b"NSR03" {
            udf = true;
            continue;
        }
        if id != b"CD001" {
            continue;
        }
        match buf[0] {
            1 if primary.is_none() => primary = parse_record(&buf[156..190]),
            2 if joliet.is_none() && buf[88] == b'%' && buf[89] == b'/' && matches!(buf[90], b'@' | b'C' | b'E') => joliet = parse_record(&buf[156..190]),
            255 if !udf => break,
            _ => {}
        }
    }
    match (joliet, primary) {
        (Some(j), _) => Ok((j, true)),
        (None, Some(p)) => Ok((p, false)),
        _ if udf => Err("This disc image uses only the UDF format, which P6 can't open yet.".into()),
        _ => Err("Not a valid ISO disc image.".into()),
    }
}

/// Every file and folder in the image.
pub fn read(path: &Path) -> Result<Vec<IsoEntry>, String> {
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    let file_len = f.metadata().map_err(|e| e.to_string())?.len();
    let (root, joliet) = root(&mut f)?;
    let mut out: Vec<IsoEntry> = Vec::new();
    let mut seen = HashSet::new();
    // (directory lba, length, path prefix, depth)
    let mut stack = vec![(root.lba, root.len, String::new(), 0usize)];
    while let Some((lba, len, prefix, depth)) = stack.pop() {
        if depth > MAX_DEPTH || !seen.insert(lba) || len > MAX_DIR_BYTES || lba * SECTOR + len > file_len {
            continue;
        }
        let mut data = vec![0u8; len as usize];
        f.seek(SeekFrom::Start(lba * SECTOR)).map_err(|e| e.to_string())?;
        f.read_exact(&mut data).map_err(|e| e.to_string())?;
        let mut pos = 0usize;
        // A file split into several extents: its records follow each other.
        let mut pending: Option<IsoEntry> = None;
        while pos < data.len() {
            let rlen = data[pos] as usize;
            if rlen == 0 {
                // Records never cross a sector: skip to the next one.
                pos = (pos / SECTOR as usize + 1) * SECTOR as usize;
                continue;
            }
            let Some(rec) = parse_record(&data[pos..]) else { break };
            pos += rlen;
            if rec.name == [0] || rec.name == [1] {
                continue; // "." and ".."
            }
            let name = name_of(&rec.name, joliet);
            if name.is_empty() || name.contains('/') || name == "." || name == ".." {
                continue;
            }
            let full = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
            if rec.is_dir {
                out.push(IsoEntry { path: full.clone(), size: 0, is_dir: true, mtime: rec.mtime, extents: vec![] });
                stack.push((rec.lba, rec.len, full, depth + 1));
            } else {
                let start = rec.lba * SECTOR;
                let piece = if start >= file_len { 0 } else { rec.len.min(file_len - start) };
                match pending.as_mut() {
                    Some(p) if p.path == full => {
                        p.size += piece;
                        p.extents.push((start, piece));
                    }
                    _ => {
                        if let Some(p) = pending.take() {
                            out.push(p);
                        }
                        pending = Some(IsoEntry { path: full, size: piece, is_dir: false, mtime: rec.mtime, extents: vec![(start, piece)] });
                    }
                }
                if !rec.multi
                    && let Some(p) = pending.take()
                {
                    out.push(p);
                }
            }
            if out.len() > MAX_ENTRIES {
                return Err("This disc image lists too many files.".into());
            }
        }
        if let Some(p) = pending.take() {
            out.push(p);
        }
    }
    Ok(out)
}

/// Reads one file's data, piece by piece.
pub struct EntryReader {
    f: File,
    extents: Vec<(u64, u64)>,
    idx: usize,
    left: u64,
}

impl EntryReader {
    pub fn new(image: &Path, e: &IsoEntry) -> io::Result<Self> {
        let f = File::open(image)?;
        let mut r = EntryReader { f, extents: e.extents.clone(), idx: 0, left: 0 };
        r.seek_piece()?;
        Ok(r)
    }

    fn seek_piece(&mut self) -> io::Result<()> {
        if let Some(&(off, len)) = self.extents.get(self.idx) {
            self.f.seek(SeekFrom::Start(off))?;
            self.left = len;
        }
        Ok(())
    }
}

impl Read for EntryReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.left == 0 {
            if self.idx + 1 >= self.extents.len() {
                return Ok(0);
            }
            self.idx += 1;
            self.seek_piece()?;
        }
        let want = buf.len().min(self.left as usize);
        let n = self.f.read(&mut buf[..want])?;
        if n == 0 {
            return Ok(0); // image shorter than it claims
        }
        self.left -= n as u64;
        Ok(n)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn dir_record(name: &[u8], lba: u32, len: u32, dir: bool) -> Vec<u8> {
        let mut r = vec![0u8; 33];
        r[2..6].copy_from_slice(&lba.to_le_bytes());
        r[10..14].copy_from_slice(&len.to_le_bytes());
        r[18..25].copy_from_slice(&[124, 3, 18, 10, 30, 0, 0]); // 2024-03-18 10:30 UTC
        r[25] = if dir { 2 } else { 0 };
        r[32] = name.len() as u8;
        r.extend_from_slice(name);
        if r.len() % 2 == 1 {
            r.push(0);
        }
        r[0] = r.len() as u8;
        r
    }

    /// A tiny image: root has HELLO.TXT;1 and DOCS/, DOCS has A.TXT;1, and a
    /// sub-directory that points back at the root (a loop P6 must not follow).
    pub fn build(path: &Path) {
        let mut img = vec![0u8; 24 * SECTOR as usize];
        let pvd = 16 * SECTOR as usize;
        img[pvd] = 1;
        img[pvd + 1..pvd + 6].copy_from_slice(b"CD001");
        let root = dir_record(&[0], 18, SECTOR as u32, true);
        img[pvd + 156..pvd + 156 + root.len()].copy_from_slice(&root);
        let term = 17 * SECTOR as usize;
        img[term] = 255;
        img[term + 1..term + 6].copy_from_slice(b"CD001");
        let mut put = |sector: usize, recs: &[Vec<u8>]| {
            let mut at = sector * SECTOR as usize;
            for r in recs {
                img[at..at + r.len()].copy_from_slice(r);
                at += r.len();
            }
        };
        put(18, &[dir_record(&[0], 18, 2048, true), dir_record(&[1], 18, 2048, true), dir_record(b"DOCS", 19, 2048, true), dir_record(b"HELLO.TXT;1", 20, 5, false)]);
        put(19, &[dir_record(&[0], 19, 2048, true), dir_record(&[1], 18, 2048, true), dir_record(b"A.TXT;1", 21, 3, false), dir_record(b"LOOP", 18, 2048, true)]);
        img[20 * SECTOR as usize..20 * SECTOR as usize + 5].copy_from_slice(b"hello");
        img[21 * SECTOR as usize..21 * SECTOR as usize + 3].copy_from_slice(b"abc");
        std::fs::write(path, img).unwrap();
    }

    #[test]
    fn reads_a_small_image() {
        let d = std::env::temp_dir().join(format!("p6-iso-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("t.iso");
        build(&p);
        let mut list = read(&p).unwrap();
        list.sort_by(|a, b| a.path.cmp(&b.path));
        let names: Vec<_> = list.iter().map(|e| (e.path.as_str(), e.is_dir, e.size)).collect();
        assert_eq!(names, vec![("DOCS", true, 0), ("DOCS/A.TXT", false, 3), ("DOCS/LOOP", true, 0), ("HELLO.TXT", false, 5)]);
        let hello = list.iter().find(|e| e.path == "HELLO.TXT").unwrap();
        let mut s = String::new();
        EntryReader::new(&p, hello).unwrap().read_to_string(&mut s).unwrap();
        assert_eq!(s, "hello");
        assert!(hello.mtime.is_some());
        let _ = std::fs::remove_dir_all(&d);
    }
}
