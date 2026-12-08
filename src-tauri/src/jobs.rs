//! Long-running background jobs (extract, compress) with progress and cancel.
//! Events: `job-progress` {id, done, total, current} and `job-done` {id, ok, message, output}.

use parking_lot::Mutex;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use tauri::{AppHandle, Emitter};

#[derive(Default)]
pub struct Jobs {
    next: AtomicU32,
    cancels: Mutex<HashMap<u32, Arc<AtomicBool>>>,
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
}

pub type JobResult = Result<(String, Option<String>), String>;

impl Jobs {
    /// Start `work` on a blocking thread. It receives the cancel flag and a
    /// progress callback, and returns (message, output path).
    pub fn spawn<F>(self: &Arc<Self>, app: AppHandle, work: F) -> u32
    where
        F: FnOnce(&AtomicBool, &(dyn Fn(u64, u64, &str) + Sync)) -> JobResult + Send + 'static,
    {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancels.lock().insert(id, cancel.clone());
        let me = Arc::clone(self);
        tauri::async_runtime::spawn_blocking(move || {
            let app2 = app.clone();
            let progress = move |done: u64, total: u64, current: &str| {
                let _ = app2.emit("job-progress", Progress { id, done, total, current });
            };
            let res =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&cancel, &progress))).unwrap_or_else(|_| Err("Unexpected error (the file may be damaged).".into()));
            me.cancels.lock().remove(&id);
            let done = match res {
                Ok((message, output)) => Done { id, ok: true, cancelled: false, message, output },
                Err(e) => Done { id, ok: false, cancelled: e == "Cancelled", message: e, output: None },
            };
            let _ = app.emit("job-done", done);
        });
        id
    }

    pub fn cancel(&self, id: u32) {
        if let Some(c) = self.cancels.lock().get(&id) {
            c.store(true, Ordering::Relaxed);
        }
    }

    pub fn cancel_all(&self) {
        for c in self.cancels.lock().values() {
            c.store(true, Ordering::Relaxed);
        }
    }
}
