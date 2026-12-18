//! File-system operations: listing, drives/places, create, rename, copy, move, delete.
//! Every mutating operation goes through `guard_writable`, which refuses system
//! locations unless the UI has explicitly confirmed (`force`).

use serde::Serialize;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

#[derive(Serialize, Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    /// Modified time, milliseconds since the Unix epoch.
    pub modified: i64,
    /// Created time, milliseconds since the Unix epoch (0 when the system doesn't say).
    pub created: i64,
    pub ext: String,
    pub hidden: bool,
}

#[derive(Serialize, Clone, Debug)]
pub struct Place {
    pub name: String,
    pub path: String,
    /// "drive" | "home" | "folder"
    pub kind: String,
}

pub fn to_string(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

pub fn friendly(err: io::Error, path: &Path) -> String {
    if crate::lockers::is_in_use(&err) {
        let who = crate::lockers::who(path);
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| path.display().to_string());
        return if who.is_empty() {
            format!("{name} is open in another program. Close it there and try again.")
        } else {
            format!("{name} is in use by {}. Close it there and try again.", who.join(", "))
        };
    }
    match err.kind() {
        io::ErrorKind::PermissionDenied => format!("Permission denied: {}", path.display()),
        io::ErrorKind::NotFound => format!("Not found: {}", path.display()),
        io::ErrorKind::AlreadyExists => format!("Already exists: {}", path.display()),
        _ => format!("{}: {}", path.display(), err),
    }
}

#[cfg(windows)]
pub fn is_hidden(name: &str, meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN: u32 = 0x2;
    const SYSTEM: u32 = 0x4;
    name.starts_with('.') || meta.file_attributes() & (HIDDEN | SYSTEM) != 0
}

#[cfg(not(windows))]
pub fn is_hidden(name: &str, _meta: &fs::Metadata) -> bool {
    name.starts_with('.')
}

pub fn mtime_ms(meta: &fs::Metadata) -> i64 {
    meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(0)
}

pub fn entry_for(path: &Path) -> Option<Entry> {
    let meta = fs::metadata(path).or_else(|_| fs::symlink_metadata(path)).ok()?;
    Some(entry_from_meta(path, &meta))
}

fn entry_from_meta(path: &Path, meta: &fs::Metadata) -> Entry {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| to_string(path));
    let is_dir = meta.is_dir();
    Entry {
        hidden: is_hidden(&name, meta),
        ext: if is_dir { String::new() } else { path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default() },
        is_dir,
        size: if is_dir { 0 } else { meta.len() },
        modified: mtime_ms(meta),
        created: meta.created().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(0),
        path: to_string(path),
        name,
    }
}

pub fn list_dir(path: &str, show_hidden: bool) -> Result<Vec<Entry>, String> {
    let dir = Path::new(path);
    let rd = fs::read_dir(dir).map_err(|e| friendly(e, dir))?;
    let mut out: Vec<(String, Entry)> = rd
        .filter_map(|e| e.ok())
        .filter_map(|de| {
            let p = de.path();
            // On Windows the directory listing already carries the metadata, so
            // DirEntry::metadata costs no extra system call. Symlinks are resolved.
            let meta = match de.metadata() {
                Ok(m) if m.file_type().is_symlink() => fs::metadata(&p).unwrap_or(m),
                Ok(m) => m,
                Err(_) => fs::metadata(&p).ok()?,
            };
            let e = entry_from_meta(&p, &meta);
            Some((e.name.to_lowercase(), e))
        })
        .filter(|(_, e)| show_hidden || !e.hidden)
        .collect();
    out.sort_by(|(an, a), (bn, b)| b.is_dir.cmp(&a.is_dir).then_with(|| natural_cmp(an, bn)));
    Ok(out.into_iter().map(|(_, e)| e).collect())
}

/// Folder-only listing for the tree (cheap: no sizes needed).
pub fn list_subdirs(path: &str, show_hidden: bool) -> Result<Vec<Entry>, String> {
    Ok(list_dir(path, show_hidden)?.into_iter().filter(|e| e.is_dir).collect())
}

/// Compare strings so that "file2" sorts before "file10".
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut ai, mut bi) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(c) = ai.peek().copied().filter(|c| c.is_ascii_digit()) {
                    na.push(c);
                    ai.next();
                }
                let mut nb = String::new();
                while let Some(c) = bi.peek().copied().filter(|c| c.is_ascii_digit()) {
                    nb.push(c);
                    bi.next();
                }
                let (ta, tb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
            (Some(x), Some(y)) => {
                if x != y {
                    return x.cmp(&y);
                }
                ai.next();
                bi.next();
            }
        }
    }
}

/// Drives and well-known folders for the sidebar.
pub fn places() -> Vec<Place> {
    let mut out = Vec::new();
    let mut push_dir = |name: &str, p: Option<PathBuf>, kind: &str| {
        if let Some(p) = p.filter(|p| p.is_dir()) {
            out.push(Place { name: name.to_string(), path: to_string(&p), kind: kind.to_string() });
        }
    };
    push_dir("Home", dirs::home_dir(), "home");
    push_dir("Desktop", dirs::desktop_dir(), "folder");
    push_dir("Documents", dirs::document_dir(), "folder");
    push_dir("Downloads", dirs::download_dir(), "folder");

    #[cfg(windows)]
    {
        // The drive list from Windows, without touching any drive: a dead
        // network drive would otherwise freeze start-up.
        let mask = unsafe { windows::Win32::Storage::FileSystem::GetLogicalDrives() };
        for (i, letter) in (b'A'..=b'Z').enumerate() {
            if mask & (1 << i) != 0 {
                let root = format!("{}:\\", letter as char);
                out.push(Place { name: format!("{}:", letter as char), path: root, kind: "drive".into() });
            }
        }
    }
    #[cfg(not(windows))]
    {
        out.push(Place { name: "/".into(), path: "/".into(), kind: "drive".into() });
        if let Ok(mounts) = fs::read_to_string("/proc/mounts") {
            for line in mounts.lines() {
                let mut parts = line.split_whitespace();
                let (_dev, Some(mp)) = (parts.next(), parts.next()) else {
                    continue;
                };
                let mp = mp.replace("\\040", " ");
                if mp.starts_with("/media/") || mp.starts_with("/mnt/") || mp.starts_with("/run/media/") {
                    let name = Path::new(&mp).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| mp.clone());
                    out.push(Place { name, path: mp, kind: "drive".into() });
                }
            }
        }
    }
    out
}

// ── Permission guard ────────────────────────────────────────────────────────

/// System locations that P6 never modifies without an explicit confirmation.
pub fn is_protected(path: &Path) -> bool {
    let norm = to_string(path).replace('\\', "/").trim_end_matches('/').to_lowercase();
    // A drive / filesystem root itself.
    if norm.is_empty() || (norm.len() == 2 && norm.ends_with(':')) || norm == "/" {
        return true;
    }
    #[cfg(windows)]
    let roots: Vec<String> = {
        let win = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
        let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| "C:\\Program Files".into());
        let pf86 = std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| "C:\\Program Files (x86)".into());
        let pd = std::env::var("ProgramData").unwrap_or_else(|_| "C:\\ProgramData".into());
        vec![win, pf, pf86, pd]
    };
    #[cfg(not(windows))]
    let roots: Vec<String> = ["/bin", "/boot", "/dev", "/etc", "/lib", "/lib64", "/proc", "/root", "/sbin", "/sys", "/usr", "/var", "/opt"].iter().map(|s| s.to_string()).collect();
    roots.iter().any(|r| {
        let r = r.replace('\\', "/").trim_end_matches('/').to_lowercase();
        norm == r || norm.starts_with(&format!("{}/", r))
    })
}

pub fn guard_writable(path: &Path, force: bool) -> Result<(), String> {
    if !force && is_protected(path) {
        return Err(format!("PROTECTED: {} is a system location. Confirm to continue.", path.display()));
    }
    Ok(())
}

// ── Mutations ───────────────────────────────────────────────────────────────

/// "name.ext" → "name (2).ext", "name (3).ext", … until it does not exist in `dir`.
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let candidate = dir.join(name);
    if !candidate.exists() {
        return candidate;
    }
    let p = Path::new(name);
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| name.to_string());
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2..).map(|n| dir.join(format!("{} ({}){}", stem, n, ext))).find(|c| !c.exists()).expect("unbounded range")
}

fn validate_name(name: &str) -> Result<(), String> {
    let bad = ['/', '\\', ':', '*', '?', '"', '<', '>', '|'];
    if name.trim().is_empty() || name == "." || name == ".." || name.chars().any(|c| bad.contains(&c)) {
        return Err(format!("Invalid name: \"{}\"", name));
    }
    Ok(())
}

pub fn create_folder(parent: &str, name: &str) -> Result<Entry, String> {
    validate_name(name)?;
    let parent = Path::new(parent);
    guard_writable(parent, false)?;
    let target = unique_path(parent, name);
    fs::create_dir(&target).map_err(|e| friendly(e, &target))?;
    entry_for(&target).ok_or_else(|| "Created folder vanished".into())
}

pub fn create_file(parent: &str, name: &str) -> Result<Entry, String> {
    validate_name(name)?;
    let parent = Path::new(parent);
    guard_writable(parent, false)?;
    let target = unique_path(parent, name);
    fs::File::create(&target).map_err(|e| friendly(e, &target))?;
    entry_for(&target).ok_or_else(|| "Created file vanished".into())
}

pub fn rename(path: &str, new_name: &str) -> Result<Entry, String> {
    validate_name(new_name)?;
    let src = Path::new(path);
    guard_writable(src, false)?;
    let dst = src.parent().ok_or("Cannot rename a root")?.join(new_name);
    let case_only = to_string(&dst).to_lowercase() == path.to_lowercase();
    if dst.exists() && !case_only {
        return Err(format!("Already exists: {}", dst.display()));
    }
    fs::rename(src, &dst).map_err(|e| friendly(e, src))?;
    entry_for(&dst).ok_or_else(|| "Renamed item vanished".into())
}

pub fn delete(paths: &[String], permanent: bool, force: bool) -> Result<(), String> {
    for p in paths {
        guard_writable(Path::new(p), force)?;
    }
    if permanent {
        for p in paths {
            let path = Path::new(p);
            let res = if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
            res.map_err(|e| friendly(e, path))?;
        }
        Ok(())
    } else {
        trash::delete_all(paths).map_err(|e| format!("Could not move to Recycle Bin: {}", e))
    }
}

fn copy_recursive(src: &Path, dst: &Path) -> io::Result<()> {
    if src.is_dir() {
        fs::create_dir_all(dst)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            copy_recursive(&entry.path(), &dst.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        fs::copy(src, dst).map(|_| ())
    }
}

/// Moved/copied item: where it was and where it is now (for undo + index updates).
#[derive(Serialize, Clone, Debug)]
pub struct Transfer {
    pub from: String,
    pub to: String,
}

/// Copy (`is_move == false`) or move items into `dest_dir`. Name clashes get " (2)".
pub fn transfer(paths: &[String], dest_dir: &str, is_move: bool, force: bool) -> Result<Vec<Transfer>, String> {
    let dest = Path::new(dest_dir);
    if !dest.is_dir() {
        return Err(format!("Not a folder: {}", dest.display()));
    }
    guard_writable(dest, force)?;
    let dest_norm = to_string(dest).replace('\\', "/").to_lowercase();
    let mut done = Vec::new();
    for p in paths {
        let src = Path::new(p);
        if is_move {
            guard_writable(src, force)?;
        }
        let src_norm = p.replace('\\', "/").to_lowercase();
        if src.is_dir() && (dest_norm == src_norm || dest_norm.starts_with(&format!("{}/", src_norm))) {
            return Err(format!("Cannot put a folder inside itself: {}", src.display()));
        }
        let name = src.file_name().ok_or_else(|| format!("Bad source path: {}", p))?.to_string_lossy().to_string();
        // Moving into the folder it is already in: nothing to do.
        if is_move && src.parent().map(|par| to_string(par).replace('\\', "/").to_lowercase() == dest_norm).unwrap_or(false) {
            continue;
        }
        let target = unique_path(dest, &name);
        if is_move {
            if fs::rename(src, &target).is_err() {
                // Different volume: copy then delete.
                copy_recursive(src, &target).map_err(|e| friendly(e, src))?;
                let rm = if src.is_dir() { fs::remove_dir_all(src) } else { fs::remove_file(src) };
                rm.map_err(|e| friendly(e, src))?;
            }
        } else {
            copy_recursive(src, &target).map_err(|e| friendly(e, src))?;
        }
        done.push(Transfer { from: p.clone(), to: to_string(&target) });
    }
    Ok(done)
}

// ── Batch rename ────────────────────────────────────────────────────────────

/// Name comparison as the file system sees it (case-insensitive on Windows/macOS).
fn fold(name: &str) -> String {
    if cfg!(any(windows, target_os = "macos")) { name.to_lowercase() } else { name.to_string() }
}

pub const MAX_BATCH: usize = 100_000;

/// Rename several items inside one folder: `items` are (path, new name).
/// Everything is checked before anything changes: valid names, one folder,
/// no two items with the same new name, no clash with a file outside the
/// batch. Swaps (a↔b) and case-only changes go through temporary names. If a
/// rename fails part-way, the ones already done are put back.
pub fn rename_batch(items: &[(String, String)], force: bool) -> Result<Vec<Transfer>, String> {
    if items.len() > MAX_BATCH {
        return Err("Too many items".into());
    }
    let items: Vec<&(String, String)> = items.iter().filter(|(p, n)| Path::new(p).file_name().map(|f| f.to_string_lossy() != n.as_str()).unwrap_or(true)).collect();
    let Some(first) = items.first() else { return Ok(vec![]) };
    let dir = Path::new(&first.0).parent().ok_or("Cannot rename a root")?.to_path_buf();
    let dir_key = crate::names::key(&to_string(&dir));
    let mut olds = std::collections::HashSet::new();
    let mut news = std::collections::HashSet::new();
    for (p, n) in &items {
        validate_name(n)?;
        let src = Path::new(p);
        let parent = src.parent().map(|x| crate::names::key(&to_string(x))).unwrap_or_default();
        if parent != dir_key {
            return Err("All items must be in the same folder".into());
        }
        if fs::symlink_metadata(src).is_err() {
            return Err(format!("Not found: {}", src.display()));
        }
        guard_writable(src, force)?;
        let old = src.file_name().map(|f| fold(&f.to_string_lossy())).unwrap_or_default();
        if !olds.insert(old) {
            return Err(format!("Listed twice: {}", src.display()));
        }
        if !news.insert(fold(n)) {
            return Err(format!("Two items would be named \"{}\"", n));
        }
    }
    for (_, n) in &items {
        if !olds.contains(&fold(n)) && fs::symlink_metadata(dir.join(n)).is_ok() {
            return Err(format!("Already exists: {}", dir.join(n).display()));
        }
    }

    // (where it is now, where it started) for rollback.
    let mut at: Vec<(PathBuf, PathBuf)> = Vec::with_capacity(items.len());
    let rollback = |at: &[(PathBuf, PathBuf)]| {
        for (now, orig) in at.iter().rev() {
            let _ = fs::rename(now, orig);
        }
    };
    let pid = std::process::id();
    for (i, (p, _)) in items.iter().enumerate() {
        let src = PathBuf::from(p);
        let tmp = dir.join(format!(".p6-rename-{pid}-{i}"));
        if let Err(e) = fs::rename(&src, &tmp) {
            rollback(&at);
            return Err(friendly(e, &src));
        }
        at.push((tmp, src));
    }
    for (i, (_, n)) in items.iter().enumerate() {
        let dst = dir.join(n);
        if let Err(e) = fs::rename(&at[i].0, &dst) {
            rollback(&at);
            return Err(friendly(e, &at[i].1));
        }
        at[i].0 = dst;
    }
    Ok(at.into_iter().map(|(now, orig)| Transfer { from: to_string(&orig), to: to_string(&now) }).collect())
}

// ── Folder size ─────────────────────────────────────────────────────────────

#[derive(Serialize, Clone, Copy, Debug, Default)]
pub struct DirSize {
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
    /// Folders that could not be read (permissions).
    pub skipped: u64,
}

#[derive(Default)]
pub struct SizeCounter {
    files: AtomicU64,
    dirs: AtomicU64,
    bytes: AtomicU64,
    skipped: AtomicU64,
}

impl SizeCounter {
    pub fn get(&self) -> DirSize {
        DirSize {
            files: self.files.load(Ordering::Relaxed),
            dirs: self.dirs.load(Ordering::Relaxed),
            bytes: self.bytes.load(Ordering::Relaxed),
            skipped: self.skipped.load(Ordering::Relaxed),
        }
    }
}

/// Add up everything under `dir`, subfolders in parallel. Links are counted
/// but not followed. Stops early when `cancel` is set.
pub fn dir_size(dir: &Path, acc: &SizeCounter, cancel: &AtomicBool) {
    use rayon::prelude::*;
    if cancel.load(Ordering::Relaxed) {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        acc.skipped.fetch_add(1, Ordering::Relaxed);
        return;
    };
    let (mut files, mut bytes) = (0u64, 0u64);
    let mut subs = Vec::new();
    for e in rd.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            subs.push(e.path());
        } else {
            files += 1;
            if ft.is_file() {
                bytes += e.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
    }
    acc.files.fetch_add(files, Ordering::Relaxed);
    acc.bytes.fetch_add(bytes, Ordering::Relaxed);
    acc.dirs.fetch_add(subs.len() as u64, Ordering::Relaxed);
    subs.par_iter().for_each(|d| dir_size(d, acc, cancel));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_sort_orders_numbers() {
        let mut v = vec!["file10", "file2", "file1"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, vec!["file1", "file2", "file10"]);
    }

    #[test]
    fn protects_roots() {
        #[cfg(windows)]
        assert!(is_protected(Path::new("C:\\")));
        #[cfg(not(windows))]
        assert!(is_protected(Path::new("/etc/passwd")));
    }

    #[test]
    fn transfer_refuses_folder_into_itself_and_never_overwrites() {
        let dir = std::env::temp_dir().join("p6-test-transfer");
        let _ = fs::remove_dir_all(&dir);
        let a = dir.join("A");
        let inner = a.join("inner");
        fs::create_dir_all(&inner).unwrap();
        fs::write(dir.join("f.txt"), "one").unwrap();
        fs::write(a.join("f.txt"), "two").unwrap();
        let s = |p: &Path| to_string(p);

        // Folder into its own child: refused.
        let err = transfer(&[s(&a)], &s(&inner), true, false).unwrap_err();
        assert!(err.contains("inside itself"));

        // Copy with a name clash: new name, original untouched.
        let done = transfer(&[s(&dir.join("f.txt"))], &s(&a), false, false).unwrap();
        assert!(done[0].to.ends_with("f (2).txt"));
        assert_eq!(fs::read_to_string(a.join("f.txt")).unwrap(), "two");

        // Move into the folder it is already in: no-op.
        assert!(transfer(&[s(&a.join("f.txt"))], &s(&a), true, false).unwrap().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rename_batch_swaps_checks_first_and_undoes() {
        let dir = std::env::temp_dir().join(format!("p6-test-batch-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a.txt"), "A").unwrap();
        fs::write(dir.join("b.txt"), "B").unwrap();
        fs::write(dir.join("c.txt"), "C").unwrap();
        let s = |n: &str| to_string(&dir.join(n));
        let pair = |a: &str, b: &str| (s(a), b.to_string());

        // Swap a and b, rename c (case only): all succeed.
        let done = rename_batch(&[pair("a.txt", "b.txt"), pair("b.txt", "a.txt"), pair("c.txt", "C.TXT")], false).unwrap();
        assert_eq!(done.len(), 3);
        assert_eq!(fs::read_to_string(dir.join("b.txt")).unwrap(), "A");
        assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "B");

        // Clash with a file outside the batch, or two equal targets: nothing changes.
        assert!(rename_batch(&[pair("a.txt", "b.txt")], false).unwrap_err().contains("Already exists"));
        assert!(rename_batch(&[pair("a.txt", "x.txt"), pair("b.txt", "x.txt")], false).is_err());
        assert!(rename_batch(&[pair("a.txt", "bad/name")], false).is_err());
        assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "B");

        // Undo = rename back with the reversed pairs.
        let back: Vec<(String, String)> = done.iter().map(|t| (t.to.clone(), Path::new(&t.from).file_name().unwrap().to_string_lossy().to_string())).collect();
        rename_batch(&back, false).unwrap();
        assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "A");
        assert!(fs::read_dir(&dir).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with(".p6-rename")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn dir_size_counts_and_cancels() {
        let dir = std::env::temp_dir().join(format!("p6-test-size-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("x/y")).unwrap();
        fs::write(dir.join("a"), "12345").unwrap();
        fs::write(dir.join("x/y/b"), "123").unwrap();
        let acc = SizeCounter::default();
        dir_size(&dir, &acc, &AtomicBool::new(false));
        let r = acc.get();
        assert_eq!((r.files, r.dirs, r.bytes), (2, 2, 8));
        let acc = SizeCounter::default();
        dir_size(&dir, &acc, &AtomicBool::new(true));
        assert_eq!(acc.get().files, 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_bad_names() {
        assert!(validate_name("a/b").is_err());
        assert!(validate_name("..").is_err());
        assert!(validate_name("  ").is_err());
        assert!(validate_name("Report v2.pdf").is_ok());
    }

    #[test]
    fn unique_path_appends_counter() {
        let dir = std::env::temp_dir().join("p6-test-unique");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a.txt"), "x").unwrap();
        assert_eq!(unique_path(&dir, "a.txt"), dir.join("a (2).txt"));
        let _ = fs::remove_dir_all(&dir);
    }
}
