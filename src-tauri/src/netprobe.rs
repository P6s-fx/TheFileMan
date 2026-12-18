//! Network folders fail fast: before listing `\\server\share\…` or a mapped
//! drive, check that the server answers on the SMB ports (445, then 139)
//! within 2 seconds. Without it, a dead server freezes a listing for ~30 s.
//! Elsewhere (Linux, local drives) this does nothing.

#[cfg(windows)]
mod imp {
    use parking_lot::Mutex;
    use std::collections::HashMap;
    use std::net::{TcpStream, ToSocketAddrs};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    const WAIT: Duration = Duration::from_secs(2);
    /// A server that answered is not probed again for this long.
    const FRESH: Duration = Duration::from_secs(60);
    static SEEN: Mutex<Option<HashMap<String, Instant>>> = Mutex::new(None);

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    /// The server of a UNC path or of a mapped network drive, if any.
    pub fn server_of(path: &str) -> Option<String> {
        let unc = if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
            Some(rest.to_string())
        } else if path.starts_with(r"\\?\") || path.starts_with(r"\\.\") {
            None
        } else if let Some(rest) = path.strip_prefix(r"\\") {
            Some(rest.to_string())
        } else {
            mapped(path)
        }?;
        let host = unc.trim_start_matches('\\').split(['\\', '/']).next()?.to_string();
        let lower = host.to_lowercase();
        // WSL and the local machine are not SMB servers to probe.
        if host.is_empty() || lower == "wsl$" || lower == "wsl.localhost" || lower == "localhost" || lower == "127.0.0.1" {
            return None;
        }
        Some(host)
    }

    /// `X:\…` on a mapped network drive → its `\\server\share` without the leading `\\`.
    fn mapped(path: &str) -> Option<String> {
        let b = path.as_bytes();
        if b.len() < 2 || b[1] != b':' || !b[0].is_ascii_alphabetic() {
            return None;
        }
        let drive = format!("{}:", b[0] as char);
        use windows::Win32::Storage::FileSystem::GetDriveTypeW;
        const DRIVE_REMOTE: u32 = 4;
        let root = wide(&format!("{drive}\\"));
        if unsafe { GetDriveTypeW(windows::core::PCWSTR(root.as_ptr())) } != DRIVE_REMOTE {
            return None;
        }
        use windows::Win32::NetworkManagement::WNet::WNetGetConnectionW;
        let local = wide(&drive);
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let r = unsafe { WNetGetConnectionW(windows::core::PCWSTR(local.as_ptr()), Some(windows::core::PWSTR(buf.as_mut_ptr())), &mut len) };
        if r.0 != 0 {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16(&buf[..end]).ok().map(|s| s.trim_start_matches('\\').to_string())
    }

    pub fn check(path: &str) -> Result<(), String> {
        let Some(host) = server_of(path) else { return Ok(()) };
        let key = host.to_lowercase();
        if SEEN.lock().get_or_insert_with(HashMap::new).get(&key).is_some_and(|t| t.elapsed() < FRESH) {
            return Ok(());
        }
        // Name lookup can block as well, so the whole probe runs on its own thread.
        let (tx, rx) = mpsc::channel();
        let h = host.clone();
        std::thread::spawn(move || {
            let ok = [445u16, 139].iter().any(|port| (h.as_str(), *port).to_socket_addrs().ok().into_iter().flatten().any(|a| TcpStream::connect_timeout(&a, WAIT).is_ok()));
            let _ = tx.send(ok);
        });
        match rx.recv_timeout(WAIT + Duration::from_millis(500)) {
            Ok(true) => {
                SEEN.lock().get_or_insert_with(HashMap::new).insert(key, Instant::now());
                Ok(())
            }
            _ => Err(format!("Can't reach {host}. The network folder may be offline, or this computer is not on that network.")),
        }
    }
}

#[cfg(windows)]
pub use imp::check;

#[cfg(not(windows))]
pub fn check(_path: &str) -> Result<(), String> {
    Ok(())
}

/// True for a folder on another computer (network share or mapped drive), where
/// automatic folder sizes would read a whole server over the network.
#[cfg(windows)]
pub fn is_remote(path: &str) -> bool {
    imp::server_of(path).is_some()
}

#[cfg(not(windows))]
pub fn is_remote(path: &str) -> bool {
    // The mount that holds `path` (longest matching mount point) and its type.
    const REMOTE: &[&str] = &["cifs", "smb3", "smbfs", "nfs", "nfs4", "fuse.sshfs", "fuse.rclone", "davfs", "9p", "afs"];
    let Ok(mounts) = std::fs::read_to_string("/proc/self/mounts") else { return false };
    let mut best: Option<(usize, bool)> = None;
    for line in mounts.lines() {
        let mut f = line.split(' ');
        let (Some(_dev), Some(at), Some(kind)) = (f.next(), f.next(), f.next()) else { continue };
        let at = at.replace("\\040", " ");
        let inside = path == at || at == "/" || path.starts_with(&format!("{}/", at.trim_end_matches('/')));
        if inside && best.is_none_or(|(len, _)| at.len() > len) {
            best = Some((at.len(), REMOTE.contains(&kind)));
        }
    }
    best.is_some_and(|(_, remote)| remote)
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn servers_of_paths() {
        use super::imp::server_of;
        assert_eq!(server_of(r"\\nas\share\x").as_deref(), Some("nas"));
        assert_eq!(server_of(r"\\?\UNC\nas\share").as_deref(), Some("nas"));
        assert_eq!(server_of(r"\\wsl$\Ubuntu\home"), None);
        assert_eq!(server_of(r"\\?\C:\x"), None);
        assert_eq!(server_of(r"C:\Windows"), None);
    }
}
