//! Durable tags (docs/02-FEATURES.md A12.3).
//!
//! Tags live in P6's data folder (`tags.json`), never in the files. Each tagged
//! item also keeps who it is: its file ID (Windows: volume serial + file index;
//! Linux: device + inode), size and a hash of its first 64 KB. When a tagged
//! path disappears (renamed or moved outside P6), `heal` finds the item again:
//! first by following other items moved with it, then by file ID, then among
//! indexed entries with the same name or size.

use crate::names::{self, NameIndex};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

pub const COLORS: [&str; 8] = ["red", "orange", "yellow", "green", "blue", "purple", "grey", "pink"];
const MAX_ITEMS: usize = 200_000;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct FileId {
    pub vol: u64,
    pub ino: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Entry {
    pub path: String,
    /// Bit `i` set = tag `i` (colour `COLORS[i]`).
    pub tags: u8,
    #[serde(default)]
    pub id: Option<FileId>,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub head: u32,
    #[serde(default)]
    pub is_dir: bool,
}

#[derive(Serialize, Deserialize, Clone)]
struct Store {
    /// Display names, one per colour.
    names: Vec<String>,
    items: HashMap<String, Entry>,
}

impl Default for Store {
    fn default() -> Self {
        Store { names: COLORS.iter().map(|c| capitalise(c)).collect(), items: HashMap::new() }
    }
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

#[derive(Serialize, Clone)]
pub struct View {
    pub names: Vec<String>,
    pub colors: Vec<&'static str>,
    /// (path, tag bits)
    pub items: Vec<(String, u8)>,
}

pub struct Tags {
    file: Option<PathBuf>,
    s: RwLock<Store>,
}

impl Tags {
    pub fn open(file: Option<PathBuf>) -> Tags {
        let s = file.as_ref().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice::<Store>(&b).ok()).unwrap_or_default();
        let mut s = s;
        s.names.resize(COLORS.len(), String::new());
        for (i, n) in s.names.iter_mut().enumerate() {
            if n.trim().is_empty() {
                *n = capitalise(COLORS[i]);
            }
        }
        Tags { file, s: RwLock::new(s) }
    }

    fn save(&self, s: &Store) {
        let Some(f) = &self.file else { return };
        let tmp = f.with_extension("tmp");
        if let Ok(b) = serde_json::to_vec(s)
            && std::fs::write(&tmp, b).is_ok()
        {
            let _ = std::fs::rename(&tmp, f);
        }
    }

    pub fn view(&self) -> View {
        let s = self.s.read();
        View { names: s.names.clone(), colors: COLORS.to_vec(), items: s.items.values().map(|e| (e.path.clone(), e.tags)).collect() }
    }

    pub fn is_empty(&self) -> bool {
        self.s.read().items.is_empty()
    }

    /// Add and remove tag bits on many paths.
    pub fn set(&self, paths: &[String], add: u8, remove: u8) -> Result<(), String> {
        let mut s = self.s.write();
        for p in paths {
            let k = names::key(p);
            let tags = (s.items.get(&k).map(|e| e.tags).unwrap_or(0) | add) & !remove;
            if tags == 0 {
                s.items.remove(&k);
                continue;
            }
            if let Some(e) = s.items.get_mut(&k) {
                e.tags = tags;
                continue;
            }
            if s.items.len() >= MAX_ITEMS {
                return Err(format!("At most {MAX_ITEMS} items can be tagged."));
            }
            let mut e = identify(Path::new(p)).ok_or_else(|| format!("Can't read {p}"))?;
            e.tags = tags;
            s.items.insert(k, e);
        }
        self.save(&s);
        Ok(())
    }

    pub fn set_names(&self, list: Vec<String>) {
        let mut s = self.s.write();
        for (i, n) in list.into_iter().take(COLORS.len()).enumerate() {
            let n: String = n.trim().chars().filter(|c| !c.is_control()).take(40).collect();
            s.names[i] = if n.is_empty() { capitalise(COLORS[i]) } else { n };
        }
        self.save(&s);
    }

    /// Remove one tag from every item.
    pub fn clear(&self, bit: u8) {
        let mut s = self.s.write();
        s.items.retain(|_, e| {
            e.tags &= !(1 << bit);
            e.tags != 0
        });
        self.save(&s);
    }

    pub fn export_json(&self) -> String {
        let s = self.s.read();
        let items: Vec<serde_json::Value> = s
            .items
            .values()
            .map(|e| serde_json::json!({ "path": e.path, "tags": (0..8).filter(|i| e.tags & (1 << i) != 0).map(|i| s.names[i].clone()).collect::<Vec<_>>() }))
            .collect();
        serde_json::to_string_pretty(&serde_json::json!({ "app": "P6", "tags": s.names, "items": items })).unwrap_or_default()
    }

    /// Tag name (or colour) → keys of the items carrying it. Unknown names give an empty set.
    pub fn keys_for(&self, name: &str) -> HashSet<String> {
        let s = self.s.read();
        let n = name.to_lowercase();
        let Some(bit) = s.names.iter().position(|x| x.to_lowercase() == n).or_else(|| COLORS.iter().position(|c| *c == n)) else {
            return HashSet::new();
        };
        s.items.iter().filter(|(_, e)| e.tags & (1 << bit) != 0).map(|(k, _)| k.clone()).collect()
    }

    /// Fill a query's tag sets.
    pub fn resolve(&self, q: &mut crate::query::Query) {
        for n in q.tag_names() {
            let keys = self.keys_for(&n);
            q.tagged.insert(n, keys);
        }
    }

    /// Re-link items whose path no longer exists. `under` limits the check to
    /// items at or below those paths (None = all). Returns how many moved.
    pub fn heal(&self, idx: &NameIndex, under: Option<&[String]>) -> usize {
        let prefixes: Option<Vec<(String, String)>> = under.map(|u| u.iter().map(|p| (names::key(p), names::dir_prefix(p))).collect());
        let mut missing: Vec<(String, Entry)> = {
            let s = self.s.read();
            s.items
                .iter()
                .filter(|(k, _)| prefixes.as_ref().is_none_or(|ps| ps.iter().any(|(eq, pre)| *k == eq || k.starts_with(pre.as_str()))))
                .filter(|(_, e)| std::fs::symlink_metadata(&e.path).is_err())
                .map(|(k, e)| (k.clone(), e.clone()))
                .collect()
        };
        if missing.is_empty() {
            return 0;
        }
        // Parents first, so their children can follow them.
        missing.sort_by_key(|(k, _)| k.len());
        let mut moves: Vec<(String, String)> = vec![]; // old dir prefix → new dir prefix (keys and real paths)
        let mut found: Vec<(String, Entry)> = vec![];
        let mut taken: HashSet<String> = self.s.read().items.keys().cloned().collect();
        for (k, e) in missing {
            let hit = follow(&e, &moves).or_else(|| by_id(&e)).or_else(|| by_search(&e, idx, &taken));
            let Some(newp) = hit else { continue };
            let nk = names::key(&newp);
            if taken.contains(&nk) {
                continue;
            }
            // Remember the move of this item's folder (and of itself, for a folder).
            if let (Some(op), Some(np)) = (Path::new(&e.path).parent(), Path::new(&newp).parent()) {
                moves.push((op.to_string_lossy().into_owned(), np.to_string_lossy().into_owned()));
            }
            if e.is_dir {
                moves.push((e.path.clone(), newp.clone()));
            }
            taken.insert(nk);
            found.push((k, Entry { path: newp, ..e }));
        }
        if found.is_empty() {
            return 0;
        }
        let mut s = self.s.write();
        let n = found.len();
        for (old, mut e) in found {
            s.items.remove(&old);
            if let Some(fresh) = identify(Path::new(&e.path)) {
                e.id = fresh.id;
                e.size = fresh.size;
                e.head = fresh.head;
            }
            s.items.insert(names::key(&e.path), e);
        }
        self.save(&s);
        n
    }
}

/// Same item? File IDs decide when both are known; otherwise size and head hash.
fn same(e: &Entry, now: &Entry) -> bool {
    if e.is_dir != now.is_dir {
        return false;
    }
    match (e.id, now.id) {
        (Some(a), Some(b)) => a == b,
        _ => !e.is_dir && e.size == now.size && e.head == now.head,
    }
}

/// The item's folder (or an ancestor) moved: look in the new place.
fn follow(e: &Entry, moves: &[(String, String)]) -> Option<String> {
    let k = names::key(&e.path);
    for (old, new) in moves.iter().rev() {
        let pre = names::dir_prefix(old);
        if k.starts_with(&pre) {
            let rest = &e.path[pre.len()..];
            let cand = Path::new(new).join(rest);
            if let Some(now) = identify(&cand)
                && same(e, &now)
            {
                return Some(cand.to_string_lossy().into_owned());
            }
        }
    }
    None
}

fn by_search(e: &Entry, idx: &NameIndex, taken: &HashSet<String>) -> Option<String> {
    let name = Path::new(&e.path).file_name()?.to_string_lossy().to_lowercase();
    idx.candidates(&name, e.size, e.is_dir, 300).into_iter().filter(|p| !taken.contains(&names::key(p))).find(|p| identify(Path::new(p)).is_some_and(|now| same(e, &now)))
}

fn head_hash(p: &Path) -> u32 {
    let mut buf = vec![0u8; 64 * 1024];
    let Ok(mut f) = std::fs::File::open(p) else { return 0 };
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..]) {
            Ok(0) | Err(_) => break,
            Ok(k) => n += k,
        }
    }
    crc32fast::hash(&buf[..n])
}

/// The file system's own ID of `p` (the same for hard links to one file).
pub fn file_identity(p: &Path) -> Option<FileId> {
    let md = std::fs::metadata(p).ok()?;
    file_id(p, &md)
}

/// Who is at `p` now.
pub fn identify(p: &Path) -> Option<Entry> {
    let md = std::fs::metadata(p).ok()?;
    let is_dir = md.is_dir();
    Some(Entry {
        path: p.to_string_lossy().into_owned(),
        tags: 0,
        id: file_id(p, &md),
        size: if is_dir { 0 } else { md.len() },
        head: if is_dir { 0 } else { head_hash(p) },
        is_dir,
    })
}

#[cfg(unix)]
fn file_id(_p: &Path, md: &std::fs::Metadata) -> Option<FileId> {
    use std::os::unix::fs::MetadataExt;
    Some(FileId { vol: md.dev(), ino: md.ino() })
}

#[cfg(unix)]
fn by_id(_e: &Entry) -> Option<String> {
    None // no open-by-inode on Linux; the index search covers it
}

#[cfg(windows)]
mod win {
    use super::FileId;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_DESCRIPTOR, FILE_ID_DESCRIPTOR_0, FILE_NAME_NORMALIZED, FILE_SHARE_DELETE, FILE_SHARE_READ,
        FILE_SHARE_WRITE, FileIdType, GetFileInformationByHandle, GetFinalPathNameByHandleW, OPEN_EXISTING, OpenFileById,
    };
    use windows::core::PCWSTR;

    struct H(HANDLE);
    impl Drop for H {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    fn open(p: &Path) -> Option<H> {
        let w: Vec<u16> = p.as_os_str().encode_wide().chain(Some(0)).collect();
        let h =
            unsafe { CreateFileW(PCWSTR(w.as_ptr()), 0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None) }.ok()?;
        Some(H(h))
    }

    pub fn file_id(p: &Path) -> Option<FileId> {
        let h = open(p)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        unsafe { GetFileInformationByHandle(h.0, &mut info) }.ok()?;
        Some(FileId { vol: info.dwVolumeSerialNumber as u64, ino: ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64 })
    }

    /// Where the file with this ID is now, on the volume of `old` (any folder of it that still exists).
    pub fn path_of(old: &Path, id: FileId) -> Option<String> {
        let hint = old.ancestors().skip(1).find(|a| a.exists()).and_then(open)?;
        // The hint must be on the same volume as the ID.
        if file_id_of(&hint)?.vol != id.vol {
            return None;
        }
        let desc = FILE_ID_DESCRIPTOR { dwSize: std::mem::size_of::<FILE_ID_DESCRIPTOR>() as u32, Type: FileIdType, Anonymous: FILE_ID_DESCRIPTOR_0 { FileId: id.ino as i64 } };
        let h = H(unsafe { OpenFileById(hint.0, &desc, 0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, FILE_FLAG_BACKUP_SEMANTICS) }.ok()?);
        let mut buf = vec![0u16; 1024];
        let n = unsafe { GetFinalPathNameByHandleW(h.0, &mut buf, FILE_NAME_NORMALIZED) } as usize;
        if n == 0 || n >= buf.len() {
            return None;
        }
        let s = String::from_utf16_lossy(&buf[..n]);
        Some(if let Some(unc) = s.strip_prefix(r"\\?\UNC\") { format!(r"\\{unc}") } else { s.strip_prefix(r"\\?\").unwrap_or(&s).to_string() })
    }

    fn file_id_of(h: &H) -> Option<FileId> {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        unsafe { GetFileInformationByHandle(h.0, &mut info) }.ok()?;
        Some(FileId { vol: info.dwVolumeSerialNumber as u64, ino: ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64 })
    }
}

#[cfg(windows)]
fn file_id(p: &Path, _md: &std::fs::Metadata) -> Option<FileId> {
    win::file_id(p)
}

#[cfg(windows)]
fn by_id(e: &Entry) -> Option<String> {
    let id = e.id?;
    let p = win::path_of(Path::new(&e.path), id)?;
    // Deleted files can linger in the Recycle Bin with the same ID: not "moved".
    if p.to_lowercase().contains("\\$recycle.bin\\") {
        return None;
    }
    Some(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_follow_a_rename_and_a_move() {
        let d = std::env::temp_dir().join(format!("p6-tags-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("a/sub")).unwrap();
        // Long names (the temp folder may be given in 8.3 form; Windows reports long names).
        let d = PathBuf::from(std::fs::canonicalize(&d).unwrap().to_string_lossy().trim_start_matches(r"\\?\").to_string());
        std::fs::create_dir_all(d.join("b")).unwrap();
        let f1 = d.join("a/one.txt");
        let f2 = d.join("a/sub/two.txt");
        std::fs::write(&f1, "first file").unwrap();
        std::fs::write(&f2, "second file").unwrap();
        let t = Tags::open(Some(d.join("tags.json")));
        let s = |p: &Path| p.to_string_lossy().into_owned();
        t.set(&[s(&f1), s(&f2), s(&d.join("a/sub"))], 1 << 2, 0).unwrap();
        t.set(&[s(&f1)], 1 << 4, 0).unwrap();
        assert_eq!(t.keys_for("yellow").len(), 3);
        assert_eq!(t.keys_for("Blue").len(), 1);

        // Rename one file and move the sub folder, as another program would.
        let f1n = d.join("a/uno.txt");
        std::fs::rename(&f1, &f1n).unwrap();
        std::fs::rename(d.join("a/sub"), d.join("b/sub")).unwrap();
        let mut idx = NameIndex::default();
        for p in [&f1n, &d.join("b/sub/two.txt")] {
            idx.upsert(names::Item::new(s(p), false, std::fs::metadata(p).unwrap().len(), 0));
        }
        idx.upsert(names::Item::new(s(&d.join("b/sub")), true, 0, 0));
        assert_eq!(t.heal(&idx, None), 3);
        let keys = t.keys_for("yellow");
        assert!(keys.contains(&names::key(&s(&f1n))));
        assert!(keys.contains(&names::key(&s(&d.join("b/sub/two.txt")))));
        assert!(keys.contains(&names::key(&s(&d.join("b/sub")))));
        assert!(t.keys_for("blue").contains(&names::key(&s(&f1n))));

        // Survives a reload; names can be changed; removing the last tag forgets the item.
        let t2 = Tags::open(Some(d.join("tags.json")));
        assert_eq!(t2.view().items.len(), 3);
        t2.set_names(vec!["Red".into(), "Orange".into(), "Work".into()]);
        assert_eq!(t2.keys_for("work").len(), 3);
        assert_eq!(t2.keys_for("yellow").len(), 3); // the colour still works
        t2.set(&[s(&f1n)], 0, 0xff).unwrap();
        assert_eq!(t2.view().items.len(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }
}
