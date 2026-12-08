//! Terminal sessions (ConPTY on Windows, Unix PTY on Linux).
//! Output is forwarded to the UI as base64 bytes so multi-byte characters are
//! never split. Only the user types into a session; no other code path writes here.

use base64::Engine;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::Serialize;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use tauri::{AppHandle, Emitter};

struct Session {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn Child + Send + Sync>,
}

#[derive(Default)]
pub struct Ptys {
    next: AtomicU32,
    sessions: Mutex<HashMap<u32, Session>>,
    /// Window label that opened each session; closing a window closes its terminals.
    owners: Mutex<HashMap<u32, String>>,
}

#[derive(Serialize)]
pub struct Opened {
    pub id: u32,
    pub shell: ShellInfo,
}

#[derive(Serialize, Clone)]
struct Output {
    id: u32,
    data: String,
}

/// A shell the user can pick. The UI only ever sends `id`; the program path
/// is resolved here from a fixed list, so the UI cannot launch arbitrary programs.
#[derive(Serialize, Clone)]
pub struct ShellInfo {
    pub id: &'static str,
    pub name: &'static str,
    /// Short label for the terminal tab.
    pub short: &'static str,
}

struct ShellSpec {
    info: ShellInfo,
    program: PathBuf,
    args: &'static [&'static str],
    /// Extra environment for this shell.
    env: &'static [(&'static str, &'static str)],
}

fn on_path(exe: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(exe)).find(|p| p.is_file())
}

#[cfg(windows)]
fn git_bash() -> Option<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    // git.exe lives in <root>/cmd, <root>/bin or <root>/mingw64/bin.
    if let Some(git) = on_path("git.exe") {
        roots.extend(git.ancestors().skip(2).take(2).map(Path::to_path_buf));
    }
    for var in ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"] {
        if let Some(d) = std::env::var_os(var) {
            roots.push(PathBuf::from(d).join("Git"));
        }
    }
    if let Some(d) = std::env::var_os("LOCALAPPDATA") {
        roots.push(PathBuf::from(d).join("Programs").join("Git"));
    }
    roots.into_iter().map(|r| r.join("bin").join("bash.exe")).find(|p| p.is_file())
}

#[cfg(windows)]
fn detect() -> Vec<ShellSpec> {
    let sys32 = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into())).join("System32");
    let mut out = Vec::new();
    let spec = |id, name, short, program, args, env| ShellSpec { info: ShellInfo { id, name, short }, program, args, env };
    if let Some(p) = on_path("pwsh.exe") {
        out.push(spec("pwsh", "PowerShell 7", "pwsh", p, &["-NoLogo"][..], &[][..]));
    }
    let ps = sys32.join("WindowsPowerShell").join("v1.0").join("powershell.exe");
    if ps.is_file() {
        out.push(spec("powershell", "Windows PowerShell", "powershell", ps, &["-NoLogo"], &[]));
    }
    let cmd = sys32.join("cmd.exe");
    if cmd.is_file() {
        out.push(spec("cmd", "Command Prompt", "cmd", cmd, &[], &[]));
    }
    if let Some(p) = git_bash() {
        // CHERE_INVOKING keeps the login shell in the chosen folder instead of ~.
        out.push(spec("gitbash", "Git Bash", "bash", p, &["--login", "-i"], &[("CHERE_INVOKING", "1"), ("TERM", "xterm-256color")]));
    }
    let wsl = sys32.join("wsl.exe");
    if wsl.is_file() {
        out.push(spec("wsl", "WSL (Linux)", "wsl", wsl, &[], &[]));
    }
    out
}

#[cfg(not(windows))]
fn detect() -> Vec<ShellSpec> {
    const KNOWN: [(&str, &str, &str); 4] = [("bash", "Bash", "bash"), ("zsh", "Zsh", "zsh"), ("fish", "Fish", "fish"), ("sh", "sh", "sh")];
    let login = std::env::var("SHELL").ok();
    let login_name = login.as_deref().and_then(|s| Path::new(s).file_name()).and_then(|s| s.to_str()).map(str::to_owned);
    let mut out: Vec<ShellSpec> = KNOWN
        .iter()
        .filter_map(|&(id, name, short)| on_path(id).map(|program| ShellSpec { info: ShellInfo { id, name, short }, program, args: &[], env: &[("TERM", "xterm-256color")] }))
        .collect();
    // The user's login shell goes first, so it is the default.
    if let Some(n) = login_name {
        if let Some(i) = out.iter().position(|s| s.info.id == n) {
            let s = out.remove(i);
            out.insert(0, s);
        }
    }
    out
}

static SHELLS: Lazy<Vec<ShellSpec>> = Lazy::new(detect);

/// Installed shells; the first one is the default.
pub fn shells() -> Vec<ShellInfo> {
    SHELLS.iter().map(|s| s.info.clone()).collect()
}

impl Ptys {
    pub fn open(self: &Arc<Self>, app: AppHandle, cwd: &str, cols: u16, rows: u16, shell: Option<&str>) -> Result<Opened, String> {
        let dir = Path::new(cwd);
        if !dir.is_dir() {
            return Err(format!("Not a folder: {}", cwd));
        }
        let pair = native_pty_system()
            .openpty(PtySize { rows: rows.max(2), cols: cols.max(10), pixel_width: 0, pixel_height: 0 })
            .map_err(|e| format!("Could not open terminal: {}", e))?;
        // An unknown id (e.g. a shell that was uninstalled) falls back to the default.
        let spec = shell.and_then(|id| SHELLS.iter().find(|s| s.info.id == id)).or_else(|| SHELLS.first()).ok_or("No shell found on this system")?;
        let mut cmd = CommandBuilder::new(&spec.program);
        cmd.args(spec.args);
        for (k, v) in spec.env {
            cmd.env(k, v);
        }
        cmd.cwd(dir);
        let child = pair.slave.spawn_command(cmd).map_err(|e| format!("Could not start shell: {}", e))?;
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let writer = pair.master.take_writer().map_err(|e| e.to_string())?;

        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        self.sessions.lock().insert(id, Session { master: pair.master, writer, child });

        let me = Arc::clone(self);
        std::thread::Builder::new()
            .name(format!("p6-pty-{}", id))
            .spawn(move || {
                let engine = base64::engine::general_purpose::STANDARD;
                let mut buf = [0u8; 16 * 1024];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let _ = app.emit("pty-output", Output { id, data: engine.encode(&buf[..n]) });
                        }
                    }
                }
                me.sessions.lock().remove(&id);
                let _ = app.emit("pty-exit", id);
            })
            .map_err(|e| e.to_string())?;
        Ok(Opened { id, shell: spec.info.clone() })
    }

    pub fn write(&self, id: u32, data: &str) -> Result<(), String> {
        let mut s = self.sessions.lock();
        let sess = s.get_mut(&id).ok_or("Terminal is closed")?;
        sess.writer.write_all(data.as_bytes()).and_then(|_| sess.writer.flush()).map_err(|e| e.to_string())
    }

    pub fn resize(&self, id: u32, cols: u16, rows: u16) -> Result<(), String> {
        let s = self.sessions.lock();
        let sess = s.get(&id).ok_or("Terminal is closed")?;
        sess.master.resize(PtySize { rows: rows.max(2), cols: cols.max(10), pixel_width: 0, pixel_height: 0 }).map_err(|e| e.to_string())
    }

    pub fn close(&self, id: u32) {
        if let Some(mut sess) = self.sessions.lock().remove(&id) {
            let _ = sess.child.kill();
        }
    }

    pub fn set_owner(&self, id: u32, window: &str) {
        self.owners.lock().insert(id, window.to_string());
    }

    pub fn close_owned_by(&self, window: &str) {
        let ids: Vec<u32> = self.owners.lock().iter().filter(|(_, w)| w.as_str() == window).map(|(id, _)| *id).collect();
        for id in ids {
            self.owners.lock().remove(&id);
            self.close(id);
        }
    }

    pub fn close_all(&self) {
        let ids: Vec<u32> = self.sessions.lock().keys().copied().collect();
        for id in ids {
            self.close(id);
        }
    }
}
