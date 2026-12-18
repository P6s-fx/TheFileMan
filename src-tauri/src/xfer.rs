//! Transfer engine (Phase 11): copy and move with progress, pause, cancel,
//! decisions for name clashes, optional verify, and a journal on disk so an
//! interrupted transfer can be resumed after a crash.
//!
//! How it works:
//! - The plan is fixed up front: every top-level item gets its target path and
//!   mode (new / replace / skip). "Keep both" names are chosen here, so a resume
//!   uses exactly the same names.
//! - Moves on one volume are renames (instant). Everything else is copied:
//!   small files four at a time, large files in 1 MB chunks so progress and
//!   pause are exact. A file is written as `name.p6part` and renamed when
//!   complete, so a half-written file never carries the real name.
//! - Replace never deletes first: the old file is renamed aside only after the
//!   new copy is complete, and goes to the Recycle Bin / Trash at the end, so
//!   undo can bring it back.
//! - A move across volumes deletes each source only after its copy succeeded.

use crate::{fsops, indexer};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

/// What to do when the target name is taken.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Choice {
    /// Files: replace (old one to the Recycle Bin). Folders: merge, replacing same-named files.
    Replace,
    Skip,
    /// Keep both: the new item gets "name (2)".
    Both,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Verify {
    #[default]
    Off,
    /// Size and modified time.
    Quick,
    /// Byte-for-byte compare.
    Full,
}

#[derive(Serialize, Clone, Debug)]
pub struct Side {
    pub size: u64,
    pub modified: i64,
    pub is_dir: bool,
}

#[derive(Serialize, Clone, Debug)]
pub struct Clash {
    pub src: String,
    pub dest: String,
    pub name: String,
    pub from: Side,
    pub to: Side,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
enum Mode {
    New,
    Replace,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct Top {
    src: String,
    target: String,
    mode: Mode,
    #[serde(default)]
    done: bool,
}

/// The on-disk journal of a running transfer.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Plan {
    pub id: String,
    pub at: i64,
    pub is_move: bool,
    pub dest: String,
    #[serde(default)]
    pub verify: Verify,
    tops: Vec<Top>,
    #[serde(default)]
    pub skipped: Vec<String>,
}

impl Plan {
    pub fn sources(&self) -> Vec<String> {
        self.tops.iter().map(|t| t.src.clone()).collect()
    }
}

/// An interrupted transfer, for the "Resume?" notice.
#[derive(Serialize, Clone, Debug)]
pub struct Pending {
    pub id: String,
    pub at: i64,
    pub is_move: bool,
    pub dest: String,
    pub items: usize,
    pub left: usize,
}

/// What a finished (or stopped) transfer did. `pairs` are the units that were
/// actually moved or created (a whole item, or single entries of a merge);
/// `replaced` are old files that went to the Recycle Bin / Trash.
#[derive(Serialize, Clone, Debug, Default)]
pub struct Outcome {
    pub pairs: Vec<(String, String)>,
    pub replaced: Vec<String>,
    /// Top-level results, to select in the list.
    pub targets: Vec<String>,
    pub skipped: Vec<String>,
    pub failed: Vec<(String, String)>,
    /// Old files that could not go to the Recycle Bin and were deleted instead.
    pub lost_old: usize,
    pub cancelled: bool,
}

pub struct Ctl<'a> {
    pub cancel: &'a AtomicBool,
    pub paused: &'a AtomicBool,
    pub progress: &'a (dyn Fn(u64, u64, &str) + Sync),
}

const CHUNK: usize = 1 << 20;
/// Files at least this big are copied in chunks (exact progress and pause).
const BIG: u64 = 32 << 20;
const PART: &str = ".p6part";
const OLD: &str = ".p6old";
/// Only one queued transfer runs at a time ("one after another").
static QUEUE: Mutex<()> = Mutex::new(());

fn journal_dir() -> PathBuf {
    indexer::data_dir().join("xfer")
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn mtime_ms(m: &fs::Metadata) -> i64 {
    fsops::mtime_ms(m)
}

fn side(m: &fs::Metadata) -> Side {
    Side { size: if m.is_dir() { 0 } else { m.len() }, modified: mtime_ms(m), is_dir: m.is_dir() }
}

fn norm(p: &Path) -> String {
    let s = fsops::to_string(p).replace('\\', "/");
    let s = s.trim_end_matches('/').to_string();
    if cfg!(windows) { s.to_lowercase() } else { s }
}

fn name_of(p: &Path) -> Result<String, String> {
    p.file_name().map(|n| n.to_string_lossy().to_string()).ok_or_else(|| format!("Bad path: {}", p.display()))
}

/// A free name in `dir`: "name (2).ext" for files, "name (2)" for folders.
pub fn free_name(dir: &Path, name: &str, is_dir: bool) -> PathBuf {
    if !is_dir {
        return fsops::unique_path(dir, name);
    }
    let c = dir.join(name);
    if !c.exists() {
        return c;
    }
    (2..).map(|n| dir.join(format!("{name} ({n})"))).find(|c| !c.exists()).expect("unbounded")
}

fn is_cross_device(e: &io::Error) -> bool {
    // Windows ERROR_NOT_SAME_DEVICE = 17; Unix EXDEV = 18.
    matches!(e.raw_os_error(), Some(17) if cfg!(windows)) || matches!(e.raw_os_error(), Some(18) if cfg!(unix)) || e.kind() == io::ErrorKind::CrossesDevices
}

/// Top-level name clashes for copying or moving `paths` into `dest_dir`.
/// Copying into the item's own folder is not a clash (it always keeps both).
pub fn clashes(paths: &[String], dest_dir: &str, is_move: bool) -> Vec<Clash> {
    let dest = Path::new(dest_dir);
    let mut out = Vec::new();
    for p in paths {
        let src = Path::new(p);
        let Ok(name) = name_of(src) else { continue };
        let same_dir = src.parent().map(|par| norm(par) == norm(dest)).unwrap_or(false);
        if same_dir {
            continue;
        }
        let target = dest.join(&name);
        if let (Ok(a), Ok(b)) = (fs::symlink_metadata(src), fs::symlink_metadata(&target)) {
            // A case-only difference of the same item on Windows is not a clash.
            if is_move && norm(src) == norm(&target) {
                continue;
            }
            out.push(Clash { src: p.clone(), dest: fsops::to_string(&target), name, from: side(&a), to: side(&b) });
        }
    }
    out
}

/// Build the plan: validate every source, fix every target name.
pub fn plan(paths: &[String], dest_dir: &str, is_move: bool, choices: &HashMap<String, Choice>, verify: Verify) -> Result<Plan, String> {
    let dest = Path::new(dest_dir);
    if !dest.is_dir() {
        return Err(format!("Not a folder: {}", dest.display()));
    }
    let dest_n = norm(dest);
    let mut tops = Vec::new();
    let mut skipped = Vec::new();
    for p in paths {
        let src = Path::new(p);
        let meta = fs::symlink_metadata(src).map_err(|e| fsops::friendly(e, src))?;
        let src_n = norm(src);
        if meta.is_dir() && (dest_n == src_n || dest_n.starts_with(&format!("{src_n}/"))) {
            return Err(format!("Cannot put a folder inside itself: {}", src.display()));
        }
        let name = name_of(src)?;
        let same_dir = src.parent().map(|par| norm(par) == dest_n).unwrap_or(false);
        if is_move && same_dir {
            continue; // already there
        }
        let wanted = dest.join(&name);
        let (target, mode) = if !wanted.exists() || same_dir {
            (if same_dir { free_name(dest, &name, meta.is_dir()) } else { wanted }, Mode::New)
        } else {
            match choices.get(p).copied().unwrap_or(Choice::Both) {
                Choice::Skip => {
                    skipped.push(p.clone());
                    continue;
                }
                Choice::Both => (free_name(dest, &name, meta.is_dir()), Mode::New),
                Choice::Replace => {
                    // A file and a folder with the same name can't replace each other: keep both.
                    if wanted.is_dir() != meta.is_dir() { (free_name(dest, &name, meta.is_dir()), Mode::New) } else { (wanted, Mode::Replace) }
                }
            }
        };
        tops.push(Top { src: p.clone(), target: fsops::to_string(&target), mode, done: false });
    }
    let id = format!("{}-{:04x}", now_ms(), std::process::id() & 0xffff);
    Ok(Plan { id, at: now_ms(), is_move, dest: dest_dir.to_string(), verify, tops, skipped })
}

fn save(plan: &Plan) {
    let dir = journal_dir();
    if fs::create_dir_all(&dir).is_ok()
        && let Ok(bytes) = serde_json::to_vec(plan)
    {
        let tmp = dir.join(format!("{}.tmp", plan.id));
        if fs::write(&tmp, bytes).is_ok() {
            let _ = fs::rename(&tmp, dir.join(format!("{}.json", plan.id)));
        }
    }
}

fn forget(id: &str) {
    let _ = fs::remove_file(journal_dir().join(format!("{id}.json")));
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() < 40 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Transfers that were running when P6 stopped (crash, power cut).
pub fn interrupted() -> Vec<Pending> {
    let Ok(rd) = fs::read_dir(journal_dir()) else { return Vec::new() };
    let mut out: Vec<Pending> = rd
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| serde_json::from_slice::<Plan>(&fs::read(e.path()).ok()?).ok())
        .filter(|p| !RUNNING.lock().contains(&p.id))
        .map(|p| Pending { left: p.tops.iter().filter(|t| !t.done).count(), items: p.tops.len(), id: p.id, at: p.at, is_move: p.is_move, dest: p.dest })
        .collect();
    out.sort_by_key(|p| p.at);
    out
}

/// Journals of transfers running in this process (not "interrupted").
static RUNNING: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn load(id: &str) -> Result<Plan, String> {
    if !valid_id(id) {
        return Err("Invalid transfer id".into());
    }
    let bytes = fs::read(journal_dir().join(format!("{id}.json"))).map_err(|_| "That transfer is no longer pending.".to_string())?;
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}

/// Drop an interrupted transfer: remove its half-written files, keep everything else.
pub fn discard(id: &str) -> Result<(), String> {
    let plan = load(id)?;
    for t in plan.tops.iter().filter(|t| !t.done) {
        sweep_parts(Path::new(&t.target));
    }
    forget(id);
    Ok(())
}

/// Remove leftover `.p6part` files at or under `target`'s folder, and put back `.p6old` files.
fn sweep_parts(target: &Path) {
    let Some(dir) = target.parent() else { return };
    let Ok(name) = name_of(target) else { return };
    let _ = fs::remove_file(dir.join(format!("{name}{PART}")));
    let _ = fs::remove_file(dir.join(format!("{name}.p6new")));
    let _ = fs::remove_file(dir.join(format!("{name}.p6new{PART}")));
    let old = dir.join(format!("{name}{OLD}"));
    if old.exists() && !target.exists() {
        let _ = fs::rename(&old, target);
    }
    if target.is_dir() {
        for e in walkdir::WalkDir::new(target).into_iter().flatten() {
            let p = e.path();
            let n = p.to_string_lossy();
            if n.ends_with(PART) || n.ends_with(".p6new") {
                let _ = fs::remove_file(p);
            } else if let Some(base) = n.strip_suffix(OLD)
                && !Path::new(base).exists()
            {
                let _ = fs::rename(p, base);
            }
        }
    }
}

// ── Running ─────────────────────────────────────────────────────────────────

struct Run<'a> {
    ctl: &'a Ctl<'a>,
    verify: Verify,
    /// Resume: a destination file identical to its source (size + time) counts as done.
    resume: bool,
    bytes: AtomicU64,
    total: AtomicU64,
    files: AtomicU64,
    total_files: AtomicU64,
    last: Mutex<Instant>,
    current: Mutex<String>,
    out: Mutex<Outcome>,
}

impl Run<'_> {
    fn wait(&self) -> Result<(), String> {
        while self.ctl.paused.load(Ordering::Relaxed) && !self.ctl.cancel.load(Ordering::Relaxed) {
            self.emit(true);
            std::thread::sleep(Duration::from_millis(100));
        }
        if self.ctl.cancel.load(Ordering::Relaxed) { Err("Cancelled".into()) } else { Ok(()) }
    }

    fn emit(&self, force: bool) {
        let mut last = self.last.lock();
        if !force && last.elapsed() < Duration::from_millis(100) {
            return;
        }
        *last = Instant::now();
        let cur = self.current.lock().clone();
        let label = format!(
            "{}{} of {} · {}",
            if self.ctl.paused.load(Ordering::Relaxed) { "Paused · " } else { "" },
            self.files.load(Ordering::Relaxed),
            self.total_files.load(Ordering::Relaxed),
            cur
        );
        (self.ctl.progress)(self.bytes.load(Ordering::Relaxed), self.total.load(Ordering::Relaxed), &label);
    }

    fn at(&self, p: &Path) {
        *self.current.lock() = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    }

    fn add(&self, bytes: u64) {
        self.bytes.fetch_add(bytes, Ordering::Relaxed);
        self.emit(false);
    }

    fn file_done(&self) {
        self.files.fetch_add(1, Ordering::Relaxed);
        self.emit(false);
    }

    fn fail(&self, p: &Path, e: String) {
        self.out.lock().failed.push((fsops::to_string(p), e));
    }
}

/// Size and file count of what will be copied.
fn measure(p: &Path) -> (u64, u64) {
    let Ok(m) = fs::symlink_metadata(p) else { return (0, 0) };
    if !m.is_dir() {
        return (m.len(), 1);
    }
    walkdir::WalkDir::new(p).into_iter().flatten().filter(|e| e.file_type().is_file()).fold((0, 0), |(b, n), e| (b + e.metadata().map(|m| m.len()).unwrap_or(0), n + 1))
}

fn same_file(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    a.len() == b.len() && (mtime_ms(a) - mtime_ms(b)).abs() < 2000
}

/// Copy one file to `dst` (which must not exist) through `dst.p6part`.
fn copy_file(r: &Run, src: &Path, dst: &Path) -> Result<(), String> {
    r.wait()?;
    r.at(src);
    let meta = fs::metadata(src).map_err(|e| fsops::friendly(e, src))?;
    if r.resume
        && let Ok(d) = fs::metadata(dst)
        && same_file(&meta, &d)
    {
        r.add(meta.len());
        r.file_done();
        return Ok(());
    }
    let dir = dst.parent().ok_or("Bad target")?;
    let part = dir.join(format!("{}{PART}", name_of(dst)?));
    let res = (|| -> Result<(), String> {
        if meta.len() >= BIG {
            let mut from = File::open(src).map_err(|e| fsops::friendly(e, src))?;
            let mut to = File::create(&part).map_err(|e| fsops::friendly(e, dst))?;
            let mut buf = vec![0u8; CHUNK];
            loop {
                r.wait()?;
                let n = from.read(&mut buf).map_err(|e| fsops::friendly(e, src))?;
                if n == 0 {
                    break;
                }
                to.write_all(&buf[..n]).map_err(|e| fsops::friendly(e, dst))?;
                r.add(n as u64);
            }
            to.flush().map_err(|e| fsops::friendly(e, dst))?;
            if let Ok(t) = meta.modified() {
                let _ = to.set_modified(t);
            }
            drop(to);
            let _ = fs::set_permissions(&part, meta.permissions());
        } else {
            fs::copy(src, &part).map_err(|e| fsops::friendly(e, src))?;
            keep_time(&part, meta.modified().ok());
            r.add(meta.len());
        }
        check(r.verify, src, &part)?;
        fs::rename(&part, dst).map_err(|e| fsops::friendly(e, dst))
    })();
    if res.is_err() {
        let _ = fs::remove_file(&part);
    }
    res?;
    r.file_done();
    Ok(())
}

/// fs::copy keeps the modified time on Windows but not on Linux.
fn keep_time(p: &Path, t: Option<SystemTime>) {
    #[cfg(unix)]
    if let (Some(t), Ok(f)) = (t, File::open(p)) {
        let _ = f.set_modified(t);
    }
    #[cfg(not(unix))]
    let _ = (p, t);
}

fn check(v: Verify, a: &Path, b: &Path) -> Result<(), String> {
    match v {
        Verify::Off => Ok(()),
        Verify::Quick => {
            let (ma, mb) = (fs::metadata(a).map_err(|e| e.to_string())?, fs::metadata(b).map_err(|e| e.to_string())?);
            if ma.len() == mb.len() { Ok(()) } else { Err(format!("Verify failed: {} differs from the original", b.display())) }
        }
        Verify::Full => {
            let (mut fa, mut fb) = (File::open(a).map_err(|e| e.to_string())?, File::open(b).map_err(|e| e.to_string())?);
            let (mut ba, mut bb) = (vec![0u8; CHUNK], vec![0u8; CHUNK]);
            loop {
                let na = read_full(&mut fa, &mut ba).map_err(|e| e.to_string())?;
                let nb = read_full(&mut fb, &mut bb).map_err(|e| e.to_string())?;
                if na != nb || ba[..na] != bb[..nb] {
                    return Err(format!("Verify failed: {} differs from the original", b.display()));
                }
                if na == 0 {
                    return Ok(());
                }
            }
        }
    }
}

fn read_full(f: &mut File, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

/// Copy a file or folder tree to `dst` (which must not exist), small files in parallel.
/// Returns false if anything failed (the failures are recorded).
fn copy_tree(r: &Run, pool: &rayon::ThreadPool, src: &Path, dst: &Path) -> Result<bool, String> {
    let meta = fs::symlink_metadata(src).map_err(|e| fsops::friendly(e, src))?;
    if meta.file_type().is_symlink() {
        r.fail(src, "Links are not copied".into());
        return Ok(false);
    }
    if !meta.is_dir() {
        return match copy_file(r, src, dst) {
            Ok(()) => Ok(true),
            Err(e) if e == "Cancelled" => Err(e),
            Err(e) => {
                r.fail(src, e);
                Ok(false)
            }
        };
    }
    fs::create_dir_all(dst).map_err(|e| fsops::friendly(e, dst))?;
    let mut small = Vec::new();
    let mut big = Vec::new();
    let mut ok = true;
    for e in walkdir::WalkDir::new(src).min_depth(1).into_iter() {
        r.wait()?;
        let e = match e {
            Ok(e) => e,
            Err(err) => {
                r.fail(src, err.to_string());
                ok = false;
                continue;
            }
        };
        let rel = e.path().strip_prefix(src).map_err(|e| e.to_string())?;
        let to = dst.join(rel);
        if e.file_type().is_dir() {
            if let Err(err) = fs::create_dir_all(&to) {
                r.fail(e.path(), fsops::friendly(err, &to));
                ok = false;
            }
        } else if e.file_type().is_symlink() {
            r.fail(e.path(), "Links are not copied".into());
            ok = false;
        } else if e.metadata().map(|m| m.len()).unwrap_or(0) >= BIG {
            big.push((e.path().to_path_buf(), to));
        } else {
            small.push((e.path().to_path_buf(), to));
        }
    }
    let bad = AtomicBool::new(false);
    let cancelled = AtomicBool::new(false);
    pool.install(|| {
        use rayon::prelude::*;
        small.par_iter().for_each(|(a, b)| {
            if cancelled.load(Ordering::Relaxed) {
                return;
            }
            match copy_file(r, a, b) {
                Ok(()) => {}
                Err(e) if e == "Cancelled" => cancelled.store(true, Ordering::Relaxed),
                Err(e) => {
                    r.fail(a, e);
                    bad.store(true, Ordering::Relaxed);
                }
            }
        });
    });
    if cancelled.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    for (a, b) in big {
        match copy_file(r, &a, &b) {
            Ok(()) => {}
            Err(e) if e == "Cancelled" => return Err(e),
            Err(e) => {
                r.fail(&a, e);
                ok = false;
            }
        }
    }
    copy_dir_times(src, dst);
    Ok(ok && !bad.load(Ordering::Relaxed))
}

/// Folders get their original modified time back (writing files into them changed it).
fn copy_dir_times(src: &Path, dst: &Path) {
    #[cfg(unix)]
    for e in walkdir::WalkDir::new(src).contents_first(true).into_iter().flatten().filter(|e| e.file_type().is_dir()) {
        if let (Ok(rel), Ok(m)) = (e.path().strip_prefix(src), e.metadata()) {
            keep_time(&dst.join(rel), m.modified().ok());
        }
    }
    #[cfg(not(unix))]
    let _ = (src, dst);
}

fn remove_any(p: &Path) -> io::Result<()> {
    if fs::symlink_metadata(p)?.is_dir() { fs::remove_dir_all(p) } else { fs::remove_file(p) }
}

/// Where the file being replaced went.
enum Cleared {
    /// In the Recycle Bin / Trash under its own path (undo and the OS's Restore find it).
    Binned(i64),
    /// No Recycle Bin here (some network drives): renamed aside, deleted once the new one is in.
    Aside(PathBuf),
}

/// Make room for a replacement: the old file goes to the Recycle Bin from its own place.
fn clear_old(target: &Path) -> Result<Cleared, String> {
    let at = now_ms();
    if trash::delete(target).is_ok() && !target.exists() {
        return Ok(Cleared::Binned(at));
    }
    let old = target.with_file_name(format!("{}{OLD}", name_of(target)?));
    let _ = fs::remove_file(&old);
    fs::rename(target, &old).map_err(|e| fsops::friendly(e, target))?;
    Ok(Cleared::Aside(old))
}

/// The replacement failed: bring the old file back.
fn put_back(c: Cleared, target: &Path) {
    match c {
        Cleared::Binned(at) => {
            let _ = restore_from_bin(&[fsops::to_string(target)], at);
        }
        Cleared::Aside(old) => {
            let _ = fs::rename(&old, target);
        }
    }
}

/// The replacement is in: note where the old file went.
fn replaced(r: &Run, c: Cleared, target: &Path) {
    match c {
        Cleared::Binned(_) => r.out.lock().replaced.push(fsops::to_string(target)),
        Cleared::Aside(old) => {
            let _ = fs::remove_file(&old);
            r.out.lock().lost_old += 1;
        }
    }
}

/// Put a new file in place of an old one.
fn swap_in(r: &Run, new: &Path, target: &Path) -> Result<(), String> {
    let c = clear_old(target)?;
    if let Err(e) = fs::rename(new, target) {
        put_back(c, target);
        return Err(fsops::friendly(e, target));
    }
    replaced(r, c, target);
    Ok(())
}

/// Copy `src` over the existing `target`: files are replaced, folders merged.
fn copy_replace(r: &Run, pool: &rayon::ThreadPool, src: &Path, target: &Path) -> Result<bool, String> {
    let sm = fs::symlink_metadata(src).map_err(|e| fsops::friendly(e, src))?;
    if !sm.is_dir() {
        if r.resume && fs::metadata(target).is_ok_and(|t| same_file(&sm, &t)) {
            r.add(sm.len());
            r.file_done();
            return Ok(true);
        }
        let tmp = target.with_file_name(format!("{}.p6new", name_of(target)?));
        let _ = fs::remove_file(&tmp);
        if !copy_tree(r, pool, src, &tmp)? {
            let _ = fs::remove_file(&tmp);
            return Ok(false);
        }
        return match swap_in(r, &tmp, target) {
            Ok(()) => {
                r.out.lock().pairs.push((fsops::to_string(src), fsops::to_string(target)));
                Ok(true)
            }
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                r.fail(src, e);
                Ok(false)
            }
        };
    }
    // Merge folders entry by entry.
    let mut ok = true;
    let entries = fs::read_dir(src).map_err(|e| fsops::friendly(e, src))?;
    for e in entries.flatten() {
        r.wait()?;
        let (s, t) = (e.path(), target.join(e.file_name()));
        let s_dir = e.file_type().map(|f| f.is_dir()).unwrap_or(false);
        let res = match fs::symlink_metadata(&t) {
            Ok(tm) if tm.is_dir() == s_dir => copy_replace(r, pool, &s, &t),
            Ok(_) => {
                // File vs folder with the same name: keep both.
                let alt = free_name(target, &e.file_name().to_string_lossy(), s_dir);
                let ok = copy_tree(r, pool, &s, &alt)?;
                if ok {
                    r.out.lock().pairs.push((fsops::to_string(&s), fsops::to_string(&alt)));
                }
                Ok(ok)
            }
            Err(_) => {
                let ok = copy_tree(r, pool, &s, &t)?;
                if ok {
                    r.out.lock().pairs.push((fsops::to_string(&s), fsops::to_string(&t)));
                }
                Ok(ok)
            }
        };
        ok &= res?;
    }
    Ok(ok)
}

/// Move `src` to the free `target`: a rename on one volume, else copy then delete.
fn move_new(r: &Run, pool: &rayon::ThreadPool, src: &Path, target: &Path) -> Result<bool, String> {
    match fs::rename(src, target) {
        Ok(()) => {
            // Inside a merge: count what moved so the bar still reaches 100%.
            let (b, n) = measure(target);
            r.bytes.fetch_add(b, Ordering::Relaxed);
            r.files.fetch_add(n, Ordering::Relaxed);
            r.out.lock().pairs.push((fsops::to_string(src), fsops::to_string(target)));
            Ok(true)
        }
        Err(e) if is_cross_device(&e) => {
            if copy_tree(r, pool, src, target)? {
                remove_any(src).map_err(|e| format!("Copied, but the original could not be removed: {}", fsops::friendly(e, src)))?;
                r.out.lock().pairs.push((fsops::to_string(src), fsops::to_string(target)));
                Ok(true)
            } else {
                // Partial copy: keep the original, remove the incomplete copy.
                let _ = remove_any(target);
                Ok(false)
            }
        }
        Err(e) => {
            r.fail(src, fsops::friendly(e, src));
            Ok(false)
        }
    }
}

/// Move `src` onto the existing `target`: files replaced, folders merged.
fn move_replace(r: &Run, pool: &rayon::ThreadPool, src: &Path, target: &Path) -> Result<bool, String> {
    let sm = fs::symlink_metadata(src).map_err(|e| fsops::friendly(e, src))?;
    if !sm.is_dir() {
        // Old one to the Recycle Bin first, then move in; on failure bring the old one back.
        let c = clear_old(target)?;
        let moved = move_new(r, pool, src, target);
        match moved {
            Ok(true) => {
                replaced(r, c, target);
                Ok(true)
            }
            other => {
                let _ = fs::remove_file(target);
                put_back(c, target);
                other
            }
        }
    } else {
        let mut ok = true;
        let entries: Vec<_> = fs::read_dir(src).map_err(|e| fsops::friendly(e, src))?.flatten().collect();
        for e in entries {
            r.wait()?;
            let (s, t) = (e.path(), target.join(e.file_name()));
            let s_dir = e.file_type().map(|f| f.is_dir()).unwrap_or(false);
            ok &= match fs::symlink_metadata(&t) {
                Ok(tm) if tm.is_dir() == s_dir => move_replace(r, pool, &s, &t)?,
                Ok(_) => move_new(r, pool, &s, &free_name(target, &e.file_name().to_string_lossy(), s_dir))?,
                Err(_) => move_new(r, pool, &s, &t)?,
            };
        }
        if ok {
            let _ = fs::remove_dir(src);
        }
        Ok(ok)
    }
}

/// Run a plan. Writes the journal as it goes; removes it when finished or cancelled.
pub fn run(mut plan: Plan, ctl: &Ctl, resume: bool, queued: bool) -> Result<Outcome, String> {
    RUNNING.lock().push(plan.id.clone());
    let res = run_inner(&mut plan, ctl, resume, queued);
    RUNNING.lock().retain(|x| x != &plan.id);
    // Finished, failed or cancelled by the user: nothing to resume. Only a crash leaves the journal.
    forget(&plan.id);
    res
}

fn run_inner(plan: &mut Plan, ctl: &Ctl, resume: bool, queued: bool) -> Result<Outcome, String> {
    save(plan);
    let _turn = if queued {
        (ctl.progress)(0, 0, "Waiting for the previous copy to finish");
        loop {
            if ctl.cancel.load(Ordering::Relaxed) {
                return Ok(Outcome { cancelled: true, ..Default::default() });
            }
            if let Some(g) = QUEUE.try_lock_for(Duration::from_millis(200)) {
                break Some(g);
            }
        }
    } else {
        None
    };
    let r = Run {
        ctl,
        verify: plan.verify,
        resume,
        bytes: AtomicU64::new(0),
        total: AtomicU64::new(0),
        files: AtomicU64::new(0),
        total_files: AtomicU64::new(0),
        last: Mutex::new(Instant::now() - Duration::from_secs(1)),
        current: Mutex::new(String::new()),
        out: Mutex::new(Outcome { skipped: plan.skipped.clone(), ..Default::default() }),
    };
    if resume {
        for t in plan.tops.iter().filter(|t| !t.done) {
            sweep_parts(Path::new(&t.target));
        }
    }
    // Moves on one volume first: plain renames, no need to measure anything.
    if plan.is_move {
        for t in plan.tops.iter_mut().filter(|t| !t.done && t.mode == Mode::New) {
            if fs::rename(&t.src, &t.target).is_ok() {
                t.done = true;
                let mut o = r.out.lock();
                o.pairs.push((t.src.clone(), t.target.clone()));
                o.targets.push(t.target.clone());
            }
        }
        save(plan);
    }
    // Measure what will be copied, so the bar shows bytes.
    let (mut bytes, mut files) = (0, 0);
    for t in plan.tops.iter().filter(|t| !t.done) {
        let (b, n) = measure(Path::new(&t.src));
        bytes += b;
        files += n;
    }
    r.total.store(bytes, Ordering::Relaxed);
    r.total_files.store(files, Ordering::Relaxed);
    r.emit(true);
    let pool = rayon::ThreadPoolBuilder::new().num_threads(4).build().map_err(|e| e.to_string())?;
    let mut cancelled = false;
    for i in 0..plan.tops.len() {
        if plan.tops[i].done {
            continue;
        }
        let (src, target) = (PathBuf::from(&plan.tops[i].src), PathBuf::from(&plan.tops[i].target));
        if resume && plan.is_move && fs::symlink_metadata(&src).is_err() {
            plan.tops[i].done = true; // moved before the interruption
            r.out.lock().targets.push(plan.tops[i].target.clone());
            continue;
        }
        let res = match (plan.is_move, plan.tops[i].mode) {
            (true, Mode::New) => move_new(&r, &pool, &src, &target),
            (true, Mode::Replace) => move_replace(&r, &pool, &src, &target),
            (false, Mode::New) => copy_tree(&r, &pool, &src, &target).inspect(|&ok| {
                if ok {
                    r.out.lock().pairs.push((plan.tops[i].src.clone(), plan.tops[i].target.clone()));
                }
            }),
            (false, Mode::Replace) => copy_replace(&r, &pool, &src, &target),
        };
        match res {
            Ok(ok) => {
                if ok || target.exists() {
                    r.out.lock().targets.push(plan.tops[i].target.clone());
                }
                plan.tops[i].done = true;
                save(plan);
            }
            Err(e) if e == "Cancelled" => {
                cancelled = true;
                sweep_parts(&target);
                break;
            }
            Err(e) => {
                r.fail(&src, e);
                plan.tops[i].done = true;
                save(plan);
            }
        }
    }
    let mut out = std::mem::take(&mut *r.out.lock());
    out.cancelled = cancelled;
    r.emit(true);
    Ok(out)
}

// ── Recycle Bin restore (undo of a replace or of a delete) ─────────────────

/// Restore the items most recently recycled from `paths` (original locations),
/// deleted at or after `since_ms` − 5 s. Returns the paths not found.
pub fn restore_from_bin(paths: &[String], since_ms: i64) -> Result<Vec<String>, String> {
    #[cfg(any(windows, all(unix, not(target_os = "macos"))))]
    {
        let items = trash::os_limited::list().map_err(|e| format!("Could not read the Recycle Bin: {e}"))?;
        let since = since_ms / 1000 - 5;
        let mut pick = Vec::new();
        let mut missing = Vec::new();
        for p in paths {
            let want = norm(&long_path(Path::new(p)));
            let best = items.iter().filter(|i| i.time_deleted >= since && norm(&long_path(&i.original_path())) == want).max_by_key(|i| i.time_deleted);
            match best {
                Some(i) => pick.push(i.clone()),
                None => missing.push(p.clone()),
            }
        }
        if !pick.is_empty() {
            trash::os_limited::restore_all(pick).map_err(|e| match e {
                trash::Error::RestoreCollision { path, .. } => format!("Something is already at {}", path.display()),
                e => format!("Could not restore from the Recycle Bin: {e}"),
            })?;
        }
        Ok(missing)
    }
    #[cfg(not(any(windows, all(unix, not(target_os = "macos")))))]
    {
        let _ = since_ms;
        Ok(paths.to_vec())
    }
}

/// The same path with its folder spelled out in full (Windows short "PARAMS~1"
/// names expanded), so paths from different sources compare equal.
fn long_path(p: &Path) -> PathBuf {
    match (p.parent().and_then(|d| fs::canonicalize(d).ok()), p.file_name()) {
        (Some(dir), Some(name)) => {
            let d = fsops::to_string(&dir);
            let d = d.strip_prefix(r"\\?\UNC\").map(|r| format!(r"\\{r}")).or_else(|| d.strip_prefix(r"\\?\").map(str::to_string)).unwrap_or(d);
            PathBuf::from(d).join(name)
        }
        _ => p.to_path_buf(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("p6-xfer-{tag}-{}", now_ms()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn go(plan: Plan) -> Outcome {
        let (c, p) = (AtomicBool::new(false), AtomicBool::new(false));
        let ctl = Ctl { cancel: &c, paused: &p, progress: &|_, _, _| {} };
        run(plan, &ctl, false, false).unwrap()
    }

    fn s(p: &Path) -> String {
        fsops::to_string(p)
    }

    #[test]
    fn copy_tree_small_and_big_files() {
        let d = tmp("copy");
        let (src, dst) = (d.join("src"), d.join("dst"));
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::create_dir_all(&dst).unwrap();
        for i in 0..50 {
            fs::write(src.join(format!("f{i}.txt")), format!("file {i}")).unwrap();
        }
        let big: Vec<u8> = (0..(BIG as usize + 12345)).map(|i| (i % 251) as u8).collect();
        fs::write(src.join("sub").join("big.bin"), &big).unwrap();
        let plan = plan(&[s(&src)], &s(&dst), false, &HashMap::new(), Verify::Full).unwrap();
        let out = go(plan);
        assert!(out.failed.is_empty(), "{:?}", out.failed);
        assert_eq!(fs::read(dst.join("src").join("sub").join("big.bin")).unwrap(), big);
        assert_eq!(fs::read_to_string(dst.join("src").join("f7.txt")).unwrap(), "file 7");
        assert!(src.join("f7.txt").exists(), "copy keeps the source");
        assert!(walkdir::WalkDir::new(&dst).into_iter().flatten().all(|e| !e.path().to_string_lossy().ends_with(PART)));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn clash_choices_replace_skip_both() {
        let d = tmp("clash");
        let (a, b) = (d.join("a"), d.join("b"));
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        for n in ["r.txt", "s.txt", "k.txt"] {
            fs::write(a.join(n), "new").unwrap();
            fs::write(b.join(n), "old").unwrap();
        }
        let srcs: Vec<String> = ["r.txt", "s.txt", "k.txt"].iter().map(|n| s(&a.join(n))).collect();
        assert_eq!(clashes(&srcs, &s(&b), false).len(), 3);
        let choices = HashMap::from([(srcs[0].clone(), Choice::Replace), (srcs[1].clone(), Choice::Skip), (srcs[2].clone(), Choice::Both)]);
        let out = go(plan(&srcs, &s(&b), false, &choices, Verify::Quick).unwrap());
        assert!(out.failed.is_empty(), "{:?}", out.failed);
        assert_eq!(fs::read_to_string(b.join("r.txt")).unwrap(), "new");
        assert_eq!(fs::read_to_string(b.join("s.txt")).unwrap(), "old");
        assert_eq!(fs::read_to_string(b.join("k.txt")).unwrap(), "old");
        assert_eq!(fs::read_to_string(b.join("k (2).txt")).unwrap(), "new");
        assert!(!b.join(format!("r.txt{OLD}")).exists(), "the old file left the folder");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn move_merges_folders_and_renames_on_one_volume() {
        let d = tmp("move");
        let (a, b) = (d.join("a"), d.join("b"));
        fs::create_dir_all(a.join("F").join("x")).unwrap();
        fs::create_dir_all(b.join("F")).unwrap();
        fs::write(a.join("F").join("x").join("1.txt"), "1").unwrap();
        fs::write(a.join("F").join("same.txt"), "new").unwrap();
        fs::write(b.join("F").join("same.txt"), "old").unwrap();
        fs::write(b.join("F").join("keep.txt"), "keep").unwrap();
        fs::write(a.join("plain.txt"), "p").unwrap();
        let choices = HashMap::from([(s(&a.join("F")), Choice::Replace)]);
        let out = go(plan(&[s(&a.join("F")), s(&a.join("plain.txt"))], &s(&b), true, &choices, Verify::Off).unwrap());
        assert!(out.failed.is_empty(), "{:?}", out.failed);
        assert_eq!(fs::read_to_string(b.join("F").join("same.txt")).unwrap(), "new");
        assert_eq!(fs::read_to_string(b.join("F").join("keep.txt")).unwrap(), "keep");
        assert!(b.join("F").join("x").join("1.txt").exists());
        assert!(b.join("plain.txt").exists() && !a.join("plain.txt").exists());
        assert!(!a.join("F").exists(), "merged source folder removed");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn cancel_leaves_no_part_files_and_resume_finishes() {
        let d = tmp("resume");
        let (src, dst) = (d.join("src"), d.join("dst"));
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();
        let big: Vec<u8> = vec![7u8; BIG as usize * 2];
        fs::write(src.join("big.bin"), &big).unwrap();
        fs::write(src.join("a.txt"), "a").unwrap();
        let p = plan(&[s(&src)], &s(&dst), false, &HashMap::new(), Verify::Off).unwrap();
        let id = p.id.clone();
        // Cancel at the first progress report (as if P6 died right after starting).
        let (c, pz) = (AtomicBool::new(false), AtomicBool::new(false));
        let prog = |_d: u64, total: u64, _c: &str| {
            if total > 0 {
                c.store(true, Ordering::Relaxed);
            }
        };
        let ctl = Ctl { cancel: &c, paused: &pz, progress: &prog };
        // Keep the journal (as after a crash) by running the inner part directly.
        let mut p2 = p.clone();
        let out = run_inner(&mut p2, &ctl, false, false).unwrap();
        assert!(out.cancelled);
        assert!(walkdir::WalkDir::new(&dst).into_iter().flatten().all(|e| !e.path().to_string_lossy().ends_with(PART)));
        assert!(interrupted().iter().any(|x| x.id == id));
        let plan = load(&id).unwrap();
        let (c2, p3) = (AtomicBool::new(false), AtomicBool::new(false));
        let ctl2 = Ctl { cancel: &c2, paused: &p3, progress: &|_, _, _| {} };
        let out = run(plan, &ctl2, true, false).unwrap();
        assert!(out.failed.is_empty(), "{:?}", out.failed);
        assert_eq!(fs::read(dst.join("src").join("big.bin")).unwrap().len(), big.len());
        assert!(!interrupted().iter().any(|x| x.id == id), "journal removed after resume");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn folder_into_itself_is_refused_and_same_folder_copy_keeps_both() {
        let d = tmp("self");
        fs::create_dir_all(d.join("A").join("in")).unwrap();
        assert!(plan(&[s(&d.join("A"))], &s(&d.join("A").join("in")), true, &HashMap::new(), Verify::Off).is_err());
        let out = go(plan(&[s(&d.join("A"))], &s(&d), false, &HashMap::new(), Verify::Off).unwrap());
        assert!(d.join("A (2)").join("in").is_dir(), "{:?}", out);
        let _ = fs::remove_dir_all(&d);
    }
}
