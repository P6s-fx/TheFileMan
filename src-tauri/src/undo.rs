//! Undo journal (Phase 11): every change P6 makes to files is recorded on disk,
//! so Ctrl+Z / Ctrl+Y work for renames, moves, copies, recycles and new items,
//! also after P6 restarts. Undo never overwrites: it first checks that each item
//! is still where the journal says and that its old place is free, and skips
//! (with a reason) anything that changed since.

use crate::{fsops, indexer, xfer};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Rename,
    Move,
    Copy,
    /// Sent to the Recycle Bin / Trash. Items are (original path, "").
    Recycle,
    /// New folder or file. Items are ("dir" | "file", path).
    Create,
    /// A file rewritten in place (a ZIP changed inside P6). Items are
    /// (the file, its previous version kept in `kept_dir()`); undo and redo swap them.
    Swap,
    /// Several changes made as one (a sync, a rules run): `parts` holds them in
    /// the order they happened; undo runs them backwards.
    Batch,
}

/// Where earlier versions for `Kind::Swap` are kept until their entry leaves History.
pub fn kept_dir() -> std::path::PathBuf {
    crate::indexer::data_dir().join("undo-files")
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Op {
    pub id: String,
    /// Unix ms.
    pub at: i64,
    pub kind: Kind,
    /// Shown in History, e.g. `Moved 3 items to "Invoices"`.
    pub label: String,
    /// (from, to) pairs; see `Kind` for the special cases.
    pub items: Vec<(String, String)>,
    /// Old files that a Replace sent to the Recycle Bin (restored on undo).
    #[serde(default)]
    pub replaced: Vec<String>,
    #[serde(default)]
    pub undone: bool,
    /// Undone, and a newer change was made after it: it can no longer be redone.
    #[serde(default)]
    pub closed: bool,
    /// When the last undo or redo of this entry happened (for finding recycled items).
    #[serde(default)]
    pub touched: i64,
    /// `Kind::Batch` only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<Op>,
}

/// One step of a batch, for `record_batch`.
pub fn part(kind: Kind, items: Vec<(String, String)>, replaced: Vec<String>) -> Op {
    Op { id: String::new(), at: 0, kind, label: String::new(), items, replaced, undone: false, closed: false, touched: 0, parts: vec![] }
}

/// Record several changes as one History entry. Empty parts are dropped.
pub fn record_batch(label: String, parts: Vec<Op>) {
    let mut parts: Vec<Op> = parts.into_iter().filter(|p| !p.items.is_empty()).collect();
    match parts.len() {
        0 => {}
        1 => {
            let p = parts.remove(0);
            record(p.kind, label, p.items, p.replaced);
        }
        _ => {
            let items = parts.iter().flat_map(|p| p.items.clone()).collect();
            record_op(Kind::Batch, label, items, vec![], parts);
        }
    }
}

/// One History row: the entry plus what can be done with it now.
#[derive(Serialize, Clone, Debug)]
pub struct Row {
    #[serde(flatten)]
    pub op: Op,
    pub can_undo: bool,
    pub can_redo: bool,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Report {
    pub label: String,
    pub done: usize,
    pub skipped: Vec<String>,
    /// Paths to select afterwards.
    pub paths: Vec<String>,
}

const KEEP: usize = 200;
static LOCK: Mutex<()> = Mutex::new(());

fn file() -> PathBuf {
    indexer::data_dir().join("undo.json")
}

fn load() -> Vec<Op> {
    fs::read(file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn store(ops: &[Op]) -> Result<(), String> {
    let f = file();
    if let Some(d) = f.parent() {
        fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let tmp = f.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_vec(ops).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &f).map_err(|e| e.to_string())
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Record a change that just happened. Recording never fails the change itself.
pub fn record(kind: Kind, label: String, items: Vec<(String, String)>, replaced: Vec<String>) {
    record_op(kind, label, items, replaced, vec![]);
}

fn record_op(kind: Kind, label: String, items: Vec<(String, String)>, replaced: Vec<String>, parts: Vec<Op>) {
    if items.is_empty() {
        return;
    }
    let _g = LOCK.lock();
    let mut ops = load();
    let at = now_ms();
    // A new change ends redo for everything undone before it, for good.
    for o in ops.iter_mut().filter(|o| o.undone) {
        o.closed = true;
    }
    ops.push(Op { id: format!("{at}-{}", ops.len()), at, kind, label, items, replaced, undone: false, closed: false, touched: at, parts });
    if ops.len() > KEEP {
        let cut = ops.len() - KEEP;
        for old in ops.drain(..cut) {
            forget(&old);
        }
    }
    let _ = store(&ops);
}

/// An entry left History: drop the earlier versions only it was keeping.
fn forget(op: &Op) {
    op.parts.iter().for_each(forget);
    if op.kind == Kind::Swap {
        for (_, kept) in &op.items {
            if Path::new(kept).starts_with(kept_dir()) {
                let _ = fs::remove_file(kept);
            }
        }
    }
}

/// Newest first, with what Ctrl+Z / Ctrl+Y would do.
pub fn history(limit: usize) -> Vec<Row> {
    let ops = load();
    let redo = redo_index(&ops);
    ops.iter().enumerate().rev().take(limit).map(|(i, op)| Row { can_undo: !op.undone, can_redo: Some(i) == redo, op: op.clone() }).collect()
}

/// Redo picks the oldest undone entry above the newest active one, so a series
/// of undos is redone in order. A new change after undos ends redo for them.
fn redo_index(ops: &[Op]) -> Option<usize> {
    let start = ops.iter().rposition(|o| !o.undone || o.closed).map_or(0, |i| i + 1);
    (start < ops.len()).then_some(start)
}

fn name(p: &str) -> String {
    Path::new(p).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

fn exists(p: &str) -> bool {
    fs::symlink_metadata(p).is_ok()
}

/// Move `from` to exactly `to` (also across volumes); `to` must be free.
pub fn move_to(from: &str, to: &str) -> Result<(), String> {
    put(from, to)
}

/// Move `from` to `to` (both full paths), across volumes if needed. `to` must be free.
fn put(from: &str, to: &str) -> Result<(), String> {
    let t = Path::new(to);
    if let Some(parent) = t.parent() {
        fs::create_dir_all(parent).map_err(|e| fsops::friendly(e, parent))?;
    }
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    // Different volume: the transfer engine (copy, then delete the original).
    let dir = fsops::to_string(t.parent().ok_or("Bad path")?);
    let plan = xfer::plan(&[from.to_string()], &dir, true, &Default::default(), xfer::Verify::Off)?;
    let (c, p) = (Default::default(), Default::default());
    let out = xfer::run(plan, &xfer::Ctl { cancel: &c, paused: &p, progress: &|_, _, _| {} }, false, false)?;
    if let Some((_, e)) = out.failed.first() {
        return Err(e.clone());
    }
    // The engine keeps the name; give it the wanted one.
    match out.targets.first() {
        Some(got) if fsops::to_string(Path::new(got)) != to => fs::rename(got, to).map_err(|e| fsops::friendly(e, t)),
        _ => Ok(()),
    }
}

/// Copy `from` to exactly `to` (a file or a whole folder) with the transfer engine.
pub fn copy_to(from: &str, to: &str) -> Result<(), String> {
    let t = Path::new(to);
    let dir = fsops::to_string(t.parent().ok_or("Bad path")?);
    if exists(to) {
        return Err(format!("Something is already at {to}"));
    }
    let plan = xfer::plan(&[from.to_string()], &dir, false, &Default::default(), xfer::Verify::Off)?;
    let (c, p) = (Default::default(), Default::default());
    let out = xfer::run(plan, &xfer::Ctl { cancel: &c, paused: &p, progress: &|_, _, _| {} }, false, false)?;
    if let Some((_, e)) = out.failed.first() {
        return Err(e.clone());
    }
    match out.targets.first() {
        Some(got) if fsops::to_string(Path::new(got)) != to => fs::rename(got, to).map_err(|e| fsops::friendly(e, t)),
        _ => Ok(()),
    }
}

fn recycle(paths: &[String]) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    trash::delete_all(paths).map_err(|e| format!("Could not move to the Recycle Bin: {e}"))
}

/// Undo the entry `id`, or the newest active one.
pub fn undo(id: Option<&str>) -> Result<Report, String> {
    let _g = LOCK.lock();
    let mut ops = load();
    let i = match id {
        Some(id) => ops.iter().position(|o| o.id == id).ok_or("That change is no longer in History.")?,
        None => ops.iter().rposition(|o| !o.undone).ok_or("Nothing to undo.")?,
    };
    if ops[i].undone {
        return Err("Already undone.".into());
    }
    let rep = apply(&ops[i], false)?;
    ops[i].undone = true;
    ops[i].touched = now_ms();
    store(&ops)?;
    Ok(rep)
}

/// Redo the entry `id`, or the one Ctrl+Y would pick.
pub fn redo(id: Option<&str>) -> Result<Report, String> {
    let _g = LOCK.lock();
    let mut ops = load();
    let i = match id {
        Some(id) => ops.iter().position(|o| o.id == id).ok_or("That change is no longer in History.")?,
        None => redo_index(&ops).ok_or("Nothing to redo.")?,
    };
    if !ops[i].undone {
        return Err("Not undone, so nothing to redo.".into());
    }
    let rep = apply(&ops[i], true)?;
    ops[i].undone = false;
    ops[i].touched = now_ms();
    store(&ops)?;
    Ok(rep)
}

/// Undo (`forward == false`) or redo (`forward == true`) one entry.
fn apply(op: &Op, forward: bool) -> Result<Report, String> {
    let mut rep = Report { label: op.label.clone(), ..Default::default() };
    let since = op.touched.max(op.at);
    match (op.kind, forward) {
        (Kind::Batch, _) => {
            let order: Vec<&Op> = if forward { op.parts.iter().collect() } else { op.parts.iter().rev().collect() };
            for p in order {
                // Each part finds what it recycled from the batch's own times.
                let p = Op { at: op.at, touched: op.touched, label: op.label.clone(), ..p.clone() };
                match apply(&p, forward) {
                    Ok(r) => {
                        rep.done += r.done;
                        rep.skipped.extend(r.skipped);
                        rep.paths.extend(r.paths);
                    }
                    Err(e) => rep.skipped.push(e),
                }
            }
        }
        (Kind::Rename, _) => {
            // Renames stay in one folder: check all, then rename as one batch (swaps handled).
            let mut batch = Vec::new();
            for (from, to) in &op.items {
                let (cur, want) = if forward { (from, to) } else { (to, from) };
                if !exists(cur) {
                    rep.skipped.push(format!("{} is no longer there", name(cur)));
                } else {
                    batch.push((cur.clone(), name(want)));
                }
            }
            if !batch.is_empty() {
                let done = fsops::rename_batch(&batch, false)?;
                rep.done = done.len();
                rep.paths = done.into_iter().map(|t| t.to).collect();
            }
        }
        (Kind::Move, _) => {
            if forward {
                // The replaced files were restored by the undo: recycle them again first.
                recycle(&op.replaced.iter().filter(|p| exists(p)).cloned().collect::<Vec<_>>())?;
            }
            for (from, to) in &op.items {
                let (cur, want) = if forward { (from, to) } else { (to, from) };
                if !exists(cur) {
                    rep.skipped.push(format!("{} is no longer at {}", name(cur), cur));
                } else if exists(want) {
                    rep.skipped.push(format!("Something is already at {want}"));
                } else {
                    match put(cur, want) {
                        Ok(()) => {
                            rep.done += 1;
                            rep.paths.push(want.clone());
                        }
                        Err(e) => rep.skipped.push(e),
                    }
                }
            }
            if !forward {
                restore(&op.replaced, since, &mut rep);
            }
        }
        (Kind::Copy, false) => {
            let made: Vec<String> = op.items.iter().map(|(_, to)| to.clone()).filter(|p| exists(p)).collect();
            rep.skipped.extend(op.items.iter().filter(|(_, to)| !exists(to)).map(|(_, to)| format!("{} is no longer there", name(to))));
            // A copy that replaced a file sits where the old one belongs. Step it aside
            // first, so the Recycle Bin holds only the old file under that name while
            // it is restored; then the aside copy goes to the bin (redo copies again
            // from the source, so its name there does not matter).
            let mut aside = Vec::new();
            let mut plain = Vec::new();
            for p in &made {
                let held = format!("{p}.p6undo-{}", now_ms());
                if op.replaced.contains(p) && fs::rename(p, &held).is_ok() {
                    aside.push((held, p.clone()));
                } else {
                    plain.push(p.clone());
                }
            }
            restore(&op.replaced, since, &mut rep);
            for (held, orig) in &aside {
                if let Err(e) = recycle(std::slice::from_ref(held)) {
                    // Could not recycle it: put it back if its place is still free.
                    if !exists(orig) {
                        let _ = fs::rename(held, orig);
                    }
                    rep.skipped.push(format!("{}: {e}", name(orig)));
                }
            }
            recycle(&plain)?;
            rep.done = made.len();
        }
        (Kind::Copy, true) => {
            recycle(&op.replaced.iter().filter(|p| exists(p)).cloned().collect::<Vec<_>>())?;
            for (from, to) in &op.items {
                match copy_to(from, to) {
                    Ok(()) => {
                        rep.done += 1;
                        rep.paths.push(to.clone());
                    }
                    Err(e) => rep.skipped.push(e),
                }
            }
        }
        (Kind::Recycle, false) => {
            let paths: Vec<String> = op.items.iter().map(|(p, _)| p.clone()).collect();
            let blocked: Vec<String> = paths.iter().filter(|p| exists(p)).cloned().collect();
            rep.skipped.extend(blocked.iter().map(|p| format!("Something is already at {p}")));
            let want: Vec<String> = paths.into_iter().filter(|p| !exists(p)).collect();
            let missing = xfer::restore_from_bin(&want, since)?;
            rep.done = want.len() - missing.len();
            rep.paths = want.iter().filter(|p| !missing.contains(p)).cloned().collect();
            rep.skipped.extend(missing.iter().map(|p| format!("{} is no longer in the Recycle Bin", name(p))));
        }
        (Kind::Recycle, true) => {
            let here: Vec<String> = op.items.iter().map(|(p, _)| p.clone()).filter(|p| exists(p)).collect();
            recycle(&here)?;
            rep.done = here.len();
        }
        (Kind::Swap, _) => {
            for (live, kept) in &op.items {
                if !exists(live) {
                    rep.skipped.push(format!("{} is no longer there", name(live)));
                } else if !exists(kept) {
                    rep.skipped.push(format!("The other version of {} is no longer kept", name(live)));
                } else {
                    let held = format!("{live}.p6swap-{}", now_ms());
                    if let Err(e) = fs::rename(live, &held) {
                        rep.skipped.push(fsops::friendly(e, Path::new(live)));
                    } else if let Err(e) = put(kept, live) {
                        let _ = fs::rename(&held, live);
                        rep.skipped.push(e);
                    } else if let Err(e) = put(&held, kept) {
                        rep.skipped.push(format!("{}: the replaced version could not be kept ({e}); it is at {held}", name(live)));
                    } else {
                        rep.done += 1;
                        rep.paths.push(live.clone());
                    }
                }
            }
        }
        (Kind::Create, false) => {
            let mut gone = Vec::new();
            for (what, p) in &op.items {
                let path = Path::new(p);
                let empty =
                    if what == "dir" { fs::read_dir(path).map(|mut d| d.next().is_none()).unwrap_or(false) } else { fs::metadata(path).map(|m| m.len() == 0).unwrap_or(false) };
                if !exists(p) {
                    rep.skipped.push(format!("{} is no longer there", name(p)));
                } else if !empty {
                    rep.skipped.push(format!("{} is not empty any more, so it was left alone", name(p)));
                } else {
                    gone.push(p.clone());
                }
            }
            recycle(&gone)?;
            rep.done = gone.len();
        }
        (Kind::Create, true) => {
            for (what, p) in &op.items {
                if exists(p) {
                    rep.skipped.push(format!("Something is already at {p}"));
                    continue;
                }
                let res = if what == "dir" { fs::create_dir(p) } else { fs::File::create_new(p).map(|_| ()) };
                match res {
                    Ok(()) => {
                        rep.done += 1;
                        rep.paths.push(p.clone());
                    }
                    Err(e) => rep.skipped.push(fsops::friendly(e, Path::new(p))),
                }
            }
        }
    }
    Ok(rep)
}

fn restore(paths: &[String], since: i64, rep: &mut Report) {
    if paths.is_empty() {
        return;
    }
    match xfer::restore_from_bin(paths, since) {
        Ok(missing) => rep.skipped.extend(missing.iter().map(|p| format!("The replaced {} is no longer in the Recycle Bin", name(p)))),
        Err(e) => rep.skipped.push(e),
    }
}

/// A short folder name for labels: `"Invoices"`.
pub fn folder_label(dir: &str) -> String {
    let n = name(dir.trim_end_matches(['\\', '/']));
    if n.is_empty() { dir.to_string() } else { n }
}

pub fn count(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// All tests share one journal file: run them one at a time.
    pub static SERIAL: Mutex<()> = Mutex::new(());

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("p6-undo-{tag}-{}", now_ms()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn s(p: &Path) -> String {
        fsops::to_string(p)
    }

    fn newest() -> Op {
        load().pop().unwrap()
    }

    pub fn drop_newest() {
        let _g = LOCK.lock();
        let mut ops = load();
        ops.pop();
        let _ = store(&ops);
    }

    #[test]
    fn rename_and_move_undo_redo() {
        let _s = SERIAL.lock();
        let d = tmp("rm");
        fs::create_dir_all(d.join("to")).unwrap();
        fs::write(d.join("a.txt"), "a").unwrap();
        let e = fsops::rename(&s(&d.join("a.txt")), "b.txt").unwrap();
        record(Kind::Rename, "Renamed".into(), vec![(s(&d.join("a.txt")), e.path.clone())], vec![]);
        let id = newest().id;
        undo(Some(&id)).unwrap();
        assert!(d.join("a.txt").exists() && !d.join("b.txt").exists());
        redo(Some(&id)).unwrap();
        assert!(d.join("b.txt").exists());
        drop_newest();

        fs::rename(d.join("b.txt"), d.join("to").join("b.txt")).unwrap();
        record(Kind::Move, "Moved".into(), vec![(s(&d.join("b.txt")), s(&d.join("to").join("b.txt")))], vec![]);
        let id = newest().id;
        let r = undo(Some(&id)).unwrap();
        assert_eq!(r.done, 1);
        assert!(d.join("b.txt").exists());
        // Redo refuses to overwrite.
        fs::write(d.join("to").join("b.txt"), "other").unwrap();
        let r = redo(Some(&id)).unwrap();
        assert_eq!(r.done, 0);
        assert_eq!(r.skipped.len(), 1);
        drop_newest();
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn copy_undo_recycles_copies_and_create_undo_only_when_empty() {
        let _s = SERIAL.lock();
        let d = tmp("cc");
        fs::write(d.join("x.txt"), "x").unwrap();
        fs::copy(d.join("x.txt"), d.join("x (2).txt")).unwrap();
        record(Kind::Copy, "Copied".into(), vec![(s(&d.join("x.txt")), s(&d.join("x (2).txt")))], vec![]);
        let id = newest().id;
        undo(Some(&id)).unwrap();
        assert!(!d.join("x (2).txt").exists() && d.join("x.txt").exists());
        redo(Some(&id)).unwrap();
        assert_eq!(fs::read_to_string(d.join("x (2).txt")).unwrap(), "x");
        drop_newest();

        fs::create_dir(d.join("New folder")).unwrap();
        record(Kind::Create, "New folder".into(), vec![("dir".into(), s(&d.join("New folder")))], vec![]);
        fs::write(d.join("New folder").join("note.txt"), "keep me").unwrap();
        let r = undo(None).unwrap();
        assert_eq!(r.done, 0);
        assert!(d.join("New folder").join("note.txt").exists(), "a folder with content is left alone");
        drop_newest();
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn swap_undo_and_redo_exchange_versions() {
        let _s = SERIAL.lock();
        let d = tmp("swap");
        fs::create_dir_all(&d).unwrap();
        fs::create_dir_all(kept_dir()).unwrap();
        let live = d.join("a.zip");
        let kept = kept_dir().join(format!("{}-a.zip", now_ms()));
        fs::write(&live, "new").unwrap();
        fs::write(&kept, "old").unwrap();
        record(Kind::Swap, "Changed a.zip".into(), vec![(s(&live), s(&kept))], vec![]);
        let id = newest().id;
        undo(Some(&id)).unwrap();
        assert_eq!(fs::read_to_string(&live).unwrap(), "old");
        assert_eq!(fs::read_to_string(&kept).unwrap(), "new");
        redo(Some(&id)).unwrap();
        assert_eq!(fs::read_to_string(&live).unwrap(), "new");
        // Gone from disk: undo says so and changes nothing.
        fs::remove_file(&live).unwrap();
        let r = undo(Some(&id)).unwrap();
        assert_eq!(r.done, 0);
        assert!(!r.skipped.is_empty());
        drop_newest();
        let _ = fs::remove_file(&kept);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn redo_order_follows_undos_and_ends_after_a_new_change() {
        let mk = |n: usize| Op {
            id: n.to_string(),
            at: n as i64,
            kind: Kind::Rename,
            label: String::new(),
            items: vec![],
            replaced: vec![],
            undone: false,
            closed: false,
            touched: 0,
            parts: vec![],
        };
        let mut ops = vec![mk(0), mk(1), mk(2)];
        assert_eq!(redo_index(&ops), None);
        ops[2].undone = true;
        ops[1].undone = true;
        assert_eq!(redo_index(&ops), Some(1), "redo the oldest undone first");
        ops.push(mk(3));
        assert_eq!(redo_index(&ops), None, "a new change ends redo");
        // ...for good: undoing that new change must not bring the older ones back.
        ops[1].closed = true;
        ops[2].closed = true;
        ops[3].undone = true;
        assert_eq!(redo_index(&ops), Some(3));
    }

    #[test]
    fn recycle_undo_restores_from_the_bin() {
        let _s = SERIAL.lock();
        // The Recycle Bin is per user and real: use a unique name and clean up.
        let d = tmp("bin");
        let f = d.join(format!("p6-undo-test-{}.txt", now_ms()));
        fs::write(&f, "bin").unwrap();
        trash::delete(&f).unwrap();
        record(Kind::Recycle, "Recycled".into(), vec![(s(&f), String::new())], vec![]);
        let r = undo(None).unwrap();
        assert_eq!(r.done, 1, "{:?}", r.skipped);
        assert_eq!(fs::read_to_string(&f).unwrap(), "bin");
        drop_newest();
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn undo_of_a_replacing_copy_brings_the_old_file_back() {
        use std::sync::atomic::AtomicBool;
        let _s = SERIAL.lock();
        let d = tmp("replace");
        fs::create_dir_all(d.join("src")).unwrap();
        fs::create_dir_all(d.join("dst")).unwrap();
        let n = format!("p6-undo-replace-{}.txt", now_ms());
        fs::write(d.join("src").join(&n), "new").unwrap();
        fs::write(d.join("dst").join(&n), "old").unwrap();
        let src = s(&d.join("src").join(&n));
        let choices = std::collections::HashMap::from([(src.clone(), xfer::Choice::Replace)]);
        let plan = xfer::plan(&[src], &s(&d.join("dst")), false, &choices, xfer::Verify::Off).unwrap();
        let (c, p) = (AtomicBool::new(false), AtomicBool::new(false));
        let out = xfer::run(plan, &xfer::Ctl { cancel: &c, paused: &p, progress: &|_, _, _| {} }, false, false).unwrap();
        assert_eq!(out.replaced.len(), 1);
        record(Kind::Copy, "Copied".into(), out.pairs, out.replaced);
        let id = newest().id;
        let target = d.join("dst").join(&n);
        assert_eq!(fs::read_to_string(&target).unwrap(), "new");
        let r = undo(Some(&id)).unwrap();
        assert!(r.skipped.is_empty(), "{:?}", r.skipped);
        assert_eq!(fs::read_to_string(&target).unwrap(), "old", "the old file is back");
        redo(Some(&id)).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "new", "redo copies again");
        drop_newest();
        let _ = fs::remove_dir_all(&d);
    }
}
