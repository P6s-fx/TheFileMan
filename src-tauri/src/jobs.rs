//! Long-running background jobs (extract, compress, copy/move) with progress,
//! pause and cancel.
//! Events: `job-progress` {id, done, total, current} and `job-done` {id, ok, message, output, data}.

use parking_lot::Mutex;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use tauri::{AppHandle, Emitter};

/// A job's (cancel, paused) flags.
type Flags = (Arc<AtomicBool>, Arc<AtomicBool>);

#[derive(Default)]
pub struct Jobs {
    next: AtomicU32,
    /// Per job: (cancel, paused).
    cancels: Mutex<HashMap<u32, Flags>>,
}

/// What a job's work function gets.
pub struct Ctl<'a> {
    pub cancel: &'a AtomicBool,
    pub paused: &'a AtomicBool,
    pub progress: &'a (dyn Fn(u64, u64, &str) + Sync),
}

#[derive(Serialize, Clone)]
struct Progress<'a> {
    id: u32,
    done: u64,
    total: u64,
    current: &'a str,
}

#[derive(Serialize, Clone)]
pub struct Done {
    pub id: u32,
    pub ok: bool,
    pub cancelled: bool,
    pub message: String,
    /// Path to show afterwards (extracted folder, created zip).
    pub output: Option<String>,
    /// Extra result for the UI (e.g. what a copy created, to select it).
    pub data: Option<serde_json::Value>,
}

pub type JobResult = Result<(String, Option<String>), String>;
pub type JobResultData = Result<(String, Option<String>, Option<serde_json::Value>), String>;

impl Jobs {
    /// Start `work` on a blocking thread. It receives the cancel flag and a
    /// progress callback, and returns (message, output path).
    pub fn spawn<F>(self: &Arc<Self>, app: AppHandle, work: F) -> u32
    where
        F: FnOnce(&AtomicBool, &(dyn Fn(u64, u64, &str) + Sync)) -> JobResult + Send + 'static,
    {
        self.spawn_ctl(app, move |c| work(c.cancel, c.progress).map(|(m, o)| (m, o, None)))
    }

    /// Like `spawn`, with pause and a data result.
    pub fn spawn_ctl<F>(self: &Arc<Self>, app: AppHandle, work: F) -> u32
    where
        F: FnOnce(&Ctl) -> JobResultData + Send + 'static,
    {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let cancel = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        self.cancels.lock().insert(id, (cancel.clone(), paused.clone()));
        let me = Arc::clone(self);
        tauri::async_runtime::spawn_blocking(move || {
            let app2 = app.clone();
            let progress = move |done: u64, total: u64, current: &str| {
                let _ = app2.emit("job-progress", Progress { id, done, total, current });
            };
            let ctl = Ctl { cancel: &cancel, paused: &paused, progress: &progress };
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&ctl))).unwrap_or_else(|_| Err("Unexpected error (the file may be damaged).".into()));
            me.cancels.lock().remove(&id);
            let done = match res {
                Ok((message, output, data)) => Done { id, ok: true, cancelled: false, message, output, data },
                Err(e) => Done { id, ok: false, cancelled: e == "Cancelled", message: e, output: None, data: None },
            };
            let _ = app.emit("job-done", done);
        });
        id
    }

    pub fn pause(&self, id: u32, on: bool) {
        if let Some((_, p)) = self.cancels.lock().get(&id) {
            p.store(on, Ordering::Relaxed);
        }
    }

    pub fn cancel(&self, id: u32) {
        if let Some((c, _)) = self.cancels.lock().get(&id) {
            c.store(true, Ordering::Relaxed);
        }
    }

    pub fn cancel_all(&self) {
        for (c, _) in self.cancels.lock().values() {
            c.store(true, Ordering::Relaxed);
        }
    }
}
