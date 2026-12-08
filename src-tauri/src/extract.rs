//! Text extraction for content indexing and for the AI "read file" tool.
//! Every extractor is isolated: panics are caught and PDF parsing has a time limit,
//! so one broken file can never stop indexing.

use std::io::Read;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

/// Max characters kept per document.
pub const MAX_CHARS: usize = 200_000;
/// Separates slides (PPTX/ODP parts) in extracted text.
pub const PAGE_BREAK: char = '\u{c}';
/// Files bigger than this are indexed by name only.
pub const MAX_FILE_BYTES: u64 = 60 * 1024 * 1024;

const TEXT_EXTS: &[&str] = &[
    "txt",
    "md",
    "markdown",
    "csv",
    "tsv",
    "json",
    "xml",
    "html",
    "htm",
    "yaml",
    "yml",
    "toml",
    "ini",
    "cfg",
    "conf",
    "log",
    "rtf",
    "sql",
    "py",
    "js",
    "ts",
    "tsx",
    "jsx",
    "rs",
    "go",
    "java",
    "c",
    "h",
    "cpp",
    "hpp",
    "cs",
    "php",
    "rb",
    "sh",
    "ps1",
    "bat",
    "css",
    "scss",
    "vue",
    "svelte",
    "kt",
    "swift",
    "dart",
    "env",
    "properties",
    "tex",
    "srt",
    "vtt",
];

/// Whether `ext` (lowercase, no dot) has a content extractor.
pub fn supported(ext: &str) -> bool {
    TEXT_EXTS.contains(&ext) || matches!(ext, "pdf" | "docx" | "pptx" | "xlsx" | "xlsm" | "xls" | "ods" | "odt" | "odp")
}

fn truncate(mut s: String) -> String {
    if s.len() > MAX_CHARS {
        let mut cut = MAX_CHARS;
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        s.truncate(cut);
    }
    s
}

/// Extract plain text. Returns `None` for unsupported, unreadable or empty files.
pub fn extract(path: &Path) -> Option<String> {
    let ext = path.extension()?.to_string_lossy().to_lowercase();
    if !supported(&ext) {
        return None;
    }
    if std::fs::metadata(path).ok()?.len() > MAX_FILE_BYTES {
        return None;
    }
    let p = path.to_path_buf();
    let text = match ext.as_str() {
        "pdf" => with_timeout(Duration::from_secs(20), move || pdf(&p)),
        _ => std::panic::catch_unwind(move || match ext.as_str() {
            "docx" => ooxml(&p, |n| n == "word/document.xml", "t", "p"),
            "pptx" => ooxml(&p, |n| n.starts_with("ppt/slides/slide") && n.ends_with(".xml"), "t", "p"),
            "odt" | "odp" => ooxml(&p, |n| n == "content.xml", "span", "p").or_else(|| ooxml(&p, |n| n == "content.xml", "p", "p")),
            "xlsx" | "xlsm" | "xls" | "ods" => sheet(&p),
            _ => plain(&p),
        })
        .ok()
        .flatten(),
    }?;
    let text = truncate(text);
    if text.trim().is_empty() { None } else { Some(text) }
}

/// Run `f` on a helper thread; give up after `limit` (the thread is left to finish).
fn with_timeout<F>(limit: Duration, f: F) -> Option<String>
where
    F: FnOnce() -> Option<String> + Send + 'static,
{
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("p6-extract".into())
        .spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).ok().flatten();
            let _ = tx.send(r);
        })
        .ok()?;
    rx.recv_timeout(limit).ok().flatten()
}

fn plain(path: &Path) -> Option<String> {
    let mut buf = Vec::new();
    std::fs::File::open(path).ok()?.take(2 * 1024 * 1024).read_to_end(&mut buf).ok()?;
    if buf.iter().take(4096).any(|&b| b == 0) {
        return None; // binary
    }
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn pdf(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    pdf_extract::extract_text_from_mem(&bytes).ok()
}

/// Text from zipped XML documents (DOCX/PPTX/ODT): collect text inside `<text_tag>`
/// elements, newline after each `<para_tag>`.
fn ooxml(path: &Path, want: impl Fn(&str) -> bool, text_tag: &str, para_tag: &str) -> Option<String> {
    use quick_xml::events::Event;
    let file = std::fs::File::open(path).ok()?;
    let mut zip = zip::ZipArchive::new(file).ok()?;
    let mut names: Vec<String> = zip.file_names().filter_map(|n| n.ok()).filter(|n| want(n)).map(|n| n.into_owned()).collect();
    names.sort_by(|a, b| crate::fsops::natural_cmp(a, b));
    let mut out = String::new();
    for name in names {
        let mut xml = String::new();
        zip.by_name(&name).ok()?.read_to_string(&mut xml).ok()?;
        let mut reader = quick_xml::Reader::from_str(&xml);
        let mut in_text = false;
        loop {
            match reader.read_event() {
                Ok(Event::Start(e)) if e.local_name().as_ref() == text_tag => in_text = true,
                Ok(Event::End(e)) => {
                    let n = e.local_name();
                    if n.as_ref() == text_tag {
                        in_text = false;
                    }
                    if n.as_ref() == para_tag {
                        out.push('\n');
                    }
                }
                Ok(Event::Text(t)) if in_text => {
                    out.push_str(&t.xml10_content());
                }
                // Entities (&amp; &#8217; ...) arrive as separate events.
                Ok(Event::GeneralRef(r)) if in_text => {
                    if let Ok(Some(c)) = r.resolve_char_ref() {
                        out.push(c);
                    } else {
                        out.push_str(match r.into_inner().as_ref() {
                            "amp" => "&",
                            "lt" => "<",
                            "gt" => ">",
                            "quot" => "\"",
                            "apos" => "'",
                            _ => "",
                        });
                    }
                }
                Ok(Event::Empty(e)) if e.local_name().as_ref() == "tab" => out.push('\t'),
                Ok(Event::Empty(e)) if matches!(e.local_name().as_ref(), "br" | "line-break") => out.push('\n'),
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
        }
        out.push(PAGE_BREAK); // one part per slide / document part
        if out.len() > MAX_CHARS {
            break;
        }
    }
    Some(out)
}

fn sheet(path: &Path) -> Option<String> {
    use calamine::{Reader, open_workbook_auto};
    let mut wb = open_workbook_auto(path).ok()?;
    let mut out = String::new();
    for name in wb.sheet_names().to_vec() {
        if let Ok(range) = wb.worksheet_range(&name) {
            out.push_str(&format!("[{}]\n", name));
            for row in range.rows() {
                let cells: Vec<String> = row.iter().map(|c| c.to_string()).filter(|s| !s.is_empty()).collect();
                if !cells.is_empty() {
                    out.push_str(&cells.join(" | "));
                    out.push('\n');
                }
                if out.len() > MAX_CHARS {
                    return Some(out);
                }
            }
        }
    }
    Some(out)
}
