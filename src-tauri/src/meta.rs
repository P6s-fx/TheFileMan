//! File metadata for the extra Details columns (docs/02-FEATURES.md A11.4):
//! dimensions, duration, date taken, authors / artist, title, album, camera.
//!
//! Windows asks the Windows Property System, so the values match Explorer's
//! columns for every format that has a property handler. Everywhere (and on
//! Windows for anything the system leaves blank) the file's own header is read:
//! picture size, EXIF date taken and camera, audio tags. Only headers are read,
//! never whole files.

use rayon::prelude::*;
use serde::Serialize;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

#[derive(Serialize, Default, Debug, Clone, PartialEq)]
pub struct Meta {
    /// Width and height in pixels (pictures and videos).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub w: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub h: Option<u32>,
    /// Duration in seconds (audio and video).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dur: Option<f64>,
    /// Date taken, milliseconds since the Unix epoch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub taken: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub camera: Option<String>,
}

impl Meta {
    /// Fill whatever is still blank from `other`.
    fn fill(&mut self, other: Meta) {
        if self.w.is_none() || self.h.is_none() {
            self.w = other.w;
            self.h = other.h;
        }
        self.dur = self.dur.or(other.dur);
        self.taken = self.taken.or(other.taken);
        self.author = self.author.take().or(other.author);
        self.title = self.title.take().or(other.title);
        self.album = self.album.take().or(other.album);
        self.camera = self.camera.take().or(other.camera);
    }
}

/// Longest text kept for one value (a tag can hold anything).
const MAX_TEXT: usize = 300;

fn clean(s: &str) -> Option<String> {
    let t: String = s.trim().trim_matches('\0').chars().filter(|c| !c.is_control()).take(MAX_TEXT).collect();
    let t = t.trim().to_string();
    (!t.is_empty()).then_some(t)
}

const PICTURES: &[&str] = &[
    "jpg", "jpeg", "jfif", "png", "gif", "bmp", "webp", "tif", "tiff", "heic", "heif", "avif", "ico", "psd", "dng", "cr2", "nef", "arw", "orf", "rw2", "raf", "tga", "dds", "qoi",
    "exr", "hdr", "jxl",
];
const EXIF: &[&str] = &["jpg", "jpeg", "jfif", "tif", "tiff", "heic", "heif", "avif", "dng", "cr2", "nef", "arw", "orf", "rw2", "raf"];
const AUDIO: &[&str] = &["mp3", "flac", "ogg", "oga", "opus", "m4a", "m4b", "aac", "wav", "aiff", "aif", "ape", "wv", "mpc", "spx", "mp4", "m4v"];

/// What the file's own header says.
pub fn read_portable(path: &Path) -> Meta {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let ext = ext.as_str();
    let mut m = Meta::default();
    if PICTURES.contains(&ext)
        && let Ok(sz) = imagesize::size(path)
    {
        m.w = u32::try_from(sz.width).ok();
        m.h = u32::try_from(sz.height).ok();
    }
    if EXIF.contains(&ext) {
        m.fill(read_exif(path));
    }
    if AUDIO.contains(&ext) {
        m.fill(read_audio(path));
    }
    m
}

fn read_exif(path: &Path) -> Meta {
    use exif::{In, Tag, Value};
    let mut m = Meta::default();
    let Ok(f) = File::open(path) else { return m };
    let Ok(x) = exif::Reader::new().read_from_container(&mut BufReader::new(f)) else { return m };
    let text = |tag: Tag| -> Option<String> {
        match &x.get_field(tag, In::PRIMARY)?.value {
            Value::Ascii(v) => v.first().and_then(|b| clean(&String::from_utf8_lossy(b))),
            _ => None,
        }
    };
    if let Some(Value::Ascii(v)) = x.get_field(Tag::DateTimeOriginal, In::PRIMARY).map(|f| &f.value)
        && let Some(raw) = v.first()
        && let Ok(dt) = exif::DateTime::from_ascii(raw)
    {
        m.taken = local_ms(dt.year.into(), dt.month.into(), dt.day.into(), dt.hour.into(), dt.minute.into(), dt.second.into());
    }
    m.camera = match (text(Tag::Make), text(Tag::Model)) {
        // "Canon" + "Canon EOS R5": don't say the make twice.
        (Some(make), Some(model)) if model.to_lowercase().starts_with(&make.to_lowercase()) => Some(model),
        (Some(make), Some(model)) => Some(format!("{make} {model}")),
        (a, b) => b.or(a),
    };
    m.author = text(Tag::Artist);
    m
}

/// EXIF dates have no time zone: they are the camera's local time.
fn local_ms(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> Option<i64> {
    use chrono::{Local, NaiveDate, TimeZone};
    let naive = NaiveDate::from_ymd_opt(y, mo, d)?.and_hms_opt(h, mi, s)?;
    Local.from_local_datetime(&naive).earliest().map(|t| t.timestamp_millis())
}

fn read_audio(path: &Path) -> Meta {
    use lofty::prelude::*;
    let mut m = Meta::default();
    let Ok(f) = lofty::read_from_path(path) else { return m };
    let d = f.properties().duration().as_secs_f64();
    if d > 0.0 {
        m.dur = Some(d);
    }
    if let Some(t) = f.primary_tag().or_else(|| f.first_tag()) {
        m.author = t.artist().and_then(|s| clean(&s));
        m.title = t.title().and_then(|s| clean(&s));
        m.album = t.album().and_then(|s| clean(&s));
    }
    m
}

#[cfg(windows)]
mod win {
    use super::{Meta, clean};
    use std::path::Path;
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::Storage::EnhancedStorage::*;
    use windows::Win32::System::Com::StructuredStorage::{
        PROPVARIANT, PropVariantClear, PropVariantToFileTime, PropVariantToStringAlloc, PropVariantToUInt32, PropVariantToUInt64,
    };
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize};
    use windows::Win32::System::Variant::{PSTF_UTC, VT_EMPTY};
    use windows::Win32::UI::Shell::PropertiesSystem::{GPS_BESTEFFORT, IPropertyStore, SHGetPropertyStoreFromParsingName};
    use windows::core::{HSTRING, PCWSTR};

    /// COM for the life of one worker thread.
    pub struct Com(bool);
    impl Com {
        pub fn init() -> Com {
            Com(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
        }
    }
    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    /// One property, cleared after use.
    struct Prop(PROPVARIANT);
    impl Drop for Prop {
        fn drop(&mut self) {
            let _ = unsafe { PropVariantClear(&mut self.0) };
        }
    }

    fn get(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<Prop> {
        let v = Prop(unsafe { store.GetValue(key) }.ok()?);
        (unsafe { v.0.Anonymous.Anonymous.vt } != VT_EMPTY).then_some(v)
    }
    fn u32_of(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<u32> {
        get(store, key).and_then(|v| unsafe { PropVariantToUInt32(&v.0) }.ok()).filter(|&n| n > 0)
    }
    fn text_of(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
        let v = get(store, key)?;
        let p = unsafe { PropVariantToStringAlloc(&v.0) }.ok()?;
        let s = unsafe { p.to_string() }.ok();
        unsafe { CoTaskMemFree(Some(p.0 as _)) };
        s.and_then(|s| clean(&s))
    }

    pub fn read(path: &Path) -> Meta {
        let mut m = Meta::default();
        let wide = HSTRING::from(path.as_os_str());
        // GPS_BESTEFFORT: a handler that fails still gives what it can. Read-only
        // (never GPS_READWRITE, which would lock the file).
        let Ok(store) = (unsafe { SHGetPropertyStoreFromParsingName::<_, _, IPropertyStore>(PCWSTR(wide.as_ptr()), None, GPS_BESTEFFORT) }) else { return m };
        m.w = u32_of(&store, &PKEY_Image_HorizontalSize).or_else(|| u32_of(&store, &PKEY_Video_FrameWidth));
        m.h = u32_of(&store, &PKEY_Image_VerticalSize).or_else(|| u32_of(&store, &PKEY_Video_FrameHeight));
        if let Some(v) = get(&store, &PKEY_Media_Duration)
            && let Ok(hns) = unsafe { PropVariantToUInt64(&v.0) }
            && hns > 0
        {
            m.dur = Some(hns as f64 / 10_000_000.0);
        }
        if let Some(v) = get(&store, &PKEY_Photo_DateTaken)
            && let Ok(ft) = unsafe { PropVariantToFileTime(&v.0, PSTF_UTC) }
        {
            let t = ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64;
            // FILETIME counts 100 ns from 1601; the Unix epoch is 11,644,473,600 s later.
            if t > 0 {
                m.taken = Some((t / 10_000) as i64 - 11_644_473_600_000);
            }
        }
        m.author = text_of(&store, &PKEY_Music_Artist).or_else(|| text_of(&store, &PKEY_Author));
        m.title = text_of(&store, &PKEY_Title);
        m.album = text_of(&store, &PKEY_Music_AlbumTitle);
        m.camera = match (text_of(&store, &PKEY_Photo_CameraManufacturer), text_of(&store, &PKEY_Photo_CameraModel)) {
            (Some(make), Some(model)) if model.to_lowercase().starts_with(&make.to_lowercase()) => Some(model),
            (Some(make), Some(model)) => Some(format!("{make} {model}")),
            (a, b) => b.or(a),
        };
        m
    }
}

/// Metadata for one file. Pictures and audio: their own header first (fast);
/// on Windows the Property System fills what that leaves blank, and handles
/// everything else (video, documents), with the same values as Explorer.
pub fn read(path: &Path) -> Meta {
    if !path.is_file() {
        return Meta::default();
    }
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let own_header = PICTURES.contains(&ext.as_str()) || AUDIO.contains(&ext.as_str());
    let m = if own_header { read_portable(path) } else { Meta::default() };
    #[cfg(windows)]
    {
        let mut m = m;
        let complete = if PICTURES.contains(&ext.as_str()) { m.w.is_some() } else { m.dur.is_some() };
        if !(own_header && complete) {
            m.fill(win::read(path));
        }
        m
    }
    #[cfg(not(windows))]
    m
}

/// Metadata for many files, in parallel. The order of the answer is the order asked.
pub fn read_many(paths: &[String]) -> Vec<Meta> {
    paths
        .par_iter()
        .map_init(
            || {
                #[cfg(windows)]
                let com = win::Com::init();
                #[cfg(not(windows))]
                let com = ();
                com
            },
            |_, p| read(Path::new(p)),
        )
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("p6-meta-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d.join(name)
    }

    #[test]
    fn picture_size_from_header() {
        let p = tmp("a.png");
        let mut f = File::create(&p).unwrap();
        let mut enc = png::Encoder::new(&mut f, 7, 3);
        enc.set_color(png::ColorType::Grayscale);
        enc.write_header().unwrap().write_image_data(&[0u8; 21]).unwrap();
        drop(f);
        let m = read_portable(&p);
        assert_eq!((m.w, m.h), (Some(7), Some(3)));
        let m = read(&p);
        assert_eq!((m.w, m.h), (Some(7), Some(3)));
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn unknown_or_missing_files_give_blanks() {
        let p = tmp("notes.xyz");
        File::create(&p).unwrap().write_all(b"hello").unwrap();
        assert_eq!(read(&p), Meta::default());
        assert_eq!(read(&p.with_file_name("gone.jpg")), Meta::default());
        // A folder is not read at all.
        assert_eq!(read(p.parent().unwrap()), Meta::default());
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    /// Timing on a real folder: `P6_META_BENCH=<folder> cargo test bench_folder -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_folder() {
        let Ok(dir) = std::env::var("P6_META_BENCH") else { return };
        let paths: Vec<String> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path().to_string_lossy().to_string()).collect();
        let t = std::time::Instant::now();
        for chunk in paths.chunks(400) {
            let got = read_many(chunk);
            assert_eq!(got.len(), chunk.len());
        }
        println!("{} files in {:?}", paths.len(), t.elapsed());
    }

    #[test]
    fn text_is_trimmed_and_capped() {
        assert_eq!(clean("  Ann\0 "), Some("Ann".into()));
        assert_eq!(clean("\u{7}"), None);
        assert_eq!(clean(&"x".repeat(1000)).map(|s| s.len()), Some(MAX_TEXT));
    }
}
