//! Plain-English filters (docs/02-FEATURES.md A12.2), turned into the search
//! language locally, with no AI call: "PDFs from last month over 5 MB" →
//! `ext:pdf modified:lastmonth size:>5MB`.

use chrono::{DateTime, Datelike, Duration, Local};

const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

/// Kind words → a filter.
fn kind(w: &str) -> Option<&'static str> {
    Some(match w {
        "pdf" | "pdfs" => "ext:pdf",
        "word" | "docx" => "ext:doc,docx,odt,rtf",
        "spreadsheet" | "spreadsheets" | "excel" | "sheets" | "xlsx" => "ext:xls,xlsx,ods,csv",
        "presentation" | "presentations" | "slides" | "powerpoint" | "pptx" => "ext:ppt,pptx,odp,key",
        "photo" | "photos" | "picture" | "pictures" | "image" | "images" | "pics" => "type:image",
        "video" | "videos" | "movie" | "movies" | "clips" => "type:video",
        "music" | "song" | "songs" | "audio" | "recordings" => "type:audio",
        "document" | "documents" | "docs" => "type:document",
        "archive" | "archives" | "zips" | "zip" => "type:archive",
        "folder" | "folders" | "directories" => "type:folder",
        "code" | "scripts" => "type:code",
        _ => return None,
    })
}

/// Words that only glue a sentence together.
const FILLER: &[&str] = &[
    "a",
    "an",
    "the",
    "all",
    "any",
    "my",
    "our",
    "file",
    "files",
    "that",
    "which",
    "were",
    "was",
    "are",
    "is",
    "be",
    "been",
    "show",
    "find",
    "list",
    "get",
    "me",
    "with",
    "of",
    "on",
    "in",
    "from",
    "since",
    "during",
    "edited",
    "modified",
    "changed",
    "updated",
    "saved",
    "created",
    "made",
    "taken",
    "than",
    "and",
    "some",
    "i",
    "please",
    "what",
    "where",
    "about",
    "regarding",
    "containing",
    "mentioning",
    "for",
    "to",
    "named",
    "called",
    "titled",
];
const CUES: &[&str] = &[
    "from", "since", "during", "in", "over", "under", "above", "below", "bigger", "larger", "smaller", "more", "less", "edited", "modified", "changed", "updated", "saved",
    "created", "taken", "before", "after", "older", "newer",
];

#[derive(Debug, PartialEq)]
pub struct Interpreted {
    /// The query in the search language.
    pub query: String,
    /// The filters alone, for the "Interpreted as" line.
    pub filters: Vec<String>,
}

pub fn interpret(text: &str) -> Option<Interpreted> {
    interpret_at(text, Local::now())
}

fn size_unit(w: &str) -> Option<&'static str> {
    Some(match w {
        "b" | "byte" | "bytes" => "B",
        "kb" | "k" | "kilobytes" => "KB",
        "mb" | "m" | "megabytes" | "meg" | "megs" => "MB",
        "gb" | "g" | "gigabytes" | "gig" | "gigs" => "GB",
        "tb" | "terabytes" => "TB",
        _ => return None,
    })
}

/// "5mb" or "5" + "mb" at `i` → ("5MB", words used).
fn size_at(w: &[String], i: usize) -> Option<(String, usize)> {
    let t = w.get(i)?;
    let split = t.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(t.len());
    if split == 0 {
        return None;
    }
    let (n, rest) = t.split_at(split);
    n.parse::<f64>().ok()?;
    if !rest.is_empty() {
        return size_unit(rest).map(|u| (format!("{n}{u}"), 1));
    }
    let u = size_unit(w.get(i + 1)?)?;
    Some((format!("{n}{u}"), 2))
}

fn year_of(w: &str) -> Option<i32> {
    (w.len() == 4).then(|| w.parse::<i32>().ok()).flatten().filter(|y| (1970..=2100).contains(y))
}

pub fn interpret_at(text: &str, now: DateTime<Local>) -> Option<Interpreted> {
    // Leave queries already written in the search language alone.
    if text.contains(':') || text.contains('"') || text.split_whitespace().any(|w| w == "OR" || w == "NOT" || w.starts_with('-')) {
        return None;
    }
    let w: Vec<String> = text.to_lowercase().split(|c: char| c.is_whitespace() || c == ',' || c == '?').filter(|s| !s.is_empty()).map(str::to_string).collect();
    let today = now.date_naive();
    let mut filters: Vec<String> = vec![];
    let mut words: Vec<String> = vec![];
    let (mut has_time, mut has_size, mut has_kind, mut has_cue) = (false, false, false, false);
    let mut i = 0;
    while i < w.len() {
        let a = w[i].as_str();
        let b = w.get(i + 1).map(String::as_str).unwrap_or("");
        let c = w.get(i + 2).map(String::as_str).unwrap_or("");
        if CUES.contains(&a) {
            has_cue = true;
        }
        // ── time ──
        let period = match (a, b) {
            ("today", _) => Some(("today", 1)),
            ("yesterday", _) => Some(("yesterday", 1)),
            ("this", "week") => Some(("thisweek", 2)),
            ("last", "week") | ("past", "week") => Some(("lastweek", 2)),
            ("this", "month") => Some(("thismonth", 2)),
            ("last", "month") | ("past", "month") => Some(("lastmonth", 2)),
            ("this", "year") => Some(("thisyear", 2)),
            ("last", "year") | ("past", "year") => Some(("lastyear", 2)),
            _ => None,
        };
        if let Some((p, n)) = period {
            filters.push(format!("modified:{p}"));
            has_time = true;
            i += n;
            continue;
        }
        // "last 3 days / 2 weeks / 6 months"
        if (a == "last" || a == "past")
            && let Ok(n) = b.parse::<i64>()
            && n > 0
            && n < 10_000
        {
            let days = match c.trim_end_matches('s') {
                "day" => Some(n),
                "week" => Some(n * 7),
                "month" => Some(n * 30),
                "year" => Some(n * 365),
                _ => None,
            };
            if let Some(d) = days {
                filters.push(format!("modified:>={}", (today - Duration::days(d)).format("%Y-%m-%d")));
                has_time = true;
                i += 3;
                continue;
            }
        }
        // "before 2024", "after march 2025", "since 2023"
        if matches!(a, "before" | "after" | "since") {
            let (val, used) = if let Some(m) = MONTHS.iter().position(|m| m.starts_with(b) && b.len() >= 3) {
                let y = year_of(c).unwrap_or(today.year());
                (Some(format!("{y}-{:02}", m + 1)), if year_of(c).is_some() { 3 } else { 2 })
            } else {
                (year_of(b).map(|y| y.to_string()), 2)
            };
            if let Some(v) = val {
                let op = if a == "before" {
                    "<"
                } else if a == "after" {
                    ">"
                } else {
                    ">="
                };
                filters.push(format!("modified:{op}{v}"));
                has_time = true;
                i += used;
                continue;
            }
        }
        // "march", "march 2025", "in 2025"
        if let Some(m) = MONTHS.iter().position(|m| *m == a || (a.len() >= 3 && a != "may" && m.starts_with(a) && a.len() == 3)) {
            // "may" alone is too often a plain word; only with a year or a cue before it.
            let prev_cue = i > 0 && matches!(w[i - 1].as_str(), "in" | "from" | "during" | "of");
            if a != "may" || prev_cue || year_of(b).is_some() {
                // Without a year: the latest such month that has started.
                let y = year_of(b).unwrap_or(if (m as u32) < today.month() { today.year() } else { today.year() - 1 });
                filters.push(format!("modified:{y}-{:02}", m + 1));
                has_time = true;
                i += if year_of(b).is_some() { 2 } else { 1 };
                continue;
            }
        }
        if let Some(y) = year_of(a)
            && i > 0
            && matches!(w[i - 1].as_str(), "in" | "from" | "during" | "of" | "since")
        {
            filters.push(format!("modified:{y}"));
            has_time = true;
            i += 1;
            continue;
        }
        // ── size ──
        let cmp = match (a, b) {
            ("over" | "above" | ">", _) | ("bigger" | "larger" | "more", "than") => Some(('>', if b == "than" { 2 } else { 1 })),
            ("under" | "below" | "<", _) | ("smaller" | "less", "than") => Some(('<', if b == "than" { 2 } else { 1 })),
            _ => None,
        };
        if let Some((op, n)) = cmp
            && let Some((v, used)) = size_at(&w, i + n)
        {
            filters.push(format!("size:{op}{v}"));
            has_size = true;
            i += n + used;
            continue;
        }
        if (a == "big" || a == "large" || a == "huge") && i + 1 < w.len() {
            filters.push("size:>100MB".into());
            has_size = true;
            i += 1;
            continue;
        }
        if a == "empty" {
            filters.push("size:empty".into());
            has_size = true;
            i += 1;
            continue;
        }
        // ── kind ──
        if let Some(k) = kind(a) {
            // "word documents": one filter.
            if a == "word" && matches!(b, "documents" | "document" | "docs" | "files" | "file") {
                i += 1;
            }
            if !filters.iter().any(|f| f == k) {
                filters.push(k.to_string());
            }
            has_kind = true;
            i += 1;
            continue;
        }
        if !FILLER.contains(&a) && !matches!(a, "last" | "this" | "past" | "over" | "under") {
            words.push(a.to_string());
        }
        i += 1;
    }
    if !(has_time || has_size || (has_kind && has_cue)) {
        return None;
    }
    let mut query: Vec<String> = words;
    query.extend(filters.iter().cloned());
    Some(Interpreted { query: query.join(" "), filters })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(s: &str) -> Option<String> {
        // Wednesday 2026-03-18.
        interpret_at(s, Local.with_ymd_and_hms(2026, 3, 18, 12, 0, 0).unwrap()).map(|i| i.query)
    }

    #[test]
    fn plain_english() {
        assert_eq!(at("PDFs from last month over 5 MB").as_deref(), Some("ext:pdf modified:lastmonth size:>5MB"));
        assert_eq!(at("photos from 2025").as_deref(), Some("type:image modified:2025"));
        assert_eq!(at("videos bigger than 1gb").as_deref(), Some("type:video size:>1GB"));
        assert_eq!(at("documents edited yesterday").as_deref(), Some("type:document modified:yesterday"));
        assert_eq!(at("invoices from march").as_deref(), Some("invoices modified:2026-03"));
        assert_eq!(at("invoices from april").as_deref(), Some("invoices modified:2025-04"));
        assert_eq!(at("contracts before 2024").as_deref(), Some("contracts modified:<2024"));
        assert_eq!(at("files changed in the last 3 days").as_deref(), Some("modified:>=2026-03-15"));
        assert_eq!(at("word documents under 100kb").as_deref(), Some("ext:doc,docx,odt,rtf size:<100KB"));
        assert_eq!(at("spreadsheets from this week").as_deref(), Some("ext:xls,xlsx,ods,csv modified:thisweek"));
        assert_eq!(at("documents about holidays from last month").as_deref(), Some("holidays type:document modified:lastmonth"));
    }

    #[test]
    fn leaves_ordinary_searches_alone() {
        assert_eq!(at("pdf"), None);
        assert_eq!(at("photos"), None);
        assert_eq!(at("annual report"), None);
        assert_eq!(at("may budget"), None);
        assert_eq!(at("ext:pdf modified:today"), None);
        assert_eq!(at("report -draft today"), None);
    }
}
