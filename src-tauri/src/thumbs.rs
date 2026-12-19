//! Thumbnails for Tiles, Large icons and Photos, served at
//! `http://p6thumb.localhost/t?s=<px>&m=<mtime>&p=<path>` (Linux: `p6thumb://localhost/…`).
//!
//! - Windows: the shell's thumbnail API (photos, videos, PDFs, Office files, camera
//!   formats: whatever has a thumbnail handler).
//! - Linux: the freedesktop thumbnail cache, else decoded here (common image types).
//!
//! Made thumbnails are kept on disk, keyed by path, size, modified time and requested
//! size. Requests wait on a small worker pool that takes the newest first, so the
//! rows on screen load before ones scrolled past.

use parking_lot::{Condvar, Mutex};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use tauri::http::{Request, Response, StatusCode, header};

const WORKERS: usize = 4;
/// Requests beyond this are old (scrolled past): the oldest are dropped.
const MAX_WAITING: usize = 300;
/// Disk cache size kept after a trim.
const CACHE_MAX: u64 = 400 << 20;

type Reply = Box<dyn FnOnce(Response<Vec<u8>>) + Send>;

struct Job {
    path: PathBuf,
    px: u32,
    reply: Reply,
}

static QUEUE: Mutex<Vec<Job>> = Mutex::new(Vec::new());
static READY: Condvar = Condvar::new();
static STARTED: std::sync::Once = std::sync::Once::new();

fn cache_dir() -> PathBuf {
    crate::indexer::data_dir().join("thumbs")
}

fn empty(status: StatusCode) -> Response<Vec<u8>> {
    Response::builder().status(status).header(header::CACHE_CONTROL, "no-store").body(Vec::new()).unwrap_or_default()
}

fn image(bytes: Vec<u8>, mime: &str) -> Response<Vec<u8>> {
    Response::builder()
        .header(header::CONTENT_TYPE, mime)
        // The URL carries the modified time, so a cached copy is never stale.
        .header(header::CACHE_CONTROL, "max-age=86400")
        .header("X-Content-Type-Options", "nosniff")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .body(bytes)
        .unwrap_or_default()
}

/// Take a request; the reply comes from a worker.
pub fn serve(req: &Request<Vec<u8>>, reply: Reply) {
    let q = req.uri().query().unwrap_or("");
    let mut px = 0u32;
    let mut path = String::new();
    for kv in q.split('&') {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        match k {
            "s" => px = v.parse().unwrap_or(0),
            "p" => path = percent_encoding::percent_decode_str(v).decode_utf8_lossy().to_string(),
            _ => {}
        }
    }
    let p = PathBuf::from(&path);
    if !(16..=1024).contains(&px) || path.is_empty() || path.contains('\0') || !p.is_absolute() {
        return reply(empty(StatusCode::BAD_REQUEST));
    }
    STARTED.call_once(|| {
        for _ in 0..WORKERS {
            std::thread::spawn(worker);
        }
        std::thread::spawn(trim);
    });
    let mut q = QUEUE.lock();
    q.push(Job { path: p, px, reply });
    if q.len() > MAX_WAITING {
        let extra = q.len() - MAX_WAITING;
        let old: Vec<Job> = q.drain(..extra).collect();
        drop(q);
        for j in old {
            (j.reply)(empty(StatusCode::SERVICE_UNAVAILABLE));
        }
    } else {
        drop(q);
    }
    READY.notify_one();
}

fn worker() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    loop {
        let job = {
            let mut q = QUEUE.lock();
            loop {
                if let Some(j) = q.pop() {
                    break j; // newest first
                }
                READY.wait(&mut q);
            }
        };
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| thumb(&job.path, job.px)));
        (job.reply)(match res {
            Ok(Some((bytes, mime))) => image(bytes, mime),
            _ => empty(StatusCode::NOT_FOUND),
        });
    }
}

/// A thumbnail as (bytes, mime), from the disk cache or made now.
fn thumb(path: &Path, px: u32) -> Option<(Vec<u8>, &'static str)> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let key = {
        let mut h = Sha256::new();
        h.update(crate::fsops::to_string(path).as_bytes());
        h.update(meta.len().to_le_bytes());
        h.update(crate::fsops::mtime_ms(&meta).to_le_bytes());
        h.update(px.to_le_bytes());
        h.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect::<String>()
    };
    let dir = cache_dir();
    for (ext, mime) in [("jpg", "image/jpeg"), ("png", "image/png")] {
        if let Ok(b) = fs::read(dir.join(format!("{key}.{ext}"))) {
            return Some((b, mime));
        }
    }
    let (w, h, mut bgra) = make(path, px)?;
    let (bytes, ext, mime) = encode(w, h, &mut bgra)?;
    if fs::create_dir_all(&dir).is_ok() {
        let tmp = dir.join(format!("{key}.tmp"));
        if fs::write(&tmp, &bytes).is_ok() {
            let _ = fs::rename(&tmp, dir.join(format!("{key}.{ext}")));
        }
    }
    Some((bytes, mime))
}

/// Opaque pictures become JPEG (small); ones with transparency PNG.
fn encode(w: u32, h: u32, bgra: &mut [u8]) -> Option<(Vec<u8>, &'static str, &'static str)> {
    let alpha: Vec<u8> = bgra.as_chunks::<4>().0.iter().map(|p| p[3]).collect();
    let opaque = alpha.iter().all(|&a| a == 255) || alpha.iter().all(|&a| a == 0);
    let mut out = Vec::new();
    if opaque {
        let enc = jpeg_encoder::Encoder::new(&mut out, 82);
        enc.encode(bgra, w as u16, h as u16, jpeg_encoder::ColorType::Bgra).ok()?;
        return Some((out, "jpg", "image/jpeg"));
    }
    // BGRA (premultiplied, as Windows gives it) → straight RGBA.
    for p in bgra.as_chunks_mut::<4>().0 {
        let a = p[3] as u32;
        let (b, g, r) = (p[0] as u32, p[1] as u32, p[2] as u32);
        let un = |c: u32| (c * 255).checked_div(a).unwrap_or(0).min(255) as u8;
        p[0] = un(r);
        p[1] = un(g);
        p[2] = un(b);
    }
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    let mut wr = enc.write_header().ok()?;
    wr.write_image_data(bgra).ok()?;
    wr.finish().ok()?;
    Some((out, "png", "image/png"))
}

/// Pixels (width, height, BGRA premultiplied) no larger than `px` on either side.
#[cfg(windows)]
fn make(path: &Path, px: u32) -> Option<(u32, u32, Vec<u8>)> {
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDIBits, GetObjectW, HGDIOBJ};
    use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_RESIZETOFIT, SIIGBF_THUMBNAILONLY};
    use windows::core::PCWSTR;
    let wide: Vec<u16> = path.as_os_str().to_string_lossy().encode_utf16().chain(Some(0)).collect();
    unsafe {
        let f: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()?;
        let side = px as i32;
        let hbmp = f.GetImage(SIZE { cx: side, cy: side }, SIIGBF_RESIZETOFIT | SIIGBF_THUMBNAILONLY).ok()?;
        let mut bm = BITMAP::default();
        let got = GetObjectW(HGDIOBJ(hbmp.0), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _));
        let (w, h) = (bm.bmWidth.max(0) as u32, bm.bmHeight.unsigned_abs());
        let mut out = None;
        if got != 0 && w > 0 && h > 0 && w <= 4096 && h <= 4096 {
            let mut info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32), // top-down rows
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut buf = vec![0u8; (w * h * 4) as usize];
            let dc = CreateCompatibleDC(None);
            let lines = GetDIBits(dc, hbmp, 0, h, Some(buf.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS);
            let _ = DeleteDC(dc);
            if lines == h as i32 {
                out = Some((w, h, buf));
            }
        }
        let _ = DeleteObject(HGDIOBJ(hbmp.0));
        out
    }
}

#[cfg(target_os = "linux")]
fn make(path: &Path, px: u32) -> Option<(u32, u32, Vec<u8>)> {
    // The desktop's own cache first (made by the file manager or image viewer).
    let uri = format!("file://{}", percent_encoding::utf8_percent_encode(&crate::fsops::to_string(path), &URI));
    let name = format!("{:x}.png", md5::Md5::digest(uri.as_bytes()));
    let sizes: &[(&str, u32)] = &[("normal", 128), ("large", 256), ("x-large", 512), ("xx-large", 1024)];
    let src_mtime = fs::metadata(path).and_then(|m| m.modified()).ok()?;
    let cached = dirs::cache_dir().and_then(|c| {
        sizes.iter().filter(|(_, s)| *s >= px.min(1024)).find_map(|(d, _)| {
            let f = c.join("thumbnails").join(d).join(&name);
            let newer = fs::metadata(&f).and_then(|m| m.modified()).is_ok_and(|t| t >= src_mtime);
            newer.then_some(f)
        })
    });
    let img = match cached {
        Some(f) => image::open(f).ok()?,
        None => {
            // Decoding a huge picture only for a thumbnail is not worth it.
            if fs::metadata(path).ok()?.len() > 80 << 20 {
                return None;
            }
            image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.decode().ok()?
        }
    };
    let t = img.thumbnail(px, px).to_rgba8();
    let (w, h) = t.dimensions();
    let mut bgra = t.into_raw();
    for p in bgra.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
        // Premultiply, as `encode` expects.
        let a = p[3] as u32;
        for c in &mut p[..3] {
            *c = (*c as u32 * a / 255) as u8;
        }
    }
    Some((w, h, bgra))
}

#[cfg(target_os = "linux")]
const URI: percent_encoding::AsciiSet = percent_encoding::NON_ALPHANUMERIC.remove(b'/').remove(b'-').remove(b'_').remove(b'.').remove(b'~');

#[cfg(not(any(windows, target_os = "linux")))]
fn make(_path: &Path, _px: u32) -> Option<(u32, u32, Vec<u8>)> {
    None
}

/// Keep the disk cache under `CACHE_MAX`: drop the least recently written.
fn trim() {
    let Ok(rd) = fs::read_dir(cache_dir()) else { return };
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            Some((m.modified().ok()?, m.len(), e.path()))
        })
        .collect();
    let total: u64 = files.iter().map(|f| f.1).sum();
    if total <= CACHE_MAX {
        return;
    }
    files.sort();
    let mut over = total - CACHE_MAX * 3 / 4;
    for (_, len, p) in files {
        if over == 0 {
            break;
        }
        if fs::remove_file(&p).is_ok() {
            over = over.saturating_sub(len);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_opaque_as_jpeg_and_transparent_as_png() {
        let mut opaque = vec![255u8; 8 * 8 * 4];
        assert_eq!(encode(8, 8, &mut opaque).unwrap().1, "jpg");
        let mut clear = vec![0u8; 8 * 8 * 4];
        clear[3] = 128;
        let (bytes, ext, _) = encode(8, 8, &mut clear).unwrap();
        assert_eq!(ext, "png");
        assert_eq!(&bytes[1..4], b"PNG");
    }

    #[cfg(windows)]
    #[test]
    fn a_bmp_gets_a_thumbnail_from_the_shell() {
        // A 2x2 BMP: Windows has a thumbnail handler for it.
        let p = std::env::temp_dir().join(format!("p6-thumb-{}.bmp", std::process::id()));
        let mut b = vec![];
        b.extend(b"BM");
        b.extend(&(54u32 + 16).to_le_bytes());
        b.extend(&[0u8; 4]);
        b.extend(&54u32.to_le_bytes());
        b.extend(&40u32.to_le_bytes());
        b.extend(&2i32.to_le_bytes());
        b.extend(&2i32.to_le_bytes());
        b.extend(&1u16.to_le_bytes());
        b.extend(&24u16.to_le_bytes());
        b.extend(&[0u8; 24]);
        b.extend(&[0, 0, 255, 0, 255, 0, 0, 0, 255, 0, 0, 255, 255, 255, 255, 0]);
        fs::write(&p, b).unwrap();
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        let got = make(&p, 64);
        let _ = fs::remove_file(&p);
        let (w, h, px) = got.expect("a thumbnail");
        assert!(w > 0 && h > 0 && px.len() == (w * h * 4) as usize);
    }
}
