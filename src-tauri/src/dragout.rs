//! Drag files out of P6 into other apps (Explorer, browsers' upload areas, mail,
//! chat apps). Windows uses the Shell's own drag loop, so targets see the same
//! data object Explorer would give them.

use std::path::PathBuf;

/// Result of a drag-out: what the target app did with the files.
#[derive(serde::Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(not(windows), allow(dead_code))] // only the Windows drag loop reports a result
pub enum DragResult {
    Copy,
    Move,
    Link,
    Cancelled,
}

/// Runs the OS drag loop. Must be called on the UI (main) thread; it blocks
/// until the user drops or cancels. `allow_move` is false for protected paths,
/// so another app can never move files out of a protected location.
#[cfg(windows)]
pub fn start(hwnd: isize, paths: &[PathBuf], allow_move: bool) -> Result<DragResult, String> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::IDataObject;
    use windows::Win32::System::Ole::{DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE};
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{BHID_DataObject, ILCreateFromPathW, ILFree, IShellItemArray, SHCreateShellItemArrayFromIDLists, SHDoDragDrop};
    use windows::core::HSTRING;

    // Owns the PIDLs so they are freed on every return path.
    struct Pidls(Vec<*const ITEMIDLIST>);
    impl Drop for Pidls {
        fn drop(&mut self) {
            for p in &self.0 {
                unsafe { ILFree(Some(*p)) };
            }
        }
    }

    // The Shell drag loop waits for the mouse; with no button held it would
    // block the UI thread until the next click. A real drag always has it down.
    {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
        if unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } >= 0 {
            return Ok(DragResult::Cancelled);
        }
    }
    let mut pidls = Pidls(Vec::with_capacity(paths.len()));
    for p in paths {
        let pidl = unsafe { ILCreateFromPathW(&HSTRING::from(p.as_os_str())) };
        if pidl.is_null() {
            return Err(format!("Cannot drag {}", p.display()));
        }
        pidls.0.push(pidl);
    }
    let mut allowed: DROPEFFECT = DROPEFFECT_COPY | DROPEFFECT_LINK;
    if allow_move {
        allowed |= DROPEFFECT_MOVE;
    }
    let effect = unsafe {
        let items: IShellItemArray = SHCreateShellItemArrayFromIDLists(&pidls.0).map_err(|e| e.message())?;
        let data: IDataObject = items.BindToHandler(None, &BHID_DataObject).map_err(|e| e.message())?;
        SHDoDragDrop(Some(HWND(hwnd as _)), &data, None, allowed).map_err(|e| e.message())?
    };
    Ok(if effect.0 & DROPEFFECT_MOVE.0 != 0 {
        DragResult::Move
    } else if effect.0 & DROPEFFECT_COPY.0 != 0 {
        DragResult::Copy
    } else if effect.0 & DROPEFFECT_LINK.0 != 0 {
        DragResult::Link
    } else {
        DragResult::Cancelled
    })
}

/// Linux: GTK drag source is planned for the Phase 3 Linux gate.
#[cfg(not(windows))]
pub fn start(_hwnd: isize, _paths: &[PathBuf], _allow_move: bool) -> Result<DragResult, String> {
    Err("Dragging files out to other apps is not available on Linux yet.".into())
}
