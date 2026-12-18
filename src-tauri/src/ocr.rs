//! Text in pictures and scanned PDFs (docs/02-FEATURES.md A12.6). Local only:
//! Windows uses its built-in OCR (Windows.Media.Ocr, with Windows.Data.Pdf to
//! render PDF pages); Linux uses `tesseract` (and `pdftoppm` for PDFs) when they
//! are installed. Off by default.

/// Pictures OCR can read.
pub fn is_picture(ext: &str) -> bool {
    matches!(ext, "png" | "jpg" | "jpeg" | "jfif" | "bmp" | "tif" | "tiff" | "gif" | "webp" | "heic")
}

pub const MAX_PDF_PAGES: u32 = 20;

/// Can this computer do OCR at all?
pub fn available() -> bool {
    imp::available()
}

/// The text in a picture or scanned PDF, or None.
pub fn read(path: &std::path::Path) -> Option<String> {
    let t = imp::read(path)?;
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    (t.chars().filter(|c| c.is_alphanumeric()).count() >= 3).then_some(t)
}

#[cfg(windows)]
mod imp {
    use std::path::Path;
    use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
    use windows::Graphics::Imaging::{BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat, BitmapTransform, ColorManagementMode, ExifOrientationMode, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::{IRandomAccessStream, InMemoryRandomAccessStream};
    use windows::Storage::{FileAccessMode, StorageFile};
    use windows::core::HSTRING;

    pub fn available() -> bool {
        OcrEngine::TryCreateFromUserProfileLanguages().is_ok()
    }

    /// Decode, scale down to what OCR accepts, and read.
    fn ocr_stream(engine: &OcrEngine, stream: &IRandomAccessStream) -> windows::core::Result<String> {
        let dec = BitmapDecoder::CreateAsync(stream)?.join()?;
        let (w, h) = (dec.OrientedPixelWidth()?, dec.OrientedPixelHeight()?);
        let max = OcrEngine::MaxImageDimension()?.max(1);
        let t = BitmapTransform::new()?;
        if w > max || h > max {
            let k = max as f64 / w.max(h) as f64;
            t.SetScaledWidth(((w as f64 * k) as u32).max(1))?;
            t.SetScaledHeight(((h as f64 * k) as u32).max(1))?;
            t.SetInterpolationMode(BitmapInterpolationMode::Fant)?;
        }
        let bmp: SoftwareBitmap = dec
            .GetSoftwareBitmapTransformedAsync(
                BitmapPixelFormat::Bgra8,
                windows::Graphics::Imaging::BitmapAlphaMode::Premultiplied,
                &t,
                ExifOrientationMode::RespectExifOrientation,
                ColorManagementMode::DoNotColorManage,
            )?
            .join()?;
        Ok(engine.RecognizeAsync(&bmp)?.join()?.Text()?.to_string())
    }

    fn run(path: &Path) -> windows::core::Result<String> {
        let engine = OcrEngine::TryCreateFromUserProfileLanguages()?;
        // StorageFile wants a plain Windows path (backslashes only).
        let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path.to_string_lossy().replace('/', "\\")))?.join()?;
        let is_pdf = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
        if !is_pdf {
            let stream = file.OpenAsync(FileAccessMode::Read)?.join()?;
            return ocr_stream(&engine, &stream);
        }
        let doc = PdfDocument::LoadFromFileAsync(&file)?.join()?;
        let mut out = String::new();
        for i in 0..doc.PageCount()?.min(super::MAX_PDF_PAGES) {
            let page = doc.GetPage(i)?;
            let mem = InMemoryRandomAccessStream::new()?;
            // About 150 dpi for a letter page: enough for OCR, small enough to be quick.
            let opts = PdfPageRenderOptions::new()?;
            opts.SetDestinationWidth(1600)?;
            page.RenderWithOptionsToStreamAsync(&mem, &opts)?.join()?;
            let s: IRandomAccessStream = mem.into();
            if let Ok(t) = ocr_stream(&engine, &s) {
                out.push_str(&t);
                out.push('\n');
            }
        }
        Ok(out)
    }

    pub fn read(path: &Path) -> Option<String> {
        // WinRT calls need COM on this thread (multi-threaded apartment is fine).
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        run(path).ok()
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::Path;
    use std::process::{Command, Stdio};

    fn has(cmd: &str) -> bool {
        Command::new(cmd).arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok()
    }

    pub fn available() -> bool {
        has("tesseract")
    }

    fn tesseract(img: &Path) -> Option<String> {
        let out = Command::new("tesseract").arg(img).arg("-").arg("--psm").arg("3").stderr(Stdio::null()).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }

    pub fn read(path: &Path) -> Option<String> {
        if !available() {
            return None;
        }
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
            return tesseract(path);
        }
        if !has("pdftoppm") {
            return None;
        }
        let dir = std::env::temp_dir().join(format!("p6-ocr-{}-{}", std::process::id(), chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)));
        std::fs::create_dir_all(&dir).ok()?;
        let ok = Command::new("pdftoppm")
            .args(["-r", "150", "-png", "-f", "1", "-l", &super::MAX_PDF_PAGES.to_string()])
            .arg(path)
            .arg(dir.join("p"))
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        let mut out = String::new();
        if ok {
            let mut pages: Vec<_> = std::fs::read_dir(&dir).ok()?.flatten().map(|e| e.path()).collect();
            pages.sort();
            for p in pages {
                if let Some(t) = tesseract(&p) {
                    out.push_str(&t);
                    out.push('\n');
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
        Some(out)
    }
}

#[cfg(all(test, windows))]
mod tests {
    /// Needs a picture with text: set P6_OCR_SAMPLE to its path.
    #[test]
    #[ignore]
    fn reads_text_from_a_picture() {
        let p = std::path::PathBuf::from(std::env::var("P6_OCR_SAMPLE").expect("P6_OCR_SAMPLE"));
        assert!(super::available());
        let t = super::read(&p).expect("some text");
        eprintln!("OCR: {t}");
        assert!(t.len() > 5);
    }
}
