//! File-system operations: listing, drives/places, create, rename, copy, move, delete.
//! Every mutating operation goes through `guard_writable`, which refuses system
//! locations unless the UI has explicitly confirmed (`force`).

use serde::Serialize;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Serialize, Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    /// Modified time, milliseconds since the Unix epoch.
    pub modified: i64,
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
        for letter in b'A'..=b'Z' {
            let root = format!("{}:\\", letter as char);
            if Path::new(&root).exists() {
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
