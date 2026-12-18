//! Phones and cameras on Windows (A15.7), through the Windows shell, the same
//! layer Explorer uses for MTP/PTP devices. A device folder's path is
//! `device://<device name>/<storage>/<folder>…`. Every shell call runs on its own
//! COM thread with a time limit, so a locked or slow phone never freezes P6.
//! On Linux, phones mount through GVFS and show as ordinary folders (netplaces).

use crate::fsops::Entry;
use serde::Serialize;

pub const PREFIX: &str = "device://";
pub type Res<T> = Result<T, String>;

pub fn is_device(path: &str) -> bool {
    path.starts_with(PREFIX)
}

/// `device://Pixel 7/Internal storage/DCIM` → ["Pixel 7", "Internal storage", "DCIM"].
pub fn segments(path: &str) -> Res<Vec<String>> {
    let rest = path.strip_prefix(PREFIX).ok_or("Not a device path")?;
    let parts: Vec<String> = rest.split('/').filter(|s| !s.is_empty()).map(str::to_string).collect();
    if parts.is_empty() || parts.iter().any(|p| p == "." || p == ".." || p.contains('\0') || p.contains('\\')) {
        return Err(format!("Not a device path: {path}"));
    }
    Ok(parts)
}

#[derive(Serialize, Clone, Debug)]
pub struct Device {
    pub name: String,
    pub path: String,
}

#[cfg(windows)]
mod imp {
    use super::{Device, Entry, PREFIX, Res, segments};
    use parking_lot::Mutex;
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;
    use windows::Win32::Storage::EnhancedStorage::{PKEY_DateModified, PKEY_Size};
    use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize};
    use windows::Win32::System::SystemServices::{SFGAO_FILESYSTEM, SFGAO_FOLDER};
    use windows::Win32::UI::Shell::{
        BHID_EnumItems, FOF_NOCONFIRMMKDIR, FOF_NOERRORUI, FOF_RENAMEONCOLLISION, FOF_SILENT, FOLDERID_ComputerFolder, FileOperation, IEnumShellItems, IFileOperation, IShellItem,
        IShellItem2, KF_FLAG_DEFAULT, SHCreateItemFromParsingName, SHGetKnownFolderItem, SIGDN, SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEEDITING,
    };
    use windows::core::{Interface, PCWSTR};

    const LIST_TIME: Duration = Duration::from_secs(30);

    /// device path → the shell's parsing name, so each folder is walked to once.
    static PARSING: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

    /// Run `f` on a fresh COM (STA) thread; give up waiting after `limit`.
    fn on_sta<T: Send + 'static>(limit: Duration, f: impl FnOnce() -> Res<T> + Send + 'static) -> Res<T> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let inited = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| Err("The device stopped answering".into()));
            if inited {
                unsafe { CoUninitialize() };
            }
            let _ = tx.send(r);
        });
        rx.recv_timeout(limit).unwrap_or_else(|_| Err("The device is not answering. Unlock it and allow file access, then try again.".into()))
    }

    fn name_of(item: &IShellItem, how: SIGDN) -> Option<String> {
        unsafe {
            let p = item.GetDisplayName(how).ok()?;
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as *const _));
            s
        }
    }

    /// A file's own name (with its extension), as shown when renaming.
    fn file_name(item: &IShellItem) -> String {
        name_of(item, SIGDN_PARENTRELATIVEEDITING).filter(|s| !s.is_empty()).or_else(|| name_of(item, SIGDN_NORMALDISPLAY)).unwrap_or_default()
    }

    fn children(item: &IShellItem) -> Res<Vec<IShellItem>> {
        let en: IEnumShellItems = unsafe { item.BindToHandler(None, &BHID_EnumItems) }.map_err(|e| format!("Can't open this folder on the device: {}", e.message()))?;
        let mut out = Vec::new();
        loop {
            let mut one = [None];
            let mut got = 0u32;
            if unsafe { en.Next(&mut one, Some(&mut got)) }.is_err() || got == 0 {
                break;
            }
            if let Some(i) = one[0].take() {
                out.push(i);
            }
            if out.len() > 100_000 {
                break;
            }
        }
        Ok(out)
    }

    fn is_device_item(item: &IShellItem) -> bool {
        let attrs = unsafe { item.GetAttributes(SFGAO_FILESYSTEM | SFGAO_FOLDER) }.unwrap_or_default();
        // Not a disk, but a browsable folder whose parsing name is a device interface (\\?\usb#…).
        attrs.contains(SFGAO_FOLDER) && !attrs.contains(SFGAO_FILESYSTEM) && name_of(item, SIGDN_DESKTOPABSOLUTEPARSING).is_some_and(|p| p.contains(r"\\?\"))
    }

    fn device_items() -> Res<Vec<IShellItem>> {
        let pc: IShellItem = unsafe { SHGetKnownFolderItem(&FOLDERID_ComputerFolder, KF_FLAG_DEFAULT, None) }.map_err(|e| e.message().to_string())?;
        Ok(children(&pc)?.into_iter().filter(is_device_item).collect())
    }

    fn by_parsing(p: &str) -> Option<IShellItem> {
        let w: Vec<u16> = p.encode_utf16().chain(Some(0)).collect();
        unsafe { SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None) }.ok()
    }

    /// The shell item for a device path, walking from the device by names.
    fn resolve(path: &str) -> Res<IShellItem> {
        let parts = segments(path)?;
        if let Some(p) = PARSING.lock().as_ref().and_then(|m| m.get(path).cloned())
            && let Some(i) = by_parsing(&p)
        {
            return Ok(i);
        }
        let mut cur =
            device_items()?.into_iter().find(|d| name_of(d, SIGDN_NORMALDISPLAY).as_deref() == Some(parts[0].as_str())).ok_or_else(|| format!("{} is not connected", parts[0]))?;
        let mut so_far = format!("{PREFIX}{}", parts[0]);
        for seg in &parts[1..] {
            cur = children(&cur)?.into_iter().find(|c| file_name(c) == *seg).ok_or_else(|| format!("\"{seg}\" is not on the device any more"))?;
            so_far = format!("{so_far}/{seg}");
            if let Some(p) = name_of(&cur, SIGDN_DESKTOPABSOLUTEPARSING) {
                PARSING.lock().get_or_insert_with(HashMap::new).insert(so_far.clone(), p);
            }
        }
        Ok(cur)
    }

    fn entry_of(parent: &str, item: &IShellItem) -> Entry {
        let name = file_name(item);
        let is_dir = unsafe { item.GetAttributes(SFGAO_FOLDER) }.unwrap_or_default().contains(SFGAO_FOLDER);
        let i2: Option<IShellItem2> = item.cast().ok();
        let size = if is_dir { 0 } else { i2.as_ref().and_then(|i| unsafe { i.GetUInt64(&PKEY_Size) }.ok()).unwrap_or(0) };
        let modified = i2
            .as_ref()
            .and_then(|i| unsafe { i.GetFileTime(&PKEY_DateModified) }.ok())
            .map(|ft| (((ft.dwHighDateTime as u64) << 32 | ft.dwLowDateTime as u64) / 10_000) as i64 - 11_644_473_600_000)
            .filter(|&ms| ms > 0)
            .unwrap_or(0);
        let ext = if is_dir { String::new() } else { Path::new(&name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default() };
        let path = format!("{}/{}", parent.trim_end_matches('/'), name);
        if let Some(p) = name_of(item, SIGDN_DESKTOPABSOLUTEPARSING) {
            PARSING.lock().get_or_insert_with(HashMap::new).insert(path.clone(), p);
        }
        Entry { path, hidden: false, name, is_dir, size, modified, created: 0, ext }
    }

    pub fn devices() -> Vec<Device> {
        on_sta(Duration::from_secs(10), || {
            Ok(device_items()?
                .iter()
                .filter_map(|d| name_of(d, SIGDN_NORMALDISPLAY))
                .filter(|n| !n.contains('/'))
                .map(|n| Device { path: format!("{PREFIX}{n}"), name: n })
                .collect())
        })
        .unwrap_or_default()
    }

    pub fn list(path: &str) -> Res<Vec<Entry>> {
        let p = path.to_string();
        on_sta(LIST_TIME, move || {
            let dir = resolve(&p)?;
            Ok(children(&dir)?.iter().map(|c| entry_of(&p, c)).filter(|e| !e.name.is_empty()).collect())
        })
    }

    fn file_op() -> Res<IFileOperation> {
        let op: IFileOperation = unsafe { CoCreateInstance(&FileOperation, None, CLSCTX_ALL) }.map_err(|e| e.message().to_string())?;
        // Quiet, and a clash gets a new name: nothing is overwritten.
        unsafe { op.SetOperationFlags(FOF_SILENT | FOF_NOCONFIRMMKDIR | FOF_NOERRORUI | FOF_RENAMEONCOLLISION) }.map_err(|e| e.message().to_string())?;
        Ok(op)
    }

    fn run_op(op: &IFileOperation) -> Res<()> {
        unsafe { op.PerformOperations() }.map_err(|e| e.message().to_string())?;
        if unsafe { op.GetAnyOperationsAborted() }.map(|b| b.as_bool()).unwrap_or(false) {
            return Err("The device stopped the copy".into());
        }
        Ok(())
    }

    /// COM for the current (job) thread, released when done.
    struct Com(bool);
    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    /// Copy between the device and this computer, one item at a time (Cancel between items).
    /// Runs on the job's own thread: a copy has no fixed time limit, only Cancel.
    pub fn copy(sources: &[String], dest: &str, cancel: &AtomicBool, progress: &(dyn Fn(u64, u64, &str) + Sync)) -> Res<Vec<String>> {
        let _com = Com(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok());
        {
            let to_device = super::is_device(dest);
            let dest_item = if to_device {
                resolve(dest)?
            } else {
                crate::fsops::guard_writable(Path::new(dest), false)?;
                by_parsing(dest).ok_or("The destination folder is gone")?
            };
            let n = sources.len() as u64;
            let mut made = Vec::new();
            for (i, s) in sources.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled".into());
                }
                let item = if super::is_device(s) { resolve(s)? } else { by_parsing(s).ok_or_else(|| format!("{s} is gone"))? };
                let name = file_name(&item);
                progress(i as u64, n, &name);
                let op = file_op()?;
                unsafe { op.CopyItem(&item, &dest_item, PCWSTR::null(), None) }.map_err(|e| e.message().to_string())?;
                run_op(&op)?;
                made.push(if to_device { format!("{}/{}", dest.trim_end_matches('/'), name) } else { crate::fsops::to_string(&PathBuf::from(dest).join(&name)) });
            }
            progress(n, n, "");
            Ok(made)
        }
    }

    /// Delete on the device (permanent: devices have no Recycle Bin; the page asks first).
    pub fn delete(paths: &[String], cancel: &AtomicBool) -> Res<()> {
        let _com = Com(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok());
        {
            for p in paths {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled".into());
                }
                let item = resolve(p)?;
                let op = file_op()?;
                unsafe { op.DeleteItem(&item, None) }.map_err(|e| e.message().to_string())?;
                run_op(&op)?;
                if let Some(m) = PARSING.lock().as_mut() {
                    m.retain(|k, _| k != p && !k.starts_with(&format!("{p}/")));
                }
            }
            Ok(())
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::{Device, Entry, Res};
    pub fn devices() -> Vec<Device> {
        Vec::new()
    }
    pub fn list(_p: &str) -> Res<Vec<Entry>> {
        Err("Phones show under DEVICES through your desktop (GVFS).".into())
    }
    pub fn copy(_s: &[String], _d: &str, _c: &std::sync::atomic::AtomicBool, _p: &(dyn Fn(u64, u64, &str) + Sync)) -> Res<Vec<String>> {
        Err("Not available here".into())
    }
    pub fn delete(_p: &[String], _c: &std::sync::atomic::AtomicBool) -> Res<()> {
        Err("Not available here".into())
    }
}

pub use imp::{copy, delete, devices, list};

#[cfg(test)]
mod tests {
    #[test]
    fn device_paths() {
        assert_eq!(super::segments("device://Pixel 7/Internal storage/DCIM").unwrap(), vec!["Pixel 7", "Internal storage", "DCIM"]);
        assert!(super::segments("device://").is_err());
        assert!(super::segments("device://P/../x").is_err());
        // Listing devices must never fail or hang, with or without one plugged in.
        let _ = super::devices();
    }
}
