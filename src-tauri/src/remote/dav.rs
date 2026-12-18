//! WebDAV over http or https (A15.4): PROPFIND to list, GET/PUT, MKCOL, MOVE, DELETE.
//! https uses the system's certificate checks (native-tls).

use super::{CONNECT_TIMEOUT, Conn, Fs, NEED_SECRET, OP_TIMEOUT, REntry, Res, lost};
use percent_encoding::{AsciiSet, CONTROLS, percent_decode_str, utf8_percent_encode};
use reqwest::Method;
use reqwest::StatusCode;
use reqwest::blocking::{Client, RequestBuilder, Response};
use std::io::{Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Everything but unreserved characters and "/" is escaped in a path.
const SEG: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}')
    .add(b'[')
    .add(b']')
    .add(b'^')
    .add(b'|')
    .add(b'\\')
    .add(b'&')
    .add(b'+')
    .add(b';')
    .add(b'=')
    .add(b'\'');

pub struct Dav {
    base: String,
    user: String,
    pass: String,
    http: Client,
}

const PROPFIND: &str =
    r#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:"><d:prop><d:resourcetype/><d:getcontentlength/><d:getlastmodified/></d:prop></d:propfind>"#;

fn net(e: reqwest::Error) -> String {
    if e.is_timeout() || e.is_connect() { lost(e) } else { e.to_string() }
}

impl Dav {
    pub fn connect(c: &Conn, secret: Option<String>) -> Res<Dav> {
        if !c.user.is_empty() && secret.is_none() {
            return Err(format!("{NEED_SECRET}:password"));
        }
        let scheme = if c.kind == "davs" { "https" } else { "http" };
        let http = Client::builder().connect_timeout(CONNECT_TIMEOUT).timeout(None).redirect(reqwest::redirect::Policy::none()).build().map_err(|e| e.to_string())?;
        let d = Dav { base: format!("{scheme}://{}:{}", c.host, c.port), user: c.user.clone(), pass: secret.unwrap_or_default(), http };
        // Sign in now, so a wrong password is asked for before the folder opens.
        let start = if c.start.is_empty() { "/".to_string() } else { super::norm(&c.start)? };
        d.list(&start).map_err(|e| match e.strip_prefix(super::LOST) {
            Some(why) => format!("Can't connect to {}: {why}", c.host),
            None => e,
        })?;
        Ok(d)
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base, utf8_percent_encode(path, SEG))
    }

    fn req(&self, m: Method, path: &str) -> RequestBuilder {
        let r = self.http.request(m, self.url(path));
        if self.user.is_empty() { r } else { r.basic_auth(&self.user, Some(&self.pass)) }
    }

    fn check(&self, r: Response) -> Res<Response> {
        let s = r.status();
        if s.is_success() || s == StatusCode::MULTI_STATUS {
            return Ok(r);
        }
        Err(match s {
            StatusCode::UNAUTHORIZED => format!("{NEED_SECRET}:password{}", if self.pass.is_empty() { "" } else { ":wrong" }),
            StatusCode::FORBIDDEN => "Permission denied on the server".into(),
            StatusCode::NOT_FOUND => "No such file or folder".into(),
            StatusCode::METHOD_NOT_ALLOWED => "The server does not allow that here".into(),
            StatusCode::INSUFFICIENT_STORAGE => "The server is full".into(),
            s if s.is_redirection() => format!("The server sent P6 elsewhere ({s}). Check the start folder and http/https."),
            s => format!("The server answered {s}"),
        })
    }

    fn propfind(&self, path: &str, depth: &str) -> Res<Vec<(String, REntry)>> {
        let m = Method::from_bytes(b"PROPFIND").map_err(|e| e.to_string())?;
        let r = self.req(m, path).timeout(OP_TIMEOUT).header("Depth", depth).header("Content-Type", "application/xml").body(PROPFIND).send().map_err(net)?;
        let r = self.check(r)?;
        let body = r.text().map_err(net)?;
        if body.len() > 64 << 20 {
            return Err("The folder listing is too large".into());
        }
        Ok(parse(&body))
    }
}

/// (decoded href path, entry) per `response`.
fn parse(xml: &str) -> Vec<(String, REntry)> {
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_str(xml);
    let mut out = Vec::new();
    let mut cur: Option<(String, REntry)> = None;
    let mut text = String::new();
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) => {
                let n = e.local_name().as_ref().to_lowercase();
                match n.as_str() {
                    "response" => cur = Some((String::new(), REntry { name: String::new(), is_dir: false, size: 0, mtime: 0 })),
                    "collection" => {
                        if let Some(c) = cur.as_mut() {
                            c.1.is_dir = true;
                        }
                    }
                    _ => {}
                }
                text.clear();
            }
            Ok(Event::Empty(e)) => {
                if e.local_name().as_ref().eq_ignore_ascii_case("collection")
                    && let Some(c) = cur.as_mut()
                {
                    c.1.is_dir = true;
                }
            }
            Ok(Event::Text(t)) => text.push_str(&t.xml10_content()),
            Ok(Event::GeneralRef(g)) => text.push_str(match g.into_inner().as_ref() {
                "amp" => "&",
                "lt" => "<",
                "gt" => ">",
                "quot" => "\"",
                "apos" => "'",
                _ => "",
            }),
            Ok(Event::End(e)) => {
                let n = e.local_name().as_ref().to_lowercase();
                if let Some(c) = cur.as_mut() {
                    match n.as_str() {
                        "href" => c.0 = text.trim().to_string(),
                        "getcontentlength" => c.1.size = text.trim().parse().unwrap_or(0),
                        "getlastmodified" => c.1.mtime = chrono::DateTime::parse_from_rfc2822(text.trim()).map(|d| d.timestamp_millis()).unwrap_or(0),
                        "response" => {
                            if let Some((href, mut e)) = cur.take() {
                                // An absolute URL or a path; either way, its path, decoded.
                                let p = match href.find("://") {
                                    Some(i) => href[i + 3..].find('/').map(|j| href[i + 3 + j..].to_string()).unwrap_or_else(|| "/".into()),
                                    None => href,
                                };
                                let p = percent_decode_str(&p).decode_utf8_lossy().into_owned();
                                let p = p.trim_end_matches('/').to_string();
                                e.name = super::base(&p).to_string();
                                out.push((if p.is_empty() { "/".into() } else { p }, e));
                            }
                        }
                        _ => {}
                    }
                }
                text.clear();
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

/// A file being sent: counts what passes through, and stops when told to.
struct Counted {
    file: std::fs::File,
    sent: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
}

impl Read for Counted {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.stop.load(Ordering::Relaxed) {
            return Err(std::io::Error::other("Cancelled"));
        }
        let n = self.file.read(buf)?;
        self.sent.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

impl Fs for Dav {
    fn home(&self) -> Res<String> {
        Ok("/".into())
    }

    fn list(&self, dir: &str) -> Res<Vec<REntry>> {
        let me = dir.trim_end_matches('/');
        Ok(self
            .propfind(dir, "1")?
            .into_iter()
            // The folder itself comes first; some servers prefix a base path, so compare the ends.
            .filter(|(p, e)| !e.name.is_empty() && p.trim_end_matches('/') != me && !(me.is_empty() && p == "/"))
            .map(|(_, e)| e)
            .collect())
    }

    fn stat(&self, path: &str) -> Res<Option<REntry>> {
        match self.propfind(path, "0") {
            Ok(v) => Ok(v.into_iter().next().map(|(_, mut e)| {
                e.name = super::base(path).to_string();
                e
            })),
            Err(e) if e == "No such file or folder" => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn get(&self, path: &str, out: &mut dyn Write, step: &mut dyn FnMut(u64) -> bool) -> Res<()> {
        let r = self.req(Method::GET, path).send().map_err(net)?;
        let mut r = self.check(r)?;
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            let n = r.read(&mut buf).map_err(lost)?;
            if n == 0 {
                return Ok(());
            }
            out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            if !step(n as u64) {
                return Err("Cancelled".into());
            }
        }
    }

    fn put(&self, path: &str, src: &std::path::Path, step: &mut dyn FnMut(u64) -> bool) -> Res<()> {
        let file = std::fs::File::open(src).map_err(|e| e.to_string())?;
        let size = file.metadata().map(|m| m.len()).unwrap_or(0);
        let sent = Arc::new(AtomicU64::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let body = reqwest::blocking::Body::sized(Counted { file, sent: sent.clone(), stop: stop.clone() }, size);
        let req = self.req(Method::PUT, path).body(body);
        // The upload streams on its own thread; this one reports progress and passes on Cancel.
        std::thread::scope(|sc| {
            let h = sc.spawn(move || req.send());
            let mut seen = 0;
            while !h.is_finished() {
                std::thread::sleep(std::time::Duration::from_millis(100));
                let now = sent.load(Ordering::Relaxed);
                if now > seen && !step(now - seen) {
                    stop.store(true, Ordering::Relaxed);
                }
                seen = now;
            }
            let r = h.join().map_err(|_| "Upload failed".to_string())?;
            if stop.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            let now = sent.load(Ordering::Relaxed);
            if now > seen {
                step(now - seen);
            }
            self.check(r.map_err(net)?).map(|_| ())
        })
    }

    fn mkdir(&self, path: &str) -> Res<()> {
        let r = self.req(Method::from_bytes(b"MKCOL").map_err(|e| e.to_string())?, path).timeout(OP_TIMEOUT).send().map_err(net)?;
        self.check(r).map(|_| ())
    }

    fn rename(&self, from: &str, to: &str) -> Res<()> {
        let r = self
            .req(Method::from_bytes(b"MOVE").map_err(|e| e.to_string())?, from)
            .header("Destination", self.url(to))
            .header("Overwrite", "F")
            .timeout(OP_TIMEOUT)
            .send()
            .map_err(net)?;
        self.check(r).map(|_| ())
    }

    fn remove(&self, path: &str, _is_dir: bool) -> Res<()> {
        let r = self.req(Method::DELETE, path).timeout(OP_TIMEOUT).send().map_err(net)?;
        self.check(r).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_a_multistatus_listing() {
        let xml = r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:">
<d:response><d:href>/files/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop></d:propstat></d:response>
<d:response><d:href>/files/My%20Notes.txt</d:href><d:propstat><d:prop><d:resourcetype/><d:getcontentlength>12</d:getcontentlength><d:getlastmodified>Tue, 15 Nov 1994 12:45:26 GMT</d:getlastmodified></d:prop></d:propstat></d:response>
<d:response><d:href>http://h/files/Sub%20dir/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop></d:propstat></d:response>
</d:multistatus>"#;
        let v = super::parse(xml);
        assert_eq!(v.len(), 3);
        assert_eq!(v[1].1.name, "My Notes.txt");
        assert_eq!(v[1].1.size, 12);
        assert!(v[1].1.mtime > 0);
        assert!(v[2].1.is_dir);
        assert_eq!(v[2].0, "/files/Sub dir");
    }
}
