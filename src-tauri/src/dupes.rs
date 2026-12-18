//! Duplicate finder (docs/02-FEATURES.md A14.4).
//!
//! Files under a folder are grouped by size, then by a hash of their first
//! 64 KB, then by a hash of their whole content (SHA-256). Hard links to one
//! file are counted once. Only reading happens here; the UI recycles what the
//! user ticks through the normal delete command (one undoable change).

use rayon::prelude::*;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const HEAD: usize = 64 * 1024;
/// Groups returned at most (biggest waste first).
const GROUPS_MAX: usize = 5000;

#[derive(Serialize, Clone, Debug)]
pub struct Dupe {
    pub path: String,
    pub mtime: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct Group {
    pub size: u64,
    pub files: Vec<Dupe>,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Found {
    pub groups: Vec<Group>,
    /// Bytes the extra copies take.
    pub waste: u64,
    pub scanned: u64,
    /// More groups than shown.
    pub more: bool,
}

fn hash(p: &Path, limit: Option<usize>, cancel: &AtomicBool) -> Option<[u8; 32]> {
    let mut f = File::open(p).ok()?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut left = limit.unwrap_or(usize::MAX);
    while left > 0 {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let want = buf.len().min(left);
        let n = f.read(&mut buf[..want]).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        left -= n;
    }
    Some(h.finalize().into())
}

/// Split each group by a key; groups of one are dropped.
fn split<K: Eq + std::hash::Hash + Send>(groups: Vec<Vec<PathBuf>>, key: impl Fn(&Path) -> Option<K> + Sync) -> Vec<Vec<PathBuf>> {
    groups
        .into_par_iter()
        .flat_map_iter(|g| {
            let mut by: HashMap<K, Vec<PathBuf>> = HashMap::new();
            for p in g {
                if let Some(k) = key(&p) {
                    by.entry(k).or_default().push(p);
                }
            }
            by.into_values().filter(|v| v.len() > 1).collect::<Vec<_>>()
        })
        .collect()
}

/// Find duplicates under `root` of at least `min_size` bytes (never empty files).
pub fn find(root: &Path, min_size: u64, cancel: &AtomicBool, progress: &(dyn Fn(u64, u64, &str) + Sync)) -> Result<Found, String> {
    if !root.is_dir() {
        return Err("That folder no longer exists.".into());
    }
    let min_size = min_size.max(1);
    let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    let mut scanned = 0u64;
    for ent in walkdir::WalkDir::new(root).follow_links(false).into_iter().filter_map(Result::ok) {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        if !ent.file_type().is_file() {
            continue;
        }
        let Ok(md) = ent.metadata() else { continue };
        scanned += 1;
        if scanned.is_multiple_of(4096) {
            progress(0, 0, &format!("Looking at {scanned} files"));
        }
        if md.len() >= min_size {
            by_size.entry(md.len()).or_default().push(ent.into_path());
        }
    }
    let groups: Vec<Vec<PathBuf>> = by_size.into_values().filter(|v| v.len() > 1).collect();
    // Hard links: one file under several names is not a duplicate of itself.
    let groups: Vec<Vec<PathBuf>> = groups
        .into_par_iter()
        .filter_map(|g| {
            let mut seen = HashSet::new();
            let g: Vec<PathBuf> = g.into_iter().filter(|p| crate::tags::file_identity(p).is_none_or(|id| seen.insert(id))).collect();
            (g.len() > 1).then_some(g)
        })
        .collect();
    let total: u64 = groups.iter().map(|g| g.len() as u64).sum();
    let done = AtomicU64::new(0);
    let tick = |p: &Path| {
        let n = done.fetch_add(1, Ordering::Relaxed) + 1;
        if n.is_multiple_of(64) || n == total {
            progress(n, total * 2, &p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
        }
    };
    let groups = split(groups, |p| {
        tick(p);
        hash(p, Some(HEAD), cancel)
    });
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    // Files no longer than HEAD were hashed whole already.
    let (small, big): (Vec<_>, Vec<_>) = groups.into_iter().partition(|g| std::fs::metadata(&g[0]).map(|m| m.len() as usize <= HEAD).unwrap_or(true));
    let mut groups = small;
    groups.extend(split(big, |p| {
        tick(p);
        hash(p, None, cancel)
    }));
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    let mut out: Vec<Group> = groups
        .into_iter()
        .filter_map(|g| {
            let size = std::fs::metadata(&g[0]).ok()?.len();
            let mut files: Vec<Dupe> =
                g.iter().map(|p| Dupe { path: crate::fsops::to_string(p), mtime: std::fs::metadata(p).map(|m| crate::fsops::mtime_ms(&m)).unwrap_or(0) }).collect();
            files.sort_by(|a, b| crate::fsops::natural_cmp(&a.path, &b.path));
            Some(Group { size, files })
        })
        .collect();
    let waste_of = |g: &Group| g.size * (g.files.len() as u64 - 1);
    out.sort_by(|a, b| waste_of(b).cmp(&waste_of(a)).then_with(|| a.files[0].path.cmp(&b.files[0].path)));
    let waste = out.iter().map(waste_of).sum();
    let more = out.len() > GROUPS_MAX;
    out.truncate(GROUPS_MAX);
    Ok(Found { groups: out, waste, scanned, more })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_true_duplicates_only() {
        let d = std::env::temp_dir().join(format!("p6-dupes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("sub")).unwrap();
        let big: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let mut big2 = big.clone();
        *big2.last_mut().unwrap() ^= 1; // same size and head, different end
        std::fs::write(d.join("a.bin"), &big).unwrap();
        std::fs::write(d.join("sub").join("a copy.bin"), &big).unwrap();
        std::fs::write(d.join("near.bin"), &big2).unwrap();
        std::fs::write(d.join("x.txt"), "same").unwrap();
        std::fs::write(d.join("y.txt"), "same").unwrap();
        std::fs::write(d.join("z.txt"), "diff").unwrap();
        std::fs::write(d.join("e1"), "").unwrap();
        std::fs::write(d.join("e2"), "").unwrap();
        // A hard link is the same file, not a copy.
        std::fs::hard_link(d.join("x.txt"), d.join("x-link.txt")).unwrap();
        let cancel = AtomicBool::new(false);
        let f = find(&d, 1, &cancel, &|_, _, _| {}).unwrap();
        assert_eq!(f.groups.len(), 2, "{:?}", f.groups);
        assert_eq!(f.groups[0].size, 200_000);
        assert_eq!(f.groups[0].files.len(), 2);
        assert_eq!(f.groups[1].files.len(), 2);
        assert!(f.groups[1].files.iter().all(|x| x.path.ends_with(".txt")));
        assert_eq!(f.waste, 200_000 + 4);
        assert!(find(&d, 1000, &cancel, &|_, _, _| {}).unwrap().groups.len() == 1);
        let _ = std::fs::remove_dir_all(&d);
    }
}
