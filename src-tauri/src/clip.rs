//! Files on the system clipboard (A2.6): copy or cut in P6 and paste in Explorer
//! or a Linux file manager, and the reverse. Only file lists are handled; the
//! clipboard is touched only on copy, cut, paste and a cheap "has files?" check.

use serde::Serialize;

#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct ClipFiles {
    pub paths: Vec<String>,
    pub cut: bool,
}

// ── Windows: CF_HDROP + "Preferred DropEffect", exactly what Explorer uses ───

#[cfg(windows)]
mod os {
    use super::ClipFiles;
    use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND, POINT};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    use windows::Win32::System::Ole::CF_HDROP;
    use windows::Win32::UI::Shell::{DROPFILES, DragQueryFileW, HDROP};
    use windows::core::{BOOL, w};

    const DROPEFFECT_COPY: u32 = 1;
    const DROPEFFECT_MOVE: u32 = 2;

    /// Holds the clipboard open; closes it on every return path.
    struct Open;
    impl Open {
        fn new(hwnd: isize) -> Result<Open, String> {
            // Another app may hold the clipboard for a moment: retry briefly.
            for _ in 0..10 {
                if unsafe { OpenClipboard(Some(HWND(hwnd as _))) }.is_ok() {
                    return Ok(Open);
                }
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
            Err("The clipboard is busy. Try again.".into())
        }
    }
    impl Drop for Open {
        fn drop(&mut self) {
            let _ = unsafe { CloseClipboard() };
        }
    }

    fn effect_format() -> u32 {
        unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) }
    }

    /// Copy `bytes` into a movable global block and hand it to the clipboard.
    fn put(format: u32, bytes: &[u8]) -> Result<(), String> {
        unsafe {
            let mem: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).map_err(|e| e.message())?;
            let ptr = GlobalLock(mem) as *mut u8;
            if ptr.is_null() {
                let _ = GlobalFree(Some(mem));
                return Err("Out of memory for the clipboard.".into());
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
            let _ = GlobalUnlock(mem);
            if SetClipboardData(format, Some(HANDLE(mem.0))).is_err() {
                let _ = GlobalFree(Some(mem));
                return Err("Could not put the files on the clipboard.".into());
            }
        }
        Ok(())
    }

    pub fn set(hwnd: isize, paths: &[String], cut: bool) -> Result<(), String> {
        // DROPFILES header, then NUL-terminated UTF-16 paths, then one more NUL.
        let head = DROPFILES { pFiles: size_of::<DROPFILES>() as u32, pt: POINT::default(), fNC: BOOL(0), fWide: BOOL(1) };
        let mut bytes: Vec<u8> = unsafe { std::slice::from_raw_parts(&head as *const DROPFILES as *const u8, size_of::<DROPFILES>()) }.to_vec();
        for p in paths {
            for u in p.encode_utf16().chain(std::iter::once(0)) {
                bytes.extend_from_slice(&u.to_le_bytes());
            }
        }
        bytes.extend_from_slice(&[0, 0]);
        let effect = if cut { DROPEFFECT_MOVE } else { DROPEFFECT_COPY };
        let _open = Open::new(hwnd)?;
        unsafe { EmptyClipboard() }.map_err(|e| e.message())?;
        put(u32::from(CF_HDROP.0), &bytes)?;
        put(effect_format(), &effect.to_le_bytes())
    }

    pub fn has(hwnd: isize) -> bool {
        let _ = hwnd;
        unsafe { IsClipboardFormatAvailable(u32::from(CF_HDROP.0)) }.is_ok()
    }

    pub fn get(hwnd: isize) -> Result<Option<ClipFiles>, String> {
        if !has(hwnd) {
            return Ok(None);
        }
        let _open = Open::new(hwnd)?;
        let Ok(h) = (unsafe { GetClipboardData(u32::from(CF_HDROP.0)) }) else { return Ok(None) };
        let drop = HDROP(h.0);
        let n = unsafe { DragQueryFileW(drop, u32::MAX, None) };
        let mut paths = Vec::with_capacity(n as usize);
        for i in 0..n {
            let len = unsafe { DragQueryFileW(drop, i, None) } as usize;
            let mut buf = vec![0u16; len + 1];
            let got = unsafe { DragQueryFileW(drop, i, Some(&mut buf)) } as usize;
            paths.push(String::from_utf16_lossy(&buf[..got]));
        }
        let mut cut = false;
        let fmt = effect_format();
        if unsafe { IsClipboardFormatAvailable(fmt) }.is_ok()
            && let Ok(h) = unsafe { GetClipboardData(fmt) }
        {
            let mem = HGLOBAL(h.0);
            let ptr = unsafe { GlobalLock(mem) } as *const u8;
            if !ptr.is_null() {
                let mut v = [0u8; 4];
                unsafe { std::ptr::copy_nonoverlapping(ptr, v.as_mut_ptr(), 4) };
                let _ = unsafe { GlobalUnlock(mem) };
                cut = u32::from_le_bytes(v) & DROPEFFECT_MOVE != 0;
            }
        }
        Ok(Some(ClipFiles { paths, cut }))
    }

    pub fn clear(hwnd: isize) {
        if let Ok(_open) = Open::new(hwnd) {
            let _ = unsafe { EmptyClipboard() };
        }
    }
}

// ── Linux: GTK clipboard (runs on the GTK main thread) ───────────────────────

#[cfg(target_os = "linux")]
mod os {
    use super::{ClipFiles, from_uri, to_uri};
    use gtk::gdk::{Atom, SELECTION_CLIPBOARD};
    use gtk::{Clipboard, TargetEntry, TargetFlags};

    const GNOME: &str = "x-special/gnome-copied-files";
    const URIS: &str = "text/uri-list";

    pub fn set(paths: &[String], cut: bool) {
        let uris: Vec<String> = paths.iter().map(|p| to_uri(p)).collect();
        let gnome = format!("{}\n{}", if cut { "cut" } else { "copy" }, uris.join("\n"));
        let list = uris.join("\r\n");
        let text = paths.join("\n");
        let targets = [TargetEntry::new(GNOME, TargetFlags::empty(), 0), TargetEntry::new(URIS, TargetFlags::empty(), 1), TargetEntry::new("UTF8_STRING", TargetFlags::empty(), 2)];
        Clipboard::get(&SELECTION_CLIPBOARD).set_with_data(&targets, move |_, sel, info| match info {
            0 => sel.set(&Atom::intern(GNOME), 8, gnome.as_bytes()),
            1 => sel.set(&Atom::intern(URIS), 8, list.as_bytes()),
            _ => {
                sel.set_text(&text);
            }
        });
    }

    pub fn has() -> bool {
        let c = Clipboard::get(&SELECTION_CLIPBOARD);
        c.wait_is_target_available(&Atom::intern(GNOME)) || c.wait_is_target_available(&Atom::intern(URIS))
    }

    pub fn get() -> Option<ClipFiles> {
        let c = Clipboard::get(&SELECTION_CLIPBOARD);
        if let Some(d) = c.wait_for_contents(&Atom::intern(GNOME)) {
            let text = String::from_utf8_lossy(&d.data()).into_owned();
            let mut lines = text.lines();
            let cut = lines.next().map(str::trim) == Some("cut");
            let paths: Vec<String> = lines.filter_map(from_uri).collect();
            if !paths.is_empty() {
                return Some(ClipFiles { paths, cut });
            }
        }
        let d = c.wait_for_contents(&Atom::intern(URIS))?;
        let text = String::from_utf8_lossy(&d.data()).into_owned();
        let paths: Vec<String> = text.lines().filter(|l| !l.starts_with('#')).filter_map(from_uri).collect();
        (!paths.is_empty()).then_some(ClipFiles { paths, cut: false })
    }

    pub fn clear() {
        Clipboard::get(&SELECTION_CLIPBOARD).clear();
    }
}

// ── file:// URIs (Linux formats; pure functions, tested everywhere) ──────────

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn to_uri(path: &str) -> String {
    let mut out = String::from("file://");
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn from_uri(line: &str) -> Option<String> {
    let rest = line.trim().strip_prefix("file://")?;
    // Skip an optional host ("file://localhost/…"); the path starts at the first '/'.
    let rest = &rest[rest.find('/')?..];
    let b = rest.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            // A '%' must be followed by two hex digits; anything else is a broken URI.
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

// ── Commands' platform-neutral surface ───────────────────────────────────────

/// Validate what the UI sends: absolute paths of existing items only.
pub fn check(paths: &[String]) -> Result<(), String> {
    if paths.is_empty() || paths.len() > 100_000 {
        return Err("Nothing to copy.".into());
    }
    for p in paths {
        let path = std::path::Path::new(p);
        if !path.is_absolute() || p.contains('\0') || !path.exists() {
            return Err(format!("Not a file or folder: {p}"));
        }
    }
    Ok(())
}

#[cfg(windows)]
pub use os::{clear as win_clear, get as win_get, has as win_has, set as win_set};
#[cfg(target_os = "linux")]
pub use os::{clear as gtk_clear, get as gtk_get, has as gtk_has, set as gtk_set};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uris_round_trip() {
        let p = "/home/a b/Résumé #1%.pdf";
        let u = to_uri(p);
        assert_eq!(u, "file:///home/a%20b/R%C3%A9sum%C3%A9%20%231%25.pdf");
        assert_eq!(from_uri(&u).as_deref(), Some(p));
        assert_eq!(from_uri("file://localhost/tmp/x").as_deref(), Some("/tmp/x"));
        assert_eq!(from_uri("http://example.com/x"), None);
        assert_eq!(from_uri("file:///bad%2"), None);
    }
}
