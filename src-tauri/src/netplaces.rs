//! NETWORK and DEVICES in the tree (docs/02-FEATURES.md A15.6–A15.8):
//! mapped drives, a server's shares, map/disconnect (Windows); WSL distributions
//! (Windows, from the registry, so WSL is not started); network and device
//! mounts (Linux: CIFS/NFS/SSHFS and GVFS).

use serde::Serialize;

#[derive(Serialize, Clone, Debug)]
pub struct NetPlace {
    pub name: String,
    pub path: String,
    /// mapped | wsl | mount | device
    pub kind: String,
    /// What it points to (a mapped drive's \\server\share).
    pub detail: String,
}

pub type Res<T> = Result<T, String>;

/// `\\server` (no share): list its shares instead of a folder.
pub fn is_server_root(path: &str) -> bool {
    cfg!(windows)
        && path.len() > 2
        && path.starts_with(r"\\")
        && !path.starts_with(r"\\?\")
        && !path.starts_with(r"\\.\")
        && !path[2..].trim_end_matches('\\').contains(['\\', '/'])
        && !path[2..].trim_end_matches('\\').is_empty()
}

#[cfg(windows)]
mod imp {
    use super::{NetPlace, Res};
    use crate::fsops::Entry;
    use windows::Win32::Foundation::{ERROR_SUCCESS, WIN32_ERROR};
    use windows::core::{PCWSTR, PWSTR};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    fn from_wide(p: PWSTR) -> String {
        if p.is_null() { String::new() } else { unsafe { p.to_string() }.unwrap_or_default() }
    }

    fn mapped_remote(drive: &str) -> Option<String> {
        use windows::Win32::NetworkManagement::WNet::WNetGetConnectionW;
        let local = wide(drive);
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let r = unsafe { WNetGetConnectionW(PCWSTR(local.as_ptr()), Some(PWSTR(buf.as_mut_ptr())), &mut len) };
        if r.0 != 0 {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16(&buf[..end]).ok()
    }

    fn wsl() -> Vec<String> {
        use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW};
        let mut out = Vec::new();
        let base = wide(r"Software\Microsoft\Windows\CurrentVersion\Lxss");
        let mut key = HKEY::default();
        if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(base.as_ptr()), Some(0), KEY_READ, &mut key) } != ERROR_SUCCESS {
            return out;
        }
        let value = wide("DistributionName");
        for i in 0..64u32 {
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            if unsafe { RegEnumKeyExW(key, i, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None) } != ERROR_SUCCESS {
                break;
            }
            let mut buf = [0u16; 256];
            let mut size = (buf.len() * 2) as u32;
            let r = unsafe { RegGetValueW(key, PCWSTR(name.as_ptr()), PCWSTR(value.as_ptr()), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size)) };
            if r == ERROR_SUCCESS {
                let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                if let Ok(s) = String::from_utf16(&buf[..end])
                    && !s.is_empty()
                    && !s.contains(['\\', '/'])
                {
                    out.push(s);
                }
            }
        }
        unsafe {
            let _ = RegCloseKey(key);
        }
        out.sort();
        out
    }

    pub fn places() -> Vec<NetPlace> {
        let mut out = Vec::new();
        let mask = unsafe { windows::Win32::Storage::FileSystem::GetLogicalDrives() };
        for (i, letter) in (b'A'..=b'Z').enumerate() {
            if mask & (1 << i) == 0 {
                continue;
            }
            let drive = format!("{}:", letter as char);
            let root = wide(&format!("{drive}\\"));
            const DRIVE_REMOTE: u32 = 4;
            if unsafe { windows::Win32::Storage::FileSystem::GetDriveTypeW(PCWSTR(root.as_ptr())) } != DRIVE_REMOTE {
                continue;
            }
            let remote = mapped_remote(&drive).unwrap_or_default();
            out.push(NetPlace { name: drive.clone(), path: format!("{drive}\\"), kind: "mapped".into(), detail: remote });
        }
        for d in wsl() {
            out.push(NetPlace { path: format!(r"\\wsl.localhost\{d}"), name: d, kind: "wsl".into(), detail: String::new() });
        }
        out
    }

    /// The shares of `\\server` as folders (disk shares only; hidden `$` shares left out).
    pub fn shares(server: &str) -> Res<Vec<Entry>> {
        use windows::Win32::NetworkManagement::NetManagement::{MAX_PREFERRED_LENGTH, NetApiBufferFree};
        use windows::Win32::Storage::FileSystem::{NetShareEnum, SHARE_INFO_1};
        let host = server.trim_start_matches('\\').trim_end_matches('\\').to_string();
        crate::netprobe::check(&format!(r"\\{host}\x"))?;
        let w = wide(&format!(r"\\{host}"));
        let mut buf: *mut u8 = std::ptr::null_mut();
        let (mut read, mut total) = (0u32, 0u32);
        let r = unsafe { NetShareEnum(PCWSTR(w.as_ptr()), 1, &mut buf, MAX_PREFERRED_LENGTH, &mut read, &mut total, None) };
        if r != 0 && r != 234 {
            return Err(match r {
                5 => format!(r"Access denied to \\{host}. Map a drive with another user name (NETWORK → Map network drive…)."),
                53 => format!(r"\\{host} was not found on the network."),
                _ => format!(r"Couldn't list the shares of \\{host} (error {r})."),
            });
        }
        let mut out = Vec::new();
        if !buf.is_null() {
            let items = unsafe { std::slice::from_raw_parts(buf as *const SHARE_INFO_1, read as usize) };
            for s in items {
                const STYPE_SPECIAL: u32 = 0x8000_0000;
                let kind = s.shi1_type.0;
                let name = from_wide(s.shi1_netname);
                if kind & 0xff != 0 || kind & STYPE_SPECIAL != 0 || name.ends_with('$') || name.is_empty() {
                    continue;
                }
                out.push(Entry { path: format!(r"\\{host}\{name}"), name, is_dir: true, size: 0, modified: 0, created: 0, ext: String::new(), hidden: false });
            }
            unsafe {
                NetApiBufferFree(Some(buf as *const _));
            }
        }
        Ok(out)
    }

    fn net_error(code: WIN32_ERROR) -> String {
        match code.0 {
            5 => "Access denied.".into(),
            53 | 67 => "That share was not found. Check the \\\\server\\share name.".into(),
            85 => "That drive letter is already in use.".into(),
            86 | 1326 => "Wrong user name or password.".into(),
            1219 => "Windows is already connected to this server as another user. Disconnect the other drive first.".into(),
            1202 => "This drive letter is remembered for another share. Disconnect it first.".into(),
            c => format!("Windows refused (error {c})."),
        }
    }

    /// Map `letter:` to `\\server\share`. The password is passed to Windows once; P6 keeps nothing.
    pub fn map(letter: &str, remote: &str, user: &str, password: &str, reconnect: bool) -> Res<()> {
        use windows::Win32::NetworkManagement::WNet::{CONNECT_UPDATE_PROFILE, NET_CONNECT_FLAGS, NETRESOURCEW, RESOURCETYPE_DISK, WNetAddConnection2W};
        let l = letter.trim_end_matches(['\\', ':']).to_ascii_uppercase();
        if l.len() != 1 || !l.as_bytes()[0].is_ascii_uppercase() {
            return Err("Pick a drive letter".into());
        }
        let r = remote.trim_end_matches('\\');
        if !r.starts_with(r"\\") || r[2..].split('\\').filter(|s| !s.is_empty()).count() < 2 || r.contains('\0') {
            return Err(r"Enter the share as \\server\share".into());
        }
        crate::netprobe::check(r)?;
        let mut local = wide(&format!("{l}:"));
        let mut rem = wide(r);
        let nr = NETRESOURCEW { dwType: RESOURCETYPE_DISK, lpLocalName: PWSTR(local.as_mut_ptr()), lpRemoteName: PWSTR(rem.as_mut_ptr()), ..Default::default() };
        let u = wide(user);
        let p = wide(password);
        let flags = if reconnect { CONNECT_UPDATE_PROFILE } else { NET_CONNECT_FLAGS(0) };
        let code = unsafe {
            WNetAddConnection2W(
                &nr,
                if password.is_empty() { PCWSTR::null() } else { PCWSTR(p.as_ptr()) },
                if user.is_empty() { PCWSTR::null() } else { PCWSTR(u.as_ptr()) },
                flags,
            )
        };
        if code != ERROR_SUCCESS { Err(net_error(code)) } else { Ok(()) }
    }

    pub fn disconnect(letter: &str) -> Res<()> {
        use windows::Win32::NetworkManagement::WNet::{CONNECT_UPDATE_PROFILE, WNetCancelConnection2W};
        let l = letter.trim_end_matches(['\\', ':']).to_ascii_uppercase();
        if l.len() != 1 {
            return Err("Not a drive letter".into());
        }
        let local = wide(&format!("{l}:"));
        let code = unsafe { WNetCancelConnection2W(PCWSTR(local.as_ptr()), CONNECT_UPDATE_PROFILE, false) };
        if code != ERROR_SUCCESS {
            return Err(match code.0 {
                2401 | 2404 => "Files on this drive are open. Close them first.".into(),
                _ => net_error(code),
            });
        }
        Ok(())
    }

    pub fn free_letters() -> Vec<String> {
        let mask = unsafe { windows::Win32::Storage::FileSystem::GetLogicalDrives() };
        (b'D'..=b'Z').rev().filter(|l| mask & (1 << (l - b'A')) == 0).map(|l| format!("{}:", l as char)).collect()
    }
}

#[cfg(not(windows))]
mod imp {
    use super::{NetPlace, Res};
    use crate::fsops::Entry;

    fn uid() -> Option<String> {
        std::fs::read_to_string("/proc/self/status").ok()?.lines().find_map(|l| l.strip_prefix("Uid:").and_then(|r| r.split_whitespace().next().map(str::to_string)))
    }

    pub fn places() -> Vec<NetPlace> {
        let mut out = Vec::new();
        if let Ok(m) = std::fs::read_to_string("/proc/self/mounts") {
            for line in m.lines() {
                let f: Vec<&str> = line.split_whitespace().collect();
                if f.len() < 3 {
                    continue;
                }
                if matches!(f[2], "cifs" | "smb3" | "smbfs" | "nfs" | "nfs4" | "fuse.sshfs" | "davfs" | "fuse.rclone") {
                    let mp = f[1].replace("\\040", " ");
                    let name = std::path::Path::new(&mp).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| mp.clone());
                    out.push(NetPlace { name, path: mp, kind: "mount".into(), detail: f[0].replace("\\040", " ") });
                }
            }
        }
        // GVFS (GNOME, and others using it): smb-share:…, sftp:…, mtp:…, gphoto2:…
        if let Some(u) = uid()
            && let Ok(rd) = std::fs::read_dir(format!("/run/user/{u}/gvfs"))
        {
            for e in rd.flatten() {
                let raw = e.file_name().to_string_lossy().into_owned();
                let (scheme, rest) = raw.split_once(':').unwrap_or((raw.as_str(), ""));
                let device = matches!(scheme, "mtp" | "gphoto2" | "afc");
                let name = rest.split(',').find_map(|kv| kv.strip_prefix("share=").or_else(|| kv.strip_prefix("host="))).unwrap_or(rest).replace("%20", " ");
                out.push(NetPlace { name, path: e.path().to_string_lossy().into_owned(), kind: if device { "device" } else { "mount" }.into(), detail: raw.clone() });
            }
        }
        out
    }

    pub fn shares(_server: &str) -> Res<Vec<Entry>> {
        Err("Open shares through your desktop's network browser, then they show under NETWORK.".into())
    }

    pub fn map(_l: &str, _r: &str, _u: &str, _p: &str, _re: bool) -> Res<()> {
        Err("Mapping drives is a Windows feature. Mount the share with your desktop, and it shows under NETWORK.".into())
    }

    pub fn disconnect(_l: &str) -> Res<()> {
        Err("Unmount it from your desktop.".into())
    }

    pub fn free_letters() -> Vec<String> {
        Vec::new()
    }
}

pub use imp::{disconnect, free_letters, map, places, shares};

#[cfg(test)]
mod tests {
    #[test]
    fn server_roots() {
        if cfg!(windows) {
            assert!(super::is_server_root(r"\\nas"));
            assert!(super::is_server_root(r"\\nas\"));
            assert!(!super::is_server_root(r"\\nas\share"));
            assert!(!super::is_server_root(r"\\?\C:\x"));
            assert!(!super::is_server_root(r"\\"));
        }
        let _ = super::places();
    }
}
