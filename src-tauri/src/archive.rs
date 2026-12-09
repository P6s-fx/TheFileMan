//! Archives: list, extract and create. See docs/02-FEATURES.md A9 and
//! docs/05-SECURITY.md S7 ("zip slip", zip bombs).
//!
//! Every format goes through `Sink`, which owns all writes: entry names are
//! sanitised to relative paths inside the destination, nothing is overwritten,
//! symlinks are never created, and the real number of bytes written is capped.

use crate::fsops::unique_path;
use serde::Serialize;
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Seek, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const MAX_TOTAL_BYTES: u64 = 50 * 1024 * 1024 * 1024;
pub const MAX_ENTRIES: u64 = 1_000_000;
const LIST_LIMIT: usize = 20_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Zip,
    SevenZ,
    Rar,
    Tar,
    TarGz,
    TarBz2,
    TarXz,
    Gz,
    Bz2,
    Xz,
}

/// Archive type from the file name (case-insensitive).
pub fn kind_of(path: &Path) -> Option<Kind> {
    let n = path.file_name()?.to_string_lossy().to_lowercase();
    let k = if n.ends_with(".tar.gz") || n.ends_with(".tgz") {
        Kind::TarGz
    } else if n.ends_with(".tar.bz2") || n.ends_with(".tbz2") || n.ends_with(".tbz") {
        Kind::TarBz2
    } else if n.ends_with(".tar.xz") || n.ends_with(".txz") {
        Kind::TarXz
    } else if n.ends_with(".tar") {
        Kind::Tar
    } else if n.ends_with(".zip") || n.ends_with(".jar") || n.ends_with(".apk") || n.ends_with(".nupkg") {
        Kind::Zip
    } else if n.ends_with(".7z") {
        Kind::SevenZ
    } else if n.ends_with(".rar") {
        Kind::Rar
    } else if n.ends_with(".gz") {
        Kind::Gz
    } else if n.ends_with(".bz2") {
        Kind::Bz2
    } else if n.ends_with(".xz") {
        Kind::Xz
    } else {
        return None;
    };
    Some(k)
}

/// Folder name for "Extract here": the archive name without its archive suffix.
pub fn base_name(path: &Path) -> String {
    let n = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let lower = n.to_lowercase();
    for suf in [".tar.gz", ".tar.bz2", ".tar.xz", ".tgz", ".tbz2", ".tbz", ".txz", ".tar", ".zip", ".7z", ".rar", ".gz", ".bz2", ".xz", ".jar", ".apk", ".nupkg"] {
        if lower.ends_with(suf) && n.len() > suf.len() {
            return n[..n.len() - suf.len()].to_string();
        }
    }
    n
}

// ── Name sanitising ─────────────────────────────────────────────────────────

/// Turns an entry name from an archive into a safe relative path, or `None`
/// if it must be skipped (absolute, `..`, drive or UNC prefix, empty).
pub fn safe_rel(name: &str) -> Option<PathBuf> {
    let name = name.replace('\\', "/");
    if name.starts_with('/') {
        return None;
    }
    let bytes = name.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        return None; // C:...
    }
    let mut out = PathBuf::new();
    for part in name.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return None;
        }
        let clean = clean_component(part)?;
        out.push(clean);
    }
    // Belt and braces: the result must be purely relative, normal components.
    if out.as_os_str().is_empty() || out.components().any(|c| !matches!(c, Component::Normal(_))) {
        return None;
    }
    Some(out)
}

fn clean_component(part: &str) -> Option<String> {
    if part.chars().any(|c| c.is_control()) {
        return None;
    }
    #[cfg(windows)]
    {
        let mut s: String = part.chars().map(|c| if matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') { '_' } else { c }).collect();
        // Windows drops trailing dots and spaces, which could alias another name.
        while s.ends_with('.') || s.ends_with(' ') {
            s.pop();
        }
        if s.is_empty() {
            return None;
        }
        let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
        const RESERVED: [&str; 22] = [
            "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8",
            "LPT9",
        ];
        if RESERVED.contains(&stem.as_str()) {
            s.insert(0, '_');
        }
        Some(s)
    }
    #[cfg(not(windows))]
    {
        Some(part.to_string())
    }
}

// ── Progress / cancel ───────────────────────────────────────────────────────

pub struct Ctl<'a> {
    pub cancel: &'a AtomicBool,
    /// (bytes done, bytes total, current entry name)
    pub progress: &'a (dyn Fn(u64, u64, &str) + Sync),
}

impl Ctl<'_> {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

const CANCELLED: &str = "Cancelled";

// ── Sink: all writes go through here ────────────────────────────────────────

struct Sink<'a> {
    dest: PathBuf,
    dest_canon: PathBuf,
    written: u64,
    entries: u64,
    total_hint: u64,
    last_emit: Instant,
    ctl: &'a Ctl<'a>,
    skipped: Vec<String>,
}

impl<'a> Sink<'a> {
    fn new(dest: &Path, total_hint: u64, ctl: &'a Ctl<'a>) -> Result<Self, String> {
        fs::create_dir_all(dest).map_err(|e| e.to_string())?;
        let dest_canon = dest.canonicalize().map_err(|e| e.to_string())?;
        Ok(Sink { dest: dest.to_path_buf(), dest_canon, written: 0, entries: 0, total_hint, last_emit: Instant::now() - Duration::from_secs(1), ctl, skipped: Vec::new() })
    }

    fn emit(&mut self, name: &str, force: bool) {
        if force || self.last_emit.elapsed() >= Duration::from_millis(120) {
            self.last_emit = Instant::now();
            (self.ctl.progress)(self.written, self.total_hint.max(self.written), name);
        }
    }

    fn count_entry(&mut self) -> Result<(), String> {
        self.entries += 1;
        if self.entries > MAX_ENTRIES {
            return Err(format!("Stopped: more than {} entries (possible archive bomb).", MAX_ENTRIES));
        }
        if self.ctl.cancelled() {
            return Err(CANCELLED.into());
        }
        Ok(())
    }

    /// Resolve a sanitised target path; `None` = skip this entry.
    fn target(&mut self, raw_name: &str) -> Option<PathBuf> {
        match safe_rel(raw_name) {
            Some(rel) => Some(self.dest.join(rel)),
            None => {
                self.skipped.push(raw_name.to_string());
                None
            }
        }
    }

    /// Make sure the (created) parent really lives inside the destination,
    /// even if a folder inside it is a symlink or junction.
    fn check_parent(&self, path: &Path) -> Result<(), String> {
        let parent = path.parent().ok_or("Bad path")?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let canon = parent.canonicalize().map_err(|e| e.to_string())?;
        if !canon.starts_with(&self.dest_canon) {
            return Err(format!("Blocked: {} points outside the destination.", path.display()));
        }
        Ok(())
    }

    fn dir(&mut self, raw_name: &str) -> Result<(), String> {
        self.count_entry()?;
        if let Some(p) = self.target(raw_name) {
            self.check_parent(&p.join("x"))?;
        }
        Ok(())
    }

    /// Write one file from `r`. Returns the path written (or None if skipped).
    fn file(&mut self, raw_name: &str, r: &mut dyn Read, mtime: Option<std::time::SystemTime>) -> Result<Option<PathBuf>, String> {
        self.count_entry()?;
        let Some(p) = self.target(raw_name) else { return Ok(None) };
        self.check_parent(&p)?;
        let p = if p.exists() {
            let name = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            unique_path(p.parent().unwrap_or(&self.dest), &name)
        } else {
            p
        };
        let mut f = File::create_new(&p).map_err(|e| format!("{}: {}", p.display(), e))?;
        let res = self.copy(r, &mut f, raw_name);
        drop(f);
        if let Err(e) = res {
            let _ = fs::remove_file(&p);
            return Err(e);
        }
        if let Some(t) = mtime {
            let _ = File::options().write(true).open(&p).and_then(|f| f.set_modified(t));
        }
        Ok(Some(p))
    }

    fn copy(&mut self, r: &mut dyn Read, w: &mut File, name: &str) -> Result<(), String> {
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            let n = match r.read(&mut buf) {
                Ok(0) => return Ok(()),
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(format!("{}: {}", name, e)),
            };
            self.written += n as u64;
            if self.written > MAX_TOTAL_BYTES {
                return Err("Stopped: the archive expands to more than 50 GB (possible archive bomb).".into());
            }
            if self.ctl.cancelled() {
                return Err(CANCELLED.into());
            }
            w.write_all(&buf[..n]).map_err(|e| format!("{}: {}", name, e))?;
            self.emit(name, false);
        }
    }
}

/// Reports bytes read from the (compressed) input, for stream formats where
/// the uncompressed total is unknown.
struct CountingReader<R> {
    inner: R,
    pos: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

impl<R: Read> Read for CountingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.pos.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

// ── Extract ─────────────────────────────────────────────────────────────────

#[derive(Serialize, Debug)]
pub struct ExtractResult {
    pub dest: String,
    pub files: u64,
    pub bytes: u64,
    /// Entries that were skipped as unsafe.
    pub skipped: Vec<String>,
}

/// The UI asks for a password when extraction fails with one of these (A9.5).
pub const NEED_PASSWORD: &str = "P6:PASSWORD";
pub const BAD_PASSWORD: &str = "P6:BADPASSWORD";

/// Map a library error to the password markers where it is about the password.
/// With a password given, a decrypt/checksum failure means the password was wrong.
fn pw_err(e: String, pw: Option<&str>) -> String {
    if e == NEED_PASSWORD || e == BAD_PASSWORD || e == "Cancelled" {
        return e;
    }
    let l = e.to_lowercase();
    if l.contains("password") {
        return if pw.is_some() { BAD_PASSWORD.into() } else { NEED_PASSWORD.into() };
    }
    if pw.is_some() && ["checksum", "crc", "invalid data", "corrupt", "hmac", "lzma", "decompress"].iter().any(|k| l.contains(k)) {
        return BAD_PASSWORD.into();
    }
    e
}

/// Extract `archive` into `dest` (created if missing). On error or cancel the
/// files written so far stay, so the user can see what happened. `password`
/// is used for encrypted zip, 7z and rar archives and is never stored.
pub fn extract(archive: &Path, dest: &Path, ctl: &Ctl, password: Option<&str>) -> Result<ExtractResult, String> {
    let kind = kind_of(archive).ok_or("Not a supported archive")?;
    let size = fs::metadata(archive).map_err(|e| e.to_string())?.len();
    let pw = password.filter(|p| !p.is_empty());
    let sink = match kind {
        Kind::Zip => extract_zip(archive, dest, ctl, pw),
        Kind::SevenZ => extract_7z(archive, dest, ctl, pw),
        Kind::Rar => extract_rar(archive, dest, ctl, pw),
        _ => extract_stream(archive, kind, dest, size, ctl),
    };
    let mut sink = sink.map_err(|e| pw_err(e, pw))?;
    sink.emit("", true);
    Ok(ExtractResult { dest: dest.to_string_lossy().to_string(), files: sink.entries, bytes: sink.written, skipped: std::mem::take(&mut sink.skipped) })
}

fn zip_mtime(f: &zip::read::ZipFile<'_, impl Read>) -> Option<std::time::SystemTime> {
    let dt = f.last_modified()?;
    let nd = chrono::NaiveDate::from_ymd_opt(dt.year() as i32, dt.month() as u32, dt.day() as u32)?.and_hms_opt(dt.hour() as u32, dt.minute() as u32, dt.second() as u32)?;
    let local = nd.and_local_timezone(chrono::Local).single()?;
    Some(std::time::SystemTime::from(local))
}

fn zip_err(e: zip::result::ZipError) -> String {
    match e {
        zip::result::ZipError::UnsupportedArchive(m) if m.contains("assword") => NEED_PASSWORD.into(),
        zip::result::ZipError::InvalidPassword => BAD_PASSWORD.into(),
        e => e.to_string(),
    }
}

fn extract_zip<'a>(archive: &Path, dest: &Path, ctl: &'a Ctl<'a>, pw: Option<&str>) -> Result<Sink<'a>, String> {
    let mut z = zip::ZipArchive::new(BufReader::new(File::open(archive).map_err(|e| e.to_string())?)).map_err(|e| format!("Not a valid ZIP: {}", e))?;
    let total: u64 = (0..z.len()).filter_map(|i| z.by_index_raw(i).ok().map(|f| f.size())).sum();
    if let Some(p) = pw {
        // ZipCrypto's header check lets ~1 in 256 wrong passwords through; only the
        // checksum at the end of an entry catches them. Read the smallest encrypted
        // entry to nowhere first, so a wrong password writes nothing.
        let probe = (0..z.len()).filter_map(|i| z.by_index_raw(i).ok().filter(|f| f.encrypted() && !f.is_dir()).map(|f| (f.size(), i))).min();
        if let Some((_, i)) = probe {
            let mut f = z.by_index_decrypt(i, p.as_bytes()).map_err(zip_err)?;
            io::copy(&mut f, &mut io::sink()).map_err(|_| BAD_PASSWORD.to_string())?;
        }
    }
    let mut sink = Sink::new(dest, total, ctl)?;
    for i in 0..z.len() {
        let mut f = match pw {
            Some(p) => z.by_index_decrypt(i, p.as_bytes()),
            None => z.by_index(i),
        }
        .map_err(zip_err)?;
        let name = match f.name() {
            Ok(n) => n.to_string(),
            Err(_) => String::from_utf8_lossy(f.name_raw()).to_string(),
        };
        if f.is_symlink() {
            sink.skipped.push(name);
            continue;
        }
        if f.is_dir() {
            sink.dir(&name)?;
        } else {
            let t = zip_mtime(&f);
            sink.file(&name, &mut f, t)?;
        }
    }
    Ok(sink)
}

fn extract_7z<'a>(archive: &Path, dest: &Path, ctl: &'a Ctl<'a>, pw: Option<&str>) -> Result<Sink<'a>, String> {
    use sevenz_rust2::{ArchiveReader, Password};
    let password = pw.map(Password::from).unwrap_or_else(Password::empty);
    let mut r = ArchiveReader::open(archive, password).map_err(|e| seven_err(&e.to_string(), pw))?;
    let total: u64 = r.archive().files.iter().map(|f| f.size).sum();
    let mut sink = Sink::new(dest, total, ctl)?;
    let mut failure: Option<String> = None;
    let res = r.for_each_entries(|entry, reader| {
        let step = if entry.is_anti_item {
            Ok(())
        } else if entry.is_directory {
            sink.dir(&entry.name)
        } else {
            let t = if entry.has_last_modified_date { Some(std::time::SystemTime::from(entry.last_modified_date)) } else { None };
            sink.file(&entry.name, reader, t).map(|_| ())
        };
        match step {
            Ok(()) => Ok(true),
            Err(e) => {
                failure = Some(e);
                Ok(false)
            }
        }
    });
    if let Some(e) = failure {
        return Err(e);
    }
    res.map_err(|e| seven_err(&e.to_string(), pw))?;
    Ok(sink)
}

/// With a password given, sevenz reports a wrong one as `MaybeBadPassword(..)`.
fn seven_err(e: &str, pw: Option<&str>) -> String {
    match pw_err(e.to_string(), pw) {
        m if m == NEED_PASSWORD || m == BAD_PASSWORD => m,
        _ => format!("Not a valid 7z archive: {}", e),
    }
}

fn extract_rar<'a>(archive: &Path, dest: &Path, ctl: &'a Ctl<'a>, pw: Option<&str>) -> Result<Sink<'a>, String> {
    use unrar::error::Code;
    let rar_err = |e: unrar::error::UnrarError| match e.code {
        Code::MissingPassword => NEED_PASSWORD.to_string(),
        Code::BadPassword => BAD_PASSWORD.to_string(),
        _ => format!("RAR: {}", e),
    };
    let open = || match pw {
        Some(p) => unrar::Archive::with_password(archive, p),
        None => unrar::Archive::new(archive),
    };
    let mut total = 0u64;
    for e in open().as_first_part().open_for_listing().map_err(rar_err)? {
        let e = e.map_err(rar_err)?;
        if e.is_encrypted() && pw.is_none() {
            return Err(NEED_PASSWORD.into());
        }
        total += e.unpacked_size;
    }
    let mut sink = Sink::new(dest, total, ctl)?;
    let mut cur = open().as_first_part().open_for_processing().map_err(rar_err)?;
    while let Some(h) = cur.read_header().map_err(rar_err)? {
        let entry = h.entry();
        let name = entry.filename.to_string_lossy().to_string();
        if entry.is_directory() {
            sink.dir(&name)?;
            cur = h.skip().map_err(rar_err)?;
            continue;
        }
        sink.count_entry()?;
        let Some(p) = sink.target(&name) else {
            cur = h.skip().map_err(rar_err)?;
            continue;
        };
        sink.check_parent(&p)?;
        if sink.written + entry.unpacked_size > MAX_TOTAL_BYTES {
            return Err("Stopped: the archive expands to more than 50 GB (possible archive bomb).".into());
        }
        let p = if p.exists() {
            let n = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            unique_path(p.parent().unwrap_or(dest), &n)
        } else {
            p
        };
        // unrar writes the file itself; the target is our checked, unique path.
        let size = entry.unpacked_size;
        cur = h.extract_to(&p).map_err(rar_err)?;
        sink.written += size;
        sink.emit(&name, false);
    }
    Ok(sink)
}

fn extract_stream<'a>(archive: &Path, kind: Kind, dest: &Path, size: u64, ctl: &'a Ctl<'a>) -> Result<Sink<'a>, String> {
    let pos = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let input = CountingReader { inner: BufReader::new(File::open(archive).map_err(|e| e.to_string())?), pos: pos.clone() };
    let reader: Box<dyn Read> = match kind {
        Kind::Tar => Box::new(input),
        Kind::TarGz | Kind::Gz => Box::new(flate2::read::MultiGzDecoder::new(input)),
        Kind::TarBz2 | Kind::Bz2 => Box::new(bzip2::read::MultiBzDecoder::new(input)),
        Kind::TarXz | Kind::Xz => Box::new(lzma_rust2::XzReader::new(input, true)),
        _ => unreachable!(),
    };
    // Progress for streams: compressed bytes read vs. archive size.
    let progress = |_: u64, _: u64, name: &str| (ctl.progress)(pos.load(Ordering::Relaxed), size, name);
    let ctl2 = Ctl { cancel: ctl.cancel, progress: &progress };
    // SAFETY of lifetimes: ctl2 lives for this call only, so finish the sink here
    // and return a fresh one carrying the counters.
    let (written, entries, skipped) = {
        let mut sink = Sink::new(dest, 0, &ctl2)?;
        if matches!(kind, Kind::Gz | Kind::Bz2 | Kind::Xz) {
            let mut r = reader;
            let name = base_name(archive);
            sink.file(&name, &mut r, None)?;
        } else {
            let mut t = tar::Archive::new(reader);
            for e in t.entries().map_err(|e| format!("Not a valid TAR: {}", e))? {
                let mut e = e.map_err(|e| format!("TAR: {}", e))?;
                let name = String::from_utf8_lossy(&e.path_bytes()).to_string();
                let et = e.header().entry_type();
                if et.is_dir() {
                    sink.dir(&name)?;
                } else if et.is_file() || et == tar::EntryType::Continuous {
                    let t = e.header().mtime().ok().map(|s| std::time::UNIX_EPOCH + Duration::from_secs(s));
                    sink.file(&name, &mut e, t)?;
                } else if et.is_pax_global_extensions() || et.is_pax_local_extensions() || et.is_gnu_longname() {
                    // metadata records, handled by the tar crate
                } else {
                    sink.skipped.push(name); // symlinks, hard links, devices
                }
            }
        }
        sink.emit("", true);
        (sink.written, sink.entries, std::mem::take(&mut sink.skipped))
    };
    let mut out = Sink::new(dest, written, ctl)?;
    out.written = written;
    out.entries = entries;
    out.skipped = skipped;
    Ok(out)
}

// ── List (viewer) ───────────────────────────────────────────────────────────

#[derive(Serialize, Debug)]
pub struct ArchiveEntry {
    pub name: String,
    pub size: u64,
    pub is_dir: bool,
}

#[derive(Serialize, Debug)]
pub struct Listing {
    pub entries: Vec<ArchiveEntry>,
    pub truncated: bool,
}

pub fn list(archive: &Path) -> Result<Listing, String> {
    list_inner(archive).map_err(|e| {
        if e == NEED_PASSWORD || e.to_lowercase().contains("password") { "This archive's file names are password-protected. Extract it to enter the password.".into() } else { e }
    })
}

fn list_inner(archive: &Path) -> Result<Listing, String> {
    let kind = kind_of(archive).ok_or("Not a supported archive")?;
    let mut entries = Vec::new();
    let mut truncated = false;
    let mut push = |name: String, size: u64, is_dir: bool| -> bool {
        if entries.len() >= LIST_LIMIT {
            truncated = true;
            return false;
        }
        entries.push(ArchiveEntry { name, size, is_dir });
        true
    };
    match kind {
        Kind::Zip => {
            let mut z = zip::ZipArchive::new(BufReader::new(File::open(archive).map_err(|e| e.to_string())?)).map_err(|e| format!("Not a valid ZIP: {}", e))?;
            for i in 0..z.len() {
                let f = z.by_index_raw(i).map_err(|e| e.to_string())?;
                let name = f.name().map(|n| n.to_string()).unwrap_or_else(|_| String::from_utf8_lossy(f.name_raw()).to_string());
                if !push(name, f.size(), f.is_dir()) {
                    break;
                }
            }
        }
        Kind::SevenZ => {
            let a = sevenz_rust2::Archive::open(archive).map_err(|e| seven_err(&e.to_string(), None))?;
            for f in &a.files {
                if !push(f.name.clone(), f.size, f.is_directory) {
                    break;
                }
            }
        }
        Kind::Rar => {
            let it = unrar::Archive::new(archive).as_first_part().open_for_listing().map_err(|e| format!("RAR: {}", e))?;
            for e in it {
                let e = e.map_err(|e| format!("RAR: {}", e))?;
                if !push(e.filename.to_string_lossy().to_string(), e.unpacked_size, e.is_directory()) {
                    break;
                }
            }
        }
        Kind::Gz | Kind::Bz2 | Kind::Xz => {
            push(base_name(archive), 0, false);
        }
        _ => {
            let input = BufReader::new(File::open(archive).map_err(|e| e.to_string())?);
            let reader: Box<dyn Read> = match kind {
                Kind::Tar => Box::new(input),
                Kind::TarGz => Box::new(flate2::read::MultiGzDecoder::new(input)),
                Kind::TarBz2 => Box::new(bzip2::read::MultiBzDecoder::new(input)),
                _ => Box::new(lzma_rust2::XzReader::new(input, true)),
            };
            let mut t = tar::Archive::new(reader);
            for e in t.entries().map_err(|e| format!("Not a valid TAR: {}", e))? {
                let e = e.map_err(|e| format!("TAR: {}", e))?;
                let name = String::from_utf8_lossy(&e.path_bytes()).to_string();
                let dir = e.header().entry_type().is_dir();
                if !push(name, e.header().size().unwrap_or(0), dir) {
                    break;
                }
            }
        }
    }
    Ok(Listing { entries, truncated })
}

// ── Compress ────────────────────────────────────────────────────────────────

/// Create a ZIP at `out` from `paths` (files and folders). Names inside the
/// ZIP are relative to each item's parent folder.
pub fn compress_zip(paths: &[PathBuf], out: &Path, ctl: &Ctl) -> Result<u64, String> {
    use zip::write::SimpleFileOptions;
    let mut files: Vec<(PathBuf, String, bool)> = Vec::new();
    let mut total = 0u64;
    for p in paths {
        let base = p.parent().unwrap_or(Path::new(""));
        for e in walkdir::WalkDir::new(p).follow_links(false) {
            let e = e.map_err(|e| e.to_string())?;
            if e.path_is_symlink() {
                continue;
            }
            let rel = e.path().strip_prefix(base).map_err(|e| e.to_string())?;
            let name = rel.to_string_lossy().replace('\\', "/");
            let is_dir = e.file_type().is_dir();
            if !is_dir {
                total += e.metadata().map(|m| m.len()).unwrap_or(0);
            }
            files.push((e.path().to_path_buf(), name, is_dir));
        }
    }
    let file = File::create_new(out).map_err(|e| format!("{}: {}", out.display(), e))?;
    let result = (|| -> Result<u64, String> {
        let mut z = zip::ZipWriter::new(io::BufWriter::new(file));
        let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(total > u32::MAX as u64);
        let mut done = 0u64;
        let mut last = Instant::now();
        let mut buf = vec![0u8; 256 * 1024];
        for (path, name, is_dir) in &files {
            if ctl.cancel.load(Ordering::Relaxed) {
                return Err(CANCELLED.into());
            }
            if *is_dir {
                z.add_directory(name.as_str(), opts).map_err(|e| e.to_string())?;
                continue;
            }
            let mut opts_f = opts;
            if let Ok(t) = fs::metadata(path).and_then(|m| m.modified()) {
                use chrono::{Datelike, Timelike};
                let dt: chrono::DateTime<chrono::Local> = t.into();
                if let Ok(zdt) =
                    zip::DateTime::from_date_and_time(dt.year().clamp(1980, 2107) as u16, dt.month() as u8, dt.day() as u8, dt.hour() as u8, dt.minute() as u8, dt.second() as u8)
                {
                    opts_f = opts_f.last_modified_time(zdt);
                }
            }
            z.start_file(name.as_str(), opts_f).map_err(|e| e.to_string())?;
            let mut f = File::open(path).map_err(|e| format!("{}: {}", path.display(), e))?;
            loop {
                let n = f.read(&mut buf).map_err(|e| e.to_string())?;
                if n == 0 {
                    break;
                }
                z.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                done += n as u64;
                if ctl.cancel.load(Ordering::Relaxed) {
                    return Err(CANCELLED.into());
                }
                if last.elapsed() >= Duration::from_millis(120) {
                    last = Instant::now();
                    (ctl.progress)(done, total, name);
                }
            }
        }
        z.finish().map_err(|e| e.to_string())?.flush().map_err(|e| e.to_string())?;
        (ctl.progress)(total, total, "");
        Ok(done)
    })();
    if result.is_err() {
        let _ = fs::remove_file(out);
    }
    result
}

/// True if `r` (a seekable file) starts like a ZIP. Used by tests.
#[allow(dead_code)]
fn looks_like_zip<R: Read + Seek>(r: &mut R) -> bool {
    let mut sig = [0u8; 4];
    r.read_exact(&mut sig).is_ok() && sig == [b'P', b'K', 3, 4]
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::write::SimpleFileOptions;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("p6-arch-{}-{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn ctl_run<T>(f: impl FnOnce(&Ctl) -> T) -> T {
        let cancel = AtomicBool::new(false);
        let progress = |_: u64, _: u64, _: &str| {};
        f(&Ctl { cancel: &cancel, progress: &progress })
    }

    fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let mut z = zip::ZipWriter::new(File::create(path).unwrap());
        for (n, data) in entries {
            z.start_file(*n, SimpleFileOptions::default()).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn safe_rel_rejects_escapes() {
        assert!(safe_rel("../evil.txt").is_none());
        assert!(safe_rel("a/../../evil.txt").is_none());
        assert!(safe_rel("/etc/passwd").is_none());
        assert!(safe_rel("\\Windows\\x.dll").is_none());
        assert!(safe_rel("C:/Windows/x.dll").is_none());
        assert!(safe_rel("c:evil").is_none());
        assert!(safe_rel("").is_none());
        assert!(safe_rel("./././").is_none());
        assert_eq!(safe_rel("a/./b.txt").unwrap(), Path::new("a").join("b.txt"));
        assert_eq!(safe_rel("dir\\sub\\f.txt").unwrap(), Path::new("dir").join("sub").join("f.txt"));
    }

    #[cfg(windows)]
    #[test]
    fn safe_rel_windows_names() {
        assert_eq!(safe_rel("con.txt").unwrap(), Path::new("_con.txt"));
        assert_eq!(safe_rel("x/a:b.txt").unwrap(), Path::new("x").join("a_b.txt"));
        assert_eq!(safe_rel("trail. . ").unwrap(), Path::new("trail"));
    }

    #[test]
    fn zip_slip_is_blocked_and_safe_files_extract() {
        let d = tmp("slip");
        let z = d.join("evil.zip");
        make_zip(&z, &[("../escape.txt", b"bad"), ("ok/inner.txt", b"good"), ("/abs.txt", b"bad")]);
        let out = d.join("out");
        let r = ctl_run(|c| extract(&z, &out, c, None)).unwrap();
        assert!(!d.join("escape.txt").exists());
        assert_eq!(fs::read(out.join("ok").join("inner.txt")).unwrap(), b"good");
        assert_eq!(r.skipped.len(), 2);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn extract_never_overwrites() {
        let d = tmp("noover");
        let z = d.join("a.zip");
        make_zip(&z, &[("f.txt", b"new")]);
        let out = d.join("out");
        fs::create_dir_all(&out).unwrap();
        fs::write(out.join("f.txt"), b"old").unwrap();
        ctl_run(|c| extract(&z, &out, c, None)).unwrap();
        assert_eq!(fs::read(out.join("f.txt")).unwrap(), b"old");
        assert_eq!(fs::read(out.join("f (2).txt")).unwrap(), b"new");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn cancel_stops_extraction() {
        let d = tmp("cancel");
        let z = d.join("a.zip");
        make_zip(&z, &[("a.txt", b"1"), ("b.txt", b"2")]);
        let cancel = AtomicBool::new(true);
        let progress = |_: u64, _: u64, _: &str| {};
        let r = extract(&z, &d.join("out"), &Ctl { cancel: &cancel, progress: &progress }, None);
        assert_eq!(r.unwrap_err(), CANCELLED);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn tar_gz_roundtrip_skips_symlink_and_dotdot() {
        let d = tmp("tgz");
        let path = d.join("a.tar.gz");
        {
            let gz = flate2::write::GzEncoder::new(File::create(&path).unwrap(), flate2::Compression::fast());
            let mut t = tar::Builder::new(gz);
            let mut h = tar::Header::new_gnu();
            h.set_size(5);
            h.set_mode(0o644);
            h.set_cksum();
            t.append_data(&mut h, "dir/hello.txt", &b"hello"[..]).unwrap();
            // A "../" entry written raw (the builder refuses it via append_data).
            let mut h2 = tar::Header::new_old();
            h2.as_old_mut().name[..9].copy_from_slice(b"../x.txt\0");
            h2.set_size(1);
            h2.set_mode(0o644);
            h2.set_cksum();
            t.append(&h2, &b"x"[..]).unwrap();
            let mut l = tar::Header::new_gnu();
            l.set_entry_type(tar::EntryType::Symlink);
            l.set_size(0);
            t.append_link(&mut l, "link", "/etc/passwd").unwrap();
            t.into_inner().unwrap().finish().unwrap();
        }
        let out = d.join("out");
        let r = ctl_run(|c| extract(&path, &out, c, None)).unwrap();
        assert_eq!(fs::read(out.join("dir").join("hello.txt")).unwrap(), b"hello");
        assert!(!d.join("x.txt").exists());
        assert!(!out.join("link").exists());
        assert_eq!(r.skipped.len(), 2);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn seven_z_roundtrip() {
        let d = tmp("7z");
        let src = d.join("src");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("sub").join("a.txt"), b"seven").unwrap();
        let path = d.join("a.7z");
        sevenz_rust2::compress_to_path(&src, &path).unwrap();
        let out = d.join("out");
        ctl_run(|c| extract(&path, &out, c, None)).unwrap();
        assert_eq!(fs::read(out.join("sub").join("a.txt")).unwrap(), b"seven");
        let l = list(&path).unwrap();
        assert!(l.entries.iter().any(|e| e.name.ends_with("a.txt") && e.size == 5));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn compress_then_extract() {
        let d = tmp("zipme");
        let src = d.join("folder");
        fs::create_dir_all(src.join("inner")).unwrap();
        fs::write(src.join("inner").join("x.txt"), b"xyz").unwrap();
        fs::write(d.join("single.txt"), b"one").unwrap();
        let out = d.join("out.zip");
        ctl_run(|c| compress_zip(&[src.clone(), d.join("single.txt")], &out, c)).unwrap();
        assert!(looks_like_zip(&mut File::open(&out).unwrap()));
        let ex = d.join("ex");
        ctl_run(|c| extract(&out, &ex, c, None)).unwrap();
        assert_eq!(fs::read(ex.join("folder").join("inner").join("x.txt")).unwrap(), b"xyz");
        assert_eq!(fs::read(ex.join("single.txt")).unwrap(), b"one");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn kinds_and_base_names() {
        assert_eq!(kind_of(Path::new("A.TAR.GZ")), Some(Kind::TarGz));
        assert_eq!(kind_of(Path::new("x.rar")), Some(Kind::Rar));
        assert_eq!(kind_of(Path::new("x.txt")), None);
        assert_eq!(base_name(Path::new("Report.2024.tar.gz")), "Report.2024");
        assert_eq!(base_name(Path::new("a.zip")), "a");
    }

    #[test]
    fn password_zip_asks_rejects_and_extracts() {
        let d = tmp("pw");
        let z = d.join("secret.zip");
        {
            let mut w = zip::ZipWriter::new(File::create(&z).unwrap());
            let o = SimpleFileOptions::default().with_aes_encryption(zip::AesMode::Aes256, "open sesame");
            w.start_file("a.txt", o).unwrap();
            w.write_all(b"hello").unwrap();
            w.start_file("big.txt", o).unwrap();
            w.write_all(&[b'x'; 5000]).unwrap();
            w.finish().unwrap();
        }
        let out = d.join("out");
        assert_eq!(ctl_run(|c| extract(&z, &out, c, None)).unwrap_err(), NEED_PASSWORD);
        let bad = d.join("bad");
        assert_eq!(ctl_run(|c| extract(&z, &bad, c, Some("wrong"))).unwrap_err(), BAD_PASSWORD);
        assert!(!bad.join("a.txt").exists() && !bad.join("big.txt").exists(), "a wrong password writes nothing");
        let good = d.join("good");
        let r = ctl_run(|c| extract(&z, &good, c, Some("open sesame"))).unwrap();
        assert_eq!(r.files, 2);
        assert_eq!(fs::read(good.join("a.txt")).unwrap(), b"hello");
        assert_eq!(pw_err("Invalid checksum".into(), Some("x")), BAD_PASSWORD);
        assert_eq!(pw_err("Invalid checksum".into(), None), "Invalid checksum");
        assert_eq!(seven_err("MaybeBadPassword(ChecksumVerificationFailed)", Some("x")), BAD_PASSWORD);
        assert_eq!(seven_err("PasswordRequired", None), NEED_PASSWORD);
        let _ = fs::remove_dir_all(&d);
    }
}
