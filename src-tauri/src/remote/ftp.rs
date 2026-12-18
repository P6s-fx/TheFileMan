//! FTP and FTPS (explicit TLS, normal certificate checks) over suppaftp (A15.4).
//! One control connection can do one thing at a time, so a few are kept:
//! browsing does not wait behind a copy.

use super::{CONNECT_TIMEOUT, Conn, Fs, NEED_SECRET, OP_TIMEOUT, REntry, Res, lost};
use parking_lot::Mutex;
use std::io::{Read, Write};
use std::net::ToSocketAddrs;
use std::str::FromStr;
use suppaftp::list::File;
use suppaftp::types::FileType;
use suppaftp::{FtpError, NativeTlsConnector, NativeTlsFtpStream, Status};

const CHUNK: usize = 256 * 1024;
const KEEP: usize = 3;

pub struct Ftp {
    host: String,
    port: u16,
    tls: bool,
    user: String,
    pass: String,
    idle: Mutex<Vec<NativeTlsFtpStream>>,
}

fn err(e: FtpError) -> String {
    match e {
        FtpError::ConnectionError(io) => lost(io),
        FtpError::UnexpectedResponse(r) => {
            let text = String::from_utf8_lossy(&r.body).trim().to_string();
            match r.status {
                Status::FileUnavailable => format!("The server refused: {text}"),
                Status::NotLoggedIn => format!("{NEED_SECRET}:password:wrong"),
                _ => text,
            }
        }
        e => e.to_string(),
    }
}

/// Was this error the connection's fault (so the stream is not reused)?
fn broken(e: &FtpError) -> bool {
    matches!(e, FtpError::ConnectionError(_) | FtpError::BadResponse | FtpError::SecureError(_) | FtpError::DataConnectionAlreadyOpen)
}

impl Ftp {
    pub fn connect(c: &Conn, secret: Option<String>) -> Res<Ftp> {
        if !c.user.is_empty() && c.user != "anonymous" && secret.is_none() {
            return Err(format!("{NEED_SECRET}:password"));
        }
        let f = Ftp {
            host: c.host.trim_start_matches('[').trim_end_matches(']').to_string(),
            port: c.port,
            tls: c.kind == "ftps",
            user: c.user.clone(),
            pass: secret.unwrap_or_default(),
            idle: Mutex::new(Vec::new()),
        };
        let s = f.open()?;
        f.idle.lock().push(s);
        Ok(f)
    }

    fn open(&self) -> Res<NativeTlsFtpStream> {
        let addr =
            (self.host.as_str(), self.port).to_socket_addrs().map_err(|e| format!("Can't find {}: {e}", self.host))?.next().ok_or_else(|| format!("Can't find {}", self.host))?;
        let mut s = NativeTlsFtpStream::connect_timeout(addr, CONNECT_TIMEOUT).map_err(|e| format!("Can't connect to {}:{}: {e}", self.host, self.port))?;
        let _ = s.get_ref().set_read_timeout(Some(OP_TIMEOUT));
        let _ = s.get_ref().set_write_timeout(Some(OP_TIMEOUT));
        if self.tls {
            let tc = native_tls::TlsConnector::new().map_err(|e| e.to_string())?;
            s = s.into_secure(NativeTlsConnector::from(tc), &self.host).map_err(|e| format!("Secure connection failed: {e}"))?;
        }
        s.set_passive_nat_workaround(true);
        let (u, p) = if self.user.is_empty() { ("anonymous", "anonymous@") } else { (self.user.as_str(), self.pass.as_str()) };
        s.login(u, p).map_err(|e| match e {
            FtpError::UnexpectedResponse(r) if r.status == Status::NotLoggedIn => format!("{NEED_SECRET}:password{}", if self.pass.is_empty() { "" } else { ":wrong" }),
            e => err(e),
        })?;
        s.transfer_type(FileType::Binary).map_err(err)?;
        Ok(s)
    }

    fn run<T>(&self, f: impl FnOnce(&mut NativeTlsFtpStream) -> Result<T, FtpError>) -> Res<T> {
        let popped = self.idle.lock().pop();
        let mut s = match popped {
            Some(s) => s,
            None => self.open().map_err(lost)?,
        };
        match f(&mut s) {
            Ok(v) => {
                self.give(s);
                Ok(v)
            }
            Err(e) => {
                if !broken(&e) {
                    self.give(s);
                }
                Err(err(e))
            }
        }
    }

    fn give(&self, s: NativeTlsFtpStream) {
        let mut g = self.idle.lock();
        if g.len() < KEEP {
            g.push(s);
        }
    }

    fn parse(lines: &[String], mlsd: bool) -> Vec<REntry> {
        lines
            .iter()
            .filter_map(|l| if mlsd { suppaftp::list::ListParser::parse_mlsd(l).ok() } else { File::from_str(l).ok() })
            .filter(|f| f.name() != "." && f.name() != ".." && !f.name().is_empty())
            .map(|f| REntry {
                name: f.name().to_string(),
                is_dir: f.is_directory(),
                size: f.size() as u64,
                mtime: f.modified().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0),
            })
            .collect()
    }
}

impl Fs for Ftp {
    fn home(&self) -> Res<String> {
        self.run(|s| s.pwd()).and_then(|p| super::norm(&p))
    }

    fn list(&self, dir: &str) -> Res<Vec<REntry>> {
        match self.run(|s| s.mlsd(Some(dir))) {
            Ok(lines) => Ok(Self::parse(&lines, true)),
            // Older servers: no MLSD, so the classic LIST (Unix or DOS style).
            Err(e) if !e.starts_with("P6R:") => self.run(|s| s.list(Some(dir))).map(|l| Self::parse(&l, false)),
            Err(e) => Err(e),
        }
    }

    fn stat(&self, path: &str) -> Res<Option<REntry>> {
        if path == "/" {
            return Ok(Some(REntry { name: "/".into(), is_dir: true, size: 0, mtime: 0 }));
        }
        let name = super::base(path);
        Ok(self.list(&super::parent(path))?.into_iter().find(|e| e.name == name))
    }

    fn get(&self, path: &str, out: &mut dyn Write, step: &mut dyn FnMut(u64) -> bool) -> Res<()> {
        let popped = self.idle.lock().pop();
        let mut s = match popped {
            Some(s) => s,
            None => self.open().map_err(lost)?,
        };
        let mut t = s.retr_as_stream(path).map_err(err)?;
        let mut buf = vec![0u8; CHUNK];
        loop {
            let n = t.read(&mut buf).map_err(lost)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            if !step(n as u64) {
                return Err("Cancelled".into()); // the stream is dropped with its connection
            }
        }
        t.finish().map_err(err)?;
        self.give(s);
        Ok(())
    }

    fn put(&self, path: &str, src: &std::path::Path, step: &mut dyn FnMut(u64) -> bool) -> Res<()> {
        let mut inp = std::fs::File::open(src).map_err(|e| e.to_string())?;
        let popped = self.idle.lock().pop();
        let mut s = match popped {
            Some(s) => s,
            None => self.open().map_err(lost)?,
        };
        let mut t = s.put_with_stream(path).map_err(err)?;
        let mut buf = vec![0u8; CHUNK];
        loop {
            let n = inp.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            t.write_all(&buf[..n]).map_err(lost)?;
            if !step(n as u64) {
                return Err("Cancelled".into());
            }
        }
        t.finish().map_err(err)?;
        self.give(s);
        Ok(())
    }

    fn mkdir(&self, path: &str) -> Res<()> {
        self.run(|s| s.mkdir(path))
    }

    fn rename(&self, from: &str, to: &str) -> Res<()> {
        self.run(|s| s.rename(from, to))
    }

    fn remove(&self, path: &str, is_dir: bool) -> Res<()> {
        self.run(|s| if is_dir { s.rmdir(path) } else { s.rm(path) })
    }
}
