//! P6 File Manager core. See docs/03-ARCHITECTURE.md.
//! Commands here are a thin, validating layer over the modules; the UI is treated
//! as untrusted input (docs/05-SECURITY.md S2.4).

mod ai;
mod archive;
mod clip;
mod content;
mod dragout;
mod editors;
mod extract;
mod fsops;
mod hash;
mod indexer;
mod jobs;
mod lockers;
mod mcp;
mod meta;
mod names;
mod netprobe;
mod nlq;
mod ocr;
mod organise;
mod pty;
mod query;
mod semantic;
mod tags;
mod thumbs;
mod undo;
mod updates;
mod usn;
mod viewer;
mod watch;
mod windows;
mod xfer;

use std::path::Path;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

type Res<T> = Result<T, String>;

/// Paths from the UI must be absolute; reject anything else early.
fn abs(path: &str) -> Res<&str> {
    let p = Path::new(path);
    if path.is_empty() || !p.is_absolute() || path.contains('\0') {
        return Err(format!("Invalid path: {}", path));
    }
    Ok(path)
}

fn abs_all(paths: &[String]) -> Res<()> {
    if paths.is_empty() {
        return Err("Nothing selected".into());
    }
    if paths.len() > 100_000 {
        return Err("Too many items".into());
    }
    paths.iter().try_for_each(|p| abs(p).map(|_| ()))
}

/// Run blocking file-system work off the async runtime.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Res<T> + Send + 'static) -> Res<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

// ── Files ───────────────────────────────────────────────────────────────────

#[tauri::command]
fn places() -> Vec<fsops::Place> {
    fsops::places()
}

#[tauri::command]
async fn list_dir(path: String, show_hidden: bool) -> Res<Vec<fsops::Entry>> {
    abs(&path)?;
    blocking(move || {
        netprobe::check(&path)?;
        fsops::list_dir(&path, show_hidden)
    })
    .await
}

#[tauri::command]
async fn list_subdirs(path: String, show_hidden: bool) -> Res<Vec<fsops::Entry>> {
    abs(&path)?;
    blocking(move || {
        netprobe::check(&path)?;
        fsops::list_subdirs(&path, show_hidden)
    })
    .await
}

#[tauri::command]
fn stat(path: String) -> Res<fsops::Entry> {
    abs(&path)?;
    fsops::entry_for(Path::new(&path)).ok_or_else(|| format!("Not found: {}", path))
}

#[tauri::command]
fn is_protected(path: String) -> bool {
    fsops::is_protected(Path::new(&path))
}

#[tauri::command]
async fn create_folder(parent: String, name: String) -> Res<fsops::Entry> {
    abs(&parent)?;
    blocking(move || {
        let e = fsops::create_folder(&parent, &name)?;
        undo::record(undo::Kind::Create, format!("New folder \"{}\"", e.name), vec![("dir".into(), e.path.clone())], vec![]);
        Ok(e)
    })
    .await
}

#[tauri::command]
async fn create_file(parent: String, name: String) -> Res<fsops::Entry> {
    abs(&parent)?;
    blocking(move || {
        let e = fsops::create_file(&parent, &name)?;
        undo::record(undo::Kind::Create, format!("New file \"{}\"", e.name), vec![("file".into(), e.path.clone())], vec![]);
        Ok(e)
    })
    .await
}

#[tauri::command]
async fn rename(path: String, new_name: String) -> Res<fsops::Entry> {
    abs(&path)?;
    blocking(move || {
        let e = fsops::rename(&path, &new_name)?;
        if e.path != path {
            undo::record(undo::Kind::Rename, format!("Renamed to \"{}\"", e.name), vec![(path, e.path.clone())], vec![]);
        }
        Ok(e)
    })
    .await
}

#[tauri::command]
async fn rename_batch(items: Vec<(String, String)>, force: bool) -> Res<Vec<fsops::Transfer>> {
    for (p, _) in &items {
        abs(p)?;
    }
    blocking(move || {
        let done = fsops::rename_batch(&items, force)?;
        let pairs: Vec<(String, String)> = done.iter().map(|t| (t.from.clone(), t.to.clone())).collect();
        undo::record(undo::Kind::Rename, format!("Renamed {}", undo::count(pairs.len(), "item")), pairs, vec![]);
        Ok(done)
    })
    .await
}

/// Running folder-size counts, by an id the UI picks, so closing Properties can stop one.
#[derive(Default)]
struct SizeJobs(parking_lot::Mutex<std::collections::HashMap<u32, Arc<std::sync::atomic::AtomicBool>>>);

/// Folder size on demand: counts in parallel, sends a running total about 8 times a second.
#[tauri::command]
async fn dir_size(jobs: State<'_, SizeJobs>, id: u32, path: String, on_progress: tauri::ipc::Channel<fsops::DirSize>) -> Res<fsops::DirSize> {
    abs(&path)?;
    if !Path::new(&path).is_dir() {
        return Err(format!("Not a folder: {}", path));
    }
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    jobs.0.lock().insert(id, cancel.clone());
    let c2 = cancel.clone();
    let res = blocking(move || {
        let acc = fsops::SizeCounter::default();
        let done = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(|| {
                fsops::dir_size(Path::new(&path), &acc, &c2);
                done.store(true, std::sync::atomic::Ordering::Release);
            });
            while !done.load(std::sync::atomic::Ordering::Acquire) {
                std::thread::sleep(std::time::Duration::from_millis(125));
                let _ = on_progress.send(acc.get());
            }
        });
        Ok(acc.get())
    })
    .await;
    jobs.0.lock().remove(&id);
    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    res
}

/// Folder sizes in the list (A11.5): every folder in `paths` counted (several at
/// once), each sent on `on_each` when done. Cancel with `dir_size_cancel(id)`.
#[tauri::command]
async fn dir_sizes(jobs: State<'_, SizeJobs>, id: u32, paths: Vec<String>, on_each: tauri::ipc::Channel<(String, fsops::DirSize)>) -> Res<()> {
    if paths.len() > 20_000 {
        return Err("Too many folders".into());
    }
    abs_all(&paths)?;
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    jobs.0.lock().insert(id, cancel.clone());
    let c2 = cancel.clone();
    let res = blocking(move || {
        use rayon::prelude::*;
        paths.par_iter().for_each(|p| {
            if c2.load(std::sync::atomic::Ordering::Relaxed) || !Path::new(p).is_dir() {
                return;
            }
            let acc = fsops::SizeCounter::default();
            fsops::dir_size(Path::new(p), &acc, &c2);
            if !c2.load(std::sync::atomic::Ordering::Relaxed) {
                let _ = on_each.send((p.clone(), acc.get()));
            }
        });
        Ok(())
    })
    .await;
    jobs.0.lock().remove(&id);
    res
}

/// Is this folder on another computer? (Automatic folder sizes skip those.)
#[tauri::command]
fn is_remote(path: String) -> Res<bool> {
    abs(&path)?;
    Ok(netprobe::is_remote(&path))
}

/// Metadata for the extra Details columns (A11.4), for up to 500 files at a time.
#[tauri::command]
async fn meta_read(paths: Vec<String>) -> Res<Vec<meta::Meta>> {
    if paths.len() > 500 {
        return Err("Too many files".into());
    }
    abs_all(&paths)?;
    blocking(move || Ok(meta::read_many(&paths))).await
}

/// A file checksum for Properties. Cancel with `dir_size_cancel(id)`.
#[tauri::command]
async fn file_hash(jobs: State<'_, SizeJobs>, id: u32, path: String, algo: String, on_progress: tauri::ipc::Channel<(u64, u64)>) -> Res<String> {
    abs(&path)?;
    if !hash::ALGOS.contains(&algo.as_str()) {
        return Err(format!("Unknown checksum: {algo}"));
    }
    if !Path::new(&path).is_file() {
        return Err(format!("Not a file: {}", path));
    }
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    jobs.0.lock().insert(id, cancel.clone());
    let c2 = cancel.clone();
    let res = blocking(move || hash::file(Path::new(&path), &algo, &c2, &|d, t| drop(on_progress.send((d, t))))).await;
    jobs.0.lock().remove(&id);
    res
}

#[tauri::command]
fn dir_size_cancel(jobs: State<'_, SizeJobs>, id: u32) {
    if let Some(c) = jobs.0.lock().get(&id) {
        c.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

#[tauri::command]
async fn delete(paths: Vec<String>, permanent: bool, force: bool) -> Res<()> {
    abs_all(&paths)?;
    blocking(move || {
        fsops::delete(&paths, permanent, force)?;
        if !permanent {
            let label = if paths.len() == 1 { format!("Deleted \"{}\"", undo::folder_label(&paths[0])) } else { format!("Deleted {}", undo::count(paths.len(), "item")) };
            undo::record(undo::Kind::Recycle, label, paths.iter().map(|p| (p.clone(), String::new())).collect(), vec![]);
        }
        Ok(())
    })
    .await
}

#[tauri::command]
async fn transfer(paths: Vec<String>, dest: String, is_move: bool, force: bool) -> Res<Vec<fsops::Transfer>> {
    abs_all(&paths)?;
    abs(&dest)?;
    blocking(move || fsops::transfer(&paths, &dest, is_move, force)).await
}

// ── Transfers and undo ──────────────────────────────────────────────────────

/// Names that already exist at the destination, for the conflict dialog.
#[tauri::command]
async fn xfer_clashes(paths: Vec<String>, dest: String, is_move: bool) -> Res<Vec<xfer::Clash>> {
    abs_all(&paths)?;
    abs(&dest)?;
    blocking(move || Ok(xfer::clashes(&paths, &dest, is_move))).await
}

fn xfer_guard(plan: &xfer::Plan, force: bool) -> Res<()> {
    fsops::guard_writable(Path::new(&plan.dest), force)?;
    if plan.is_move {
        for s in plan.sources() {
            fsops::guard_writable(Path::new(&s), force)?;
        }
    }
    Ok(())
}

/// Run a transfer plan as a status-bar job and record it for undo.
fn xfer_spawn(app: AppHandle, jobs: &Arc<jobs::Jobs>, plan: xfer::Plan, resume: bool, queued: bool) -> u32 {
    jobs.spawn_ctl(app, move |c| {
        let is_move = plan.is_move;
        let dest = plan.dest.clone();
        let skipped_before = plan.skipped.clone();
        let ctl = xfer::Ctl { cancel: c.cancel, paused: c.paused, progress: c.progress };
        let out = xfer::run(plan, &ctl, resume, queued)?;
        let n = out.targets.len();
        let verb = if is_move { "Moved" } else { "Copied" };
        let label = format!("{verb} {} to \"{}\"", undo::count(n.max(1), "item"), undo::folder_label(&dest));
        if !out.pairs.is_empty() {
            undo::record(if is_move { undo::Kind::Move } else { undo::Kind::Copy }, label.clone(), out.pairs.clone(), out.replaced.clone());
        }
        let mut skipped = skipped_before;
        skipped.extend(out.skipped.iter().cloned());
        if out.cancelled {
            return Err("Cancelled".into());
        }
        let mut msg = if n == 0 && out.failed.is_empty() { "Nothing to do: everything was skipped".to_string() } else { label };
        if !skipped.is_empty() {
            msg.push_str(&format!(" ({} skipped)", skipped.len()));
        }
        if !out.failed.is_empty() {
            msg.push_str(&format!(" ({} failed)", out.failed.len()));
        }
        let data = serde_json::json!({
            "select": out.targets,
            "dest": dest,
            "skipped": skipped,
            "failed": out.failed,
            "lostOld": out.lost_old,
        });
        Ok((msg, None, Some(data)))
    })
}

/// Copy or move with per-name choices. Returns a job id.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn xfer_start(
    app: AppHandle,
    jobs: State<'_, Arc<jobs::Jobs>>,
    paths: Vec<String>,
    dest: String,
    is_move: bool,
    choices: std::collections::HashMap<String, xfer::Choice>,
    verify: xfer::Verify,
    queue: bool,
    force: bool,
) -> Res<u32> {
    abs_all(&paths)?;
    abs(&dest)?;
    for k in choices.keys() {
        abs(k)?;
    }
    let plan = xfer::plan(&paths, &dest, is_move, &choices, verify)?;
    xfer_guard(&plan, force)?;
    Ok(xfer_spawn(app, jobs.inner(), plan, false, queue))
}

#[tauri::command]
fn xfer_interrupted() -> Vec<xfer::Pending> {
    xfer::interrupted()
}

#[tauri::command]
fn xfer_resume(app: AppHandle, jobs: State<'_, Arc<jobs::Jobs>>, id: String, force: bool) -> Res<u32> {
    let plan = xfer::load(&id)?;
    xfer_guard(&plan, force)?;
    Ok(xfer_spawn(app, jobs.inner(), plan, true, false))
}

#[tauri::command]
async fn xfer_discard(id: String) -> Res<()> {
    blocking(move || xfer::discard(&id)).await
}

#[tauri::command]
fn job_pause(jobs: State<'_, Arc<jobs::Jobs>>, id: u32, paused: bool) {
    jobs.pause(id, paused)
}

#[tauri::command]
async fn undo_last(id: Option<String>) -> Res<undo::Report> {
    blocking(move || undo::undo(id.as_deref())).await
}

#[tauri::command]
async fn redo_last(id: Option<String>) -> Res<undo::Report> {
    blocking(move || undo::redo(id.as_deref())).await
}

#[tauri::command]
async fn history(limit: Option<usize>) -> Res<Vec<undo::Row>> {
    blocking(move || Ok(undo::history(limit.unwrap_or(200).min(200)))).await
}

#[tauri::command]
fn open_path(path: String) -> Res<()> {
    abs(&path)?;
    tauri_plugin_opener::open_path(&path, None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command]
fn open_with(path: String) -> Res<()> {
    abs(&path)?;
    #[cfg(windows)]
    {
        std::process::Command::new("rundll32.exe").arg("shell32.dll,OpenAs_RunDLL").arg(&path).spawn().map(|_| ()).map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        Err("\"Open with\" is not available on this system yet".into())
    }
}

#[tauri::command]
fn reveal_path(path: String) -> Res<()> {
    abs(&path)?;
    tauri_plugin_opener::reveal_item_in_dir(&path).map_err(|e| e.to_string())
}

#[tauri::command]
fn watch_dir(app: AppHandle, window: tauri::Window, w: State<'_, watch::DirWatch>, path: String, pane: Option<u8>) -> Res<()> {
    abs(&path)?;
    // Each window has up to two file lists (dual pane), each watching its own folder.
    let pane = pane.unwrap_or(0).min(1);
    w.watch(app, &format!("{}#{pane}", window.label()), &path)
}

/// Newer versions from the release service (docs/07-UPDATES.md).
#[tauri::command]
async fn updates_check(channel: String) -> Res<updates::Updates> {
    updates::check(&channel).await
}

/// Whether this build knows the release service (a build without it never asks).
#[tauri::command]
fn updates_configured() -> bool {
    updates::configured()
}

/// Open a download or release page, only if it is on the project's GitHub releases.
#[tauri::command]
fn updates_open(url: String) -> Res<()> {
    if !updates::allowed(&url) {
        return Err("Only downloads from the project's GitHub releases can be opened.".into());
    }
    tauri_plugin_opener::open_url(&url, None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command]
fn platform() -> &'static str {
    std::env::consts::OS
}

/// Drag the given files out of P6 into another app. Resolves when the user drops
/// or cancels. Moves are refused for protected locations (S3).
#[tauri::command]
async fn drag_out(window: tauri::WebviewWindow, paths: Vec<String>) -> Res<dragout::DragResult> {
    abs_all(&paths)?;
    let paths: Vec<std::path::PathBuf> = paths.into_iter().map(Into::into).collect();
    if let Some(p) = paths.iter().find(|p| !p.exists()) {
        return Err(format!("Not found: {}", p.display()));
    }
    let allow_move = !paths.iter().any(|p| fsops::is_protected(p) || p.parent().is_some_and(fsops::is_protected));
    #[cfg(windows)]
    let hwnd = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    #[cfg(not(windows))]
    let hwnd = 0isize;
    let (tx, rx) = tokio::sync::oneshot::channel();
    window
        .run_on_main_thread(move || {
            let _ = tx.send(dragout::start(hwnd, &paths, allow_move));
        })
        .map_err(|e| e.to_string())?;
    rx.await.map_err(|e| e.to_string())?
}

// ── System clipboard (A2.6) ─────────────────────────────────────────────────
// Clipboard calls run on the UI thread (GTK requires it; Win32 owns it by window).

async fn on_main<T: Send + 'static>(window: &tauri::WebviewWindow, f: impl FnOnce(isize) -> T + Send + 'static) -> Res<T> {
    #[cfg(windows)]
    let hwnd = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    #[cfg(not(windows))]
    let hwnd = 0isize;
    let (tx, rx) = tokio::sync::oneshot::channel();
    window
        .run_on_main_thread(move || {
            let _ = tx.send(f(hwnd));
        })
        .map_err(|e| e.to_string())?;
    rx.await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn clip_set(window: tauri::WebviewWindow, paths: Vec<String>, cut: bool) -> Res<()> {
    clip::check(&paths)?;
    // Like drag-out: another app may never move files out of a protected place.
    let cut = cut && !paths.iter().map(std::path::Path::new).any(|p| fsops::is_protected(p) || p.parent().is_some_and(fsops::is_protected));
    on_main(&window, move |_h| {
        #[cfg(windows)]
        return clip::win_set(_h, &paths, cut);
        #[cfg(target_os = "linux")]
        return {
            clip::gtk_set(&paths, cut);
            Ok(())
        };
        #[cfg(not(any(windows, target_os = "linux")))]
        Err::<(), String>("Not supported on this system.".into())
    })
    .await?
}

#[tauri::command]
async fn clip_has(window: tauri::WebviewWindow) -> Res<bool> {
    on_main(&window, |_h| {
        #[cfg(windows)]
        return clip::win_has(_h);
        #[cfg(target_os = "linux")]
        return clip::gtk_has();
        #[cfg(not(any(windows, target_os = "linux")))]
        false
    })
    .await
}

#[tauri::command]
async fn clip_get(window: tauri::WebviewWindow) -> Res<Option<clip::ClipFiles>> {
    on_main(&window, |_h| {
        #[cfg(windows)]
        return clip::win_get(_h);
        #[cfg(target_os = "linux")]
        return Ok(clip::gtk_get());
        #[cfg(not(any(windows, target_os = "linux")))]
        Ok(None)
    })
    .await?
}

#[tauri::command]
async fn clip_clear(window: tauri::WebviewWindow) -> Res<()> {
    on_main(&window, |_h| {
        #[cfg(windows)]
        clip::win_clear(_h);
        #[cfg(target_os = "linux")]
        clip::gtk_clear();
    })
    .await
}

// ── Index + search ──────────────────────────────────────────────────────────

type Idx<'a> = State<'a, Arc<indexer::Indexer>>;

#[tauri::command]
fn index_status(idx: Idx<'_>) -> indexer::Status {
    idx.status()
}

#[tauri::command]
fn index_add_root(idx: Idx<'_>, path: String) -> Res<()> {
    abs(&path)?;
    idx.add_root(&path)
}

#[tauri::command]
fn index_remove_root(idx: Idx<'_>, path: String) -> Res<()> {
    abs(&path)?;
    let idx = idx.inner().clone();
    // Removal touches the whole index; keep it off the IPC thread.
    std::thread::spawn(move || idx.remove_root(&path));
    Ok(())
}

#[tauri::command]
fn index_rescan(idx: Idx<'_>, path: String) -> Res<()> {
    abs(&path)?;
    idx.rescan(&path)
}

#[tauri::command]
fn index_pause(idx: Idx<'_>, paused: bool) {
    idx.set_paused(paused)
}

#[tauri::command]
fn index_cancel(idx: Idx<'_>) {
    idx.cancel()
}

#[tauri::command]
fn index_settings_set(idx: Idx<'_>, exclude: Vec<String>, sensitive: Vec<String>, include_hidden: bool) {
    idx.update_settings(exclude, sensitive, include_hidden)
}

#[tauri::command]
async fn search_names(idx: Idx<'_>, query: String, scope: Option<String>, limit: Option<usize>) -> Res<Vec<names::Hit>> {
    if query.len() > 500 {
        return Err("Query too long".into());
    }
    let idx = idx.inner().clone();
    blocking(move || {
        let mut q = names::Query::parse(&query);
        idx.tags.resolve(&mut q);
        Ok(idx.names.read().search(&q, scope.as_deref(), limit.unwrap_or(200).min(2000)))
    })
    .await
}

#[tauri::command]
async fn search_content(idx: Idx<'_>, query: String, scope: Option<String>, limit: Option<usize>) -> Res<Vec<content::ContentHit>> {
    if query.len() > 500 {
        return Err("Query too long".into());
    }
    let idx = idx.inner().clone();
    blocking(move || {
        let mut q = names::Query::parse(&query);
        idx.tags.resolve(&mut q);
        content_hits(&idx, &q, scope.as_deref(), limit.unwrap_or(50).min(500))
    })
    .await
}

/// Document hits for a parsed query: the words go to the text index, then
/// every filter is checked against the file (A12.1).
fn content_hits(idx: &indexer::Indexer, q: &query::Query, scope: Option<&str>, limit: usize) -> Res<Vec<content::ContentHit>> {
    let Some(c) = &idx.content else { return Ok(vec![]) };
    let text = q.text();
    if text.is_empty() {
        return Ok(vec![]); // only filters: that's a name search
    }
    let filtered = q.clauses.iter().any(|c| c.iter().any(|t| t.neg || !matches!(t.pred, query::Pred::Word(_))));
    let hits = c.search(&text, scope, if filtered { limit * 6 } else { limit }).map_err(|e| e.to_string())?;
    if !filtered {
        return Ok(hits);
    }
    let names = idx.names.read();
    Ok(hits.into_iter().filter(|h| names.get(&h.path).is_some_and(|it| q.matches_filters(&it.subject()))).take(limit).collect())
}

/// A smart folder's items (A12.4): name matches and document matches, as entries.
#[tauri::command]
async fn smart_list(idx: Idx<'_>, query: String, scope: Option<String>) -> Res<Vec<fsops::Entry>> {
    if query.len() > 500 {
        return Err("Query too long".into());
    }
    if let Some(s) = &scope {
        abs(s)?;
    }
    let idx = idx.inner().clone();
    blocking(move || {
        let mut q = names::Query::parse(&query);
        idx.tags.resolve(&mut q);
        let mut paths: Vec<String> = idx.names.read().search(&q, scope.as_deref(), 5000).into_iter().map(|h| h.path).collect();
        let mut seen: std::collections::HashSet<String> = paths.iter().map(|p| names::key(p)).collect();
        for h in content_hits(&idx, &q, scope.as_deref(), 500)? {
            if seen.insert(names::key(&h.path)) {
                paths.push(h.path);
            }
        }
        Ok(paths.iter().filter_map(|p| fsops::entry_for(std::path::Path::new(p))).collect())
    })
    .await
}

/// Plain-English filters (A12.2): the query in the search language, or None.
#[tauri::command]
fn search_interpret(text: String) -> Option<(String, Vec<String>)> {
    if text.len() > 500 {
        return None;
    }
    nlq::interpret(&text).map(|i| (i.query, i.filters))
}

/// OCR (A12.6) and meaning search (A12.7) on or off.
#[tauri::command]
fn index_features_set(idx: Idx<'_>, ocr: bool, semantic: bool) {
    idx.set_features(ocr, semantic)
}

/// Remove the meaning-search model and everything computed with it.
#[tauri::command]
fn semantic_remove(idx: Idx<'_>) {
    idx.remove_semantic()
}

/// Documents close in meaning to `query` (A12.7). Empty when meaning search is off.
#[tauri::command]
async fn search_semantic(idx: Idx<'_>, query: String, scope: Option<String>, limit: Option<usize>) -> Res<Vec<semantic::Hit>> {
    if query.len() > 500 {
        return Err("Query too long".into());
    }
    let idx = idx.inner().clone();
    blocking(move || {
        if !idx.semantic_on() {
            return Ok(vec![]);
        }
        let mut q = names::Query::parse(&query);
        idx.tags.resolve(&mut q);
        let text = q.text().replace(['(', ')', '"'], " ").replace(" OR ", " ");
        let limit = limit.unwrap_or(10).min(50);
        // Filters (ext:, modified:, tag: …) apply to related documents too.
        let filtered = q.clauses.iter().any(|c| c.iter().any(|t| t.neg || !matches!(t.pred, query::Pred::Word(_))));
        let hits = idx.semantic.search(&text, scope.as_deref(), if filtered { limit * 8 } else { limit });
        if !filtered {
            return Ok(hits);
        }
        let names = idx.names.read();
        Ok(hits.into_iter().filter(|h| names.get(&h.path).is_some_and(|it| q.matches_filters(&it.subject()))).take(limit).collect())
    })
    .await
}

// ── Tags (A12.3) ────────────────────────────────────────────────────────────

#[tauri::command]
fn tags_get(idx: Idx<'_>) -> tags::View {
    idx.tags.view()
}

#[tauri::command]
async fn tags_set(app: AppHandle, idx: Idx<'_>, paths: Vec<String>, add: u8, remove: u8) -> Res<()> {
    abs_all(&paths)?;
    if paths.len() > 100_000 {
        return Err("Too many items".into());
    }
    let idx = idx.inner().clone();
    blocking(move || idx.tags.set(&paths, add, remove)).await?;
    let _ = app.emit("tags-changed", ());
    Ok(())
}

#[tauri::command]
fn tags_names_set(app: AppHandle, idx: Idx<'_>, names: Vec<String>) {
    idx.tags.set_names(names);
    let _ = app.emit("tags-changed", ());
}

#[tauri::command]
fn tags_clear(app: AppHandle, idx: Idx<'_>, bit: u8) -> Res<()> {
    if bit as usize >= tags::COLORS.len() {
        return Err("Unknown tag".into());
    }
    idx.tags.clear(bit);
    let _ = app.emit("tags-changed", ());
    Ok(())
}

#[tauri::command]
async fn tags_export(idx: Idx<'_>, path: String) -> Res<()> {
    let p = std::path::PathBuf::from(abs(&path)?);
    fsops::guard_writable(&p, false)?;
    let json = idx.tags.export_json();
    blocking(move || std::fs::write(&p, json).map_err(|e| fsops::friendly(e, &p))).await
}

/// A folder changed: re-link tagged items under it that were moved away.
#[tauri::command]
fn tags_heal(idx: Idx<'_>, paths: Vec<String>) -> Res<()> {
    abs_all(&paths)?;
    idx.heal_tags_later(paths);
    Ok(())
}

#[tauri::command]
fn index_private_set(idx: Idx<'_>, folders: Vec<String>) {
    idx.set_private(folders)
}

// ── AI (docs/05-SECURITY.md S4–S6) ──────────────────────────────────────────

type AiState<'a> = State<'a, Arc<ai::Ai>>;

#[tauri::command]
fn ai_get_config(ai: AiState<'_>) -> ai::ConfigView {
    ai.config()
}

#[tauri::command]
fn ai_set_config(ai: AiState<'_>, config: ai::AiConfig) -> Res<()> {
    ai.set_config(config)
}

/// Write-only: the key goes to the OS keychain and never comes back. Saving
/// a key checks the provider's models at once and picks one (auto mode).
#[tauri::command]
async fn ai_set_key(ai: AiState<'_>, id: String, key: String) -> Res<String> {
    let clearing = key.trim().is_empty();
    let id2 = id.clone();
    blocking(move || ai::set_key(&id2, &key)).await?;
    if clearing {
        return Ok("Key removed.".into());
    }
    Ok(ai.inner().clone().key_saved(&id).await)
}

/// Re-check every provider's model list now (Settings → AI "Check models").
#[tauri::command]
async fn ai_refresh_models(ai: AiState<'_>, id: String) -> Res<Vec<String>> {
    ai.inner().clone().refresh_models(&id).await.map(|(m, _)| m)
}

#[tauri::command]
async fn ai_test(ai: AiState<'_>, id: String) -> Res<ai::TestResult> {
    Ok(ai.inner().clone().test(&id).await)
}

#[tauri::command]
async fn ai_chat(app: AppHandle, ai: AiState<'_>, idx: Idx<'_>, history: Vec<ai::Turn>, question: String, folder: Option<String>) -> Res<ai::Answer> {
    if history.len() > 500 {
        return Err("History too long".into());
    }
    let (ai, idx) = (ai.inner().clone(), idx.inner().clone());
    ai.chat(&app, idx, history, question, folder).await
}

#[tauri::command]
fn ai_stop(ai: AiState<'_>) {
    ai.stop()
}

#[tauri::command]
fn ai_history_get(ai: AiState<'_>) -> serde_json::Value {
    ai.history_get()
}

#[tauri::command]
fn ai_history_set(ai: AiState<'_>, history: serde_json::Value) -> Res<()> {
    ai.history_set(history)
}

// ── Organiser (docs/02-FEATURES.md B2) ──────────────────────────────────────

#[tauri::command]
async fn org_plan(app: AppHandle, ai: AiState<'_>, idx: Idx<'_>, inbox: String, library: String, use_ai: bool) -> Res<organise::Plan> {
    abs(&inbox)?;
    abs(&library)?;
    let (ai, idx) = (ai.inner().clone(), idx.inner().clone());
    organise::CANCEL.store(false, std::sync::atomic::Ordering::Relaxed);
    organise::plan(&ai, idx, inbox, library, use_ai, org_progress(app)).await
}

fn org_progress(app: AppHandle) -> organise::Progress {
    std::sync::Arc::new(move |done, total, what: &str| {
        let _ = app.emit("org-progress", serde_json::json!({"done": done, "total": total, "what": what}));
    })
}

/// Stops a running plan or move between files; whatever already moved stays journaled.
#[tauri::command]
fn org_cancel() {
    organise::CANCEL.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Runs only after the user clicks Move in the plan table; every row is re-validated.
#[tauri::command]
async fn org_execute(app: AppHandle, idx: Idx<'_>, inbox: String, library: String, rows: Vec<organise::ExecRow>) -> Res<organise::Batch> {
    abs(&inbox)?;
    abs(&library)?;
    let s = idx.settings();
    organise::CANCEL.store(false, std::sync::atomic::Ordering::Relaxed);
    let p = org_progress(app);
    blocking(move || organise::execute(rows, &inbox, &library, &s, p)).await
}

#[tauri::command]
fn org_journal() -> Vec<organise::Batch> {
    organise::journal(50)
}

#[tauri::command]
async fn org_undo(id: String, item: Option<usize>) -> Res<(usize, Vec<String>)> {
    blocking(move || organise::undo(&id, item)).await
}

// ── Archives ────────────────────────────────────────────────────────────────

/// Extract an archive. `dest` = None → a new folder next to it named after the
/// archive ("Extract here"). Returns a job id; progress comes as events.
#[tauri::command]
fn extract(app: AppHandle, jobs: State<'_, Arc<jobs::Jobs>>, path: String, dest: Option<String>, force: bool, password: Option<String>) -> Res<u32> {
    abs(&path)?;
    let src = std::path::PathBuf::from(&path);
    archive::kind_of(&src).ok_or("Not a supported archive")?;
    if !src.is_file() {
        return Err(format!("Not found: {}", path));
    }
    let (dest, created) = match dest {
        Some(d) => {
            abs(&d)?;
            let d = std::path::PathBuf::from(d);
            if !d.is_dir() {
                return Err(format!("Not a folder: {}", d.display()));
            }
            (d, false)
        }
        None => {
            let parent = src.parent().ok_or("No parent folder")?;
            fsops::guard_writable(parent, force)?;
            // Create the folder now, so two extractions started together never share it.
            let mut d = fsops::unique_path(parent, &archive::base_name(&src));
            while let Err(e) = std::fs::create_dir(&d) {
                if e.kind() != std::io::ErrorKind::AlreadyExists {
                    return Err(fsops::friendly(e, &d));
                }
                d = fsops::unique_path(parent, &archive::base_name(&src));
            }
            (d, true)
        }
    };
    fsops::guard_writable(&dest, force)?;
    Ok(jobs.inner().spawn(app, move |cancel, progress| {
        let ctl = archive::Ctl { cancel, progress };
        match archive::extract(&src, &dest, &ctl, password.as_deref()) {
            Ok(r) => {
                let mut msg = format!("Extracted {} items to {}", r.files, fsops::to_string(&dest));
                if !r.skipped.is_empty() {
                    msg.push_str(&format!(" ({} unsafe entries skipped)", r.skipped.len()));
                }
                Ok((msg, Some(r.dest)))
            }
            Err(e) => {
                // Our own fresh folder goes away when nothing useful was extracted.
                if created && (e == "Cancelled" || e == archive::NEED_PASSWORD || e == archive::BAD_PASSWORD) {
                    let _ = std::fs::remove_dir_all(&dest);
                }
                Err(e)
            }
        }
    }))
}

/// Compress the given items into a new ZIP next to the first one.
#[tauri::command]
fn compress(app: AppHandle, jobs: State<'_, Arc<jobs::Jobs>>, paths: Vec<String>, force: bool) -> Res<u32> {
    abs_all(&paths)?;
    let items: Vec<std::path::PathBuf> = paths.iter().map(Into::into).collect();
    let first = &items[0];
    let parent = first.parent().ok_or("No parent folder")?.to_path_buf();
    let stem = if first.is_dir() { first.file_name().map(|s| s.to_string_lossy().to_string()) } else { first.file_stem().map(|s| s.to_string_lossy().to_string()) }
        .unwrap_or_else(|| "Archive".into());
    let out = fsops::unique_path(&parent, &format!("{}.zip", stem));
    fsops::guard_writable(&out, force)?;
    Ok(jobs.inner().spawn(app, move |cancel, progress| {
        let ctl = archive::Ctl { cancel, progress };
        archive::compress_zip(&items, &out, &ctl)?;
        Ok((format!("Created {}", fsops::to_string(&out)), Some(fsops::to_string(&out))))
    }))
}

#[tauri::command]
async fn archive_list(path: String) -> Res<archive::Listing> {
    abs(&path)?;
    blocking(move || archive::list(Path::new(&path))).await
}

#[tauri::command]
fn job_cancel(jobs: State<'_, Arc<jobs::Jobs>>, id: u32) {
    jobs.cancel(id)
}

// ── Viewer ──────────────────────────────────────────────────────────────────

const VIEW_BASE: &str = if cfg!(windows) { "http://p6view.localhost/" } else { "p6view://localhost/" };

/// Issue a viewer URL for one file the user chose to preview.
#[tauri::command]
fn view_open(tokens: State<'_, Arc<viewer::Tokens>>, path: String) -> Res<String> {
    abs(&path)?;
    let p = std::path::PathBuf::from(&path);
    if !p.is_file() {
        return Err(format!("Not found: {}", path));
    }
    Ok(format!("{}{}", VIEW_BASE, tokens.issue(p)?))
}

#[tauri::command]
fn view_close(tokens: State<'_, Arc<viewer::Tokens>>) {
    tokens.revoke_all()
}

#[tauri::command]
async fn view_text(path: String) -> Res<viewer::TextView> {
    abs(&path)?;
    blocking(move || viewer::text(Path::new(&path))).await
}

#[tauri::command]
async fn view_sheets(path: String) -> Res<Vec<viewer::Sheet>> {
    abs(&path)?;
    blocking(move || viewer::sheets(Path::new(&path))).await
}

#[tauri::command]
async fn view_doc(path: String) -> Res<viewer::DocView> {
    abs(&path)?;
    blocking(move || viewer::document(Path::new(&path))).await
}

// ── Terminal ────────────────────────────────────────────────────────────────

#[tauri::command]
fn pty_open(app: AppHandle, window: tauri::Window, ptys: State<'_, Arc<pty::Ptys>>, cwd: String, cols: u16, rows: u16, shell: Option<String>) -> Res<pty::Opened> {
    abs(&cwd)?;
    let opened = ptys.inner().open(app, &cwd, cols, rows, shell.as_deref())?;
    ptys.set_owner(opened.id, window.label());
    Ok(opened)
}

#[tauri::command]
fn list_shells() -> Vec<pty::ShellInfo> {
    pty::shells()
}

#[tauri::command]
fn pty_write(ptys: State<'_, Arc<pty::Ptys>>, id: u32, data: String) -> Res<()> {
    ptys.write(id, &data)
}

#[tauri::command]
fn pty_resize(ptys: State<'_, Arc<pty::Ptys>>, id: u32, cols: u16, rows: u16) -> Res<()> {
    ptys.resize(id, cols, rows)
}

#[tauri::command]
fn pty_close(ptys: State<'_, Arc<pty::Ptys>>, id: u32) {
    ptys.close(id)
}

/// First argument that names an existing folder (`p6 D:\Work`), made absolute.
fn folder_arg(argv: &[String], cwd: Option<&str>) -> Option<String> {
    argv.iter().skip(1).filter(|a| !a.starts_with("--")).find_map(|a| {
        let p = Path::new(a);
        let p = if p.is_absolute() { p.to_path_buf() } else { Path::new(cwd?).join(p) };
        p.is_dir().then(|| p.to_string_lossy().to_string())
    })
}

/// Folder passed on the command line at startup, if any.
#[tauri::command]
fn startup_path() -> Option<String> {
    let cwd = std::env::current_dir().ok().map(|c| c.to_string_lossy().to_string());
    folder_arg(&std::env::args().collect::<Vec<_>>(), cwd.as_deref())
}

/// `p6 --mcp`: stdio MCP server for Claude Code / Claude Desktop (no window).
pub fn mcp_main() {
    mcp::serve()
}

/// The command line to register P6 as an MCP server.
/// New window showing `path`, offset from the window that asked (B8).
/// Async on purpose: building a window inside a synchronous command deadlocks on Windows.
#[tauri::command]
async fn window_new(app: AppHandle, window: tauri::Window, w: State<'_, windows::Windows>, path: String) -> Res<()> {
    abs(&path)?;
    let at = window.outer_position().ok().map(|p| (p.x + 32, p.y + 32));
    w.open(&app, &path, at).map(drop)
}

/// The folder this window was opened for, if any (asked once at start-up).
#[tauri::command]
fn window_start(window: tauri::Window, w: State<'_, windows::Windows>) -> Option<String> {
    w.take_start(window.label())
}

/// A tab was dragged out of this window and released at physical screen point (x, y).
#[tauri::command]
async fn tab_drop(app: AppHandle, window: tauri::Window, w: State<'_, windows::Windows>, path: String, x: i32, y: i32, last_tab: bool) -> Res<&'static str> {
    abs(&path)?;
    w.drop_tab(&app, window.label(), &path, x, y, last_tab)
}

#[tauri::command]
fn editors_list() -> Vec<editors::Editor> {
    editors::list()
}

#[tauri::command]
async fn editor_open(id: String, path: String) -> Res<()> {
    tauri::async_runtime::spawn_blocking(move || editors::open(&id, &path)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn mcp_command() -> Res<String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(exe.to_string_lossy().to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Must be first: a second launch hands its folder argument to the running
        // window instead of starting a second indexer on the same index files.
        .plugin(tauri_plugin_single_instance::init(|app, argv, cwd| {
            let Some(w) = windows::target_window(app) else { return };
            let _ = w.unminimize();
            let _ = w.show();
            let _ = w.set_focus();
            if let Some(dir) = folder_arg(&argv, Some(&cwd)) {
                let _ = app.emit_to(w.label(), "open-path", dir);
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .manage(Arc::new(pty::Ptys::default()))
        .manage(Arc::new(jobs::Jobs::default()))
        .manage(Arc::new(viewer::Tokens::default()))
        .manage(Arc::new(ai::Ai::new()))
        .setup(|app| {
            // AI: let it notify the UI, and keep model lists fresh (every 6 h).
            let ai = app.state::<Arc<ai::Ai>>().inner().clone();
            ai.attach(app.handle().clone());
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(10)).await;
                loop {
                    ai.refresh_stale().await;
                    tokio::time::sleep(std::time::Duration::from_secs(30 * 60)).await;
                }
            });
            let idx = indexer::Indexer::new();
            idx.start(app.handle().clone());
            app.manage(idx);
            Ok(())
        })
        .register_asynchronous_uri_scheme_protocol("p6thumb", |_ctx, req, responder| {
            thumbs::serve(&req, Box::new(move |r| responder.respond(r)));
        })
        .register_asynchronous_uri_scheme_protocol("p6view", |ctx, req, responder| {
            let tokens = ctx.app_handle().state::<Arc<viewer::Tokens>>().inner().clone();
            std::thread::spawn(move || responder.respond(viewer::serve(&tokens, &req)));
        })
        .manage(watch::DirWatch::default())
        .manage(SizeJobs::default())
        .manage(windows::Windows::default())
        .invoke_handler(tauri::generate_handler![
            places,
            list_dir,
            list_subdirs,
            stat,
            is_protected,
            create_folder,
            create_file,
            rename,
            rename_batch,
            dir_size,
            dir_size_cancel,
            dir_sizes,
            is_remote,
            meta_read,
            file_hash,
            delete,
            xfer_clashes,
            xfer_start,
            xfer_interrupted,
            xfer_resume,
            xfer_discard,
            job_pause,
            undo_last,
            redo_last,
            history,
            transfer,
            open_path,
            open_with,
            reveal_path,
            watch_dir,
            platform,
            updates_check,
            updates_configured,
            updates_open,
            drag_out,
            clip_set,
            clip_has,
            clip_get,
            clip_clear,
            extract,
            compress,
            archive_list,
            job_cancel,
            index_status,
            index_add_root,
            index_remove_root,
            index_rescan,
            index_pause,
            index_cancel,
            index_settings_set,
            index_private_set,
            ai_get_config,
            ai_set_config,
            ai_set_key,
            ai_test,
            ai_refresh_models,
            editors_list,
            window_new,
            window_start,
            tab_drop,
            editor_open,
            ai_chat,
            ai_stop,
            ai_history_get,
            ai_history_set,
            org_plan,
            org_execute,
            org_cancel,
            org_journal,
            org_undo,
            mcp_command,
            startup_path,
            search_names,
            search_content,
            search_interpret,
            search_semantic,
            index_features_set,
            semantic_remove,
            smart_list,
            tags_get,
            tags_set,
            tags_names_set,
            tags_clear,
            tags_export,
            tags_heal,
            view_open,
            view_close,
            view_text,
            view_sheets,
            view_doc,
            list_shells,
            pty_open,
            pty_write,
            pty_resize,
            pty_close,
        ])
        .on_window_event(|window, event| {
            match event {
                tauri::WindowEvent::Focused(true) => window.state::<windows::Windows>().focused(window.label()),
                tauri::WindowEvent::Destroyed => {
                    let label = window.label();
                    window.state::<Arc<pty::Ptys>>().close_owned_by(label);
                    window.state::<watch::DirWatch>().forget(label);
                    // Background work stops only with the last window.
                    let others = window.app_handle().webview_windows().keys().filter(|l| l.as_str() != label).count();
                    if others == 0 {
                        window.state::<Arc<pty::Ptys>>().close_all();
                        window.state::<Arc<jobs::Jobs>>().cancel_all();
                        window.state::<Arc<indexer::Indexer>>().shutdown();
                    }
                }
                _ => {}
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running P6");
}
