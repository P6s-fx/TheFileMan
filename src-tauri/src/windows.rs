//! Several P6 windows (docs/02-FEATURES.md B8): new windows, tabs dragged
//! between windows, and tabs torn out into a new window.
//!
//! The WebView never names a window or an executable: it asks to open a folder
//! in a new window, or reports where on screen a dragged tab was dropped, and
//! Rust decides which window (if any) is under that point.

use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, WebviewUrl, WebviewWindowBuilder};

#[derive(Default)]
pub struct Windows {
    next: AtomicU32,
    /// Folder each new window starts with, taken once by that window.
    pending: Mutex<HashMap<String, String>>,
    /// Label of the window the user used last (gets folders from a second launch).
    last: Mutex<String>,
}

fn checked_dir(path: &str) -> Result<String, String> {
    let p = Path::new(path);
    if !p.is_absolute() || !p.is_dir() {
        return Err("That folder no longer exists.".into());
    }
    Ok(path.to_string())
}

impl Windows {
    /// Open a window showing `dir`; `at` is a physical screen position for its top-left corner.
    pub fn open(&self, app: &AppHandle, dir: &str, at: Option<(i32, i32)>) -> Result<String, String> {
        let dir = checked_dir(dir)?;
        let label = format!("w-{}", self.next.fetch_add(1, Ordering::Relaxed) + 1);
        self.pending.lock().insert(label.clone(), dir);
        let built = WebviewWindowBuilder::new(app, &label, WebviewUrl::App("index.html".into()))
            .title("P6 File Manager")
            .inner_size(1100.0, 720.0)
            .min_inner_size(760.0, 480.0)
            .decorations(false)
            .shadow(true)
            .visible(false)
            .build();
        let w = match built {
            Ok(w) => w,
            Err(e) => {
                self.pending.lock().remove(&label);
                return Err(e.to_string());
            }
        };
        match at {
            Some((x, y)) => {
                let _ = w.set_position(PhysicalPosition::new(x, y));
            }
            None => {
                let _ = w.center();
            }
        }
        let _ = w.show();
        let _ = w.set_focus();
        Ok(label)
    }

    /// The folder a freshly opened window should show (once).
    pub fn take_start(&self, label: &str) -> Option<String> {
        self.pending.lock().remove(label)
    }

    pub fn focused(&self, label: &str) {
        *self.last.lock() = label.to_string();
    }

    pub fn last(&self) -> String {
        self.last.lock().clone()
    }

    /// A tab from window `from` showing `dir` was dropped at physical screen point (x, y).
    /// Returns "moved" (another window took it), "new" (a new window was made),
    /// or "none" (dropped back on its own window: nothing to do).
    pub fn drop_tab(&self, app: &AppHandle, from: &str, dir: &str, x: i32, y: i32, last_tab: bool) -> Result<&'static str, String> {
        let dir = checked_dir(dir)?;
        let inside = |w: &tauri::WebviewWindow| -> bool {
            let (Ok(p), Ok(s)) = (w.outer_position(), w.outer_size()) else { return false };
            if w.is_minimized().unwrap_or(false) || !w.is_visible().unwrap_or(false) {
                return false;
            }
            x >= p.x && y >= p.y && x < p.x + s.width as i32 && y < p.y + s.height as i32
        };
        let windows = app.webview_windows();
        if windows.get(from).is_some_and(inside) {
            return Ok("none");
        }
        if let Some((label, w)) = windows.iter().find(|(l, w)| l.as_str() != from && inside(w)) {
            app.emit_to(label.as_str(), "tab-receive", &dir).map_err(|e| e.to_string())?;
            let _ = w.set_focus();
            return Ok("moved");
        }
        if last_tab {
            return Ok("none"); // tearing out the only tab would just move the window
        }
        // Centre the title bar under the pointer.
        self.open(app, &dir, Some((x - 200, y - 16)))?;
        Ok("new")
    }
}

/// Where a second launch's folder goes: the last-used window, else any.
pub fn target_window(app: &AppHandle) -> Option<tauri::WebviewWindow> {
    let last = app.state::<Windows>().last();
    app.get_webview_window(&last).or_else(|| app.webview_windows().into_values().next())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_folder_is_validated_and_taken_once() {
        assert!(checked_dir("relative").is_err());
        assert!(checked_dir("Z:\\definitely\\not\\here\\p6").is_err());
        let w = Windows::default();
        w.pending.lock().insert("w-1".into(), "C:\\".into());
        assert_eq!(w.take_start("w-1").as_deref(), Some("C:\\"));
        assert_eq!(w.take_start("w-1"), None);
    }
}
