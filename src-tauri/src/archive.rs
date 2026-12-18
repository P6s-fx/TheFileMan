//! Archives: list, extract and create. See docs/02-FEATURES.md A9 and
//! docs/05-SECURITY.md S7 ("zip slip", zip bombs).
//!
//! Every format goes through `Sink`, which owns all writes: entry names are
//! sanitised to relative paths inside the destination, nothing is overwritten,
//! symlinks are never created, and the real number of bytes written is capped.

use crate::fsops::unique_path;
use parking_lot::Mutex;
use serde::Serialize;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Seek, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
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
    TarZst,
    Gz,
    Bz2,
    Xz,
    Zst,
    /// ISO 9660 disc image (read-only).
    Iso,
}

/// Archive type from the file name (case-insensitive).
pub fn kind_of(path: &Path) -> Option<Kind> {
    let n = path.file_name()?.to_string_lossy().to_lowercase();
    // Split archives (7-Zip style byte splits): only the first part opens.
    if let Some(stem) = n.strip_suffix(".001") {
        return if stem.ends_with(".zip") {
            Some(Kind::Zip)
        } else if stem.ends_with(".7z") {
            Some(Kind::SevenZ)
        } else {
            None
        };
    }
    let k = if n.ends_with(".tar.zst") || n.ends_with(".tzst") {
        Kind::TarZst
    } else if n.ends_with(".tar.gz") || n.ends_with(".tgz") {
        Kind::TarGz
    } else if n.ends_with(".tar.bz2") || n.ends_with(".tbz2") || n.ends_with(".tbz") {
        Kind::TarBz2
    } else if n.ends_with(".tar.xz") || n.ends_with(".txz") {
        Kind::TarXz
    } else if n.ends_with(".tar") || n.ends_with(".cbt") {
        Kind::Tar
    } else if n.ends_with(".zip") || n.ends_with(".jar") || n.ends_with(".apk") || n.ends_with(".nupkg") || n.ends_with(".cbz") {
        Kind::Zip
    } else if n.ends_with(".7z") || n.ends_with(".cb7") {
        Kind::SevenZ
    } else if n.ends_with(".rar") || n.ends_with(".cbr") {
        Kind::Rar
    } else if n.ends_with(".iso") {
        Kind::Iso
    } else if n.ends_with(".zst") {
        Kind::Zst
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
    for suf in [
        ".zip.001", ".7z.001", ".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst", ".tgz", ".tbz2", ".tbz", ".txz", ".tzst", ".tar", ".zip", ".7z", ".rar", ".gz", ".bz2", ".xz", ".zst",
        ".jar", ".apk", ".nupkg", ".cbz", ".cbr", ".cb7", ".cbt", ".iso",
    ] {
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
    sel: Option<&'a Sel>,
}

impl<'a> Sink<'a> {
    fn new(dest: &Path, total_hint: u64, ctl: &'a Ctl<'a>) -> Result<Self, String> {
        fs::create_dir_all(dest).map_err(|e| e.to_string())?;
        let dest_canon = dest.canonicalize().map_err(|e| e.to_string())?;
        Ok(Sink {
            dest: dest.to_path_buf(),
            dest_canon,
            written: 0,
            entries: 0,
            total_hint,
            last_emit: Instant::now() - Duration::from_secs(1),
            ctl,
            skipped: Vec::new(),
            sel: None,
        })
    }

    /// The name to write an entry under, or `None` when a selection leaves it out.
    fn wants(&self, raw: &str) -> Option<String> {
        match self.sel {
            None => Some(raw.to_string()),
            Some(s) => s.map(raw),
        }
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
        let Some(name) = self.wants(raw_name) else { return Ok(()) };
        let raw_name = name.as_str();
        self.count_entry()?;
        if let Some(p) = self.target(raw_name) {
            self.check_parent(&p.join("x"))?;
        }
        Ok(())
    }

    /// Write one file from `r`. Returns the path written (or None if skipped).
    fn file(&mut self, raw_name: &str, r: &mut dyn Read, mtime: Option<std::time::SystemTime>) -> Result<Option<PathBuf>, String> {
        let Some(name) = self.wants(raw_name) else { return Ok(None) };
        let raw_name = name.as_str();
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
#[cfg(test)]
pub fn extract(archive: &Path, dest: &Path, ctl: &Ctl, password: Option<&str>) -> Result<ExtractResult, String> {
    extract_sel(archive, dest, ctl, password, None)
}

/// Like `extract`, but only the entries `sel` picks, renamed as it says.
pub fn extract_sel(archive: &Path, dest: &Path, ctl: &Ctl, password: Option<&str>, sel: Option<&Sel>) -> Result<ExtractResult, String> {
    let kind = kind_of(archive).ok_or("Not a supported archive")?;
    let size = fs::metadata(archive).map_err(|e| e.to_string())?.len();
    let pw = password.filter(|p| !p.is_empty());
    let sink = match kind {
        Kind::Zip => extract_zip(archive, dest, ctl, pw, sel),
        Kind::SevenZ => extract_7z(archive, dest, ctl, pw, sel),
        Kind::Rar => extract_rar(archive, dest, ctl, pw, sel),
        Kind::Iso => extract_iso(archive, dest, ctl, sel),
        _ => extract_stream(archive, kind, dest, size, ctl, sel),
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

fn open_zip(archive: &Path) -> Result<zip::ZipArchive<BufReader<Input>>, String> {
    zip::ZipArchive::new(BufReader::new(Input::open(archive).map_err(|e| e.to_string())?)).map_err(|e| format!("Not a valid ZIP: {}", e))
}

fn extract_zip<'a>(archive: &Path, dest: &Path, ctl: &'a Ctl<'a>, pw: Option<&str>, sel: Option<&'a Sel>) -> Result<Sink<'a>, String> {
    let mut z = open_zip(archive)?;
    let picked =
        |z: &mut zip::ZipArchive<_>, i: usize| -> bool { sel.is_none_or(|s| z.by_index_raw(i).ok().and_then(|f| f.name().ok().map(|n| s.map(&n).is_some())).unwrap_or(false)) };
    let mut total = 0u64;
    for i in 0..z.len() {
        if picked(&mut z, i) {
            total += z.by_index_raw(i).map(|f| f.size()).unwrap_or(0);
        }
    }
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
    sink.sel = sel;
    for i in 0..z.len() {
        if !picked(&mut z, i) {
            continue;
        }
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

fn extract_7z<'a>(archive: &Path, dest: &Path, ctl: &'a Ctl<'a>, pw: Option<&str>, sel: Option<&'a Sel>) -> Result<Sink<'a>, String> {
    use sevenz_rust2::{ArchiveReader, EntryDecision, Password};
    let password = pw.map(Password::from).unwrap_or_else(Password::empty);
    let input = BufReader::new(Input::open(archive).map_err(|e| e.to_string())?);
    let mut r = ArchiveReader::new(input, password).map_err(|e| seven_err(&e.to_string(), pw))?;
    let wanted = |name: &str| sel.is_none_or(|s| s.map(name).is_some());
    let total: u64 = r.archive().files.iter().filter(|f| wanted(&f.name)).map(|f| f.size).sum();
    // With a selection, stop once its last entry is written (no need to decode the rest).
    let mut left = r.archive().files.iter().filter(|f| !f.is_anti_item && wanted(&f.name)).count();
    let mut sink = Sink::new(dest, total, ctl)?;
    sink.sel = sel;
    let mut failure: Option<String> = None;
    let res = r.for_each_entries_with_decision(|entry, reader| {
        if sel.is_some() && left == 0 {
            return Ok(EntryDecision::Stop);
        }
        if !entry.is_anti_item && wanted(&entry.name) {
            left = left.saturating_sub(1);
        }
        let step = if entry.is_anti_item {
            Ok(())
        } else if entry.is_directory {
            sink.dir(&entry.name)
        } else {
            let t = if entry.has_last_modified_date { Some(std::time::SystemTime::from(entry.last_modified_date)) } else { None };
            sink.file(&entry.name, reader, t).map(|_| ())
        };
        match step {
            Ok(()) => Ok(EntryDecision::Continue),
            Err(e) => {
                failure = Some(e);
                Ok(EntryDecision::Stop)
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

fn extract_rar<'a>(archive: &Path, dest: &Path, ctl: &'a Ctl<'a>, pw: Option<&str>, sel: Option<&'a Sel>) -> Result<Sink<'a>, String> {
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
        let name = e.filename.to_string_lossy();
        if sel.is_some_and(|s| s.map(&name).is_none()) {
            continue;
        }
        if e.is_encrypted() && pw.is_none() {
            return Err(NEED_PASSWORD.into());
        }
        total += e.unpacked_size;
    }
    let mut sink = Sink::new(dest, total, ctl)?;
    sink.sel = sel;
    let mut cur = open().as_first_part().open_for_processing().map_err(rar_err)?;
    while let Some(h) = cur.read_header().map_err(rar_err)? {
        let entry = h.entry();
        let raw = entry.filename.to_string_lossy().to_string();
        let Some(name) = sink.wants(&raw) else {
            cur = h.skip().map_err(rar_err)?;
            continue;
        };
        if entry.is_directory() {
            sink.dir(&raw)?;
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

/// The decompressed bytes of a stream format (tar family and single-file .gz/.bz2/.xz/.zst).
fn decoder<'r>(input: impl Read + 'r, kind: Kind) -> Result<Box<dyn Read + 'r>, String> {
    Ok(match kind {
        Kind::Tar => Box::new(input),
        Kind::TarGz | Kind::Gz => Box::new(flate2::read::MultiGzDecoder::new(input)),
        Kind::TarBz2 | Kind::Bz2 => Box::new(bzip2::read::MultiBzDecoder::new(input)),
        Kind::TarXz | Kind::Xz => Box::new(lzma_rust2::XzReader::new(input, true)),
        Kind::TarZst | Kind::Zst => Box::new(zstd::stream::read::Decoder::new(input).map_err(|e| format!("Not valid zstd data: {e}"))?),
        _ => return Err("Not a stream archive".into()),
    })
}

fn extract_iso<'a>(archive: &Path, dest: &Path, ctl: &'a Ctl<'a>, sel: Option<&'a Sel>) -> Result<Sink<'a>, String> {
    let list = crate::iso::read(archive)?;
    let wanted = |p: &str| sel.is_none_or(|s| s.map(p).is_some());
    let total = list.iter().filter(|e| wanted(&e.path)).map(|e| e.size).sum();
    let mut sink = Sink::new(dest, total, ctl)?;
    sink.sel = sel;
    for e in &list {
        if !wanted(&e.path) {
            continue;
        }
        if e.is_dir {
            sink.dir(&e.path)?;
        } else {
            let mut r = crate::iso::EntryReader::new(archive, e).map_err(|err| err.to_string())?;
            sink.file(&e.path, &mut r, e.mtime)?;
        }
    }
    Ok(sink)
}

fn extract_stream<'a>(archive: &Path, kind: Kind, dest: &Path, size: u64, ctl: &'a Ctl<'a>, sel: Option<&'a Sel>) -> Result<Sink<'a>, String> {
    let pos = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let input = CountingReader { inner: BufReader::new(File::open(archive).map_err(|e| e.to_string())?), pos: pos.clone() };
    let reader = decoder(input, kind)?;
    // Progress for streams: compressed bytes read vs. archive size.
    let progress = |_: u64, _: u64, name: &str| (ctl.progress)(pos.load(Ordering::Relaxed), size, name);
    let ctl2 = Ctl { cancel: ctl.cancel, progress: &progress };
    // SAFETY of lifetimes: ctl2 lives for this call only, so finish the sink here
    // and return a fresh one carrying the counters.
    let (written, entries, skipped) = {
        let mut sink = Sink::new(dest, 0, &ctl2)?;
        sink.sel = sel;
        if matches!(kind, Kind::Gz | Kind::Bz2 | Kind::Xz | Kind::Zst) {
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

// ── Input: one file, or the parts of a split archive ───────────────────────

/// The bytes of an archive. For `name.7z.001` / `name.zip.001`, the parts
/// `.001`, `.002`, … are read as one stream (7-Zip style byte splits).
pub struct Input {
    /// (file, start offset in the whole, length)
    parts: Vec<(File, u64, u64)>,
    pos: u64,
    len: u64,
    /// Part index and file offset the last read left off at (saves a seek).
    at: Option<(usize, u64)>,
}

impl Input {
    pub fn open(path: &Path) -> io::Result<Input> {
        let mut paths = vec![path.to_path_buf()];
        let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        if name.ends_with(".001") {
            let stem = &name[..name.len() - 4];
            let dir = path.parent().unwrap_or(Path::new(""));
            for i in 2..=9999 {
                let p = dir.join(format!("{stem}.{i:03}"));
                if !p.is_file() {
                    break;
                }
                paths.push(p);
            }
        }
        let mut parts = Vec::with_capacity(paths.len());
        let mut start = 0;
        for p in paths {
            let f = File::open(&p)?;
            let len = f.metadata()?.len();
            parts.push((f, start, len));
            start += len;
        }
        Ok(Input { parts, pos: 0, len: start, at: None })
    }
}

impl Read for Input {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.len || buf.is_empty() {
            return Ok(0);
        }
        let i = self.parts.partition_point(|(_, start, _)| *start <= self.pos) - 1;
        let (f, start, len) = &mut self.parts[i];
        let off = self.pos - *start;
        if self.at != Some((i, off)) {
            f.seek(io::SeekFrom::Start(off))?;
        }
        let want = buf.len().min((*len - off) as usize);
        let n = f.read(&mut buf[..want])?;
        self.pos += n as u64;
        self.at = Some((i, off + n as u64));
        Ok(n)
    }
}

impl Seek for Input {
    fn seek(&mut self, to: io::SeekFrom) -> io::Result<u64> {
        let p = match to {
            io::SeekFrom::Start(p) => p as i128,
            io::SeekFrom::End(d) => self.len as i128 + d as i128,
            io::SeekFrom::Current(d) => self.pos as i128 + d as i128,
        };
        if p < 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "seek before start"));
        }
        self.pos = p as u64;
        Ok(self.pos)
    }
}

// ── Selection: extract some entries, renamed ────────────────────────────────

/// Picks entries for `extract_sel`: those at or under one of `items`
/// (normalised inner paths), with `strip` taken off the front and the first
/// remaining part renamed through `tops` (used to avoid merging into an
/// existing folder).
#[derive(Default, Debug, Clone)]
pub struct Sel {
    pub items: Vec<String>,
    /// "" or a folder path ending in '/'.
    pub strip: String,
    pub tops: HashMap<String, String>,
}

impl Sel {
    pub fn map(&self, raw: &str) -> Option<String> {
        let n = norm(raw)?;
        if !self.items.iter().any(|i| n == *i || (n.len() > i.len() && n.starts_with(i.as_str()) && n.as_bytes()[i.len()] == b'/')) {
            return None;
        }
        let rest = n.strip_prefix(self.strip.as_str())?;
        if rest.is_empty() {
            return None;
        }
        let (top, tail) = match rest.split_once('/') {
            Some((a, b)) => (a, Some(b)),
            None => (rest, None),
        };
        let top = self.tops.get(top).map(String::as_str).unwrap_or(top);
        Some(match tail {
            Some(t) => format!("{top}/{t}"),
            None => top.to_string(),
        })
    }
}

/// An entry name as a clean inner path: `/`-separated, no `.` parts, no
/// leading or trailing slash. `None` for names that escape (`..`) or are empty.
pub fn norm(name: &str) -> Option<String> {
    let mut out = String::with_capacity(name.len());
    for part in name.split(['/', '\\']) {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return None;
        }
        if !out.is_empty() {
            out.push('/');
        }
        out.push_str(part);
    }
    (!out.is_empty()).then_some(out)
}

// ── Tree: the listing, as folders ───────────────────────────────────────────

#[derive(Clone, Debug)]
pub struct Node {
    /// Inner path, `/`-separated.
    pub path: String,
    pub size: u64,
    /// Modified, ms since the Unix epoch (0 = unknown).
    pub mtime: i64,
    pub is_dir: bool,
}

impl Node {
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

pub struct Tree {
    pub nodes: Vec<Node>,
    kids: HashMap<String, Vec<usize>>,
    by_path: HashMap<String, usize>,
}

impl Tree {
    fn build(raw: Vec<Node>) -> Tree {
        let mut nodes: Vec<Node> = Vec::with_capacity(raw.len());
        let mut by_path: HashMap<String, usize> = HashMap::with_capacity(raw.len());
        for n in raw {
            let Some(path) = norm(&n.path) else { continue };
            // Folders that only appear as part of a longer name.
            let mut cut = 0;
            while let Some(i) = path[cut..].find('/') {
                let dir = &path[..cut + i];
                if !by_path.contains_key(dir) {
                    by_path.insert(dir.to_string(), nodes.len());
                    nodes.push(Node { path: dir.to_string(), size: 0, mtime: 0, is_dir: true });
                }
                cut += i + 1;
            }
            match by_path.get(&path) {
                // Listed twice (an explicit folder after an implied one, or a re-added tar entry): the last wins.
                Some(&i) => nodes[i] = Node { path, ..n },
                None => {
                    by_path.insert(path.clone(), nodes.len());
                    nodes.push(Node { path, ..n });
                }
            }
        }
        let mut kids: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, n) in nodes.iter().enumerate() {
            let parent = n.path.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
            kids.entry(parent.to_string()).or_default().push(i);
        }
        Tree { nodes, kids, by_path }
    }

    pub fn get(&self, path: &str) -> Option<&Node> {
        self.by_path.get(path).map(|&i| &self.nodes[i])
    }

    /// The items directly inside `dir` ("" = the top).
    pub fn children(&self, dir: &str) -> Vec<&Node> {
        self.kids.get(dir).map(|v| v.iter().map(|&i| &self.nodes[i]).collect()).unwrap_or_default()
    }

    /// Total size of the files at or under `path`.
    pub fn size_under(&self, path: &str) -> u64 {
        let pre = format!("{path}/");
        self.nodes.iter().filter(|n| !n.is_dir && (n.path == path || n.path.starts_with(&pre))).map(|n| n.size).sum()
    }
}

fn dos_ms(dos: u32) -> i64 {
    let (date, time) = ((dos >> 16) as u16, dos as u16);
    chrono::NaiveDate::from_ymd_opt(1980 + (date >> 9) as i32, ((date >> 5) & 15) as u32, (date & 31) as u32)
        .and_then(|d| d.and_hms_opt((time >> 11) as u32, ((time >> 5) & 63) as u32, ((time & 31) * 2) as u32))
        .and_then(|dt| dt.and_local_timezone(chrono::Local).single())
        .map(|t| t.timestamp_millis())
        .unwrap_or(0)
}

fn st_ms(t: std::time::SystemTime) -> i64 {
    t.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Every entry, as stored (names not yet normalised).
fn list_raw(archive: &Path) -> Result<Vec<Node>, String> {
    let kind = kind_of(archive).ok_or("Not a supported archive")?;
    let mut out: Vec<Node> = Vec::new();
    let too_many = || format!("Stopped: more than {} entries (possible archive bomb).", MAX_ENTRIES);
    match kind {
        Kind::Zip => {
            let mut z = open_zip(archive)?;
            for i in 0..z.len() {
                let f = z.by_index_raw(i).map_err(|e| e.to_string())?;
                let name = f.name().map(|n| n.to_string()).unwrap_or_else(|_| String::from_utf8_lossy(f.name_raw()).to_string());
                let mtime = zip_mtime(&f).map(st_ms).unwrap_or(0);
                out.push(Node { path: name, size: f.size(), mtime, is_dir: f.is_dir() });
            }
        }
        Kind::SevenZ => {
            let mut input = BufReader::new(Input::open(archive).map_err(|e| e.to_string())?);
            let a = sevenz_rust2::Archive::read(&mut input, &sevenz_rust2::Password::empty()).map_err(|e| seven_err(&e.to_string(), None))?;
            for f in a.files.iter().filter(|f| !f.is_anti_item) {
                let mtime = if f.has_last_modified_date { st_ms(std::time::SystemTime::from(f.last_modified_date)) } else { 0 };
                out.push(Node { path: f.name.clone(), size: f.size, mtime, is_dir: f.is_directory });
            }
        }
        Kind::Rar => {
            let it = unrar::Archive::new(archive).as_first_part().open_for_listing().map_err(|e| format!("RAR: {}", e))?;
            for e in it {
                let e = e.map_err(|e| format!("RAR: {}", e))?;
                out.push(Node { path: e.filename.to_string_lossy().to_string(), size: e.unpacked_size, mtime: dos_ms(e.file_time), is_dir: e.is_directory() });
                if out.len() as u64 > MAX_ENTRIES {
                    return Err(too_many());
                }
            }
        }
        Kind::Iso => {
            for e in crate::iso::read(archive)? {
                out.push(Node { path: e.path, size: e.size, mtime: e.mtime.map(st_ms).unwrap_or(0), is_dir: e.is_dir });
            }
        }
        Kind::Gz | Kind::Bz2 | Kind::Xz | Kind::Zst => {
            let mtime = fs::metadata(archive).and_then(|m| m.modified()).map(st_ms).unwrap_or(0);
            out.push(Node { path: base_name(archive), size: 0, mtime, is_dir: false });
        }
        _ => {
            let input = BufReader::new(File::open(archive).map_err(|e| e.to_string())?);
            let mut t = tar::Archive::new(decoder(input, kind)?);
            for e in t.entries().map_err(|e| format!("Not a valid TAR: {}", e))? {
                let e = e.map_err(|e| format!("TAR: {}", e))?;
                let et = e.header().entry_type();
                if !(et.is_dir() || et.is_file() || et == tar::EntryType::Continuous) {
                    continue; // links and devices are never extracted, so not listed
                }
                let mtime = e.header().mtime().map(|s| s as i64 * 1000).unwrap_or(0);
                out.push(Node { path: String::from_utf8_lossy(&e.path_bytes()).to_string(), size: e.header().size().unwrap_or(0), mtime, is_dir: et.is_dir() });
                if out.len() as u64 > MAX_ENTRIES {
                    return Err(too_many());
                }
            }
        }
    }
    if out.len() as u64 > MAX_ENTRIES {
        return Err(too_many());
    }
    Ok(out)
}

type Cached = (PathBuf, u64, Option<std::time::SystemTime>, Arc<Tree>);
static TREES: Mutex<Vec<Cached>> = Mutex::new(Vec::new());
const CACHED_TREES: usize = 6;

/// The archive's listing, cached while its size and time stay the same.
pub fn tree(archive: &Path) -> Result<Arc<Tree>, String> {
    let md = fs::metadata(archive).map_err(|e| crate::fsops::friendly(e, archive))?;
    let (len, mtime) = (md.len(), md.modified().ok());
    {
        let mut c = TREES.lock();
        if let Some(i) = c.iter().position(|(p, l, m, _)| p == archive && *l == len && *m == mtime) {
            let hit = c.remove(i);
            let t = hit.3.clone();
            c.insert(0, hit);
            return Ok(t);
        }
    }
    let raw = list_raw(archive).map_err(|e| {
        if e == NEED_PASSWORD || e.to_lowercase().contains("password") { "This archive's file names are password-protected. Extract it to enter the password.".into() } else { e }
    })?;
    let t = Arc::new(Tree::build(raw));
    let mut c = TREES.lock();
    c.retain(|(p, ..)| p != archive);
    c.insert(0, (archive.to_path_buf(), len, mtime, t.clone()));
    c.truncate(CACHED_TREES);
    Ok(t)
}

/// `C:\a\b.zip\x\y` → (`C:\a\b.zip`, "x/y"); `C:\a\b.zip` → (`C:\a\b.zip`, "").
/// `None` when no archive file is on the path (a real folder is found first).
pub fn split(path: &Path) -> Option<(PathBuf, String)> {
    let mut cur = path.to_path_buf();
    let mut rest: Vec<String> = Vec::new();
    loop {
        match fs::metadata(&cur) {
            Ok(m) if m.is_file() => {
                kind_of(&cur)?;
                rest.reverse();
                return Some((cur, rest.join("/")));
            }
            Ok(_) => return None,
            Err(_) => {}
        }
        rest.push(cur.file_name()?.to_string_lossy().to_string());
        cur = cur.parent()?.to_path_buf();
    }
}

/// The OS path of an inner item: the archive path, then the inner parts.
pub fn join(archive: &Path, inner: &str) -> PathBuf {
    let mut p = archive.to_path_buf();
    for part in inner.split('/').filter(|s| !s.is_empty()) {
        p.push(part);
    }
    p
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
    let t = tree(archive)?;
    let entries = t.nodes.iter().take(LIST_LIMIT).map(|n| ArchiveEntry { name: n.path.clone(), size: n.size, is_dir: n.is_dir }).collect();
    Ok(Listing { entries, truncated: t.nodes.len() > LIST_LIMIT })
}

// ── Temporary copies (Open, Preview, drag out) ──────────────────────────────

pub fn temp_root() -> PathBuf {
    crate::indexer::data_dir().join("tmp").join("arc")
}

/// Extract one item (file or folder) to P6's temporary folder and return its
/// path there. Reused while the archive is unchanged. `max` caps its size.
pub fn to_temp(archive: &Path, inner: &str, max: u64, ctl: &Ctl) -> Result<PathBuf, String> {
    let t = tree(archive)?;
    let node = t.get(inner).ok_or("This item is no longer in the archive.")?;
    let size = if node.is_dir { t.size_under(inner) } else { node.size };
    if size > max {
        return Err(format!("Too large to open from inside the archive ({} MB). Extract it first.", size / (1024 * 1024)));
    }
    let md = fs::metadata(archive).map_err(|e| e.to_string())?;
    let key = format!("{}|{}|{:?}", archive.display(), md.len(), md.modified().ok());
    let base = temp_root().join(format!("{:08x}", crc32fast::hash(key.as_bytes())));
    let rel = safe_rel(inner).ok_or("This item's name can't be used on this system.")?;
    let target = base.join(&rel);
    if target.exists() {
        return Ok(target);
    }
    // Extract into a fresh folder first, so a cancelled or failed copy is never reused.
    let stage = base.join(format!(".part-{}", std::process::id() as u128 * 1_000_000 + Instant::now().elapsed().as_nanos() % 1_000_000));
    let sel = Sel { items: vec![inner.to_string()], ..Default::default() };
    let res = extract_sel(archive, &stage, ctl, None, Some(&sel))
        .map_err(|e| if e == NEED_PASSWORD || e == BAD_PASSWORD { "This archive is password-protected: use Extract to enter the password.".to_string() } else { e });
    let out = res.and_then(|_| {
        let got = stage.join(&rel);
        if !got.exists() {
            return Err("This item could not be read from the archive.".into());
        }
        fs::create_dir_all(target.parent().unwrap_or(&base)).map_err(|e| e.to_string())?;
        match fs::rename(&got, &target) {
            Ok(()) => Ok(target.clone()),
            Err(_) if target.exists() => Ok(target.clone()), // another request got there first
            Err(e) => Err(e.to_string()),
        }
    });
    let _ = fs::remove_dir_all(&stage);
    out
}

// ── Smart "Extract here" ────────────────────────────────────────────────────

/// Where "Extract here" puts things (A13.5).
#[derive(Debug, PartialEq)]
pub enum Smart {
    /// Everything is inside this one top-level folder: extract it as itself.
    OneFolder(String),
    /// A single file: extract it next to the archive.
    OneFile,
    /// Several items: make a folder named after the archive.
    NewFolder,
}

pub fn smart_plan(archive: &Path) -> Smart {
    let Ok(t) = tree(archive) else { return Smart::NewFolder };
    let top = t.children("");
    match top.as_slice() {
        [one] if one.is_dir => Smart::OneFolder(one.path.clone()),
        [one] if !one.is_dir => Smart::OneFile,
        _ => Smart::NewFolder,
    }
}

// ── Compress ────────────────────────────────────────────────────────────────

/// Files and folders to pack: (path on disk, name inside, is folder), and the
/// total bytes. Names are relative to each item's parent folder, `/`-separated.
/// (path on disk, name inside, is folder).
type Packed = Vec<(PathBuf, String, bool)>;

fn collect(paths: &[PathBuf], under: &str) -> Result<(Packed, u64), String> {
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
            let name = format!("{under}{}", rel.to_string_lossy().replace('\\', "/"));
            let is_dir = e.file_type().is_dir();
            if !is_dir {
                total += e.metadata().map(|m| m.len()).unwrap_or(0);
            }
            files.push((e.path().to_path_buf(), name, is_dir));
            if files.len() as u64 > MAX_ENTRIES {
                return Err(format!("More than {} items.", MAX_ENTRIES));
            }
        }
    }
    Ok((files, total))
}

/// Reads a source file, reporting progress and stopping on Cancel.
struct Feed<'c, 'a, R> {
    inner: R,
    ctl: &'c Ctl<'a>,
    done: &'c mut u64,
    total: u64,
    name: &'c str,
    last: &'c mut Instant,
}

impl<R: Read> Read for Feed<'_, '_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.ctl.cancelled() {
            return Err(io::Error::other(CANCELLED));
        }
        let n = self.inner.read(buf)?;
        *self.done += n as u64;
        if self.last.elapsed() >= Duration::from_millis(120) {
            *self.last = Instant::now();
            (self.ctl.progress)(*self.done, self.total, self.name);
        }
        Ok(n)
    }
}

fn zip_time(path: &Path) -> Option<zip::DateTime> {
    use chrono::{Datelike, Timelike};
    let t = fs::metadata(path).and_then(|m| m.modified()).ok()?;
    let dt: chrono::DateTime<chrono::Local> = t.into();
    zip::DateTime::from_date_and_time(dt.year().clamp(1980, 2107) as u16, dt.month() as u8, dt.day() as u8, dt.hour() as u8, dt.minute() as u8, dt.second() as u8).ok()
}

/// Write `files` into an open ZIP writer.
fn zip_add<W: Write + Seek>(z: &mut zip::ZipWriter<W>, files: &[(PathBuf, String, bool)], total: u64, ctl: &Ctl) -> Result<u64, String> {
    use zip::write::SimpleFileOptions;
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(total > u32::MAX as u64);
    let mut done = 0u64;
    let mut last = Instant::now();
    for (path, name, is_dir) in files {
        if ctl.cancelled() {
            return Err(CANCELLED.into());
        }
        if *is_dir {
            z.add_directory(name.as_str(), opts).map_err(|e| e.to_string())?;
            continue;
        }
        let o = match zip_time(path) {
            Some(t) => opts.last_modified_time(t),
            None => opts,
        };
        z.start_file(name.as_str(), o).map_err(|e| e.to_string())?;
        let f = File::open(path).map_err(|e| format!("{}: {}", path.display(), e))?;
        let mut feed = Feed { inner: f, ctl, done: &mut done, total, name, last: &mut last };
        io::copy(&mut feed, z).map_err(|e| if ctl.cancelled() { CANCELLED.into() } else { format!("{}: {}", path.display(), e) })?;
    }
    Ok(done)
}

/// Create a ZIP at `out` from `paths` (files and folders). Names inside the
/// ZIP are relative to each item's parent folder.
pub fn compress_zip(paths: &[PathBuf], out: &Path, ctl: &Ctl) -> Result<u64, String> {
    let (files, total) = collect(paths, "")?;
    let file = File::create_new(out).map_err(|e| format!("{}: {}", out.display(), e))?;
    let result = (|| -> Result<u64, String> {
        let mut z = zip::ZipWriter::new(io::BufWriter::new(file));
        let done = zip_add(&mut z, &files, total, ctl)?;
        z.finish().map_err(|e| e.to_string())?.flush().map_err(|e| e.to_string())?;
        (ctl.progress)(total, total, "");
        Ok(done)
    })();
    if result.is_err() {
        let _ = fs::remove_file(out);
    }
    result
}

/// Create a 7z (LZMA2) at `out` from `paths`.
pub fn compress_7z(paths: &[PathBuf], out: &Path, ctl: &Ctl) -> Result<u64, String> {
    let (files, total) = collect(paths, "")?;
    let file = File::create_new(out).map_err(|e| format!("{}: {}", out.display(), e))?;
    let result = (|| -> Result<u64, String> {
        let mut w = sevenz_rust2::ArchiveWriter::new(io::BufWriter::new(file)).map_err(|e| e.to_string())?;
        let mut done = 0u64;
        let mut last = Instant::now();
        for (path, name, is_dir) in &files {
            if ctl.cancelled() {
                return Err(CANCELLED.into());
            }
            let entry = sevenz_rust2::ArchiveEntry::from_path(path, name.clone());
            if *is_dir {
                w.push_archive_entry::<File>(entry, None).map_err(|e| e.to_string())?;
                continue;
            }
            let f = File::open(path).map_err(|e| format!("{}: {}", path.display(), e))?;
            let feed = Feed { inner: f, ctl, done: &mut done, total, name, last: &mut last };
            w.push_archive_entry(entry, Some(feed)).map_err(|e| if ctl.cancelled() { CANCELLED.into() } else { e.to_string() })?;
        }
        w.finish().map_err(|e| e.to_string())?.flush().map_err(|e| e.to_string())?;
        (ctl.progress)(total, total, "");
        Ok(done)
    })();
    if result.is_err() {
        let _ = fs::remove_file(out);
    }
    result
}

/// Create a .tar.zst at `out` from `paths` (zstd level 3).
pub fn compress_tar_zst(paths: &[PathBuf], out: &Path, ctl: &Ctl) -> Result<u64, String> {
    let (files, total) = collect(paths, "")?;
    let file = File::create_new(out).map_err(|e| format!("{}: {}", out.display(), e))?;
    let result = (|| -> Result<u64, String> {
        let enc = zstd::stream::write::Encoder::new(io::BufWriter::new(file), 3).map_err(|e| e.to_string())?;
        let mut t = tar::Builder::new(enc);
        t.follow_symlinks(false);
        let mut done = 0u64;
        let mut last = Instant::now();
        for (path, name, is_dir) in &files {
            if ctl.cancelled() {
                return Err(CANCELLED.into());
            }
            let md = fs::metadata(path).map_err(|e| format!("{}: {}", path.display(), e))?;
            let mut h = tar::Header::new_gnu();
            h.set_metadata(&md);
            if *is_dir {
                h.set_size(0);
                t.append_data(&mut h, format!("{name}/"), io::empty()).map_err(|e| e.to_string())?;
                continue;
            }
            let f = File::open(path).map_err(|e| format!("{}: {}", path.display(), e))?;
            let feed = Feed { inner: f, ctl, done: &mut done, total, name, last: &mut last };
            t.append_data(&mut h, name, feed).map_err(|e| if ctl.cancelled() { CANCELLED.into() } else { format!("{}: {}", path.display(), e) })?;
        }
        let enc = t.into_inner().map_err(|e| e.to_string())?;
        enc.finish().map_err(|e| e.to_string())?.flush().map_err(|e| e.to_string())?;
        (ctl.progress)(total, total, "");
        Ok(done)
    })();
    if result.is_err() {
        let _ = fs::remove_file(out);
    }
    result
}

// ── Change a ZIP (A13.3) ────────────────────────────────────────────────────

/// What to change in a ZIP. Paths are normalised inner paths.
#[derive(Default, Debug)]
pub struct ZipEdit {
    /// Items to remove (folders with everything under them).
    pub delete: Vec<String>,
    /// Rename one item (a folder renames everything under it).
    pub rename: Option<(String, String)>,
    /// Files and folders on disk to add into this inner folder ("" = top).
    pub add: Vec<PathBuf>,
    pub add_into: String,
}

fn under(name: &str, item: &str) -> bool {
    let n = name.trim_end_matches('/');
    n == item || (n.len() > item.len() && n.starts_with(item) && n.as_bytes()[item.len()] == b'/')
}

/// A valid single name for an item inside an archive.
pub fn check_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\']) || name.chars().any(char::is_control) {
        return Err("That name can't be used.".into());
    }
    Ok(())
}

/// Write the changed ZIP to `out` (a new file next to the archive). Entries
/// are copied without recompressing. Added items whose names are taken get
/// "name (2)". Password-protected ZIPs are refused.
pub fn zip_edit(archive: &Path, edit: &ZipEdit, out: &Path, ctl: &Ctl) -> Result<(), String> {
    if kind_of(archive) != Some(Kind::Zip) || archive.to_string_lossy().ends_with(".001") {
        return Err("Only ZIP archives can be changed. Extract this one to change it.".into());
    }
    let mut z = open_zip(archive)?;
    let mut names: Vec<String> = Vec::with_capacity(z.len());
    for i in 0..z.len() {
        let f = z.by_index_raw(i).map_err(|e| e.to_string())?;
        if f.encrypted() {
            return Err("This ZIP is password-protected, so P6 can't change it.".into());
        }
        names.push(f.name().map(|n| n.to_string()).map_err(|_| "This ZIP has names P6 can't read, so it can't change it.".to_string())?);
    }
    let taken: Vec<String> = names.iter().filter_map(|n| norm(n)).collect();
    let tree_has = |p: &str| taken.iter().any(|n| under(n, p));
    if let Some((from, to)) = &edit.rename {
        let leaf = to.rsplit('/').next().unwrap_or(to);
        check_name(leaf)?;
        if tree_has(to) {
            return Err(format!("\"{leaf}\" already exists here."));
        }
        if !tree_has(from) {
            return Err("This item is no longer in the archive.".into());
        }
    }
    // Added items keep their names unless taken: then "name (2)".
    let prefix = if edit.add_into.is_empty() { String::new() } else { format!("{}/", edit.add_into) };
    let mut renamed_adds = Vec::new();
    for src in &edit.add {
        let name = src.file_name().map(|s| s.to_string_lossy().to_string()).ok_or("Bad source path")?;
        let mut pick = name.clone();
        let (stem, ext) = match name.rfind('.') {
            Some(i) if i > 0 && src.is_file() => (name[..i].to_string(), name[i..].to_string()),
            _ => (name.clone(), String::new()),
        };
        let mut k = 2;
        while tree_has(&format!("{prefix}{pick}")) {
            pick = format!("{stem} ({k}){ext}");
            k += 1;
        }
        renamed_adds.push((src.clone(), pick));
    }
    let file = File::create_new(out).map_err(|e| format!("{}: {}", out.display(), e))?;
    let result = (|| -> Result<(), String> {
        let mut w = zip::ZipWriter::new(io::BufWriter::new(file));
        for (i, name) in names.iter().enumerate() {
            if ctl.cancelled() {
                return Err(CANCELLED.into());
            }
            let n = norm(name).unwrap_or_default();
            if edit.delete.iter().any(|d| under(&n, d)) {
                continue;
            }
            let f = z.by_index_raw(i).map_err(|e| e.to_string())?;
            match &edit.rename {
                Some((from, to)) if under(&n, from) => {
                    let new = format!("{to}{}{}", &n[from.len()..], if f.is_dir() { "/" } else { "" });
                    w.raw_copy_file_rename(f, new).map_err(|e| e.to_string())?;
                }
                _ => w.raw_copy_file(f).map_err(|e| e.to_string())?,
            }
        }
        // Added items: each under its (possibly changed) name.
        let mut files = Vec::new();
        let mut total = 0;
        for (src, pick) in &renamed_adds {
            let (mut f, t) = collect(std::slice::from_ref(src), &prefix)?;
            let old = format!("{prefix}{}", src.file_name().unwrap_or_default().to_string_lossy());
            for item in f.iter_mut() {
                if let Some(rest) = item.1.strip_prefix(&old).filter(|r| r.is_empty() || r.starts_with('/')) {
                    item.1 = format!("{prefix}{pick}{rest}");
                }
            }
            files.extend(f);
            total += t;
        }
        zip_add(&mut w, &files, total, ctl)?;
        w.finish().map_err(|e| e.to_string())?.flush().map_err(|e| e.to_string())?;
        Ok(())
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

    fn names(t: &Tree, dir: &str) -> Vec<String> {
        let mut v: Vec<String> = t.children(dir).iter().map(|n| format!("{}{}", n.name(), if n.is_dir { "/" } else { "" })).collect();
        v.sort();
        v
    }

    #[test]
    fn tree_folders_selection_and_split_paths() {
        let d = tmp("tree");
        let z = d.join("a.zip");
        // No explicit folder entries, a "./" prefix, backslashes, and an escape that must vanish.
        make_zip(&z, &[("./docs/one.txt", b"1"), ("docs\\sub\\two.txt", b"22"), ("top.txt", b"333"), ("../evil.txt", b"x")]);
        let t = tree(&z).unwrap();
        assert_eq!(names(&t, ""), vec!["docs/", "top.txt"]);
        assert_eq!(names(&t, "docs"), vec!["one.txt", "sub/"]);
        assert_eq!(t.size_under("docs"), 3);
        // Paths inside the archive split at the archive file.
        assert_eq!(split(&z.join("docs").join("sub")), Some((z.clone(), "docs/sub".into())));
        assert_eq!(split(&z), Some((z.clone(), String::new())));
        assert_eq!(split(&d), None);
        // Copy out "docs/sub" into a folder that already has "sub": it becomes "sub (2)".
        let out = d.join("out");
        fs::create_dir_all(out.join("sub")).unwrap();
        let sel = Sel { items: vec!["docs/sub".into()], strip: "docs/".into(), tops: [("sub".to_string(), "sub (2)".to_string())].into() };
        ctl_run(|c| extract_sel(&z, &out, c, None, Some(&sel))).unwrap();
        assert_eq!(fs::read_to_string(out.join("sub (2)").join("two.txt")).unwrap(), "22");
        assert!(!out.join("one.txt").exists() && !out.join("top.txt").exists());
        // A temporary copy for Open / Preview.
        let tmp_copy = ctl_run(|c| to_temp(&z, "docs/one.txt", 1 << 20, c)).unwrap();
        assert_eq!(fs::read_to_string(&tmp_copy).unwrap(), "1");
        let _ = fs::remove_dir_all(tmp_copy.parent().unwrap().parent().unwrap());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn smart_extract_plans() {
        let d = tmp("smart");
        let one = d.join("one.zip");
        make_zip(&one, &[("proj/a.txt", b"a"), ("proj/b/c.txt", b"c")]);
        assert_eq!(smart_plan(&one), Smart::OneFolder("proj".into()));
        let file = d.join("file.zip");
        make_zip(&file, &[("only.txt", b"x")]);
        assert_eq!(smart_plan(&file), Smart::OneFile);
        let many = d.join("many.zip");
        make_zip(&many, &[("a.txt", b"a"), ("b.txt", b"b")]);
        assert_eq!(smart_plan(&many), Smart::NewFolder);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn zip_edit_adds_deletes_and_renames() {
        let d = tmp("edit");
        let z = d.join("e.zip");
        make_zip(&z, &[("keep.txt", b"k"), ("gone/x.txt", b"x"), ("dir/in.txt", b"i")]);
        let src = d.join("keep.txt");
        fs::write(&src, "new").unwrap();
        let edit = ZipEdit { delete: vec!["gone".into()], rename: Some(("dir".into(), "folder".into())), add: vec![src], add_into: String::new() };
        let out = d.join("e.new.zip");
        ctl_run(|c| zip_edit(&z, &edit, &out, c)).unwrap();
        let t = tree(&out).unwrap();
        assert_eq!(names(&t, ""), vec!["folder/", "keep (2).txt", "keep.txt"]);
        assert_eq!(names(&t, "folder"), vec!["in.txt"]);
        // A rename onto a taken name is refused and writes nothing.
        let bad = ZipEdit { rename: Some(("keep.txt".into(), "dir".into())), ..Default::default() };
        let out2 = d.join("e2.zip");
        assert!(ctl_run(|c| zip_edit(&z, &bad, &out2, c)).is_err());
        assert!(!out2.exists());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn seven_z_and_tar_zst_roundtrip_and_split_parts() {
        let d = tmp("formats");
        let src = d.join("src");
        fs::create_dir_all(src.join("inner")).unwrap();
        fs::write(src.join("a.txt"), "alpha").unwrap();
        fs::write(src.join("inner").join("b.txt"), "beta".repeat(1000)).unwrap();
        for (name, f) in [("x.7z", compress_7z as fn(&[PathBuf], &Path, &Ctl) -> Result<u64, String>), ("x.tar.zst", compress_tar_zst)] {
            let out = d.join(name);
            ctl_run(|c| f(std::slice::from_ref(&src), &out, c)).unwrap();
            let t = tree(&out).unwrap();
            assert_eq!(names(&t, "src"), vec!["a.txt", "inner/"], "{name}");
            let ex = d.join(format!("ex-{name}"));
            ctl_run(|c| extract(&out, &ex, c, None)).unwrap();
            assert_eq!(fs::read_to_string(ex.join("src").join("inner").join("b.txt")).unwrap(), "beta".repeat(1000), "{name}");
        }
        // Split the 7z into parts: x.7z.001, .002, .003 open as one.
        let whole = fs::read(d.join("x.7z")).unwrap();
        let part = whole.len() / 3 + 1;
        for (i, chunk) in whole.chunks(part).enumerate() {
            fs::write(d.join(format!("y.7z.{:03}", i + 1)), chunk).unwrap();
        }
        let first = d.join("y.7z.001");
        assert_eq!(kind_of(&first), Some(Kind::SevenZ));
        assert_eq!(names(&tree(&first).unwrap(), "src"), vec!["a.txt", "inner/"]);
        let ex = d.join("ex-split");
        ctl_run(|c| extract(&first, &ex, c, None)).unwrap();
        assert_eq!(fs::read_to_string(ex.join("src").join("a.txt")).unwrap(), "alpha");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn iso_images_list_and_extract() {
        let d = tmp("iso");
        let img = d.join("disc.iso");
        crate::iso::tests::build(&img);
        assert_eq!(names(&tree(&img).unwrap(), ""), vec!["DOCS/", "HELLO.TXT"]);
        let ex = d.join("ex");
        ctl_run(|c| extract(&img, &ex, c, None)).unwrap();
        assert_eq!(fs::read_to_string(ex.join("DOCS").join("A.TXT")).unwrap(), "abc");
        let _ = fs::remove_dir_all(&d);
    }

    /// Exit criterion: a 1 GB archive opens as a folder in under 1 s.
    /// `P6_BENCH_DIR=<folder> cargo test --lib bench_big_archives -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_big_archives() {
        use zip::write::SimpleFileOptions;
        let dir = PathBuf::from(std::env::var("P6_BENCH_DIR").expect("set P6_BENCH_DIR"));
        fs::create_dir_all(&dir).unwrap();
        let (files, each) = (10_000usize, 100 * 1024usize);
        let block: Vec<u8> = (0..each).map(|i| (i * 31 % 251) as u8).collect();
        let zip_path = dir.join("big-1gb.zip");
        if !zip_path.exists() {
            let mut z = zip::ZipWriter::new(io::BufWriter::new(File::create(&zip_path).unwrap()));
            let o = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            for i in 0..files {
                z.start_file(format!("set-{:02}/part-{i:05}.bin", i / 500), o).unwrap();
                z.write_all(&block).unwrap();
            }
            z.finish().unwrap();
        }
        let sz_path = dir.join("big-1gb.7z");
        if !sz_path.exists() {
            let mut w = sevenz_rust2::ArchiveWriter::create(&sz_path).unwrap();
            w.set_content_methods(vec![sevenz_rust2::EncoderMethod::COPY.into()]);
            for i in 0..files {
                let e = sevenz_rust2::ArchiveEntry::new_file(&format!("set-{:02}/part-{i:05}.bin", i / 500));
                w.push_archive_entry(e, Some(&block[..])).unwrap();
            }
            w.finish().unwrap();
        }
        for p in [&zip_path, &sz_path] {
            TREES.lock().clear();
            let t = Instant::now();
            let tr = tree(p).unwrap();
            let ms = t.elapsed().as_millis();
            println!("{}: {} MB, {} entries, opened in {} ms", p.display(), fs::metadata(p).unwrap().len() / (1 << 20), tr.nodes.len(), ms);
            assert_eq!(tr.children("").len(), files / 500);
            assert!(ms < 1000, "{} took {} ms", p.display(), ms);
            let t = Instant::now();
            tree(p).unwrap();
            println!("  again (cached): {} µs", t.elapsed().as_micros());
        }
    }

    #[test]
    fn kinds_and_base_names() {
        assert_eq!(kind_of(Path::new("A.TAR.GZ")), Some(Kind::TarGz));
        assert_eq!(kind_of(Path::new("x.rar")), Some(Kind::Rar));
        assert_eq!(kind_of(Path::new("x.txt")), None);
        assert_eq!(base_name(Path::new("Report.2024.tar.gz")), "Report.2024");
        assert_eq!(base_name(Path::new("a.zip")), "a");
        assert_eq!(kind_of(Path::new("Comic.CBZ")), Some(Kind::Zip));
        assert_eq!(kind_of(Path::new("c.cbr")), Some(Kind::Rar));
        assert_eq!(kind_of(Path::new("b.tar.zst")), Some(Kind::TarZst));
        assert_eq!(kind_of(Path::new("disc.iso")), Some(Kind::Iso));
        assert_eq!(kind_of(Path::new("big.zip.001")), Some(Kind::Zip));
        assert_eq!(kind_of(Path::new("movie.mkv.001")), None);
        assert_eq!(base_name(Path::new("big.7z.001")), "big");
        assert_eq!(base_name(Path::new("logs.tar.zst")), "logs");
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
