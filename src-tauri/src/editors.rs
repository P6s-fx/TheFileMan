//! "Open in VS Code / Cursor / …" (docs/02-FEATURES.md B7).
//!
//! Editors are found once per run, on PATH and in their standard install
//! folders. The UI only ever names an editor by id; the executable path never
//! comes from the WebView. The folder is passed as a single argument with no
//! shell in between, so names with spaces, `&` or quotes are safe.

use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

#[derive(Clone, Serialize)]
pub struct Editor {
    pub id: &'static str,
    pub name: &'static str,
}

struct Known {
    id: &'static str,
    name: &'static str,
    /// Windows: GUI executable, relative to %LOCALAPPDATA%\Programs or %ProgramFiles%.
    #[cfg_attr(not(windows), allow(dead_code))]
    win_exe: &'static str,
    /// Command names on PATH (Linux; on Windows the `bin\<cmd>.cmd` shim leads to the GUI exe).
    cmds: &'static [&'static str],
}

const KNOWN: &[Known] = &[
    Known { id: "vscode", name: "VS Code", win_exe: r"Microsoft VS Code\Code.exe", cmds: &["code"] },
    Known { id: "cursor", name: "Cursor", win_exe: r"cursor\Cursor.exe", cmds: &["cursor"] },
    Known { id: "insiders", name: "VS Code Insiders", win_exe: r"Microsoft VS Code Insiders\Code - Insiders.exe", cmds: &["code-insiders"] },
    Known { id: "vscodium", name: "VSCodium", win_exe: r"VSCodium\VSCodium.exe", cmds: &["codium"] },
    Known { id: "windsurf", name: "Windsurf", win_exe: r"Windsurf\Windsurf.exe", cmds: &["windsurf"] },
    Known { id: "zed", name: "Zed", win_exe: r"Zed\Zed.exe", cmds: &["zed", "zeditor"] },
];

fn found() -> &'static Vec<(Editor, PathBuf)> {
    static CELL: OnceLock<Vec<(Editor, PathBuf)>> = OnceLock::new();
    CELL.get_or_init(|| KNOWN.iter().filter_map(|k| locate(k).map(|p| (Editor { id: k.id, name: k.name }, p))).collect())
}

fn path_dirs() -> Vec<PathBuf> {
    std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default()
}

#[cfg(windows)]
fn locate(k: &Known) -> Option<PathBuf> {
    let mut roots: Vec<PathBuf> = vec![];
    if let Some(l) = std::env::var_os("LOCALAPPDATA") {
        roots.push(Path::new(&l).join("Programs"));
    }
    for v in ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"] {
        if let Some(p) = std::env::var_os(v) {
            roots.push(PathBuf::from(p));
        }
    }
    if let Some(p) = roots.iter().map(|r| r.join(k.win_exe)).find(|p| p.is_file()) {
        return Some(p);
    }
    // Custom install folder: PATH has `<install>\bin` holding `<cmd>.cmd`; the GUI exe sits in `<install>`.
    let exe_name = Path::new(k.win_exe).file_name()?;
    path_dirs().into_iter().find_map(|d| {
        let shim = k.cmds.iter().any(|c| d.join(format!("{c}.cmd")).is_file() || d.join(format!("{c}.exe")).is_file());
        if !shim {
            return None;
        }
        [d.parent().map(|p| p.join(exe_name)), Some(d.join(exe_name))].into_iter().flatten().find(|p| p.is_file())
    })
}

#[cfg(not(windows))]
fn locate(k: &Known) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    path_dirs().into_iter().flat_map(|d| k.cmds.iter().map(move |c| d.join(c))).find(|p| p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))
}

/// Installed editors, in a fixed order (VS Code, Cursor, …).
pub fn list() -> Vec<Editor> {
    found().iter().map(|(e, _)| e.clone()).collect()
}

/// Open `target` (a folder or a file) in the editor `id`.
pub fn open(id: &str, target: &str) -> Result<(), String> {
    let (e, exe) = found().iter().find(|(e, _)| e.id == id).ok_or("That editor is not installed.")?;
    let p = Path::new(target);
    if !p.is_absolute() || !p.exists() {
        return Err("The folder no longer exists.".into());
    }
    let mut cmd = Command::new(exe);
    cmd.arg(p);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        cmd.creation_flags(DETACHED_PROCESS);
    }
    cmd.spawn().map(drop).map_err(|err| format!("Could not start {}: {err}", e.name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_editor_and_bad_paths_are_refused() {
        assert!(open("notepad-evil", "C:\\").is_err());
        assert!(open("vscode", "relative\\path").is_err());
    }
}
