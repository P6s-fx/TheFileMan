//! Watches the folder currently shown in the file list (non-recursive) and tells
//! the UI to refresh when something changes outside P6. Events are coalesced to
//! at most one `dir-changed` per 300 ms.

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;
use tauri::{AppHandle, Emitter};

#[derive(Default)]
pub struct DirWatch {
    /// One watcher per file list (`window#pane`), each for the folder that list shows.
    current: Mutex<HashMap<String, (PathBuf, RecommendedWatcher)>>,
}

impl DirWatch {
    pub fn watch(&self, app: AppHandle, key: &str, dir: &str) -> Result<(), String> {
        let path = PathBuf::from(dir);
        let mut cur = self.current.lock();
        if cur.get(key).is_some_and(|(p, _)| p == &path) {
            return Ok(());
        }
        cur.remove(key); // drops that list's previous watcher (and its thread)

        let (tx, rx) = mpsc::channel::<()>();
        let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if res.is_ok() {
                let _ = tx.send(());
            }
        })
        .map_err(|e| e.to_string())?;
        watcher.watch(&path, RecursiveMode::NonRecursive).map_err(|e| e.to_string())?;

        let shown = dir.to_string();
        std::thread::spawn(move || {
            // Ends when the watcher (sender) is dropped.
            while rx.recv().is_ok() {
                std::thread::sleep(Duration::from_millis(300));
                while rx.try_recv().is_ok() {}
                let _ = app.emit("dir-changed", &shown); // each window checks it against its own folder
            }
        });
        cur.insert(key.to_string(), (path, watcher));
        Ok(())
    }

    /// A window closed: stop watching for all its file lists.
    pub fn forget(&self, window: &str) {
        let prefix = format!("{window}#");
        self.current.lock().retain(|k, _| !k.starts_with(&prefix));
    }
}
