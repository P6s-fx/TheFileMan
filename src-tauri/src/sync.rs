//! Folder compare and sync (docs/02-FEATURES.md A14.5).
//!
//! `plan` compares two folder trees and decides what a sync would do; the plan
//! stays here (the UI shows it and may untick lines), and `run` carries out
//! the ticked lines as one undoable change: items recycled on the target, then
//! copies (a file being replaced goes to the Recycle Bin first, so undo brings
//! it back).

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// File times differ by up to 2 s across file systems (FAT, network shares).
const SAME_TIME_MS: i64 = 2000;
const ITEMS_MAX: usize = 500_000;

#[derive(Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    /// Left → right.
    Right,
    /// Right → left.
    Left,
    Both,
}

#[derive(Deserialize, Clone, Copy, Debug)]
pub struct Options {
    pub direction: Direction,
    /// One-way only: recycle what is only on the target, and overwrite a newer target.
    pub mirror: bool,
    /// Compare same-size files by content instead of by date.
    pub content: bool,
}

#[derive(Clone, Copy, Debug)]
struct Side {
    is_dir: bool,
    size: u64,
    mtime: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Op {
    Copy,
    Replace,
    Recycle,
    /// Shown, never done.
    Skip,
}

#[derive(Serialize, Clone, Debug)]
pub struct Line {
    pub op: Op,
    /// Relative path with the OS separator.
    pub rel: String,
    /// Copies: true when left → right. Recycle: true when on the right.
    pub to_right: bool,
    pub is_dir: bool,
    pub size: u64,
    /// Why (skips and replaces).
    pub why: String,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Plan {
    pub id: u64,
    pub left: String,
    pub right: String,
    pub lines: Vec<Line>,
    /// Items the same on both sides.
    pub same: u64,
}

fn key(rel: &str) -> String {
    if cfg!(windows) { rel.to_lowercase() } else { rel.to_string() }
}

fn walk(root: &Path, cancel: &AtomicBool) -> Result<BTreeMap<String, (String, Side)>, String> {
    if !root.is_dir() {
        return Err(format!("{} is not a folder that exists.", root.display()));
    }
    let mut out = BTreeMap::new();
    for ent in walkdir::WalkDir::new(root).follow_links(false).min_depth(1).into_iter().filter_map(Result::ok) {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let ft = ent.file_type();
        if !ft.is_dir() && !ft.is_file() {
            continue;
        }
        let Ok(md) = ent.metadata() else { continue };
        let rel = ent.path().strip_prefix(root).map(|r| r.to_string_lossy().to_string()).unwrap_or_default();
        out.insert(key(&rel), (rel, Side { is_dir: ft.is_dir(), size: if ft.is_dir() { 0 } else { md.len() }, mtime: crate::fsops::mtime_ms(&md) }));
        if out.len() > ITEMS_MAX {
            return Err(format!("More than {ITEMS_MAX} items: pick smaller folders."));
        }
    }
    Ok(out)
}

fn same_content(a: &Path, b: &Path, cancel: &AtomicBool) -> bool {
    use std::io::Read;
    let (Ok(mut fa), Ok(mut fb)) = (std::fs::File::open(a), std::fs::File::open(b)) else { return false };
    let (mut ba, mut bb) = (vec![0u8; 256 * 1024], vec![0u8; 256 * 1024]);
    loop {
        if cancel.load(Ordering::Relaxed) {
            return true;
        }
        let na = fa.read(&mut ba).unwrap_or(0);
        let mut nb = 0;
        while nb < na {
            match fb.read(&mut bb[nb..na]) {
                Ok(0) | Err(_) => break,
                Ok(n) => nb += n,
            }
        }
        if na != nb || ba[..na] != bb[..nb] {
            return false;
        }
        if na == 0 {
            return true;
        }
    }
}

/// Is `rel` inside a folder that an earlier line already copies or recycles?
fn covered(rel: &str, done: &[String]) -> bool {
    let sep = std::path::MAIN_SEPARATOR;
    done.iter().any(|d| key(rel).starts_with(&format!("{}{sep}", key(d))))
}

pub fn plan(left: &Path, right: &Path, o: Options, cancel: &AtomicBool) -> Result<Plan, String> {
    if left.starts_with(right) || right.starts_with(left) {
        return Err("One folder is inside the other; pick two separate folders.".into());
    }
    let l = walk(left, cancel)?;
    let r = walk(right, cancel)?;
    let mut lines = Vec::new();
    let mut whole: Vec<String> = Vec::new(); // folders copied or recycled whole
    let mut same = 0u64;
    let one_way_right = o.direction == Direction::Right;
    let keys: std::collections::BTreeSet<&String> = l.keys().chain(r.keys()).collect();
    for k in keys {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let (a, b) = (l.get(k), r.get(k));
        let rel = a.or(b).map(|x| x.0.clone()).unwrap_or_default();
        if covered(&rel, &whole) {
            continue;
        }
        let line = |op: Op, to_right: bool, s: &Side, why: &str| Line { op, rel: rel.clone(), to_right, is_dir: s.is_dir, size: s.size, why: why.into() };
        match (a, b) {
            (Some((_, sa)), None) | (None, Some((_, sa))) => {
                let on_left = a.is_some();
                // Only on the source: copy. Only on the target: recycle when mirroring.
                let source_side = match o.direction {
                    Direction::Both => true,
                    Direction::Right => on_left,
                    Direction::Left => !on_left,
                };
                if source_side {
                    lines.push(line(Op::Copy, on_left, sa, ""));
                    if sa.is_dir {
                        whole.push(rel.clone());
                    }
                } else if o.mirror {
                    lines.push(line(Op::Recycle, !on_left, sa, "Only on the target"));
                    if sa.is_dir {
                        whole.push(rel.clone());
                    }
                }
            }
            (Some((_, sa)), Some((_, sb))) => {
                if sa.is_dir != sb.is_dir {
                    lines.push(line(Op::Skip, true, sa, "A file on one side and a folder on the other"));
                    whole.push(rel.clone());
                    continue;
                }
                if sa.is_dir {
                    continue;
                }
                let dt = sa.mtime - sb.mtime;
                let differs = if sa.size != sb.size {
                    true
                } else if o.content {
                    !same_content(&left.join(&rel), &right.join(&rel), cancel)
                } else {
                    dt.abs() > SAME_TIME_MS
                };
                if !differs {
                    same += 1;
                    continue;
                }
                let left_newer = dt > SAME_TIME_MS;
                let right_newer = dt < -SAME_TIME_MS;
                match o.direction {
                    Direction::Both => {
                        if left_newer {
                            lines.push(line(Op::Replace, true, sa, "Newer on the left"));
                        } else if right_newer {
                            lines.push(line(Op::Replace, false, sb, "Newer on the right"));
                        } else {
                            lines.push(line(Op::Skip, true, sa, "Changed on both sides at the same time"));
                        }
                    }
                    _ => {
                        let (src, tgt_newer) = if one_way_right { (sa, right_newer) } else { (sb, left_newer) };
                        if tgt_newer && !o.mirror {
                            lines.push(line(Op::Skip, one_way_right, src, "The target is newer (left alone)"));
                        } else {
                            let why = if tgt_newer {
                                "The target is newer (mirror replaces it)"
                            } else if dt.abs() <= SAME_TIME_MS {
                                "Different"
                            } else {
                                "Newer"
                            };
                            lines.push(line(Op::Replace, one_way_right, src, why));
                        }
                    }
                }
            }
            (None, None) => {}
        }
    }
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    Ok(Plan { id: NEXT.fetch_add(1, Ordering::Relaxed), left: crate::fsops::to_string(left), right: crate::fsops::to_string(right), lines, same })
}

static PLANS: Mutex<Option<Plan>> = Mutex::new(None);

pub fn keep(p: &Plan) {
    *PLANS.lock() = Some(p.clone());
}

pub fn take(id: u64) -> Result<Plan, String> {
    let mut g = PLANS.lock();
    match g.take() {
        Some(p) if p.id == id => Ok(p),
        other => {
            *g = other;
            Err("That comparison is out of date. Compare again.".into())
        }
    }
}

#[derive(Serialize, Default, Debug)]
pub struct Outcome {
    pub copied: usize,
    pub recycled: usize,
    pub failed: Vec<String>,
}

/// Carry out the lines of `plan` not in `skip`. Records one History entry.
pub fn run(plan: &Plan, skip: &[usize], cancel: &AtomicBool, progress: &dyn Fn(u64, u64, &str)) -> Result<Outcome, String> {
    let (left, right) = (PathBuf::from(&plan.left), PathBuf::from(&plan.right));
    let chosen: Vec<&Line> = plan.lines.iter().enumerate().filter(|(i, l)| l.op != Op::Skip && !skip.contains(i)).map(|(_, l)| l).collect();
    let total = chosen.len() as u64;
    let mut out = Outcome::default();
    // Recycle first: a mirror frees names before copies arrive.
    let bin: Vec<String> = chosen.iter().filter(|l| l.op == Op::Recycle).map(|l| crate::fsops::to_string(&if l.to_right { &right } else { &left }.join(&l.rel))).collect();
    for p in &bin {
        crate::fsops::guard_writable(Path::new(p), false)?;
    }
    let mut recycled = Vec::new();
    if !bin.is_empty() {
        progress(0, total, "Recycling");
        match trash::delete_all(&bin) {
            Ok(()) => recycled = bin.clone(),
            Err(e) => out.failed.push(format!("Could not move to the Recycle Bin: {e}")),
        }
    }
    out.recycled = recycled.len();
    let mut pairs = Vec::new();
    let mut replaced = Vec::new();
    let mut n = recycled.len() as u64;
    for l in chosen.iter().filter(|l| l.op != Op::Recycle) {
        if cancel.load(Ordering::Relaxed) {
            out.failed.push("Cancelled before the end".into());
            break;
        }
        let (from, to) = if l.to_right { (left.join(&l.rel), right.join(&l.rel)) } else { (right.join(&l.rel), left.join(&l.rel)) };
        n += 1;
        progress(n, total, &l.rel);
        if let Err(e) = crate::fsops::guard_writable(&to, false) {
            out.failed.push(format!("{}: {e}", l.rel));
            continue;
        }
        if l.op == Op::Replace && to.exists() {
            if let Err(e) = trash::delete(&to) {
                out.failed.push(format!("{}: could not move the old one to the Recycle Bin ({e})", l.rel));
                continue;
            }
            replaced.push(crate::fsops::to_string(&to));
        }
        if let Some(parent) = to.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let (f, t) = (crate::fsops::to_string(&from), crate::fsops::to_string(&to));
        match crate::undo::copy_to(&f, &t) {
            Ok(()) => {
                pairs.push((f, t));
                out.copied += 1;
            }
            Err(e) => out.failed.push(format!("{}: {e}", l.rel)),
        }
    }
    let label = format!("Synced \"{}\" and \"{}\"", crate::undo::folder_label(&plan.left), crate::undo::folder_label(&plan.right));
    crate::undo::record_batch(
        label,
        vec![
            crate::undo::part(crate::undo::Kind::Recycle, recycled.into_iter().map(|p| (p, String::new())).collect(), vec![]),
            crate::undo::part(crate::undo::Kind::Copy, pairs, replaced),
        ],
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn touch(p: &Path, text: &str, secs_ago: u64) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
        let t = std::time::SystemTime::now() - std::time::Duration::from_secs(secs_ago);
        fs::File::options().write(true).open(p).unwrap().set_modified(t).unwrap();
    }

    #[test]
    fn plans_one_way_mirror_and_both_ways() {
        let d = std::env::temp_dir().join(format!("p6-sync-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let (l, r) = (d.join("L"), d.join("R"));
        touch(&l.join("same.txt"), "x", 1000);
        touch(&r.join("same.txt"), "x", 1000);
        touch(&l.join("newer-left.txt"), "new", 10);
        touch(&r.join("newer-left.txt"), "old", 1000);
        touch(&l.join("newer-right.txt"), "old", 1000);
        touch(&r.join("newer-right.txt"), "new", 10);
        touch(&l.join("only-left").join("deep.txt"), "a", 50);
        touch(&r.join("only-right.txt"), "b", 50);
        let c = AtomicBool::new(false);
        let ops = |p: &Plan| p.lines.iter().map(|x| (x.op.clone(), x.rel.replace('\\', "/"), x.to_right)).collect::<Vec<_>>();

        let p = plan(&l, &r, Options { direction: Direction::Right, mirror: false, content: false }, &c).unwrap();
        assert_eq!(ops(&p), vec![(Op::Replace, "newer-left.txt".into(), true), (Op::Skip, "newer-right.txt".into(), true), (Op::Copy, "only-left".into(), true),]);
        assert_eq!(p.same, 1);

        let p = plan(&l, &r, Options { direction: Direction::Right, mirror: true, content: false }, &c).unwrap();
        assert!(ops(&p).contains(&(Op::Recycle, "only-right.txt".into(), true)));
        assert!(ops(&p).contains(&(Op::Replace, "newer-right.txt".into(), true)));

        let p = plan(&l, &r, Options { direction: Direction::Both, mirror: false, content: false }, &c).unwrap();
        assert!(ops(&p).contains(&(Op::Replace, "newer-right.txt".into(), false)));
        assert!(ops(&p).contains(&(Op::Copy, "only-right.txt".into(), false)));
        assert!(plan(&l, &l.join("only-left"), Options { direction: Direction::Both, mirror: false, content: false }, &c).is_err());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn sync_runs_and_undoes_as_one_change() {
        let _s = crate::undo::tests::SERIAL.lock();
        let d = std::env::temp_dir().join(format!("p6-syncrun-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let (l, r) = (d.join("L"), d.join("R"));
        touch(&l.join("a.txt"), "new", 10);
        touch(&r.join("a.txt"), "old", 1000);
        touch(&l.join("sub").join("b.txt"), "b", 10);
        touch(&r.join("extra.txt"), "x", 10);
        let c = AtomicBool::new(false);
        let p = plan(&l, &r, Options { direction: Direction::Right, mirror: true, content: false }, &c).unwrap();
        let o = run(&p, &[], &c, &|_, _, _| {}).unwrap();
        assert_eq!((o.copied, o.recycled), (2, 1), "{:?}", o.failed);
        assert_eq!(fs::read_to_string(r.join("a.txt")).unwrap(), "new");
        assert!(r.join("sub").join("b.txt").exists());
        assert!(!r.join("extra.txt").exists());
        crate::undo::undo(None).unwrap();
        assert_eq!(fs::read_to_string(r.join("a.txt")).unwrap(), "old");
        assert!(!r.join("sub").exists());
        assert!(r.join("extra.txt").exists());
        crate::undo::tests::drop_newest();
        let _ = fs::remove_dir_all(&d);
    }
}
