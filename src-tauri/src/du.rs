//! Disk usage (docs/02-FEATURES.md A14.3).
//!
//! A scan walks a folder once and keeps a compact tree in memory: every folder,
//! and per folder only its largest files (the rest summed as one "smaller
//! files" row). The UI asks for one level at a time (`children`), so a drive
//! with millions of files never crosses IPC whole. The last few scans are kept.

use parking_lot::Mutex;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Files kept by name per folder; the rest are summed.
const FILES_PER_DIR: usize = 300;
/// Rows one `children` call returns.
const ROWS_MAX: usize = 2000;
/// Scans kept for drilling in.
const KEEP: usize = 3;

struct Dir {
    name: String,
    size: u64,
    files: u64,
    dirs: Vec<usize>,
    /// (name, size, mtime): the largest files directly here.
    top: Vec<(String, u64, i64)>,
    rest_size: u64,
    rest_count: u64,
}

pub struct Scan {
    root: PathBuf,
    dirs: Vec<Dir>,
    /// Folders that could not be read.
    pub denied: u64,
}

#[derive(Serialize, Clone, Debug)]
pub struct Row {
    pub name: String,
    /// Full path; empty for the "smaller files" row.
    pub path: String,
    pub size: u64,
    pub is_dir: bool,
    /// Files inside (folders), 1 for a file, the count for "smaller files".
    pub files: u64,
    pub mtime: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct Level {
    pub path: String,
    pub size: u64,
    pub files: u64,
    pub rows: Vec<Row>,
}

/// Count `root`. `progress(files, bytes)` is called now and then.
pub fn scan(root: &Path, cancel: &AtomicBool, progress: &dyn Fn(u64, u64)) -> Result<Scan, String> {
    if !root.is_dir() {
        return Err("That folder no longer exists.".into());
    }
    let mut dirs = vec![Dir { name: String::new(), size: 0, files: 0, dirs: vec![], top: vec![], rest_size: 0, rest_count: 0 }];
    // walkdir yields a folder before its contents, depth first: a stack of
    // (depth, index) finds each entry's parent.
    let mut stack: Vec<usize> = vec![0];
    let (mut n, mut bytes, mut denied) = (0u64, 0u64, 0u64);
    let walk = walkdir::WalkDir::new(root).follow_links(false).min_depth(1).into_iter();
    for ent in walk {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let ent = match ent {
            Ok(e) => e,
            Err(_) => {
                denied += 1;
                continue;
            }
        };
        let depth = ent.depth();
        stack.truncate(depth);
        let Some(&parent) = stack.last() else { continue };
        let ft = ent.file_type();
        let name = ent.file_name().to_string_lossy().to_string();
        if ft.is_dir() {
            let i = dirs.len();
            dirs.push(Dir { name, size: 0, files: 0, dirs: vec![], top: vec![], rest_size: 0, rest_count: 0 });
            dirs[parent].dirs.push(i);
            stack.push(i);
        } else if ft.is_file() {
            let md = ent.metadata().ok();
            let size = md.as_ref().map(|m| m.len()).unwrap_or(0);
            let mtime = md.as_ref().map(crate::fsops::mtime_ms).unwrap_or(0);
            let d = &mut dirs[parent];
            d.top.push((name, size, mtime));
            if d.top.len() > FILES_PER_DIR * 2 {
                d.top.sort_unstable_by_key(|f| std::cmp::Reverse(f.1));
                for (_, s, _) in d.top.drain(FILES_PER_DIR..) {
                    d.rest_size += s;
                    d.rest_count += 1;
                }
            }
            for &a in &stack {
                dirs[a].size += size;
                dirs[a].files += 1;
            }
            n += 1;
            bytes += size;
            if n.is_multiple_of(4096) {
                progress(n, bytes);
            }
        }
        // Links and other special entries take no space of their own here.
    }
    for d in &mut dirs {
        d.top.sort_unstable_by_key(|f| std::cmp::Reverse(f.1));
        if d.top.len() > FILES_PER_DIR {
            for (_, s, _) in d.top.drain(FILES_PER_DIR..) {
                d.rest_size += s;
                d.rest_count += 1;
            }
        }
    }
    progress(n, bytes);
    Ok(Scan { root: root.to_path_buf(), dirs, denied })
}

impl Scan {
    pub fn total(&self) -> (u64, u64) {
        (self.dirs[0].size, self.dirs[0].files)
    }

    fn find(&self, path: &Path) -> Option<usize> {
        let rel = path.strip_prefix(&self.root).ok()?;
        let mut at = 0;
        for part in rel.components() {
            let want = part.as_os_str().to_string_lossy();
            at = *self.dirs[at].dirs.iter().find(|&&i| self.dirs[i].name == want)?;
        }
        Some(at)
    }

    /// One folder's contents, largest first.
    pub fn children(&self, path: &Path) -> Option<Level> {
        let at = self.find(path)?;
        let d = &self.dirs[at];
        let mut rows: Vec<Row> = d
            .dirs
            .iter()
            .map(|&i| {
                let c = &self.dirs[i];
                Row { name: c.name.clone(), path: crate::fsops::to_string(&path.join(&c.name)), size: c.size, is_dir: true, files: c.files, mtime: 0 }
            })
            .chain(d.top.iter().map(|(n, s, m)| Row { name: n.clone(), path: crate::fsops::to_string(&path.join(n)), size: *s, is_dir: false, files: 1, mtime: *m }))
            .collect();
        rows.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.name.cmp(&b.name)));
        let mut rest = (d.rest_size, d.rest_count);
        if rows.len() > ROWS_MAX {
            for r in rows.drain(ROWS_MAX..) {
                rest.0 += r.size;
                rest.1 += r.files;
            }
        }
        if rest.1 > 0 {
            rows.push(Row { name: format!("{} smaller files", rest.1), path: String::new(), size: rest.0, is_dir: false, files: rest.1, mtime: 0 });
        }
        Some(Level { path: crate::fsops::to_string(path), size: d.size, files: d.files, rows })
    }

    /// Something under `path` was removed (recycled from the map): subtract it.
    pub fn remove(&mut self, path: &Path) {
        let Some(parent) = path.parent() else { return };
        let Some(pi) = self.find(parent) else { return };
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let (size, files) = if let Some(k) = self.dirs[pi].dirs.iter().position(|&i| self.dirs[i].name == name) {
            let i = self.dirs[pi].dirs.remove(k);
            (self.dirs[i].size, self.dirs[i].files)
        } else if let Some(k) = self.dirs[pi].top.iter().position(|(n, _, _)| *n == name) {
            (self.dirs[pi].top.remove(k).1, 1)
        } else {
            return;
        };
        // Subtract from the folder and every folder above it.
        let rel = parent.strip_prefix(&self.root).map(Path::to_path_buf).unwrap_or_default();
        let mut at = 0;
        self.dirs[0].size = self.dirs[0].size.saturating_sub(size);
        self.dirs[0].files = self.dirs[0].files.saturating_sub(files);
        for part in rel.components() {
            let want = part.as_os_str().to_string_lossy();
            let Some(&i) = self.dirs[at].dirs.iter().find(|&&i| self.dirs[i].name == want) else { return };
            at = i;
            self.dirs[at].size = self.dirs[at].size.saturating_sub(size);
            self.dirs[at].files = self.dirs[at].files.saturating_sub(files);
        }
    }
}

static SCANS: Mutex<Vec<(u32, Scan)>> = Mutex::new(Vec::new());

pub fn keep(id: u32, s: Scan) {
    let mut v = SCANS.lock();
    v.push((id, s));
    if v.len() > KEEP {
        v.remove(0);
    }
}

pub fn with<R>(id: u32, f: impl FnOnce(&mut Scan) -> R) -> Result<R, String> {
    let mut v = SCANS.lock();
    let s = v.iter_mut().find(|(i, _)| *i == id).ok_or("That count is no longer kept. Count again.")?;
    Ok(f(&mut s.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_levels_and_removals() {
        let d = std::env::temp_dir().join(format!("p6-du-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("a/b")).unwrap();
        std::fs::create_dir_all(d.join("c")).unwrap();
        std::fs::write(d.join("a/b/big.bin"), vec![0u8; 5000]).unwrap();
        std::fs::write(d.join("a/one.txt"), vec![0u8; 100]).unwrap();
        std::fs::write(d.join("top.txt"), vec![0u8; 10]).unwrap();
        for i in 0..(FILES_PER_DIR + 5) {
            std::fs::write(d.join("c").join(format!("f{i}.txt")), vec![0u8; 1]).unwrap();
        }
        let cancel = AtomicBool::new(false);
        let mut s = scan(&d, &cancel, &|_, _| {}).unwrap();
        let total = 5000 + 100 + 10 + (FILES_PER_DIR as u64 + 5);
        assert_eq!(s.total(), (total, 3 + FILES_PER_DIR as u64 + 5));
        let top = s.children(&d).unwrap();
        assert_eq!(top.rows[0].name, "a");
        assert_eq!(top.rows[0].size, 5100);
        assert!(top.rows[0].is_dir);
        let c = s.children(&d.join("c")).unwrap();
        assert_eq!(c.rows.len(), FILES_PER_DIR + 1);
        assert_eq!(c.rows.last().unwrap().name, "5 smaller files");
        s.remove(&d.join("a").join("b"));
        assert_eq!(s.children(&d).unwrap().rows[0].name, "c");
        assert_eq!(s.total().0, total - 5000);
        assert!(s.children(&d.join("nope")).is_none());
        let _ = std::fs::remove_dir_all(&d);
    }
}
