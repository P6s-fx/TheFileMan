//! Remote folders (docs/02-FEATURES.md A15.1–A15.5): SFTP, FTP/FTPS, WebDAV.
//!
//! A remote folder's path is `remote://<connection id>/<absolute path on the server>`.
//! The page only ever names a saved connection by id: it cannot make P6 connect
//! anywhere the user did not save. Secrets are never written by P6: SFTP
//! passwords and key passphrases live in memory while P6 runs; FTP and WebDAV
//! passwords may be remembered in the OS keychain only.

pub mod dav;
pub mod ftp;
pub mod sftp;

use crate::fsops::Entry;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub type Res<T> = Result<T, String>;

pub const PREFIX: &str = "remote://";
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
pub const OP_TIMEOUT: Duration = Duration::from_secs(30);
const KEYCHAIN_SERVICE: &str = "p6-file-manager";

// Errors the page acts on (it shows a prompt, then retries).
/// A password (or, with `:passphrase`, a key passphrase) is needed; `:wrong` when the last one failed.
pub const NEED_SECRET: &str = "P6R:need-secret";
/// `P6R:unknown-host:<algorithm> <SHA256 fingerprint>`: ask the user to trust the key.
pub const UNKNOWN_HOST: &str = "P6R:unknown-host:";
/// The connection dropped: reconnect once (A15.5).
pub const LOST: &str = "P6R:lost:";

pub fn lost(e: impl std::fmt::Display) -> String {
    format!("{LOST}{e}")
}

/// A saved server. No secret is ever part of it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Conn {
    pub id: String,
    pub name: String,
    /// sftp | ftp | ftps | dav | davs
    pub kind: String,
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub user: String,
    /// Folder to open first ("" = the server's home folder).
    #[serde(default)]
    pub start: String,
    /// SFTP: a private key file ("" = agent, default keys, then password).
    #[serde(default)]
    pub key: String,
}

impl Conn {
    pub fn default_port(kind: &str) -> u16 {
        match kind {
            "sftp" => 22,
            "ftp" | "ftps" => 21,
            "dav" => 80,
            _ => 443,
        }
    }

    pub fn encrypted(&self) -> bool {
        matches!(self.kind.as_str(), "sftp" | "ftps" | "davs")
    }

    pub fn validate(&self) -> Res<()> {
        if !valid_id(&self.id) {
            return Err("Invalid connection id".into());
        }
        if !matches!(self.kind.as_str(), "sftp" | "ftp" | "ftps" | "dav" | "davs") {
            return Err(format!("Unknown kind of server: {}", self.kind));
        }
        let host_ok = !self.host.is_empty()
            && self.host.len() <= 253
            && self.host.chars().all(|c| c.is_ascii_alphanumeric() || "-._:[]".contains(c) || (!c.is_ascii() && c.is_alphanumeric()));
        if !host_ok {
            return Err("Enter a host name or address, without a scheme or folder.".into());
        }
        if self.port == 0 {
            return Err("Enter a port".into());
        }
        let clean = |s: &str, max: usize| s.len() <= max && !s.chars().any(char::is_control);
        if !clean(&self.name, 100) || !clean(&self.user, 200) || !clean(&self.start, 1000) || !clean(&self.key, 1000) {
            return Err("A field is too long or has control characters".into());
        }
        if !self.start.is_empty() {
            norm(&self.start)?;
        }
        if !self.key.is_empty() && !std::path::Path::new(&self.key).is_absolute() {
            return Err("The key file needs its full path".into());
        }
        Ok(())
    }

    pub fn label(&self) -> String {
        if self.name.trim().is_empty() { if self.user.is_empty() { self.host.clone() } else { format!("{}@{}", self.user, self.host) } } else { self.name.clone() }
    }
}

pub fn valid_id(id: &str) -> bool {
    (1..=32).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// A server path made safe: absolute, `/`-separated, no `..`, no NUL.
pub fn norm(p: &str) -> Res<String> {
    if p.contains('\0') || p.contains('\\') && !p.starts_with('/') {
        return Err(format!("Invalid remote path: {p}"));
    }
    let mut out = Vec::new();
    for part in p.split('/') {
        match part {
            "" | "." => {}
            ".." => return Err(format!("Invalid remote path: {p}")),
            s => out.push(s),
        }
    }
    Ok(format!("/{}", out.join("/")))
}

/// `remote://id/a/b` → (id, "/a/b").
pub fn split(path: &str) -> Res<(String, String)> {
    let rest = path.strip_prefix(PREFIX).ok_or_else(|| format!("Not a remote path: {path}"))?;
    let (id, p) = rest.split_once('/').unwrap_or((rest, ""));
    if !valid_id(id) {
        return Err(format!("Not a remote path: {path}"));
    }
    Ok((id.to_string(), norm(p)?))
}

pub fn is_remote(path: &str) -> bool {
    path.starts_with(PREFIX)
}

pub fn join_path(id: &str, p: &str) -> String {
    format!("{PREFIX}{id}{p}")
}

pub fn child(dir: &str, name: &str) -> String {
    if dir.ends_with('/') { format!("{dir}{name}") } else { format!("{dir}/{name}") }
}

pub fn parent(p: &str) -> String {
    match p.rfind('/') {
        Some(0) | None => "/".into(),
        Some(i) => p[..i].into(),
    }
}

pub fn base(p: &str) -> &str {
    p.rsplit('/').next().unwrap_or(p)
}

/// A name the server can store: not empty, no separators.
pub fn valid_name(name: &str) -> Res<()> {
    if name.is_empty() || name == "." || name == ".." || name.contains('/') || name.contains('\\') || name.chars().any(char::is_control) || name.len() > 255 {
        return Err(format!("Not a valid name: {name}"));
    }
    Ok(())
}

// ── Saved connections ───────────────────────────────────────────────────────

fn store_path() -> PathBuf {
    crate::indexer::data_dir().join("remotes.json")
}

static CONNS: Mutex<Option<Vec<Conn>>> = Mutex::new(None);

pub fn conns() -> Vec<Conn> {
    let mut g = CONNS.lock();
    g.get_or_insert_with(|| std::fs::read(store_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()).clone()
}

pub fn conn(id: &str) -> Res<Conn> {
    conns().into_iter().find(|c| c.id == id).ok_or_else(|| "This connection was removed. Add it again with \"Connect to server…\".".to_string())
}

/// Save (add or replace by id). Changing where a connection points drops its session and secret.
pub fn save(c: Conn) -> Res<Conn> {
    c.validate()?;
    retry_now(&c.id);
    let mut all = conns();
    if let Some(old) = all.iter_mut().find(|o| o.id == c.id) {
        if old.host != c.host || old.port != c.port || old.user != c.user || old.kind != c.kind || old.key != c.key {
            forget_session(&c.id);
            drop_secret(&c.id);
        }
        *old = c.clone();
    } else {
        if all.len() >= 200 {
            return Err("Too many saved servers".into());
        }
        all.push(c.clone());
    }
    write_all(all)?;
    Ok(c)
}

pub fn remove(id: &str) -> Res<()> {
    let all: Vec<Conn> = conns().into_iter().filter(|c| c.id != id).collect();
    forget_session(id);
    drop_secret(id);
    let _ = keychain(id).and_then(|e| e.delete_credential().map_err(|e| e.to_string()));
    write_all(all)
}

fn write_all(all: Vec<Conn>) -> Res<()> {
    let p = store_path();
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &p).map_err(|e| e.to_string())?;
    *CONNS.lock() = Some(all);
    Ok(())
}

pub fn new_id() -> String {
    let mut b = [0u8; 6];
    let _ = getrandom::fill(&mut b);
    b.iter().map(|x| format!("{:02x}", x)).collect::<String>()
}

// ── Secrets (memory; FTP/WebDAV optionally the keychain) ────────────────────

static SECRETS: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

fn keychain(id: &str) -> Res<keyring::Entry> {
    keyring::Entry::new(KEYCHAIN_SERVICE, &format!("remote:{id}")).map_err(|e| format!("Keychain unavailable: {e}"))
}

/// The secret to try for a connection: the one given this session, else (FTP/WebDAV) the keychain's.
pub fn secret(c: &Conn) -> Option<String> {
    if let Some(s) = SECRETS.lock().as_ref().and_then(|m| m.get(&c.id).cloned()) {
        return Some(s);
    }
    if c.kind != "sftp" { keychain(&c.id).ok()?.get_password().ok() } else { None }
}

/// Set by the page after asking. `remember` is ignored for SFTP (never stored).
pub fn set_secret(id: &str, secret: String, remember: bool) -> Res<()> {
    retry_now(id);
    let c = conn(id)?;
    if secret.len() > 4096 {
        return Err("Too long".into());
    }
    if remember && c.kind != "sftp" {
        keychain(id)?.set_password(&secret).map_err(|e| format!("Couldn't save in the keychain: {e}"))?;
    }
    SECRETS.lock().get_or_insert_with(HashMap::new).insert(id.to_string(), secret);
    forget_session(id);
    Ok(())
}

/// Forget the secret given this session (a wrong password, Disconnect).
pub fn drop_secret(id: &str) {
    if let Some(m) = SECRETS.lock().as_mut() {
        m.remove(id);
    }
}

pub fn has_saved_secret(id: &str) -> bool {
    keychain(id).ok().and_then(|e| e.get_password().ok()).is_some()
}

pub fn forget_saved_secret(id: &str) {
    let _ = keychain(id).and_then(|e| e.delete_credential().map_err(|e| e.to_string()));
}

// ── Sessions ────────────────────────────────────────────────────────────────

/// What every kind of server offers. Paths are normalised absolute server paths.
pub trait Fs: Send + Sync {
    fn home(&self) -> Res<String>;
    fn list(&self, dir: &str) -> Res<Vec<REntry>>;
    /// None when nothing is there.
    fn stat(&self, path: &str) -> Res<Option<REntry>>;
    /// Copy a file out; `step(bytes)` returns false to cancel.
    fn get(&self, path: &str, out: &mut dyn Write, step: &mut dyn FnMut(u64) -> bool) -> Res<()>;
    /// Create or replace a file with the local file `src`.
    fn put(&self, path: &str, src: &std::path::Path, step: &mut dyn FnMut(u64) -> bool) -> Res<()>;
    fn mkdir(&self, path: &str) -> Res<()>;
    fn rename(&self, from: &str, to: &str) -> Res<()>;
    /// One file, or one empty folder.
    fn remove(&self, path: &str, is_dir: bool) -> Res<()>;
}

#[derive(Clone, Debug, Serialize)]
pub struct REntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    /// Milliseconds since the Unix epoch (0 = unknown).
    pub mtime: i64,
}

static POOL: Mutex<Option<HashMap<String, Arc<dyn Fs>>>> = Mutex::new(None);
/// Host keys waiting for the user's yes: id → (host, port, key).
/// (host, port, key) shown to the user, by connection id.
pub type Pending = HashMap<String, (String, u16, russh::keys::PublicKey)>;
pub static PENDING: Mutex<Option<Pending>> = Mutex::new(None);

pub fn forget_session(id: &str) {
    if let Some(m) = POOL.lock().as_mut() {
        m.remove(id);
    }
}

fn connect(c: &Conn) -> Res<Arc<dyn Fs>> {
    let secret = secret(c);
    let fs: Arc<dyn Fs> = match c.kind.as_str() {
        "sftp" => Arc::new(sftp::Sftp::connect(c, secret.as_deref())?),
        "ftp" | "ftps" => Arc::new(ftp::Ftp::connect(c, secret)?),
        _ => Arc::new(dav::Dav::connect(c, secret)?),
    };
    Ok(fs)
}

/// One connection attempt per server at a time: the list and the tree often ask together.
static OPENING: Mutex<Option<HashMap<String, Arc<Mutex<()>>>>> = Mutex::new(None);
/// A server that just failed to answer fails again at once for a few seconds,
/// instead of every caller waiting out its own timeout.
static FAILED: Mutex<Option<HashMap<String, (std::time::Instant, String)>>> = Mutex::new(None);
const FAIL_MEMO: Duration = Duration::from_secs(5);

pub fn session(id: &str) -> Res<Arc<dyn Fs>> {
    let pooled = || POOL.lock().as_ref().and_then(|m| m.get(id).cloned());
    if let Some(s) = pooled() {
        return Ok(s);
    }
    let gate = OPENING.lock().get_or_insert_with(HashMap::new).entry(id.to_string()).or_default().clone();
    let _one = gate.lock();
    if let Some(s) = pooled() {
        return Ok(s);
    }
    if let Some((at, e)) = FAILED.lock().as_ref().and_then(|m| m.get(id).cloned())
        && at.elapsed() < FAIL_MEMO
    {
        return Err(e);
    }
    let c = conn(id)?;
    match connect(&c) {
        Ok(s) => {
            POOL.lock().get_or_insert_with(HashMap::new).insert(id.to_string(), s.clone());
            Ok(s)
        }
        Err(e) => {
            // Questions for the user (password, host key) are asked, never remembered.
            if !e.starts_with("P6R:") {
                FAILED.lock().get_or_insert_with(HashMap::new).insert(id.to_string(), (std::time::Instant::now(), e.clone()));
            }
            Err(e)
        }
    }
}

/// Forget a recent failure: the user changed something (password, settings) or asked again.
pub fn retry_now(id: &str) {
    if let Some(m) = FAILED.lock().as_mut() {
        m.remove(id);
    }
}

/// Run `op` on a connection; a dropped connection is reopened once (A15.5).
pub fn with<T>(id: &str, mut op: impl FnMut(&dyn Fs) -> Res<T>) -> Res<T> {
    let s = session(id)?;
    match op(s.as_ref()) {
        Err(e) if e.starts_with(LOST) => {
            forget_session(id);
            let s = session(id).map_err(|e| unreachable_msg(id, &e))?;
            op(s.as_ref()).map_err(|e| unreachable_msg(id, &e))
        }
        r => r,
    }
}

fn unreachable_msg(id: &str, e: &str) -> String {
    match e.strip_prefix(LOST) {
        Some(why) => format!("Can't reach {}: {why}", conn(id).map(|c| c.label()).unwrap_or_default()),
        None => e.to_string(),
    }
}

/// A user-facing error, without the internal LOST marker.
pub fn plain(id: &str, e: String) -> String {
    unreachable_msg(id, &e)
}

pub fn disconnect(id: &str) {
    retry_now(id);
    forget_session(id);
    drop_secret(id);
}

/// Remember the host key the user accepted, only if it is the one shown to them.
pub fn trust(id: &str, fingerprint: &str) -> Res<()> {
    let (host, port, key) = PENDING.lock().as_mut().and_then(|m| m.remove(id)).ok_or("Nothing to trust: connect again.")?;
    if sftp::fingerprint(&key) != fingerprint {
        return Err("The server's key changed while you were deciding. Connect again.".into());
    }
    russh::keys::known_hosts::learn_known_hosts_path(&host, port, &key, sftp::own_known_hosts()).map_err(|e| format!("Couldn't save the host key: {e}"))
}

// ── Listing as file-list entries ────────────────────────────────────────────

pub fn entries(path: &str, show_hidden: bool) -> Res<Vec<Entry>> {
    let (id, dir) = split(path)?;
    let list = with(&id, |fs| fs.list(&dir)).map_err(|e| plain(&id, e))?;
    Ok(list.into_iter().filter(|e| show_hidden || !e.name.starts_with('.')).map(|e| to_entry(&id, &dir, e)).collect())
}

pub fn to_entry(id: &str, dir: &str, e: REntry) -> Entry {
    let ext = if e.is_dir { String::new() } else { std::path::Path::new(&e.name).extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default() };
    Entry {
        path: join_path(id, &child(dir, &e.name)),
        hidden: e.name.starts_with('.'),
        name: e.name,
        is_dir: e.is_dir,
        size: if e.is_dir { 0 } else { e.size },
        modified: e.mtime,
        created: 0,
        ext,
    }
}

/// The start folder of a connection (its saved one, else the server's home).
pub fn start(id: &str) -> Res<String> {
    let c = conn(id)?;
    let p = if c.start.is_empty() { with(id, |fs| fs.home()).map_err(|e| plain(id, e))? } else { norm(&c.start)? };
    Ok(join_path(id, &p))
}

// ── Copying (jobs) ──────────────────────────────────────────────────────────

/// Either side of a copy.
#[derive(Clone, Debug)]
pub enum Loc {
    Local(PathBuf),
    Remote(String, String),
}

impl Loc {
    pub fn parse(p: &str) -> Res<Loc> {
        if is_remote(p) {
            let (id, rp) = split(p)?;
            Ok(Loc::Remote(id, rp))
        } else {
            let pb = PathBuf::from(p);
            if !pb.is_absolute() || p.contains('\0') {
                return Err(format!("Invalid path: {p}"));
            }
            Ok(Loc::Local(pb))
        }
    }
    fn name(&self) -> String {
        match self {
            Loc::Local(p) => p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            Loc::Remote(_, p) => base(p).to_string(),
        }
    }
    fn child(&self, name: &str) -> Loc {
        match self {
            Loc::Local(p) => Loc::Local(p.join(name)),
            Loc::Remote(id, p) => Loc::Remote(id.clone(), child(p, name)),
        }
    }
    fn stat(&self) -> Res<Option<REntry>> {
        match self {
            Loc::Local(p) => Ok(std::fs::symlink_metadata(p).ok().map(|m| REntry { name: self.name(), is_dir: m.is_dir(), size: m.len(), mtime: 0 })),
            Loc::Remote(id, p) => with(id, |fs| fs.stat(p)).map_err(|e| plain(id, e)),
        }
    }
    fn list(&self) -> Res<Vec<REntry>> {
        match self {
            Loc::Local(p) => {
                let mut v = Vec::new();
                for e in std::fs::read_dir(p).map_err(|e| e.to_string())?.flatten() {
                    let Ok(m) = e.metadata() else { continue };
                    v.push(REntry { name: e.file_name().to_string_lossy().into_owned(), is_dir: m.is_dir(), size: m.len(), mtime: 0 });
                }
                Ok(v)
            }
            Loc::Remote(id, p) => with(id, |fs| fs.list(p)).map_err(|e| plain(id, e)),
        }
    }
    fn mkdir(&self) -> Res<()> {
        match self {
            Loc::Local(p) => {
                crate::fsops::guard_writable(p, false)?;
                std::fs::create_dir(p).map_err(|e| e.to_string())
            }
            Loc::Remote(id, p) => with(id, |fs| fs.mkdir(p)).map_err(|e| plain(id, e)),
        }
    }
    pub fn display(&self) -> String {
        match self {
            Loc::Local(p) => crate::fsops::to_string(p),
            Loc::Remote(id, p) => join_path(id, p),
        }
    }
}

/// A free name in `dir` for `name`: "a.txt", else "a (2).txt", … (never overwrite).
fn free_name(dir: &Loc, name: &str, taken: &[String]) -> Res<String> {
    let exists = |n: &str| -> Res<bool> { Ok(taken.iter().any(|t| t.eq_ignore_ascii_case(n)) || dir.child(n).stat()?.is_some()) };
    if !exists(name)? {
        return Ok(name.to_string());
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    for n in 2..10_000 {
        let cand = format!("{stem} ({n}){ext}");
        if !exists(&cand)? {
            return Ok(cand);
        }
    }
    Err("No free name".into())
}

struct Plan {
    files: Vec<(Loc, Loc, u64)>,
    dirs: Vec<Loc>,
    bytes: u64,
}

fn plan_item(src: &Loc, dst: &Loc, p: &mut Plan, cancel: &AtomicBool, depth: usize) -> Res<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    if depth > 64 {
        return Err("Folders nested too deep".into());
    }
    let st = src.stat()?.ok_or_else(|| format!("{} is gone", src.display()))?;
    if st.is_dir {
        p.dirs.push(dst.clone());
        for e in src.list()? {
            plan_item(&src.child(&e.name), &dst.child(&e.name), p, cancel, depth + 1)?;
        }
    } else {
        p.bytes += st.size;
        p.files.push((src.clone(), dst.clone(), st.size));
    }
    Ok(())
}

fn same_place(a: &Loc, b: &Loc) -> bool {
    match (a, b) {
        (Loc::Remote(i, p), Loc::Remote(j, q)) => i == j && (q == p || q.starts_with(&format!("{p}/"))),
        (Loc::Local(p), Loc::Local(q)) => q.starts_with(p),
        _ => false,
    }
}

/// Copy (or move) `sources` into the folder `dest`, at least one side remote.
/// Clashing names get " (2)"; nothing is overwritten. Returns the created paths.
pub fn copy(sources: &[String], dest: &str, mv: bool, cancel: &AtomicBool, progress: &(dyn Fn(u64, u64, &str) + Sync)) -> Res<Vec<String>> {
    let dst_dir = Loc::parse(dest)?;
    let srcs: Vec<Loc> = sources.iter().map(|s| Loc::parse(s)).collect::<Res<_>>()?;
    let mut plan = Plan { files: Vec::new(), dirs: Vec::new(), bytes: 0 };
    let mut tops = Vec::new();
    let mut taken = Vec::new();
    for s in &srcs {
        if same_place(s, &dst_dir) {
            return Err("A folder can't be copied into itself".into());
        }
        let name = free_name(&dst_dir, &s.name(), &taken)?;
        taken.push(name.clone());
        let to = dst_dir.child(&name);
        tops.push(to.display());
        progress(0, 0, &format!("Looking at {}", s.name()));
        plan_item(s, &to, &mut plan, cancel, 0)?;
    }
    let total = plan.bytes.max(1);
    let mut done = 0u64;
    for d in &plan.dirs {
        d.mkdir()?;
    }
    for (from, to, _) in &plan.files {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let label = to.name();
        let mut step = |n: u64| {
            done += n;
            progress(done, total, &label);
            !cancel.load(Ordering::Relaxed)
        };
        let r = copy_file(from, to, &mut step);
        if let Err(e) = r {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            return Err(format!("{}: {e}", from.display()));
        }
    }
    if mv {
        for s in &srcs {
            progress(total, total, &format!("Removing {}", s.name()));
            remove_source(s)?;
        }
    }
    Ok(tops)
}

fn remove_source(s: &Loc) -> Res<()> {
    match s {
        // Local originals go to the Recycle Bin, so a move to a server can be taken back by hand.
        Loc::Local(p) => {
            crate::fsops::guard_writable(p, false)?;
            trash::delete(p).map_err(|e| e.to_string())
        }
        Loc::Remote(id, p) => delete_tree(id, p, &AtomicBool::new(false)),
    }
}

/// One file across: written to a ".p6part" first locally, removed on failure remotely.
fn copy_file(from: &Loc, to: &Loc, step: &mut dyn FnMut(u64) -> bool) -> Res<()> {
    match (from, to) {
        (Loc::Remote(id, p), Loc::Local(dst)) => {
            crate::fsops::guard_writable(dst, false)?;
            let part = dst.with_file_name(format!("{}.p6part", dst.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
            let mut f = std::fs::File::create(&part).map_err(|e| e.to_string())?;
            let r = with(id, |fs| fs.get(p, &mut f, step)).map_err(|e| plain(id, e));
            drop(f);
            match r {
                Ok(()) => std::fs::rename(&part, dst).map_err(|e| e.to_string()),
                Err(e) => {
                    let _ = std::fs::remove_file(&part);
                    Err(e)
                }
            }
        }
        (Loc::Local(src), Loc::Remote(id, p)) => {
            let r = with(id, |fs| fs.put(p, src, step)).map_err(|e| plain(id, e));
            if r.is_err() {
                let _ = with(id, |fs| fs.remove(p, false));
            }
            r
        }
        (Loc::Remote(..), Loc::Remote(..)) => {
            // Through a temporary file: two servers (or one) never talk to each other directly.
            let tmp = crate::indexer::data_dir().join("tmp").join("remote").join(format!("xfer-{}", new_id()));
            if let Some(d) = tmp.parent() {
                std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
            }
            let mut half = |n: u64| step(n / 2);
            let r = copy_file(from, &Loc::Local(tmp.clone()), &mut half).and_then(|_| {
                let mut half2 = |n: u64| step(n - n / 2);
                copy_file(&Loc::Local(tmp.clone()), to, &mut half2)
            });
            let _ = std::fs::remove_file(&tmp);
            r
        }
        (Loc::Local(..), Loc::Local(..)) => Err("Use a normal copy for two local folders".into()),
    }
}

/// Delete a remote file or folder with everything in it (permanent: servers have no Recycle Bin).
pub fn delete_tree(id: &str, p: &str, cancel: &AtomicBool) -> Res<()> {
    if p == "/" {
        return Err("The server's top folder can't be deleted".into());
    }
    fn walk(fs: &dyn Fs, p: &str, cancel: &AtomicBool, depth: usize) -> Res<()> {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        if depth > 64 {
            return Err("Folders nested too deep".into());
        }
        let st = fs.stat(p)?;
        match st {
            None => Ok(()),
            Some(e) if e.is_dir => {
                for c in fs.list(p)? {
                    walk(fs, &child(p, &c.name), cancel, depth + 1)?;
                }
                fs.remove(p, true)
            }
            Some(_) => fs.remove(p, false),
        }
    }
    with(id, |fs| walk(fs, p, cancel, 0)).map_err(|e| plain(id, e))
}

/// A local copy of a remote file, for opening or previewing. Kept while size and time match.
pub fn fetch(path: &str, cancel: &AtomicBool, progress: &(dyn Fn(u64, u64, &str) + Sync)) -> Res<PathBuf> {
    let (id, p) = split(path)?;
    let st = with(&id, |fs| fs.stat(&p)).map_err(|e| plain(&id, e))?.ok_or_else(|| format!("{} is gone", base(&p)))?;
    if st.is_dir {
        return Err("That is a folder".into());
    }
    let dir = crate::indexer::data_dir().join("tmp").join("remote").join(&id).join(format!("{:08x}", crc32fast::hash(p.as_bytes())));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let name = base(&p);
    valid_name(name)?;
    let local = dir.join(name);
    let stamp = dir.join(".p6stamp");
    let want = format!("{} {}", st.size, st.mtime);
    if local.is_file() && std::fs::read_to_string(&stamp).is_ok_and(|s| s == want) {
        return Ok(local);
    }
    let part = dir.join(format!("{name}.p6part"));
    let mut f = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    let total = st.size.max(1);
    let mut done = 0;
    let r = with(&id, |fs| {
        fs.get(&p, &mut f, &mut |n| {
            done += n;
            progress(done, total, name);
            !cancel.load(Ordering::Relaxed)
        })
    })
    .map_err(|e| plain(&id, e));
    drop(f);
    if let Err(e) = r {
        let _ = std::fs::remove_file(&part);
        return Err(if cancel.load(Ordering::Relaxed) { "Cancelled".into() } else { e });
    }
    std::fs::rename(&part, &local).map_err(|e| e.to_string())?;
    let _ = std::fs::write(&stamp, want);
    Ok(local)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_parsed_and_kept_inside_the_server() {
        assert_eq!(split("remote://abc123/home/me").unwrap(), ("abc123".into(), "/home/me".into()));
        assert_eq!(split("remote://abc123").unwrap(), ("abc123".into(), "/".into()));
        assert_eq!(split("remote://abc123//a//b/./").unwrap().1, "/a/b");
        assert!(split("remote://abc123/a/../etc").is_err());
        assert!(split("remote://ABC/x").is_err());
        assert!(split("remote://a.b/x").is_err());
        assert!(split("C:\\x").is_err());
        assert_eq!(parent("/a/b"), "/a");
        assert_eq!(parent("/a"), "/");
        assert_eq!(child("/", "x"), "/x");
        assert!(valid_name("a/b").is_err());
        assert!(valid_name("..").is_err());
    }

    /// Against the local test servers (scratchpad servers.py): FTP 2121, WebDAV 8088, SFTP 2222.
    #[test]
    #[ignore]
    fn live_servers() {
        let tmp = std::env::temp_dir().join("p6-remote-live");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("up/sub")).unwrap();
        std::fs::write(tmp.join("up/a.txt"), b"alpha").unwrap();
        std::fs::write(tmp.join("up/sub/b.bin"), vec![7u8; 3 << 20]).unwrap();
        let none = AtomicBool::new(false);
        let quiet = |_: u64, _: u64, _: &str| {};
        for (kind, port) in [("ftp", 2121u16), ("dav", 8088), ("sftp", 2222)] {
            let id = format!("live{kind}");
            save(Conn { id: id.clone(), name: kind.into(), kind: kind.into(), host: "127.0.0.1".into(), port, user: "tester".into(), start: String::new(), key: String::new() })
                .unwrap();
            drop_secret(&id);
            forget_session(&id);
            // No password yet: asked for.
            let e = entries(&join_path(&id, "/"), false).unwrap_err();
            if kind == "sftp" {
                // First an unknown host key: shown, then trusted.
                assert!(e.starts_with(UNKNOWN_HOST), "{kind}: {e}");
                let fp = e.rsplit(' ').next().unwrap().to_string();
                assert!(trust(&id, "SHA256:wrong").is_err());
                // trust() consumed the pending key: connect again to get it back.
                let e = entries(&join_path(&id, "/"), false).unwrap_err();
                assert!(e.starts_with(UNKNOWN_HOST));
                trust(&id, &fp).unwrap();
                let e = entries(&join_path(&id, "/"), false).unwrap_err();
                assert!(e.starts_with(NEED_SECRET), "{kind}: {e}");
            } else {
                assert!(e.starts_with(NEED_SECRET), "{kind}: {e}");
            }
            set_secret(&id, "nope".into(), false).unwrap();
            let e = entries(&join_path(&id, "/"), false).unwrap_err();
            assert!(e.contains(":wrong"), "{kind}: {e}");
            set_secret(&id, "pw123".into(), false).unwrap();
            let list = entries(&join_path(&id, "/"), false).unwrap();
            let names: Vec<_> = list.iter().map(|e| e.name.as_str()).collect();
            assert!(names.contains(&"readme.txt") && names.contains(&"docs") && !names.contains(&".hidden"), "{kind}: {names:?}");
            assert!(list.iter().find(|e| e.name == "docs").unwrap().is_dir);
            assert!(entries(&join_path(&id, "/"), true).unwrap().iter().any(|e| e.name == ".hidden"));
            assert!(entries(&join_path(&id, "/docs"), false).unwrap().iter().any(|e| e.name == "My Notes.txt"));
            // Up: a folder tree, twice (the second gets " (2)").
            let up = crate::fsops::to_string(&tmp.join("up"));
            let made = copy(std::slice::from_ref(&up), &join_path(&id, "/"), false, &none, &quiet).unwrap();
            assert_eq!(made, vec![join_path(&id, "/up")]);
            let made2 = copy(std::slice::from_ref(&up), &join_path(&id, "/"), false, &none, &quiet).unwrap();
            assert_eq!(made2, vec![join_path(&id, "/up (2)")]);
            let st = with(&id, |fs| fs.stat("/up/sub/b.bin")).unwrap().unwrap();
            assert_eq!(st.size, 3 << 20, "{kind}");
            // Down again, and compare.
            let down = tmp.join(format!("down-{kind}"));
            std::fs::create_dir_all(&down).unwrap();
            copy(&[join_path(&id, "/up")], &crate::fsops::to_string(&down), false, &none, &quiet).unwrap();
            assert_eq!(std::fs::read(down.join("up/a.txt")).unwrap(), b"alpha");
            assert_eq!(std::fs::read(down.join("up/sub/b.bin")).unwrap().len(), 3 << 20);
            // Open: fetched once, then reused.
            let f = fetch(&join_path(&id, "/docs/My Notes.txt"), &none, &quiet).unwrap();
            assert_eq!(std::fs::read_to_string(&f).unwrap().trim(), "notes");
            // Rename, make a folder, delete trees.
            with(&id, |fs| fs.rename("/up (2)", "/up-renamed")).unwrap();
            with(&id, |fs| fs.mkdir("/made")).unwrap();
            assert!(with(&id, |fs| fs.stat("/made")).unwrap().unwrap().is_dir);
            for p in ["/up", "/up-renamed", "/made"] {
                delete_tree(&id, p, &none).unwrap();
                assert!(with(&id, |fs| fs.stat(p)).unwrap().is_none(), "{kind} {p}");
            }
            // A dropped session is reopened (A15.5).
            forget_session(&id);
            assert!(entries(&join_path(&id, "/"), false).is_ok());
            // Cancel stops a copy and leaves nothing half-written.
            let stop = AtomicBool::new(true);
            assert!(copy(&[join_path(&id, "/docs")], &crate::fsops::to_string(&down), false, &stop, &quiet).is_err());
            remove(&id).unwrap();
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn connections_are_validated() {
        let mut c =
            Conn { id: "abc".into(), name: "Box".into(), kind: "sftp".into(), host: "box.lan".into(), port: 22, user: "me".into(), start: String::new(), key: String::new() };
        assert!(c.validate().is_ok());
        c.host = "sftp://box".into();
        assert!(c.validate().is_err());
        c.host = "box".into();
        c.kind = "http".into();
        assert!(c.validate().is_err());
        c.kind = "ftp".into();
        c.start = "/a/../../etc".into();
        assert!(c.validate().is_err());
        c.start = "/srv".into();
        c.key = "id_rsa".into();
        assert!(c.validate().is_err());
    }
}
