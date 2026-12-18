//! Built-in viewer (docs/02-FEATURES.md A8, docs/05-SECURITY.md S7).
//!
//! Binary content (images, PDF, audio, video) is served through the `p6view:`
//! protocol, which only accepts tokens issued here for a file the user chose to
//! preview. Text, sheets and documents come back as data via commands.

use crate::extract;
use parking_lot::Mutex;
use serde::Serialize;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tauri::http::{Request, Response, StatusCode, header};

const TOKEN_TTL: Duration = Duration::from_secs(30 * 60);
const MAX_LIVE_TOKENS: usize = 4;
/// Largest single response; media players ask for ranges, so they never hit it.
const MAX_CHUNK: u64 = 8 * 1024 * 1024;
/// Whole-file responses (images, PDF) up to this size.
const MAX_WHOLE: u64 = 300 * 1024 * 1024;
pub const MAX_TEXT: u64 = 5 * 1024 * 1024;
const MAX_ROWS: usize = 5_000;
const MAX_COLS: usize = 100;

#[derive(Default)]
pub struct Tokens {
    map: Mutex<HashMap<String, (PathBuf, Instant)>>,
}

impl Tokens {
    /// Issue a token for `path`. Older tokens beyond a few are dropped.
    pub fn issue(&self, path: PathBuf) -> Result<String, String> {
        let mut raw = [0u8; 16];
        getrandom::fill(&mut raw).map_err(|e| e.to_string())?;
        let token: String = raw.iter().map(|b| format!("{:02x}", b)).collect();
        let mut m = self.map.lock();
        m.retain(|_, (_, t)| t.elapsed() < TOKEN_TTL);
        while m.len() >= MAX_LIVE_TOKENS {
            let oldest = m.iter().min_by_key(|(_, (_, t))| *t).map(|(k, _)| k.clone());
            match oldest {
                Some(k) => m.remove(&k),
                None => break,
            };
        }
        m.insert(token.clone(), (path, Instant::now()));
        Ok(token)
    }

    pub fn resolve(&self, token: &str) -> Option<PathBuf> {
        let m = self.map.lock();
        m.get(token).filter(|(_, t)| t.elapsed() < TOKEN_TTL).map(|(p, _)| p.clone())
    }

    pub fn revoke_all(&self) {
        self.map.lock().clear();
    }
}

pub fn mime(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "jpg" | "jpeg" | "jfif" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        "pdf" => "application/pdf",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" | "oga" => "audio/ogg",
        "flac" => "audio/flac",
        "m4a" | "aac" => "audio/mp4",
        "opus" => "audio/ogg",
        "mp4" | "m4v" | "mov" => "video/mp4",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "ogv" => "video/ogg",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttc" => "font/collection",
        _ => "application/octet-stream",
    }
}

fn ext_of(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Fonts are fetched in CORS mode, so they need the app's own origin echoed
/// back. Only P6's pages are allowed, never `*`.
fn app_origin(req: &Request<Vec<u8>>) -> Option<String> {
    let o = req.headers().get(header::ORIGIN)?.to_str().ok()?;
    let ok = matches!(o, "tauri://localhost" | "http://tauri.localhost" | "https://tauri.localhost") || (cfg!(debug_assertions) && o == "http://localhost:1420");
    ok.then(|| o.to_string())
}

fn plain(status: StatusCode, msg: &str) -> Response<Vec<u8>> {
    Response::builder().status(status).header(header::CONTENT_TYPE, "text/plain").body(msg.as_bytes().to_vec()).unwrap_or_default()
}

/// Parse `bytes=a-b` / `bytes=a-` / `bytes=-n` into an inclusive range.
fn parse_range(h: &str, size: u64) -> Option<(u64, u64)> {
    let spec = h.strip_prefix("bytes=")?.split(',').next()?.trim();
    let (a, b) = spec.split_once('-')?;
    if size == 0 {
        return None;
    }
    let (start, end) = if a.is_empty() {
        let n: u64 = b.parse().ok()?;
        (size.saturating_sub(n), size - 1)
    } else {
        let s: u64 = a.parse().ok()?;
        let e = if b.is_empty() { size - 1 } else { b.parse::<u64>().ok()?.min(size - 1) };
        (s, e)
    };
    (start <= end && start < size).then_some((start, end))
}

/// Serve `p6view://localhost/<token>` (Windows: `http://p6view.localhost/<token>`).
pub fn serve(tokens: &Tokens, req: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let token = req.uri().path().trim_start_matches('/');
    let Some(path) = tokens.resolve(token) else {
        return plain(StatusCode::FORBIDDEN, "Expired or unknown preview");
    };
    let mut f = match File::open(&path) {
        Ok(f) => f,
        Err(_) => return plain(StatusCode::NOT_FOUND, "File not found"),
    };
    let size = f.metadata().map(|m| m.len()).unwrap_or(0);
    let ext = ext_of(&path);
    let ctype = mime(&ext);
    let range = req.headers().get(header::RANGE).and_then(|v| v.to_str().ok()).and_then(|h| parse_range(h, size));
    let mut b = Response::builder()
        .header(header::CONTENT_TYPE, ctype)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "no-store")
        .header("X-Content-Type-Options", "nosniff");
    // Nothing served here may run script (an SVG opened directly, for example).
    // PDF is left to the WebView's own viewer, which needs its scripts.
    if let Some(o) = app_origin(req).filter(|_| ctype.starts_with("font/")) {
        b = b.header(header::ACCESS_CONTROL_ALLOW_ORIGIN, o).header(header::VARY, "Origin");
    }
    if ext != "pdf" {
        b = b.header(header::CONTENT_SECURITY_POLICY, "default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'; media-src 'self'; sandbox");
    }
    let (status, start, len) = match range {
        Some((s, e)) => (StatusCode::PARTIAL_CONTENT, s, (e - s + 1).min(MAX_CHUNK)),
        None if size > MAX_WHOLE => (StatusCode::PARTIAL_CONTENT, 0, MAX_CHUNK.min(size)),
        None => (StatusCode::OK, 0, size),
    };
    if status == StatusCode::PARTIAL_CONTENT {
        b = b.header(header::CONTENT_RANGE, format!("bytes {}-{}/{}", start, start + len.saturating_sub(1), size));
    }
    let mut body = vec![0u8; len as usize];
    if f.seek(SeekFrom::Start(start)).is_err() || f.read_exact(&mut body).is_err() {
        return plain(StatusCode::INTERNAL_SERVER_ERROR, "Read failed");
    }
    b.status(status).header(header::CONTENT_LENGTH, len).body(body).unwrap_or_default()
}

// ── Data views ──────────────────────────────────────────────────────────────

#[derive(Serialize)]
pub struct TextView {
    pub text: String,
    pub truncated: bool,
    pub binary: bool,
}

/// Read a file as text (UTF-8, or UTF-16 with BOM). Binary files are flagged.
pub fn text(path: &Path) -> Result<TextView, String> {
    let f = File::open(path).map_err(|e| e.to_string())?;
    let size = f.metadata().map(|m| m.len()).unwrap_or(0);
    let mut buf = Vec::new();
    f.take(MAX_TEXT).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    let truncated = size > MAX_TEXT;
    if buf.len() >= 2 && (buf[0..2] == [0xFF, 0xFE] || buf[0..2] == [0xFE, 0xFF]) {
        let le = buf[0] == 0xFF;
        let units: Vec<u16> = buf[2..].as_chunks::<2>().0.iter().map(|c| if le { u16::from_le_bytes(*c) } else { u16::from_be_bytes(*c) }).collect();
        return Ok(TextView { text: String::from_utf16_lossy(&units), truncated, binary: false });
    }
    let start = if buf.starts_with(&[0xEF, 0xBB, 0xBF]) { 3 } else { 0 };
    let sample = &buf[start..buf.len().min(start + 8192)];
    let binary = sample.contains(&0) || sample.iter().filter(|&&b| b < 9 || (b > 13 && b < 32)).count() * 20 > sample.len().max(1);
    if binary {
        return Ok(TextView { text: String::new(), truncated, binary: true });
    }
    Ok(TextView { text: String::from_utf8_lossy(&buf[start..]).into_owned(), truncated, binary: false })
}

#[derive(Serialize)]
pub struct Sheet {
    pub name: String,
    pub rows: Vec<Vec<String>>,
    pub truncated: bool,
}

/// Spreadsheet cells (XLSX/XLSM/XLS/ODS), capped per sheet.
pub fn sheets(path: &Path) -> Result<Vec<Sheet>, String> {
    use calamine::{Reader, open_workbook_auto};
    let run = || -> Result<Vec<Sheet>, String> {
        let mut wb = open_workbook_auto(path).map_err(|e| format!("Cannot read workbook: {}", e))?;
        let mut out = Vec::new();
        for name in wb.sheet_names().to_vec() {
            let Ok(range) = wb.worksheet_range(&name) else { continue };
            let mut rows = Vec::new();
            let mut truncated = false;
            for (i, row) in range.rows().enumerate() {
                if i >= MAX_ROWS {
                    truncated = true;
                    break;
                }
                if row.len() > MAX_COLS {
                    truncated = true;
                }
                rows.push(row.iter().take(MAX_COLS).map(|c| c.to_string()).collect());
            }
            out.push(Sheet { name, rows, truncated });
        }
        Ok(out)
    };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).unwrap_or_else(|_| Err("This workbook could not be read.".into()))
}

#[derive(Serialize)]
pub struct DocView {
    /// One entry per slide (PPTX/ODP) or a single entry for documents.
    pub pages: Vec<String>,
}

/// Readable text of DOCX/ODT/PPTX/ODP/RTF (and PDF on Linux).
pub fn document(path: &Path) -> Result<DocView, String> {
    let text = extract::extract(path).ok_or("No readable text in this file.")?;
    let pages = text.split(extract::PAGE_BREAK).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    Ok(DocView { pages })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        assert_eq!(parse_range("bytes=0-", 100), Some((0, 99)));
        assert_eq!(parse_range("bytes=10-19", 100), Some((10, 19)));
        assert_eq!(parse_range("bytes=-10", 100), Some((90, 99)));
        assert_eq!(parse_range("bytes=50-500", 100), Some((50, 99)));
        assert_eq!(parse_range("bytes=200-", 100), None);
        assert_eq!(parse_range("items=0-1", 100), None);
    }

    #[test]
    fn tokens_expire_and_cap() {
        let t = Tokens::default();
        let a = t.issue(PathBuf::from("a")).unwrap();
        assert_eq!(a.len(), 32);
        assert_eq!(t.resolve(&a), Some(PathBuf::from("a")));
        for i in 0..MAX_LIVE_TOKENS {
            t.issue(PathBuf::from(format!("x{}", i))).unwrap();
        }
        assert_eq!(t.resolve(&a), None, "oldest token is dropped");
        assert_eq!(t.resolve("not-a-token"), None);
    }

    #[test]
    fn text_detects_binary_and_utf16() {
        let d = std::env::temp_dir().join(format!("p6-view-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("b.bin"), [0u8, 1, 2, 3, 0, 0]).unwrap();
        assert!(text(&d.join("b.bin")).unwrap().binary);
        std::fs::write(d.join("u.txt"), [0xFF, 0xFE, b'h', 0, b'i', 0]).unwrap();
        assert_eq!(text(&d.join("u.txt")).unwrap().text, "hi");
        std::fs::write(d.join("a.txt"), "héllo").unwrap();
        assert_eq!(text(&d.join("a.txt")).unwrap().text, "héllo");
        let _ = std::fs::remove_dir_all(&d);
    }
}
