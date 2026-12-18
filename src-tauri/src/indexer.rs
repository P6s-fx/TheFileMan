//! Indexing engine (docs/02-FEATURES.md A5, docs/03-ARCHITECTURE.md §3).
//!
//! One worker thread runs tasks in order:
//!  - `Scan(root)`: stage 1 walks names (parallel, excluded folders are never
//!    entered), stage 2 extracts text from new/changed files into tantivy.
//!  - `Changed(paths)`: live updates from the file-system watcher.
//!
//! Progress is emitted as `index-progress`; root summaries as `index-status`.

use crate::content::ContentIndex;
use crate::names::{self, Item, NameIndex};
use crate::{extract, fsops};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use parking_lot::{Mutex, RwLock};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

/// Folders that are never entered (lowercase names).
pub const BUILTIN_EXCLUDES: &[&str] = &[
    "node_modules",
    ".git",
    ".svn",
    ".hg",
    "__pycache__",
    ".venv",
    "venv",
    ".tox",
    ".mypy_cache",
    ".pytest_cache",
    ".next",
    ".nuxt",
    ".gradle",
    ".cache",
    ".pnpm-store",
    "bower_components",
    ".terraform",
    "$recycle.bin",
    "system volume information",
    "$windows.~bt",
    "$windows.~ws",
];

/// Indexed by name only, never by content (docs/05-SECURITY.md S5).
const SENSITIVE_EXTS: &[&str] = &["env", "pem", "key", "p12", "pfx", "kdbx", "ppk", "crt", "cer", "ovpn", "gpg", "keystore", "jks"];
const SENSITIVE_PATTERNS: &[&str] =
    &[".env", ".env.*", "id_rsa*", "id_ed25519*", "id_ecdsa*", "*password*", "*passwd*", "*secret*", "*credential*", "*token*", "wallet.dat", ".npmrc", ".netrc", ".pgpass"];

const COMMIT_EVERY_DOCS: usize = 500;
const COMMIT_EVERY: Duration = Duration::from_secs(5);
const SAVE_NAMES_EVERY: Duration = Duration::from_secs(60);
const DEBOUNCE: Duration = Duration::from_secs(1);
/// A root fully checked more recently than this is not walked again at start-up:
/// the live watcher has kept it current while P6 ran (Re-index forces a walk).
const FRESH_FOR_MS: i64 = 12 * 3600 * 1000;

pub fn data_dir() -> PathBuf {
    // Unit tests never touch the user's real journals, History or index.
    if cfg!(test) {
        return std::env::temp_dir().join("p6-unit-test-data");
    }
    // P6_DATA_DIR (absolute) keeps a development or test run away from the real index.
    if let Some(d) = std::env::var_os("P6_DATA_DIR").map(PathBuf::from).filter(|d| d.is_absolute()) {
        return d;
    }
    dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join("p6")
}

// ── Settings ────────────────────────────────────────────────────────────────

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct IndexSettings {
    pub roots: Vec<String>,
    /// Extra folder/file name patterns to skip (`*` and `?` wildcards).
    pub exclude: Vec<String>,
    /// Extra name patterns that are indexed by name only.
    pub sensitive: Vec<String>,
    pub include_hidden: bool,
    /// Folders whose files are never given to the AI (Phase 4).
    pub private: Vec<String>,
    /// root → last finished index (ms since epoch).
    pub last_indexed: HashMap<String, i64>,
    /// Read text in pictures and scanned PDFs (A12.6).
    pub ocr: bool,
    /// Search by meaning (A12.7).
    pub semantic: bool,
}

impl IndexSettings {
    /// The saved settings (index.json), or defaults.
    pub fn load() -> IndexSettings {
        std::fs::read(data_dir().join("index.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
}

/// Simple glob for names: `*` = any run, `?` = one char. Case-insensitive.
pub fn glob(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let n: Vec<char> = name.to_lowercase().chars().collect();
    let (mut pi, mut ni, mut star, mut mark) = (0usize, 0usize, None::<usize>, 0usize);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ni;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Immutable rules for one scan.
#[derive(Clone)]
struct Rules {
    exclude: Vec<String>,
    sensitive: Vec<String>,
    include_hidden: bool,
    data_dir: String,
}

impl Rules {
    fn from(s: &IndexSettings) -> Rules {
        Rules {
            exclude: s.exclude.iter().map(|p| p.trim().to_lowercase()).filter(|p| !p.is_empty()).collect(),
            sensitive: s.sensitive.iter().map(|p| p.trim().to_lowercase()).filter(|p| !p.is_empty()).collect(),
            include_hidden: s.include_hidden,
            data_dir: names::key(&data_dir().to_string_lossy()),
        }
    }

    /// Should this directory entry be skipped (and, for folders, never entered)?
    fn skip(&self, name: &str, is_dir: bool, meta: Option<&std::fs::Metadata>) -> bool {
        let lc = name.to_lowercase();
        if is_dir && BUILTIN_EXCLUDES.contains(&lc.as_str()) {
            return true;
        }
        if self.exclude.iter().any(|p| glob(p, &lc)) {
            return true;
        }
        if !self.include_hidden {
            if let Some(m) = meta {
                if fsops::is_hidden(name, m) {
                    return true;
                }
            } else if name.starts_with('.') {
                return true;
            }
        }
        false
    }

    fn sensitive(&self, name: &str) -> bool {
        is_sensitive(name, &self.sensitive)
    }
}

pub fn is_sensitive(name: &str, extra: &[String]) -> bool {
    let lc = name.to_lowercase();
    let ext = lc.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    SENSITIVE_EXTS.contains(&ext) || SENSITIVE_PATTERNS.iter().any(|p| glob(p, &lc)) || extra.iter().any(|p| glob(p, &lc))
}

// ── Status ──────────────────────────────────────────────────────────────────

#[derive(Serialize, Clone)]
pub struct RootStatus {
    pub path: String,
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
    pub content_docs: u64,
    pub last_indexed: i64,
    /// queued | names | content | idle | missing
    pub state: String,
}

#[derive(Serialize, Clone, Default)]
pub struct Progress {
    pub root: String,
    /// names | content
    pub phase: String,
    pub done: u64,
    pub total: u64,
    pub current: String,
    pub rate: f64,
    pub paused: bool,
}

#[derive(Serialize, Clone)]
pub struct Status {
    pub roots: Vec<RootStatus>,
    pub progress: Option<Progress>,
    pub paused: bool,
    pub total_names: u64,
    pub total_docs: u64,
    pub content_available: bool,
    pub exclude: Vec<String>,
    pub sensitive: Vec<String>,
    pub include_hidden: bool,
    pub builtin_excludes: Vec<String>,
    /// Folders never given to the AI.
    pub private: Vec<String>,
    pub ocr: bool,
    pub ocr_available: bool,
    /// Pictures and scanned PDFs waiting for OCR.
    pub ocr_pending: usize,
    pub semantic: crate::semantic::Status,
}

enum Task {
    /// Walk a root (or a folder inside one) and refresh names, then text.
    Scan(String),
    /// Finish text indexing from the stored name list, without walking the disk.
    Content(String),
    Changed(HashSet<PathBuf>),
    /// Re-link tagged items under these paths (None = all).
    HealTags(Option<Vec<String>>),
    /// Read a drive's change journal since the saved position (A12.5).
    Catchup(String, crate::usn::Cursor, Vec<String>),
}

// ── Indexer ─────────────────────────────────────────────────────────────────

pub struct Indexer {
    dir: PathBuf,
    pub names: RwLock<NameIndex>,
    pub content: Option<ContentIndex>,
    pub tags: crate::tags::Tags,
    /// Journal positions to write at the next names.bin save.
    usn_next: Mutex<HashMap<String, crate::usn::Cursor>>,
    pub semantic: crate::semantic::Semantic,
    /// Wakes the meaning-search worker (coalesced).
    sem_tx: Mutex<Option<Sender<()>>>,
    ocr_tx: Mutex<Option<Sender<Item>>>,
    /// Paths queued for OCR (no duplicates).
    ocr_queued: Mutex<HashSet<String>>,
    /// path → modified time already through OCR (found text or not).
    ocr_done: Mutex<HashMap<String, i64>>,
    ocr_available: std::sync::OnceLock<bool>,
    settings: Mutex<IndexSettings>,
    progress: Mutex<Option<Progress>>,
    queued: Mutex<Vec<String>>,
    paused: AtomicBool,
    cancel: AtomicBool,
    names_dirty: AtomicBool,
    tx: Mutex<Option<Sender<Task>>>,
    app: Mutex<Option<AppHandle>>,
    watchers: Mutex<HashMap<String, RecommendedWatcher>>,
    log: Mutex<Option<std::fs::File>>,
    pool: rayon::ThreadPool,
}

impl Indexer {
    pub fn new() -> Arc<Indexer> {
        Self::open(false)
    }

    /// Search-only view of the saved index for the MCP server: no writer,
    /// no watchers, no background work. Safe to run next to the app.
    pub fn read_only() -> Arc<Indexer> {
        Self::open(true)
    }

    fn open(read_only: bool) -> Arc<Indexer> {
        let dir = data_dir();
        let _ = std::fs::create_dir_all(&dir);
        let settings: IndexSettings = std::fs::read(dir.join("index.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let names = NameIndex::load(&dir.join("names.bin")).unwrap_or_default();
        let content = match if read_only { ContentIndex::open_read_only(&dir) } else { ContentIndex::open(&dir) } {
            Ok(c) => Some(c),
            Err(e) => {
                eprintln!("content index unavailable: {e}");
                None
            }
        };
        let log_path = dir.join("index.log");
        if std::fs::metadata(&log_path).map(|m| m.len() > 5 * 1024 * 1024).unwrap_or(false) {
            let _ = std::fs::remove_file(&log_path);
        }
        let log = if read_only { None } else { std::fs::OpenOptions::new().create(true).append(true).open(&log_path).ok() };
        let threads = std::thread::available_parallelism().map(|n| n.get().saturating_sub(1).max(1)).unwrap_or(2);
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).thread_name(|i| format!("p6-index-{i}")).build().expect("index thread pool");
        let tags = crate::tags::Tags::open(Some(dir.join("tags.json")));
        let semantic = crate::semantic::Semantic::open(&dir);
        let ocr_done: HashMap<String, i64> =
            std::fs::File::open(dir.join("ocr.bin")).ok().and_then(|f| bincode::deserialize_from(std::io::BufReader::new(f)).ok()).unwrap_or_default();
        Arc::new(Indexer {
            dir,
            names: RwLock::new(names),
            content,
            tags,
            usn_next: Mutex::new(HashMap::new()),
            semantic,
            sem_tx: Mutex::new(None),
            ocr_tx: Mutex::new(None),
            ocr_queued: Mutex::new(HashSet::new()),
            ocr_done: Mutex::new(ocr_done),
            ocr_available: std::sync::OnceLock::new(),
            settings: Mutex::new(settings),
            progress: Mutex::new(None),
            queued: Mutex::new(Vec::new()),
            paused: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
            names_dirty: AtomicBool::new(false),
            tx: Mutex::new(None),
            app: Mutex::new(None),
            watchers: Mutex::new(HashMap::new()),
            log: Mutex::new(log),
            pool,
        })
    }

    pub fn log(&self, msg: &str) {
        if let Some(f) = self.log.lock().as_mut() {
            let _ = writeln!(f, "{} {}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), msg);
        }
    }

    /// Start the worker and watchers, then queue a quick re-check of every root.
    pub fn start(self: &Arc<Self>, app: AppHandle) {
        *self.app.lock() = Some(app);
        let (tx, rx) = mpsc::channel::<Task>();
        *self.tx.lock() = Some(tx);
        let me = Arc::clone(self);
        std::thread::Builder::new()
            .name("p6-indexer".into())
            .spawn(move || {
                let mut last_save = Instant::now();
                loop {
                    match rx.recv_timeout(Duration::from_secs(15)) {
                        Ok(Task::Scan(root)) => {
                            me.queued.lock().retain(|r| r != &root);
                            if !me.cancel.load(Ordering::Relaxed) {
                                me.scan(&root);
                            }
                        }
                        Ok(Task::Content(root)) => {
                            me.queued.lock().retain(|r| r != &root);
                            if !me.cancel.load(Ordering::Relaxed) {
                                me.resume_content(&root);
                            }
                        }
                        Ok(Task::Changed(paths)) => me.apply_changes(paths),
                        Ok(Task::HealTags(under)) => me.heal_tags(under.as_deref()),
                        Ok(Task::Catchup(vol, c, roots)) => me.catch_up(&vol, c, roots),
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                    // A cancel applies to the queue that existed when it was pressed.
                    if me.cancel.load(Ordering::Relaxed) && me.queued.lock().is_empty() {
                        me.cancel.store(false, Ordering::Relaxed);
                    }
                    if last_save.elapsed() > SAVE_NAMES_EVERY {
                        me.save_names();
                        last_save = Instant::now();
                    }
                }
            })
            .expect("indexer thread");
        // Start-up is incremental: a root checked recently is only watched; one whose
        // text stage was interrupted resumes from the stored names; only stale or
        // never-scanned roots are walked again.
        let (roots, done) = {
            let s = self.settings.lock();
            (s.roots.clone(), s.last_indexed.clone())
        };
        // On NTFS drives with a saved journal position, read only what changed
        // while P6 was closed (A12.5); the indexer thread falls back to the
        // rules below when the journal can't answer.
        let cursors = self.load_cursors();
        let mut catchup: HashMap<String, Vec<String>> = HashMap::new();
        for r in roots {
            self.watch_root(&r);
            let known = self.names.read().stats_under(&r);
            let has_names = known.0 + known.1 > 0;
            if !done.contains_key(&r) && has_names {
                self.queue(&r, Task::Content(r.clone()));
            }
            match crate::usn::volume_of(&r) {
                Some(v) if has_names && done.contains_key(&r) && cursors.contains_key(&v) => catchup.entry(v).or_default().push(r),
                _ => self.start_root(&r, done.get(&r).copied(), has_names),
            }
        }
        for (vol, rs) in catchup {
            let c = cursors[&vol];
            self.send(Task::Catchup(vol, c, rs));
        }
        // Positions for the next save (written only once no walk is pending).
        self.note_cursors();
        if !self.tags.is_empty() {
            self.send(Task::HealTags(None));
        }
        self.start_workers();
        self.after_text_change();
        self.emit_status();
    }

    // ── OCR and meaning search: their own low-priority threads ────────────────

    fn start_workers(self: &Arc<Self>) {
        let (stx, srx) = mpsc::channel::<()>();
        *self.sem_tx.lock() = Some(stx);
        let me = Arc::clone(self);
        let _ = std::thread::Builder::new().name("p6-semantic".into()).spawn(move || {
            while srx.recv().is_ok() {
                while srx.try_recv().is_ok() {} // coalesce
                me.semantic_sync();
            }
        });
        let (otx, orx) = mpsc::channel::<Item>();
        *self.ocr_tx.lock() = Some(otx);
        let me = Arc::clone(self);
        let _ = std::thread::Builder::new().name("p6-ocr".into()).spawn(move || {
            let mut since = 0usize;
            loop {
                let it = match orx.recv_timeout(Duration::from_secs(5)) {
                    Ok(it) => Some(it),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                };
                if let Some(it) = it {
                    me.ocr_one(&it);
                    me.ocr_queued.lock().remove(&it.path);
                    since += 1;
                }
                // Commit after a batch, or when the queue runs dry.
                if since > 0 && (since >= 20 || me.ocr_queued.lock().is_empty()) {
                    me.ocr_commit();
                    since = 0;
                }
            }
        });
    }

    /// The text index changed: bring meaning search up to date (when it's on).
    fn after_text_change(&self) {
        if self.settings.lock().semantic
            && let Some(tx) = self.sem_tx.lock().as_ref()
        {
            let _ = tx.send(());
        }
    }

    fn semantic_sync(&self) {
        let Some(c) = &self.content else { return };
        if !self.settings.lock().semantic {
            return;
        }
        let Some(model) = self.semantic.model() else { return };
        let t0 = Instant::now();
        let docs = c.docs();
        let known = self.semantic.known();
        let keys: HashSet<String> = docs.keys().map(|p| crate::names::key(p)).collect();
        let gone: Vec<String> = known.keys().filter(|k| !keys.contains(*k)).cloned().collect();
        if !gone.is_empty() {
            self.semantic.remove(&gone);
        }
        let mut n = 0usize;
        for (p, mt) in docs {
            if known.get(&crate::names::key(&p)) == Some(&mt) {
                continue;
            }
            if !self.settings.lock().semantic {
                break;
            }
            let body = c.stored_text(&p).unwrap_or_default();
            let name = Path::new(&p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            self.semantic.upsert(&model, &p, &name, &body, mt);
            n += 1;
            if n.is_multiple_of(2000) {
                self.semantic.save();
                self.emit_status();
            }
        }
        self.semantic.save();
        if n > 0 || !gone.is_empty() {
            self.log(&format!("meaning search: {n} documents added or updated, {} removed in {} ms", gone.len(), t0.elapsed().as_millis()));
        }
        self.emit_status();
    }

    /// Queue every indexed picture and scanned PDF that hasn't been through OCR.
    fn ocr_scan(&self) {
        let roots = self.settings.lock().roots.clone();
        let items: Vec<Item> = roots.iter().flat_map(|r| self.names.read().items_under(r)).collect();
        self.ocr_queue(items);
    }

    /// Queue those of `items` that need OCR.
    fn ocr_queue(&self, items: Vec<Item>) {
        let Some(c) = &self.content else { return };
        if !self.settings.lock().ocr || !*self.ocr_available.get_or_init(crate::ocr::available) {
            return;
        }
        let rules = Rules::from(&self.settings.lock());
        let done = self.ocr_done.lock().clone();
        let mut picked: Vec<Item> = vec![];
        {
            for it in items {
                if it.is_dir || it.size > extract::MAX_FILE_BYTES || it.size < 2048 || done.get(&it.path) == Some(&it.mtime) {
                    continue;
                }
                let name = it.name();
                let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
                let pdf = ext == "pdf";
                if !(pdf || crate::ocr::is_picture(&ext)) || rules.sensitive(name) {
                    continue;
                }
                // A PDF with real text needs no OCR.
                if pdf && c.stored_text(&it.path).is_some_and(|t| t.trim().len() >= 80) {
                    continue;
                }
                picked.push(it);
            }
        }
        if picked.is_empty() {
            return;
        }
        let tx = self.ocr_tx.lock().clone();
        let Some(tx) = tx else { return };
        let mut q = self.ocr_queued.lock();
        let mut n = 0;
        for it in picked {
            if q.insert(it.path.clone()) {
                let _ = tx.send(it);
                n += 1;
            }
        }
        drop(q);
        if n > 0 {
            self.log(&format!("OCR: {n} pictures and scanned PDFs queued"));
            self.emit_status();
        }
    }

    fn ocr_one(&self, it: &Item) {
        if !self.settings.lock().ocr {
            return;
        }
        let Some(c) = &self.content else { return };
        // Still there and unchanged?
        if std::fs::metadata(&it.path).map(|m| fsops::mtime_ms(&m)).ok() != Some(it.mtime) {
            return;
        }
        let path = PathBuf::from(&it.path);
        let text = std::panic::catch_unwind(move || crate::ocr::read(&path)).ok().flatten();
        if let Some(t) = text {
            // Keep any real text a PDF had, then the recognised text.
            let before = c.stored_text(&it.path).unwrap_or_default();
            let body = if before.trim().is_empty() { t } else { format!("{before}\n{t}") };
            if let Err(e) = c.upsert(&it.path, it.name(), &body, it.mtime) {
                self.log(&format!("index write failed: {}: {e}", it.path));
            }
        }
        self.ocr_done.lock().insert(it.path.clone(), it.mtime);
    }

    fn ocr_commit(&self) {
        if let Some(c) = &self.content {
            let _ = c.commit();
        }
        let done = self.ocr_done.lock().clone();
        let f = self.dir.join("ocr.bin");
        let tmp = f.with_extension("tmp");
        if let Ok(w) = std::fs::File::create(&tmp)
            && bincode::serialize_into(std::io::BufWriter::new(w), &done).is_ok()
        {
            let _ = std::fs::rename(&tmp, &f);
        }
        self.emit_status();
        self.after_text_change();
    }

    /// Turn OCR and meaning search on or off. Meaning search downloads its
    /// model the first time (progress in the status).
    pub fn set_features(self: &Arc<Self>, ocr: bool, semantic: bool) {
        {
            let mut s = self.settings.lock();
            s.ocr = ocr;
            s.semantic = semantic;
        }
        self.save_settings();
        if ocr {
            let me = Arc::clone(self);
            std::thread::spawn(move || me.ocr_scan());
        }
        if semantic && !self.semantic.status.lock().model && self.semantic.status.lock().downloading.is_none() {
            let me = Arc::clone(self);
            self.semantic.status.lock().downloading = Some(0.0);
            std::thread::spawn(move || {
                let last = Mutex::new(Instant::now());
                let r = me.semantic.download(|f| {
                    me.semantic.status.lock().downloading = Some(f);
                    let mut l = last.lock();
                    if l.elapsed() > Duration::from_millis(300) {
                        *l = Instant::now();
                        me.emit_status();
                    }
                });
                {
                    let mut st = me.semantic.status.lock();
                    st.downloading = None;
                    st.error = r.as_ref().err().cloned();
                }
                if let Err(e) = &r {
                    me.log(&format!("meaning search: model download failed: {e}"));
                }
                me.emit_status();
                me.after_text_change();
            });
        } else {
            self.after_text_change();
        }
        self.emit_status();
    }

    pub fn semantic_on(&self) -> bool {
        self.settings.lock().semantic
    }

    /// Remove the meaning-search model and vectors.
    pub fn remove_semantic(&self) {
        self.settings.lock().semantic = false;
        self.save_settings();
        self.semantic.wipe();
        self.emit_status();
    }

    /// The start-up rule without a change journal: a root checked within 12 h is
    /// only watched; others are walked again.
    fn start_root(&self, r: &str, done: Option<i64>, has_names: bool) {
        let now = chrono::Utc::now().timestamp_millis();
        match done {
            Some(t) if has_names && now - t < FRESH_FOR_MS => self.log(&format!("start-up: {r} is current (checked {} min ago), watching only", (now - t) / 60_000)),
            None if has_names => {} // text resume already queued
            _ => self.queue_scan(r),
        }
    }

    fn load_cursors(&self) -> HashMap<String, crate::usn::Cursor> {
        std::fs::read(self.dir.join("usn.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// Journal positions of the drives holding index roots, read now. They are
    /// written at the *next* save of the name index, so a saved position never
    /// runs ahead of the saved names (re-reading a little is harmless).
    fn note_cursors(&self) {
        let vols: HashSet<String> = self.settings.lock().roots.iter().filter_map(|r| crate::usn::volume_of(r)).collect();
        let mut m = HashMap::new();
        for v in vols {
            if let Some(c) = crate::usn::cursor(&v) {
                m.insert(v, c);
            }
        }
        *self.usn_next.lock() = m;
    }

    fn catch_up(&self, vol: &str, c: crate::usn::Cursor, roots: Vec<String>) {
        let t0 = Instant::now();
        let prefixes: Vec<String> = roots.iter().map(|r| crate::names::dir_prefix(r)).collect();
        match crate::usn::changes_since(vol, c, &prefixes, Duration::from_secs(20)) {
            Ok((dirs, records)) => {
                // Each changed folder: what's on disk now plus what the index had.
                let keys: HashSet<String> = dirs.iter().map(|d| crate::names::key(&d.to_string_lossy())).collect();
                let mut paths: HashSet<PathBuf> = self.names.read().children_of(&keys).into_iter().map(PathBuf::from).collect();
                for d in &dirs {
                    paths.insert(d.clone());
                    if let Ok(rd) = std::fs::read_dir(d) {
                        paths.extend(rd.flatten().map(|e| e.path()));
                    }
                }
                let n = paths.len();
                self.apply_changes(paths);
                self.log(&format!(
                    "start-up: {vol} caught up from the change journal: {records} records, {} folders, {n} entries checked in {} ms",
                    dirs.len(),
                    t0.elapsed().as_millis()
                ));
                if !self.tags.is_empty() {
                    self.heal_tags(None);
                }
            }
            Err(e) => {
                self.log(&format!("start-up: {vol} journal catch-up not possible ({e}); using the 12-hour rule"));
                let done = self.settings.lock().last_indexed.clone();
                for r in roots {
                    self.start_root(&r, done.get(&r).copied(), true);
                }
            }
        }
        self.note_cursors();
    }

    /// Re-link tagged items that were renamed or moved by another program.
    pub fn heal_tags(&self, under: Option<&[String]>) {
        let n = self.tags.heal(&self.names.read(), under);
        if n > 0 {
            self.log(&format!("tags: re-linked {n} moved item(s)"));
            if let Some(app) = self.app() {
                let _ = app.emit("tags-changed", ());
            }
        }
    }

    /// Ask the indexer thread to re-link tags (or do it here when it isn't running).
    pub fn heal_tags_later(&self, under: Vec<String>) {
        if self.tags.is_empty() {
            return;
        }
        if self.tx.lock().is_some() {
            self.send(Task::HealTags(Some(under)));
        } else {
            self.heal_tags(Some(&under));
        }
    }

    fn app(&self) -> Option<AppHandle> {
        self.app.lock().clone()
    }

    fn send(&self, t: Task) {
        if let Some(tx) = self.tx.lock().as_ref() {
            let _ = tx.send(t);
        }
    }

    fn queue_scan(&self, root: &str) {
        self.queue(root, Task::Scan(root.to_string()));
    }

    fn queue(&self, root: &str, task: Task) {
        {
            let mut q = self.queued.lock();
            if q.iter().any(|r| r == root) {
                return;
            }
            q.push(root.to_string());
        }
        self.send(task);
    }

    fn save_settings(&self) {
        let s = self.settings.lock().clone();
        let tmp = self.dir.join("index.json.tmp");
        if serde_json::to_vec_pretty(&s).ok().and_then(|b| std::fs::write(&tmp, b).ok()).is_some() {
            let _ = std::fs::rename(&tmp, self.dir.join("index.json"));
        }
    }

    pub fn save_names(&self) {
        if self.names_dirty.swap(false, Ordering::Relaxed)
            && let Err(e) = self.names.read().save(&self.dir.join("names.bin"))
        {
            self.log(&format!("could not save names.bin: {e}"));
            return;
        }
        // While a walk is queued or running the saved names are behind the disk
        // in ways the journal can't describe: keep the old position.
        if !self.queued.lock().is_empty() || self.progress.lock().is_some() {
            return;
        }
        // The positions noted at the previous save are now covered by names.bin.
        let noted = std::mem::take(&mut *self.usn_next.lock());
        if !noted.is_empty() {
            let mut all = self.load_cursors();
            all.extend(noted);
            if let Ok(b) = serde_json::to_vec(&all) {
                let tmp = self.dir.join("usn.tmp");
                if std::fs::write(&tmp, b).is_ok() {
                    let _ = std::fs::rename(&tmp, self.dir.join("usn.json"));
                }
            }
        }
        self.note_cursors();
    }

    pub fn shutdown(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.watchers.lock().clear();
        self.save_names();
        if let Some(c) = &self.content {
            let _ = c.commit();
        }
    }

    // ── Commands ────────────────────────────────────────────────────────────

    pub fn status(&self) -> Status {
        let s = self.settings.lock().clone();
        let progress = self.progress.lock().clone();
        let queued = self.queued.lock().clone();
        let names = self.names.read();
        let roots = s
            .roots
            .iter()
            .map(|r| {
                let (files, folders, bytes) = names.stats_under(r);
                let state = if progress.as_ref().is_some_and(|p| &p.root == r) {
                    progress.as_ref().map(|p| p.phase.clone()).unwrap_or_default()
                } else if queued.contains(r) {
                    "queued".into()
                } else if !Path::new(r).is_dir() {
                    "missing".into()
                } else {
                    "idle".into()
                };
                RootStatus {
                    path: r.clone(),
                    files,
                    folders,
                    bytes,
                    content_docs: self.content.as_ref().map(|c| c.count_under(r) as u64).unwrap_or(0),
                    last_indexed: s.last_indexed.get(r).copied().unwrap_or(0),
                    state,
                }
            })
            .collect();
        Status {
            roots,
            progress,
            paused: self.paused.load(Ordering::Relaxed),
            total_names: names.len() as u64,
            total_docs: self.content.as_ref().map(|c| c.num_docs()).unwrap_or(0),
            content_available: self.content.is_some(),
            exclude: s.exclude,
            sensitive: s.sensitive,
            include_hidden: s.include_hidden,
            private: s.private,
            builtin_excludes: BUILTIN_EXCLUDES.iter().map(|s| s.to_string()).collect(),
            ocr: s.ocr,
            ocr_available: *self.ocr_available.get_or_init(crate::ocr::available),
            ocr_pending: self.ocr_queued.lock().len(),
            semantic: crate::semantic::Status { enabled: s.semantic, ..self.semantic.status.lock().clone() },
        }
    }

    pub fn emit_status(&self) {
        if let Some(app) = self.app() {
            let _ = app.emit("index-status", self.status());
        }
    }

    fn emit_progress(&self, p: Option<Progress>) {
        *self.progress.lock() = p.clone();
        if let Some(app) = self.app() {
            let _ = app.emit("index-progress", p);
        }
    }

    pub fn add_root(&self, path: &str) -> Result<(), String> {
        let p = Path::new(path);
        if !p.is_dir() {
            return Err(format!("Not a folder: {path}"));
        }
        let root = path.trim_end_matches(['\\', '/']).to_string();
        let root = if root.ends_with(':') {
            format!("{root}\\")
        } else if root.is_empty() {
            "/".into()
        } else {
            root
        };
        let k = names::dir_prefix(&root);
        {
            let mut s = self.settings.lock();
            if let Some(parent) = s.roots.iter().find(|r| k.starts_with(&names::dir_prefix(r))) {
                return Err(format!("Already indexed as part of {parent}"));
            }
            // A new parent replaces any roots inside it.
            let inner: Vec<String> = s.roots.iter().filter(|r| names::dir_prefix(r).starts_with(&k)).cloned().collect();
            s.roots.retain(|r| !inner.contains(r));
            for r in &inner {
                self.watchers.lock().remove(r);
            }
            s.roots.push(root.clone());
        }
        self.save_settings();
        self.log(&format!("root added: {root}"));
        self.watch_root(&root);
        self.queue_scan(&root);
        self.emit_status();
        Ok(())
    }

    pub fn remove_root(&self, path: &str) {
        {
            let mut s = self.settings.lock();
            s.roots.retain(|r| r != path);
            s.last_indexed.remove(path);
        }
        self.queued.lock().retain(|r| r != path);
        self.watchers.lock().remove(path);
        self.names.write().remove_tree(path);
        self.names.write().compact();
        self.names_dirty.store(true, Ordering::Relaxed);
        if let Some(c) = &self.content {
            c.remove_tree(path);
            let _ = c.commit();
        }
        self.save_settings();
        self.save_names();
        self.log(&format!("root removed: {path}"));
        self.emit_status();
    }

    /// Re-index a root, or just one folder inside a root (only that subtree is walked).
    pub fn rescan(&self, path: &str) -> Result<(), String> {
        let path = path.trim_end_matches(['\\', '/']);
        let path = if path.ends_with(':') { format!("{path}\\") } else { path.to_string() };
        if self.root_of(&path).is_none() {
            return Err("This folder is not in the index.".into());
        }
        if !Path::new(&path).is_dir() {
            return Err(format!("Not a folder: {path}"));
        }
        self.queue_scan(&path);
        self.emit_status();
        Ok(())
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
        let mut p = self.progress.lock().clone();
        if let Some(pp) = p.as_mut() {
            pp.paused = paused;
        }
        self.emit_progress(p);
        self.emit_status();
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.paused.store(false, Ordering::Relaxed);
        self.queued.lock().clear();
        self.emit_status();
    }

    pub fn update_settings(&self, exclude: Vec<String>, sensitive: Vec<String>, include_hidden: bool) {
        {
            let mut s = self.settings.lock();
            s.exclude = exclude.into_iter().map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).take(500).collect();
            s.sensitive = sensitive.into_iter().map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).take(500).collect();
            s.include_hidden = include_hidden;
        }
        self.save_settings();
        self.emit_status();
    }

    /// "Never send to AI" folders. Absolute paths only; at most 500.
    pub fn set_private(&self, folders: Vec<String>) {
        self.settings.lock().private =
            folders.into_iter().map(|x| x.trim().trim_end_matches(['\\', '/']).to_string()).filter(|x| std::path::Path::new(x).is_absolute()).take(500).collect();
        self.save_settings();
        self.emit_status();
    }

    /// Replace the in-memory settings without saving (read-only views).
    pub fn reload_settings(&self) {
        *self.settings.lock() = IndexSettings::load();
    }

    pub fn settings(&self) -> IndexSettings {
        self.settings.lock().clone()
    }

    fn root_of(&self, path: &str) -> Option<String> {
        let k = names::key(path);
        self.settings.lock().roots.iter().find(|r| k == names::key(r) || k.starts_with(&names::dir_prefix(r))).cloned()
    }

    // ── Watcher ─────────────────────────────────────────────────────────────

    fn watch_root(&self, root: &str) {
        let Some(tx) = self.tx.lock().clone() else { return };
        let (ev_tx, ev_rx) = mpsc::channel::<notify::Event>();
        let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(ev) = res {
                let _ = ev_tx.send(ev);
            }
        });
        let mut watcher = match watcher {
            Ok(w) => w,
            Err(e) => {
                self.log(&format!("watcher failed for {root}: {e}"));
                return;
            }
        };
        if let Err(e) = watcher.watch(Path::new(root), RecursiveMode::Recursive) {
            self.log(&format!("watcher failed for {root}: {e}"));
            return;
        }
        let root_s = root.to_string();
        let data_prefix = names::dir_prefix(&data_dir().to_string_lossy());
        // Debounce: collect paths until 1 s of quiet (max 5 s), then send one batch.
        std::thread::Builder::new()
            .name("p6-index-watch".into())
            .spawn(move || {
                while let Ok(first) = ev_rx.recv() {
                    let mut batch: HashSet<PathBuf> = HashSet::new();
                    let mut rescan = false;
                    let started = Instant::now();
                    let push = |ev: notify::Event, batch: &mut HashSet<PathBuf>, rescan: &mut bool| {
                        if ev.need_rescan() {
                            *rescan = true;
                        }
                        for p in ev.paths {
                            if !names::key(&p.to_string_lossy()).starts_with(&data_prefix) {
                                batch.insert(p);
                            }
                        }
                    };
                    push(first, &mut batch, &mut rescan);
                    loop {
                        match ev_rx.recv_timeout(DEBOUNCE) {
                            Ok(ev) => push(ev, &mut batch, &mut rescan),
                            Err(RecvTimeoutError::Timeout) => break,
                            Err(RecvTimeoutError::Disconnected) => return,
                        }
                        if started.elapsed() > Duration::from_secs(5) || batch.len() > 50_000 {
                            break;
                        }
                    }
                    if rescan || batch.len() > 50_000 {
                        let _ = tx.send(Task::Scan(root_s.clone()));
                    } else if !batch.is_empty() {
                        let _ = tx.send(Task::Changed(batch));
                    }
                }
            })
            .ok();
        self.watchers.lock().insert(root.to_string(), watcher);
    }

    // ── Scan ────────────────────────────────────────────────────────────────

    fn wait_if_paused(&self) {
        while self.paused.load(Ordering::Relaxed) && !self.cancel.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn scan(&self, root: &str) {
        if !Path::new(root).is_dir() {
            self.log(&format!("root missing, skipped: {root}"));
            self.emit_status();
            return;
        }
        let rules = Rules::from(&self.settings.lock());
        let t0 = Instant::now();
        let prog = Progress { root: root.into(), phase: "names".into(), ..Default::default() };
        self.emit_progress(Some(prog.clone()));
        self.emit_status();

        // Stage 1: names.
        let items = self.walk(root, &rules, &prog);
        if self.cancel.load(Ordering::Relaxed) {
            self.log(&format!("cancelled during name scan: {root}"));
            self.emit_progress(None);
            self.emit_status();
            return;
        }
        let n_items = items.len();
        self.names.write().replace_root(root, items.clone());
        self.names_dirty.store(true, Ordering::Relaxed);
        self.save_names();
        self.log(&format!("names: {root}: {n_items} entries in {:.2}s", t0.elapsed().as_secs_f64()));
        self.emit_status();

        // Stage 2: contents.
        self.content_stage(root, &items, &rules, prog);
        self.finish(root);
    }

    /// Stage 2: extract text from files that are new or changed since they were last read.
    fn content_stage(&self, root: &str, items: &[Item], rules: &Rules, mut prog: Progress) {
        if let Some(content) = &self.content {
            let present: HashSet<String> = items.iter().filter(|i| !i.is_dir).map(|i| i.path.clone()).collect();
            for p in content.paths_under(root) {
                if !present.contains(&p) {
                    content.remove(&p);
                }
            }
            let todo: Vec<&Item> = items
                .iter()
                .filter(|i| !i.is_dir && i.size <= extract::MAX_FILE_BYTES)
                .filter(|i| {
                    let name = i.name();
                    let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
                    extract::supported(&ext) && !rules.sensitive(name)
                })
                .filter(|i| !content.is_current(&i.path, i.mtime))
                .collect();
            prog.phase = "content".into();
            prog.total = todo.len() as u64;
            prog.done = 0;
            self.emit_progress(Some(prog.clone()));
            self.emit_status();
            let t1 = Instant::now();
            let mut last_commit = Instant::now();
            let mut since_commit = 0usize;
            let mut last_emit = Instant::now();
            let (mut ok, mut empty) = (0u64, 0u64);
            for chunk in todo.chunks(32) {
                self.wait_if_paused();
                if self.cancel.load(Ordering::Relaxed) {
                    self.log(&format!("cancelled during content stage: {root}"));
                    break;
                }
                let texts: Vec<(&Item, Option<String>)> = self.pool.install(|| chunk.par_iter().map(|it| (*it, extract::extract(Path::new(&it.path)))).collect());
                for (it, text) in texts {
                    match text {
                        Some(t) => {
                            if let Err(e) = content.upsert(&it.path, it.name(), &t, it.mtime) {
                                self.log(&format!("index write failed: {}: {e}", it.path));
                            }
                            ok += 1;
                        }
                        None => {
                            self.log(&format!("skipped (no text, damaged or timed out): {}", it.path));
                            content.mark_empty(&it.path, it.mtime);
                            empty += 1;
                        }
                    }
                    since_commit += 1;
                    prog.done += 1;
                    prog.current = it.path.clone();
                }
                if since_commit >= COMMIT_EVERY_DOCS || last_commit.elapsed() >= COMMIT_EVERY {
                    let _ = content.commit();
                    since_commit = 0;
                    last_commit = Instant::now();
                }
                if last_emit.elapsed() >= Duration::from_millis(250) {
                    prog.rate = prog.done as f64 / t1.elapsed().as_secs_f64().max(0.001);
                    prog.paused = self.paused.load(Ordering::Relaxed);
                    self.emit_progress(Some(prog.clone()));
                    last_emit = Instant::now();
                }
            }
            if let Err(e) = content.commit() {
                self.log(&format!("commit failed: {e}"));
            }
            self.log(&format!("content: {root}: {ok} indexed, {empty} without text, {} files checked in {:.1}s", prog.done, t1.elapsed().as_secs_f64()));
        }
    }

    /// Record a completed root (a folder inside a root does not count).
    fn finish(&self, root: &str) {
        if !self.cancel.load(Ordering::Relaxed) {
            let mut s = self.settings.lock();
            if s.roots.iter().any(|r| r == root) {
                s.last_indexed.insert(root.to_string(), chrono::Utc::now().timestamp_millis());
                drop(s);
                self.save_settings();
            }
        }
        self.emit_progress(None);
        self.emit_status();
        self.after_text_change();
        if self.settings.lock().ocr {
            self.ocr_scan();
        }
    }

    /// Text stage only, from the names already in the index (no disk walk).
    fn resume_content(&self, root: &str) {
        let items = self.names.read().items_under(root);
        self.log(&format!("start-up: resuming text indexing of {root} from {} stored names", items.len()));
        let rules = Rules::from(&self.settings.lock());
        let prog = Progress { root: root.into(), phase: "content".into(), ..Default::default() };
        self.content_stage(root, &items, &rules, prog);
        self.finish(root);
    }

    /// Stage 1 walk. Top-level folders are walked in parallel.
    fn walk(&self, root: &str, rules: &Rules, prog: &Progress) -> Vec<Item> {
        let count = AtomicU64::new(0);
        let last_emit = Mutex::new(Instant::now());
        let tick = |path: &Path| {
            let n = count.fetch_add(1, Ordering::Relaxed) + 1;
            if n.is_multiple_of(1024)
                && let Some(mut t) = last_emit.try_lock()
                && t.elapsed() >= Duration::from_millis(250)
            {
                *t = Instant::now();
                let mut p = prog.clone();
                p.done = n;
                p.current = path.to_string_lossy().into_owned();
                self.emit_progress(Some(p));
            }
        };
        let item_of =
            |path: &Path, md: &std::fs::Metadata| Item::new(path.to_string_lossy().into_owned(), md.is_dir(), if md.is_dir() { 0 } else { md.len() }, fsops::mtime_ms(md));
        let mut top_dirs = Vec::new();
        let mut out = Vec::new();
        match std::fs::read_dir(root) {
            Ok(rd) => {
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().into_owned();
                    let Ok(md) = e.metadata() else { continue };
                    if md.is_symlink() {
                        continue;
                    }
                    let path = e.path();
                    if rules.skip(&name, md.is_dir(), Some(&md)) || self.is_excluded_dir(&path, md.is_dir(), rules) {
                        if md.is_dir() {
                            self.log(&format!("excluded, not entered: {}", path.display()));
                        }
                        continue;
                    }
                    tick(&path);
                    out.push(item_of(&path, &md));
                    if md.is_dir() {
                        top_dirs.push(path);
                    }
                }
            }
            Err(e) => self.log(&format!("cannot read {root}: {e}")),
        }
        let pruned: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let nested: Vec<Vec<Item>> = self.pool.install(|| {
            top_dirs
                .par_iter()
                .map(|dir| {
                    let mut v = Vec::new();
                    let it = walkdir::WalkDir::new(dir).min_depth(1).follow_links(false).into_iter().filter_entry(|e| {
                        if self.cancel.load(Ordering::Relaxed) {
                            return false;
                        }
                        let name = e.file_name().to_string_lossy();
                        let is_dir = e.file_type().is_dir();
                        let md = e.metadata().ok();
                        let skip = rules.skip(&name, is_dir, md.as_ref()) || self.is_excluded_dir(e.path(), is_dir, rules);
                        if skip && is_dir {
                            pruned.lock().push(e.path().to_string_lossy().into_owned());
                        }
                        !skip
                    });
                    for e in it.flatten() {
                        if e.path_is_symlink() {
                            continue;
                        }
                        if let Ok(md) = e.metadata() {
                            tick(e.path());
                            v.push(item_of(e.path(), &md));
                        }
                    }
                    v
                })
                .collect()
        });
        let pruned = pruned.into_inner();
        for p in pruned.iter().take(2000) {
            self.log(&format!("excluded, not entered: {p}"));
        }
        if pruned.len() > 2000 {
            self.log(&format!("... and {} more excluded folders", pruned.len() - 2000));
        }
        for mut v in nested {
            out.append(&mut v);
        }
        out
    }

    /// Folders that mark themselves as caches (CACHEDIR.TAG, e.g. Rust `target`)
    /// and P6's own data folder are not indexed.
    fn is_excluded_dir(&self, path: &Path, is_dir: bool, rules: &Rules) -> bool {
        is_dir && (path.join("CACHEDIR.TAG").is_file() || names::key(&path.to_string_lossy()) == rules.data_dir)
    }

    // ── Live changes ────────────────────────────────────────────────────────

    fn apply_changes(&self, paths: HashSet<PathBuf>) {
        let rules = Rules::from(&self.settings.lock());
        let mut touched = 0usize;
        let mut gone: Vec<String> = vec![];
        let mut changed: Vec<Item> = vec![];
        for p in paths {
            let ps = p.to_string_lossy().into_owned();
            let Some(root) = self.root_of(&ps) else { continue };
            // Skip anything inside an excluded or hidden folder.
            let rel = Path::new(&ps).strip_prefix(&root).map(Path::to_path_buf).unwrap_or_default();
            let comps: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
            if comps.iter().take(comps.len().saturating_sub(1)).any(|c| rules.skip(c, true, None)) {
                continue;
            }
            match std::fs::symlink_metadata(&p) {
                Ok(md) if !md.is_symlink() => {
                    let name = comps.last().cloned().unwrap_or_default();
                    if rules.skip(&name, md.is_dir(), Some(&md)) {
                        continue;
                    }
                    let known = self.names.read().get(&ps).is_some();
                    let item = Item::new(ps.clone(), md.is_dir(), if md.is_dir() { 0 } else { md.len() }, fsops::mtime_ms(&md));
                    self.names.write().upsert(item.clone());
                    touched += 1;
                    if md.is_dir() {
                        if !known {
                            // New or renamed-in folder: index what's inside.
                            let prog = Progress { root: root.clone(), phase: "names".into(), ..Default::default() };
                            let inner = self.walk(&ps, &rules, &prog);
                            touched += inner.len();
                            let files: Vec<Item> = inner.iter().filter(|i| !i.is_dir).cloned().collect();
                            for it in inner {
                                self.names.write().upsert(it);
                            }
                            for it in files {
                                self.index_content(&it, &rules);
                            }
                            self.emit_progress(None);
                        }
                    } else {
                        self.index_content(&item, &rules);
                        changed.push(item);
                    }
                }
                _ => {
                    // Gone (deleted or renamed away).
                    self.names.write().remove_tree(&ps);
                    gone.push(ps.clone());
                    if let Some(c) = &self.content {
                        c.remove_tree(&ps);
                    }
                    touched += 1;
                }
            }
        }
        if touched > 0 {
            self.names_dirty.store(true, Ordering::Relaxed);
            if let Some(c) = &self.content {
                let _ = c.commit();
            }
            self.emit_status();
        }
        if !gone.is_empty() && !self.tags.is_empty() {
            self.heal_tags(Some(&gone));
        }
        if touched > 0 {
            self.after_text_change();
            if self.settings.lock().ocr {
                self.ocr_queue(changed);
            }
        }
    }

    fn index_content(&self, it: &Item, rules: &Rules) {
        let Some(content) = &self.content else { return };
        let name = it.name();
        let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
        if !extract::supported(&ext) || rules.sensitive(name) || it.size > extract::MAX_FILE_BYTES {
            return;
        }
        if content.is_current(&it.path, it.mtime) {
            return;
        }
        match extract::extract(Path::new(&it.path)) {
            Some(t) => {
                let _ = content.upsert(&it.path, name, &t, it.mtime);
            }
            None => {
                self.log(&format!("skipped (no text, damaged or timed out): {}", it.path));
                content.mark_empty(&it.path, it.mtime);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globbing() {
        assert!(glob("*.tmp", "a.TMP"));
        assert!(glob("id_rsa*", "id_rsa.pub"));
        assert!(glob("*secret*", "my-secrets.txt"));
        assert!(glob("?.txt", "a.txt"));
        assert!(!glob("?.txt", "ab.txt"));
        assert!(glob("build", "Build"));
        assert!(!glob("build", "builder"));
        assert!(glob("*", ""));
    }

    #[test]
    fn sensitive_files() {
        assert!(is_sensitive(".env", &[]));
        assert!(is_sensitive(".env.local", &[]));
        assert!(is_sensitive("server.PEM", &[]));
        assert!(is_sensitive("id_rsa", &[]));
        assert!(is_sensitive("Bank Passwords.xlsx", &[]));
        assert!(is_sensitive("api_token.txt", &[]));
        assert!(!is_sensitive("GST Certificate.pdf", &[]));
        assert!(is_sensitive("salary.xlsx", &["salary*".into()]));
    }

    #[test]
    fn rules_skip_builtin_and_user_patterns() {
        let r = Rules { exclude: vec!["*.tmp".into(), "old".into()], sensitive: vec![], include_hidden: false, data_dir: String::new() };
        assert!(r.skip("node_modules", true, None));
        assert!(r.skip(".git", true, None));
        assert!(!r.skip("node_modules", false, None), "only folders are builtin-excluded");
        assert!(r.skip("x.tmp", false, None));
        assert!(r.skip("Old", true, None));
        assert!(r.skip(".hidden", false, None));
        assert!(!r.skip("Docs", true, None));
        let r2 = Rules { include_hidden: true, ..r };
        assert!(!r2.skip(".hidden", false, None));
    }
}
