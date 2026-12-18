//! SFTP (A15.3) over russh, a pure-Rust SSH client.
//! Sign-in order: a key file named in the connection, a password given now,
//! the SSH agent, the default keys in ~/.ssh, then ask for a password.
//! Host keys: ~/.ssh/known_hosts and P6's own list; unknown → ask, changed → refuse.

use super::{CONNECT_TIMEOUT, Conn, Fs, NEED_SECRET, OP_TIMEOUT, PENDING, REntry, Res, UNKNOWN_HOST, lost};
use parking_lot::Mutex;
use russh::client::{self, AuthResult};
use russh::keys::{self, HashAlg, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};
use russh_sftp::client::SftpSession;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::StatusCode;
use std::collections::HashMap;
use std::future::Future;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::timeout;

const CHUNK: usize = 256 * 1024;

fn block<F: Future>(f: F) -> F::Output {
    tauri::async_runtime::handle().block_on(f)
}

pub fn own_known_hosts() -> PathBuf {
    crate::indexer::data_dir().join("known_hosts")
}

pub fn fingerprint(k: &PublicKey) -> String {
    k.fingerprint(HashAlg::Sha256).to_string()
}

#[derive(Default)]
enum Verdict {
    #[default]
    None,
    Unknown(PublicKey),
    Changed,
}

struct Handler {
    host: String,
    port: u16,
    verdict: Arc<Mutex<Verdict>>,
}

/// Ok(true) known, Ok(false) unknown, Err(()) a different key is on record.
fn known(host: &str, port: u16, key: &PublicKey) -> Result<bool, ()> {
    let mut files = vec![own_known_hosts()];
    if let Some(h) = dirs::home_dir() {
        files.insert(0, h.join(".ssh").join("known_hosts"));
    }
    for f in files.iter().filter(|f| f.is_file()) {
        match keys::check_known_hosts_path(host, port, key, f) {
            Ok(true) => return Ok(true),
            Err(keys::Error::KeyChanged { .. }) => return Err(()),
            _ => {}
        }
    }
    Ok(false)
}

impl client::Handler for Handler {
    type Error = russh::Error;

    async fn check_server_key(&mut self, k: &PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        let key = match k {
            PublicKeyOrCertificate::PublicKey { key, .. } => key.clone(),
            PublicKeyOrCertificate::Certificate(c) => PublicKey::new(c.public_key().clone(), ""),
        };
        Ok(match known(&self.host, self.port, &key) {
            Ok(true) => true,
            Ok(false) => {
                *self.verdict.lock() = Verdict::Unknown(key);
                false
            }
            Err(()) => {
                *self.verdict.lock() = Verdict::Changed;
                false
            }
        })
    }
}

pub struct Sftp {
    _ssh: client::Handle<Handler>,
    sftp: SftpSession,
}

fn ok(r: Result<AuthResult, impl std::fmt::Debug>) -> bool {
    matches!(r, Ok(AuthResult::Success))
}

async fn agent_auth<R>(ssh: &mut client::Handle<Handler>, a: &mut keys::agent::client::AgentClient<R>, user: &str, rsa: Option<HashAlg>) -> bool
where
    R: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let Ok(ids) = timeout(Duration::from_secs(5), a.request_identities()).await.unwrap_or(Err(keys::Error::AgentFailure)) else { return false };
    for id in ids.iter().take(10) {
        let pk = id.public_key().into_owned();
        let hash = if pk.algorithm().is_rsa() { rsa } else { None };
        if ok(ssh.authenticate_publickey_with(user, pk, hash, a).await) {
            return true;
        }
    }
    false
}

async fn try_agent(ssh: &mut client::Handle<Handler>, user: &str, rsa: Option<HashAlg>) -> bool {
    use keys::agent::client::AgentClient;
    #[cfg(windows)]
    {
        if let Ok(Ok(mut a)) = timeout(Duration::from_secs(3), AgentClient::connect_named_pipe(r"\\.\pipe\openssh-ssh-agent")).await
            && agent_auth(ssh, &mut a, user, rsa).await
        {
            return true;
        }
        if let Ok(Ok(mut a)) = timeout(Duration::from_secs(3), AgentClient::connect_pageant()).await
            && agent_auth(ssh, &mut a, user, rsa).await
        {
            return true;
        }
    }
    #[cfg(unix)]
    {
        if let Ok(Ok(mut a)) = timeout(Duration::from_secs(3), AgentClient::connect_env()).await
            && agent_auth(ssh, &mut a, user, rsa).await
        {
            return true;
        }
    }
    false
}

async fn open(c: &Conn, secret: Option<&str>) -> Res<Sftp> {
    let config = Arc::new(client::Config { inactivity_timeout: Some(Duration::from_secs(900)), keepalive_interval: Some(Duration::from_secs(30)), ..Default::default() });
    let verdict = Arc::new(Mutex::new(Verdict::None));
    let host = c.host.trim_start_matches('[').trim_end_matches(']').to_string();
    let h = Handler { host: host.clone(), port: c.port, verdict: verdict.clone() };
    // A server that never answers gives up after CONNECT_TIMEOUT, not the system's ~20 s.
    let tcp = timeout(CONNECT_TIMEOUT, tokio::net::TcpStream::connect((host.as_str(), c.port)))
        .await
        .map_err(|_| format!("{host} did not answer in time"))?
        .map_err(|e| format!("Can't connect to {host}:{}: {e}", c.port))?;
    let mut ssh = match client::connect_stream(config, tcp, h).await {
        Ok(s) => s,
        Err(e) => {
            return Err(match std::mem::take(&mut *verdict.lock()) {
                Verdict::Unknown(k) => {
                    let msg = format!("{UNKNOWN_HOST}{} {}", k.algorithm(), fingerprint(&k));
                    PENDING.lock().get_or_insert_with(HashMap::new).insert(c.id.clone(), (host.clone(), c.port, k));
                    msg
                }
                Verdict::Changed => format!(
                    "The host key of {host} has CHANGED since you last connected. Someone may be intercepting the connection, or the server was reinstalled. P6 will not connect. If the change is expected, remove the old key from known_hosts (ssh-keygen -R {host}) and connect again."
                ),
                Verdict::None => format!("Can't connect to {host}:{}: {e}", c.port),
            });
        }
    };
    let user = if c.user.is_empty() { std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default() } else { c.user.clone() };
    let rsa = ssh.best_supported_rsa_hash().await.ok().flatten().flatten();
    let mut signed_in = false;
    if !c.key.is_empty() {
        let k = match keys::load_secret_key(&c.key, secret) {
            Ok(k) => k,
            Err(keys::Error::KeyIsEncrypted) => return Err(format!("{NEED_SECRET}:passphrase")),
            Err(_) if secret.is_some() => return Err(format!("{NEED_SECRET}:passphrase:wrong")),
            Err(e) => return Err(format!("Can't read the key file: {e}")),
        };
        if !ok(ssh.authenticate_publickey(&user, PrivateKeyWithHashAlg::new(Arc::new(k), rsa)).await) {
            return Err(format!("{host} did not accept the key {}", c.key));
        }
        signed_in = true;
    } else if let Some(pw) = secret {
        if !ok(ssh.authenticate_password(&user, pw).await) {
            return Err(format!("{NEED_SECRET}:password:wrong"));
        }
        signed_in = true;
    }
    if !signed_in {
        signed_in = try_agent(&mut ssh, &user, rsa).await;
    }
    if !signed_in && let Some(home) = dirs::home_dir() {
        for f in ["id_ed25519", "id_ecdsa", "id_rsa"] {
            let p = home.join(".ssh").join(f);
            // Only keys without a passphrase: a protected one is named in the connection instead.
            if let Ok(k) = keys::load_secret_key(&p, None)
                && ok(ssh.authenticate_publickey(&user, PrivateKeyWithHashAlg::new(Arc::new(k), rsa)).await)
            {
                signed_in = true;
                break;
            }
        }
    }
    if !signed_in {
        return Err(format!("{NEED_SECRET}:password"));
    }
    let ch = ssh.channel_open_session().await.map_err(|e| e.to_string())?;
    ch.request_subsystem(true, "sftp").await.map_err(|e| format!("The server has no SFTP: {e}"))?;
    let sftp = SftpSession::new(ch.into_stream()).await.map_err(|e| format!("The server has no SFTP: {e}"))?;
    sftp.set_timeout(OP_TIMEOUT.as_secs());
    Ok(Sftp { _ssh: ssh, sftp })
}

fn err(e: SftpError) -> String {
    match e {
        SftpError::Status(s) => match s.status_code {
            StatusCode::NoSuchFile => "No such file or folder".into(),
            StatusCode::PermissionDenied => "Permission denied on the server".into(),
            StatusCode::NoConnection | StatusCode::ConnectionLost => lost("the connection dropped"),
            _ if !s.error_message.is_empty() => s.error_message,
            c => c.to_string(),
        },
        SftpError::Timeout => lost("no answer"),
        SftpError::IO(m) => lost(m),
        e => e.to_string(),
    }
}

fn io_err(e: std::io::Error) -> String {
    lost(e)
}

fn rentry(name: String, m: &russh_sftp::client::fs::Metadata) -> REntry {
    REntry { name, is_dir: m.is_dir(), size: m.size.unwrap_or(0), mtime: m.mtime.map(|t| t as i64 * 1000).unwrap_or(0) }
}

impl Sftp {
    pub fn connect(c: &Conn, secret: Option<&str>) -> Res<Sftp> {
        block(async { timeout(CONNECT_TIMEOUT * 2, open(c, secret)).await.unwrap_or_else(|_| Err(format!("{} did not answer in time", c.host))) })
    }
}

impl Fs for Sftp {
    fn home(&self) -> Res<String> {
        block(self.sftp.canonicalize(".")).map_err(err).and_then(|p| super::norm(&p))
    }

    fn list(&self, dir: &str) -> Res<Vec<REntry>> {
        block(async {
            let rd = self.sftp.read_dir(dir).await.map_err(err)?;
            let mut out = Vec::new();
            for e in rd {
                let name = e.file_name();
                if name == "." || name == ".." {
                    continue;
                }
                let m = e.metadata();
                let mut r = rentry(name, &m);
                // A link to a folder opens like a folder.
                if m.is_symlink()
                    && let Ok(t) = self.sftp.metadata(super::child(dir, &r.name)).await
                {
                    r = rentry(r.name, &t);
                }
                out.push(r);
            }
            Ok(out)
        })
    }

    fn stat(&self, path: &str) -> Res<Option<REntry>> {
        match block(self.sftp.metadata(path)) {
            Ok(m) => Ok(Some(rentry(super::base(path).to_string(), &m))),
            Err(SftpError::Status(s)) if s.status_code == StatusCode::NoSuchFile => Ok(None),
            Err(e) => Err(err(e)),
        }
    }

    fn get(&self, path: &str, out: &mut dyn Write, step: &mut dyn FnMut(u64) -> bool) -> Res<()> {
        block(async {
            let mut f = self.sftp.open(path).await.map_err(err)?;
            let mut buf = vec![0u8; CHUNK];
            loop {
                let n = timeout(OP_TIMEOUT, f.read(&mut buf)).await.map_err(|_| lost("no answer"))?.map_err(io_err)?;
                if n == 0 {
                    break;
                }
                out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                if !step(n as u64) {
                    return Err("Cancelled".into());
                }
            }
            Ok(())
        })
    }

    fn put(&self, path: &str, src: &std::path::Path, step: &mut dyn FnMut(u64) -> bool) -> Res<()> {
        let mut inp = std::fs::File::open(src).map_err(|e| e.to_string())?;
        block(async {
            let mut f = self.sftp.create(path).await.map_err(err)?;
            let mut buf = vec![0u8; CHUNK];
            loop {
                let n = inp.read(&mut buf).map_err(|e| e.to_string())?;
                if n == 0 {
                    break;
                }
                timeout(OP_TIMEOUT, f.write_all(&buf[..n])).await.map_err(|_| lost("no answer"))?.map_err(io_err)?;
                if !step(n as u64) {
                    return Err("Cancelled".into());
                }
            }
            timeout(OP_TIMEOUT, f.shutdown()).await.map_err(|_| lost("no answer"))?.map_err(io_err)
        })
    }

    fn mkdir(&self, path: &str) -> Res<()> {
        block(self.sftp.create_dir(path)).map_err(err)
    }

    fn rename(&self, from: &str, to: &str) -> Res<()> {
        block(self.sftp.rename(from, to)).map_err(err)
    }

    fn remove(&self, path: &str, is_dir: bool) -> Res<()> {
        if is_dir { block(self.sftp.remove_dir(path)) } else { block(self.sftp.remove_file(path)) }.map_err(err)
    }
}
