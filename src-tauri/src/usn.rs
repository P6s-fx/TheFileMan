//! Start-up catch-up from the NTFS change journal (docs/02-FEATURES.md A12.5).
//!
//! P6 remembers where each drive's change journal was when the name index was
//! last saved. At the next start it reads only what changed since then, so a
//! restart touches the entries that changed instead of walking every folder.
//! Uses FSCTL_READ_UNPRIVILEGED_USN_JOURNAL: no admin rights needed.

use serde::{Deserialize, Serialize};
#[cfg(not(windows))]
use std::collections::HashSet;
#[cfg(not(windows))]
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Cursor {
    pub journal: u64,
    pub next: i64,
}

/// "C:" for a path on a lettered drive; None otherwise (network shares, Linux).
pub fn volume_of(path: &str) -> Option<String> {
    let b = path.as_bytes();
    (cfg!(windows) && b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':').then(|| path[..2].to_uppercase())
}

#[cfg(not(windows))]
pub fn cursor(_vol: &str) -> Option<Cursor> {
    None
}

#[cfg(not(windows))]
pub fn changes_since(_vol: &str, _c: Cursor, _roots: &[String], _limit: std::time::Duration) -> Result<(HashSet<PathBuf>, usize), String> {
    Err("no change journal on this system".into())
}

#[cfg(all(test, windows))]
pub use win::first_usn as win_first;
#[cfg(windows)]
pub use win::{changes_since, cursor};

#[cfg(windows)]
mod win {
    use super::Cursor;
    use std::collections::HashSet;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_DESCRIPTOR, FILE_ID_DESCRIPTOR_0, FILE_NAME_NORMALIZED, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileIdType,
        GetFinalPathNameByHandleW, OPEN_EXISTING, OpenFileById,
    };
    use windows::Win32::System::IO::DeviceIoControl;
    use windows::Win32::System::Ioctl::{FSCTL_QUERY_USN_JOURNAL, FSCTL_READ_UNPRIVILEGED_USN_JOURNAL, READ_USN_JOURNAL_DATA_V0, USN_JOURNAL_DATA_V0};
    use windows::core::PCWSTR;

    // Changes that can alter a name, existence, size or date.
    const REASONS: u32 = 0x1 | 0x2 | 0x4 | 0x100 | 0x200 | 0x1000 | 0x2000 | 0x8000;

    struct H(HANDLE);
    impl Drop for H {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    fn open(path: &str) -> Option<H> {
        let w: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
        let h =
            unsafe { CreateFileW(PCWSTR(w.as_ptr()), 0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None) }.ok()?;
        Some(H(h))
    }

    /// A handle to the drive's root folder: enough for the unprivileged journal calls.
    fn root(vol: &str) -> Option<H> {
        open(&format!("{vol}\\"))
    }

    fn query(h: &H) -> Option<USN_JOURNAL_DATA_V0> {
        let mut d = USN_JOURNAL_DATA_V0::default();
        let mut got = 0u32;
        unsafe {
            DeviceIoControl(h.0, FSCTL_QUERY_USN_JOURNAL, None, 0, Some(&mut d as *mut _ as *mut _), std::mem::size_of::<USN_JOURNAL_DATA_V0>() as u32, Some(&mut got), None)
        }
        .ok()?;
        Some(d)
    }

    #[cfg(test)]
    pub fn first_usn(vol: &str) -> i64 {
        query(&root(vol).unwrap()).unwrap().FirstUsn
    }

    pub fn cursor(vol: &str) -> Option<Cursor> {
        let d = query(&root(vol)?)?;
        Some(Cursor { journal: d.UsnJournalID, next: d.NextUsn })
    }

    fn path_of(hint: &H, frn: u64) -> Option<String> {
        let desc = FILE_ID_DESCRIPTOR { dwSize: std::mem::size_of::<FILE_ID_DESCRIPTOR>() as u32, Type: FileIdType, Anonymous: FILE_ID_DESCRIPTOR_0 { FileId: frn as i64 } };
        let h = H(unsafe { OpenFileById(hint.0, &desc, 0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, FILE_FLAG_BACKUP_SEMANTICS) }.ok()?);
        let mut buf = vec![0u16; 1024];
        let n = unsafe { GetFinalPathNameByHandleW(h.0, &mut buf, FILE_NAME_NORMALIZED) } as usize;
        if n == 0 || n >= buf.len() {
            return None;
        }
        let s = String::from_utf16_lossy(&buf[..n]);
        Some(s.strip_prefix(r"\\?\").unwrap_or(&s).to_string())
    }

    fn u16_at(b: &[u8], o: usize) -> u16 {
        u16::from_le_bytes([b[o], b[o + 1]])
    }
    fn u32_at(b: &[u8], o: usize) -> u32 {
        u32::from_le_bytes(b[o..o + 4].try_into().unwrap_or_default())
    }
    fn u64_at(b: &[u8], o: usize) -> u64 {
        u64::from_le_bytes(b[o..o + 8].try_into().unwrap_or_default())
    }

    /// Folders under `roots` (lowercased `names::dir_prefix` form) whose contents
    /// changed since `c`, and how many journal records were read. Err = can't tell: rescan instead.
    pub fn changes_since(vol: &str, c: Cursor, roots: &[String], limit: Duration) -> Result<(HashSet<PathBuf>, usize), String> {
        let t0 = Instant::now();
        let h = root(vol).ok_or("can't open the drive")?;
        let j = query(&h).ok_or("no change journal")?;
        if j.UsnJournalID != c.journal {
            return Err("the change journal was recreated".into());
        }
        if c.next < j.FirstUsn || c.next < j.LowestValidUsn {
            return Err("the change journal no longer goes back that far".into());
        }
        // Parent folder ID → handled. Unprivileged reads leave out the file
        // names, so the answer is the set of folders whose contents changed;
        // the caller compares each with the index.
        let mut parents: HashSet<u64> = HashSet::new();
        let mut out = HashSet::new();
        let mut records = 0usize;
        let mut start = c.next;
        let mut buf = vec![0u8; 1 << 20];
        loop {
            if start >= j.NextUsn {
                break;
            }
            if t0.elapsed() > limit {
                return Err("too many changes to catch up quickly".into());
            }
            let req = READ_USN_JOURNAL_DATA_V0 { StartUsn: start, ReasonMask: REASONS, ReturnOnlyOnClose: 0, Timeout: 0, BytesToWaitFor: 0, UsnJournalID: c.journal };
            let mut got = 0u32;
            unsafe {
                DeviceIoControl(
                    h.0,
                    FSCTL_READ_UNPRIVILEGED_USN_JOURNAL,
                    Some(&req as *const _ as *const _),
                    std::mem::size_of::<READ_USN_JOURNAL_DATA_V0>() as u32,
                    Some(buf.as_mut_ptr() as *mut _),
                    buf.len() as u32,
                    Some(&mut got),
                    None,
                )
            }
            .map_err(|e| format!("reading the change journal failed: {e}"))?;
            let got = got as usize;
            if got <= 8 {
                break;
            }
            let next = u64_at(&buf, 0) as i64;
            let mut o = 8;
            while o + 60 <= got {
                let len = u32_at(&buf, o) as usize;
                if len < 60 || o + len > got {
                    break;
                }
                let r = &buf[o..o + len];
                o += len;
                records += 1;
                if u16_at(r, 4) != 2 {
                    continue; // only V2 records are asked for
                }
                let parent = u64_at(r, 16);
                if !parents.insert(parent) {
                    continue;
                }
                if let Some(d) = path_of(&h, parent) {
                    let k = crate::names::dir_prefix(&d);
                    if roots.iter().any(|r| k.starts_with(r.as_str())) {
                        out.insert(PathBuf::from(d));
                    }
                }
            }
            if next <= start {
                break;
            }
            start = next;
        }
        Ok((out, records))
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Create, rename and delete in a temp folder; the journal must report them.
    #[test]
    fn journal_reports_changes_since_a_cursor() {
        let d = std::env::temp_dir().join(format!("p6-usn-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let d = PathBuf::from(std::fs::canonicalize(&d).unwrap().to_string_lossy().trim_start_matches(r"\\?\").to_string());
        let ds = d.to_string_lossy().into_owned();
        let Some(vol) = volume_of(&ds) else { return };
        let Some(c) = cursor(&vol) else {
            eprintln!("no NTFS change journal on {vol}; skipped");
            return;
        };
        std::fs::write(d.join("made.txt"), "x").unwrap();
        std::fs::write(d.join("old.txt"), "y").unwrap();
        std::fs::rename(d.join("old.txt"), d.join("new.txt")).unwrap();
        let (paths, n) = changes_since(&vol, c, &[crate::names::dir_prefix(&ds)], std::time::Duration::from_secs(20)).unwrap();
        assert!(n > 0);
        assert!(paths.iter().any(|p| crate::names::key(&p.to_string_lossy()) == crate::names::key(&ds)), "{paths:?}");
        // A changed journal id means "can't tell".
        assert!(changes_since(&vol, Cursor { journal: c.journal ^ 1, next: c.next }, &[], std::time::Duration::from_secs(5)).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Worst case: read the whole journal of the system drive. P6_USN_BENCH=1.
    #[test]
    #[ignore]
    fn bench_whole_journal() {
        let vol = "C:";
        let c = cursor(vol).unwrap();
        let h = win_first(vol);
        let t0 = std::time::Instant::now();
        let r = changes_since(vol, Cursor { journal: c.journal, next: h }, &[crate::names::dir_prefix(r"C:\Users")], std::time::Duration::from_secs(60));
        match r {
            Ok((dirs, n)) => eprintln!("whole journal: {n} records, {} folders under C:\\Users, {} ms", dirs.len(), t0.elapsed().as_millis()),
            Err(e) => eprintln!("whole journal: {e} after {} ms", t0.elapsed().as_millis()),
        }
    }
}
