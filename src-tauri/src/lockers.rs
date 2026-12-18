//! Which programs hold a file open, for "in use by …" messages.
//! Windows: the Restart Manager. Linux: a scan of /proc/*/fd.

/// Names of the programs that have `path` open (may be empty).
#[cfg(windows)]
pub fn who(path: &std::path::Path) -> Vec<String> {
    use windows::Win32::System::RestartManager::{RM_PROCESS_INFO, RmEndSession, RmGetList, RmRegisterResources, RmStartSession};
    use windows::core::{PCWSTR, PWSTR};
    let mut session = 0u32;
    let mut key = [0u16; 33];
    unsafe {
        if RmStartSession(&mut session, None, PWSTR(key.as_mut_ptr())).0 != 0 {
            return Vec::new();
        }
    }
    let wide: Vec<u16> = path.as_os_str().to_string_lossy().encode_utf16().chain(Some(0)).collect();
    let mut out = Vec::new();
    unsafe {
        if RmRegisterResources(session, Some(&[PCWSTR(wide.as_ptr())]), None, None).0 == 0 {
            let mut needed = 0u32;
            let mut count = 0u32;
            let mut reasons = 0u32;
            // First call sizes the list; ERROR_MORE_DATA (234) is expected.
            let _ = RmGetList(session, &mut needed, &mut count, None, &mut reasons);
            if needed > 0 {
                let mut list = vec![RM_PROCESS_INFO::default(); needed as usize + 2];
                count = list.len() as u32;
                if RmGetList(session, &mut needed, &mut count, Some(list.as_mut_ptr()), &mut reasons).0 == 0 {
                    for p in &list[..count as usize] {
                        let end = p.strAppName.iter().position(|&c| c == 0).unwrap_or(p.strAppName.len());
                        let name = String::from_utf16_lossy(&p.strAppName[..end]);
                        if !name.is_empty() && !out.contains(&name) {
                            out.push(name);
                        }
                    }
                }
            }
        }
        let _ = RmEndSession(session);
    }
    out
}

#[cfg(target_os = "linux")]
pub fn who(path: &std::path::Path) -> Vec<String> {
    let Ok(target) = std::fs::canonicalize(path) else { return Vec::new() };
    let mut out = Vec::new();
    let Ok(procs) = std::fs::read_dir("/proc") else { return out };
    for p in procs.flatten() {
        let pid = p.file_name();
        if !pid.to_string_lossy().bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(fds) = std::fs::read_dir(p.path().join("fd")) else { continue };
        if fds.flatten().any(|fd| std::fs::read_link(fd.path()).is_ok_and(|l| l == target)) {
            if let Ok(comm) = std::fs::read_to_string(p.path().join("comm")) {
                let name = comm.trim().to_string();
                if !name.is_empty() && !out.contains(&name) {
                    out.push(name);
                }
            }
        }
    }
    out
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn who(_path: &std::path::Path) -> Vec<String> {
    Vec::new()
}

/// True for "the file is open in another program" errors.
pub fn is_in_use(err: &std::io::Error) -> bool {
    match err.raw_os_error() {
        // ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION
        #[cfg(windows)]
        Some(32) | Some(33) => true,
        // EBUSY, ETXTBSY
        #[cfg(unix)]
        Some(16) | Some(26) => true,
        _ => false,
    }
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn finds_this_process_holding_a_file() {
        let p = std::env::temp_dir().join(format!("p6-lock-{}.txt", std::process::id()));
        let f = std::fs::File::create(&p).unwrap();
        let names = super::who(&p);
        drop(f);
        let _ = std::fs::remove_file(&p);
        // The test binary itself holds it.
        assert!(!names.is_empty(), "expected at least one holder");
    }
}
