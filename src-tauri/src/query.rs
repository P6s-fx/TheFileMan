//! The search language (docs/02-FEATURES.md A12.1).
//!
//! A query is a list of clauses that must all match (AND). A clause is one or
//! more terms joined by `OR` / `|`; it matches when any of its terms does. A
//! term is a plain word or a filter, optionally negated with `-` or `NOT`.
//! Filters whose value doesn't parse are kept as plain words, so a typo never
//! makes a search fail.

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, TimeZone};
use std::collections::{HashMap, HashSet};

pub const KINDS: &[(&str, &[&str])] = &[
    ("image", &["jpg", "jpeg", "png", "gif", "webp", "bmp", "tif", "tiff", "heic", "heif", "avif", "svg", "ico", "raw", "cr2", "cr3", "nef", "arw", "dng", "orf", "rw2"]),
    ("video", &["mp4", "mkv", "mov", "avi", "webm", "wmv", "m4v", "flv", "mpg", "mpeg", "3gp", "mts", "m2ts"]),
    ("audio", &["mp3", "wav", "flac", "aac", "ogg", "m4a", "opus", "wma", "aiff", "aif", "mid", "midi"]),
    ("document", &["pdf", "doc", "docx", "odt", "rtf", "txt", "md", "xls", "xlsx", "ods", "csv", "ppt", "pptx", "odp", "epub", "pages", "numbers", "key"]),
    ("archive", &["zip", "7z", "rar", "tar", "gz", "bz2", "xz", "zst", "tgz", "iso", "cab", "001"]),
    (
        "code",
        &[
            "rs", "ts", "tsx", "js", "jsx", "mjs", "py", "go", "java", "c", "cpp", "cc", "h", "hpp", "cs", "rb", "php", "swift", "kt", "sh", "ps1", "bat", "json", "toml", "yaml",
            "yml", "html", "css", "scss", "sql", "lua", "dart", "vue", "svelte",
        ],
    ),
];

/// Kind name (with common synonyms) → its extensions.
pub fn kind_exts(word: &str) -> Option<&'static [&'static str]> {
    let k = match word {
        "image" | "images" | "picture" | "pictures" | "photo" | "photos" | "pic" | "pics" => "image",
        "video" | "videos" | "movie" | "movies" | "film" | "films" => "video",
        "audio" | "music" | "song" | "songs" | "sound" | "sounds" => "audio",
        "document" | "documents" | "doc" | "docs" => "document",
        "archive" | "archives" | "compressed" => "archive",
        "code" | "source" => "code",
        _ => return None,
    };
    KINDS.iter().find(|(n, _)| *n == k).map(|(_, e)| *e)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Pred {
    /// Lowercased text; matches a name or path substring.
    Word(String),
    Ext(Vec<String>),
    Dir,
    File,
    Kind(&'static [&'static str]),
    /// Inclusive byte range. Files only.
    Size(u64, u64),
    /// Modified time in ms, `[from, to)`.
    Modified(i64, i64),
    /// Lowercased tag name.
    Tag(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Term {
    pub pred: Pred,
    pub neg: bool,
}

#[derive(Default, Clone, Debug)]
pub struct Query {
    pub clauses: Vec<Vec<Term>>,
    /// Tag name → path keys (`names::key`). Filled by the caller from the tag store.
    pub tagged: HashMap<String, HashSet<String>>,
}

/// What a predicate needs to know about an entry.
pub struct Subject<'a> {
    /// Lowercased name.
    pub name: &'a str,
    /// `names::key` of the full path.
    pub key: &'a str,
    pub is_dir: bool,
    pub size: u64,
    pub mtime: i64,
}

impl Query {
    pub fn parse(q: &str) -> Query {
        Self::parse_at(q, Local::now())
    }

    pub fn parse_at(q: &str, now: DateTime<Local>) -> Query {
        let mut out = Query::default();
        let mut join = false;
        let mut neg_next = false;
        for tok in tokens(q) {
            if !tok.quoted {
                match tok.text.as_str() {
                    "OR" | "|" => {
                        join = !out.clauses.is_empty();
                        continue;
                    }
                    "NOT" => {
                        neg_next = true;
                        continue;
                    }
                    "AND" | "&&" => continue,
                    _ => {}
                }
            }
            let (neg, body) = if !tok.quoted && tok.text.len() > 1 && tok.text.starts_with('-') { (true, &tok.text[1..]) } else { (false, tok.text.as_str()) };
            let pred = if tok.quoted { Pred::Word(body.to_lowercase().replace('\\', "/")) } else { term(body, now) };
            let t = Term { pred, neg: neg ^ neg_next };
            neg_next = false;
            match (join, out.clauses.last_mut()) {
                (true, Some(last)) => last.push(t),
                _ => out.clauses.push(vec![t]),
            }
            join = false;
        }
        out
    }

    /// Nothing to look for: no clause with a positive term.
    pub fn is_empty(&self) -> bool {
        !self.clauses.iter().any(|c| c.iter().any(|t| !t.neg))
    }

    /// Plain words that every result must contain (single, positive word clauses).
    pub fn must_words(&self) -> impl Iterator<Item = &str> {
        self.clauses.iter().filter_map(|c| match c.as_slice() {
            [Term { pred: Pred::Word(w), neg: false }] => Some(w.as_str()),
            _ => None,
        })
    }

    /// Tag names used anywhere in the query.
    pub fn tag_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.clauses.iter().flatten().filter_map(|t| if let Pred::Tag(n) = &t.pred { Some(n.clone()) } else { None }).collect();
        v.dedup();
        v
    }

    /// Text for the document index: the word parts only (`a OR b` kept, NOT
    /// dropped). Filters are applied afterwards with `matches_filters`.
    pub fn text(&self) -> String {
        let mut parts = vec![];
        for c in &self.clauses {
            let words: Vec<String> = c
                .iter()
                .filter_map(|t| match (&t.pred, t.neg) {
                    (Pred::Word(w), false) => Some(if w.contains(' ') { format!("\"{w}\"") } else { w.clone() }),
                    _ => None,
                })
                .collect();
            // A clause with a filter alternative can't be narrowed by words.
            if words.is_empty() || words.len() != c.len() {
                continue;
            }
            parts.push(if words.len() == 1 { words[0].clone() } else { format!("({})", words.join(" OR ")) });
        }
        parts.join(" ")
    }

    /// Every clause holds for `s` (words and filters alike).
    pub fn matches(&self, s: &Subject) -> bool {
        self.clauses.iter().all(|c| c.iter().any(|t| self.term_matches(t, s).is_some()))
    }

    /// For a document hit: every clause that holds a filter must match, and no
    /// negated word may appear in the name. Word-only clauses were already
    /// answered by the document index.
    pub fn matches_filters(&self, s: &Subject) -> bool {
        self.clauses.iter().all(|c| {
            let word_only = c.iter().all(|t| matches!(t.pred, Pred::Word(_)) && !t.neg);
            word_only || c.iter().any(|t| self.term_matches(t, s).is_some())
        })
    }

    /// `Some(score)` when the term holds for `s`. Words score by where they
    /// match; filters score 0. `fuzzy` lets a 4+ letter word be one typo off.
    pub fn term_matches(&self, t: &Term, s: &Subject) -> Option<i32> {
        let hit = self.pred_score(&t.pred, s, false);
        match (t.neg, hit) {
            (false, h) => h,
            (true, Some(_)) => None,
            (true, None) => Some(0),
        }
    }

    pub fn pred_score(&self, p: &Pred, s: &Subject, fuzzy: bool) -> Option<i32> {
        let ext = || if s.is_dir { "" } else { s.name.rsplit_once('.').map(|(_, e)| e).unwrap_or("") };
        let ok = |b: bool| b.then_some(0);
        match p {
            Pred::Word(w) => word_score(s, w, fuzzy),
            Pred::Ext(list) => ok(!s.is_dir && list.iter().any(|e| e == ext())),
            Pred::Dir => ok(s.is_dir),
            Pred::File => ok(!s.is_dir),
            Pred::Kind(list) => ok(!s.is_dir && list.contains(&ext())),
            Pred::Size(lo, hi) => ok(!s.is_dir && s.size >= *lo && s.size <= *hi),
            Pred::Modified(from, to) => ok(s.mtime >= *from && s.mtime < *to),
            Pred::Tag(n) => ok(self.tagged.get(n).is_some_and(|keys| keys.contains(s.key))),
        }
    }
}

fn is_boundary(s: &str, at: usize) -> bool {
    at == 0 || s[..at].chars().next_back().map(|c| !c.is_alphanumeric()).unwrap_or(true)
}

fn word_score(s: &Subject, w: &str, fuzzy: bool) -> Option<i32> {
    if let Some(pos) = s.name.find(w) {
        Some(
            40 + if pos == 0 {
                30
            } else if is_boundary(s.name, pos) {
                15
            } else {
                0
            },
        )
    } else if s.key.contains(w) {
        Some(8) // matched a parent folder name
    } else if fuzzy && fuzzy_word(s.name, w) {
        Some(20)
    } else {
        None
    }
}

/// True when `a` and `b` differ by at most one insert, delete or substitution.
pub fn within_one(a: &str, b: &str) -> bool {
    if a.is_ascii() && b.is_ascii() {
        return within_one_slice(a.as_bytes(), b.as_bytes());
    }
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    within_one_slice(&a, &b)
}

fn within_one_slice<T: PartialEq>(a: &[T], b: &[T]) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    if long.len() - short.len() > 1 {
        return false;
    }
    let mut i = 0;
    while i < short.len() && short[i] == long[i] {
        i += 1;
    }
    if i == short.len() {
        true
    } else if short.len() == long.len() {
        short[i + 1..] == long[i + 1..]
    } else {
        short[i..] == long[i + 1..]
    }
}

/// Typo fallback: some word of the name is within one edit of `w`.
fn fuzzy_word(name: &str, w: &str) -> bool {
    w.chars().count() >= 4 && !w.contains(' ') && name.split(|c: char| !c.is_alphanumeric()).any(|x| x.len().abs_diff(w.len()) <= 4 && within_one(x, w))
}

struct Tok {
    text: String,
    quoted: bool,
}

/// Split on whitespace, keeping "quoted phrases" whole. `|` stands alone.
fn tokens(q: &str) -> Vec<Tok> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut quoted = false;
    let mut in_q = false;
    let push = |cur: &mut String, quoted: &mut bool, out: &mut Vec<Tok>| {
        if !cur.is_empty() || *quoted {
            if !cur.trim().is_empty() {
                out.push(Tok { text: std::mem::take(cur), quoted: *quoted });
            }
            cur.clear();
        }
        *quoted = false;
    };
    let balanced = q.matches('"').count().is_multiple_of(2);
    for c in q.chars() {
        match c {
            '"' if balanced => {
                if in_q {
                    in_q = false;
                    push(&mut cur, &mut quoted, &mut out);
                } else {
                    push(&mut cur, &mut quoted, &mut out);
                    in_q = true;
                    quoted = true;
                }
            }
            c if in_q => cur.push(c),
            c if c.is_whitespace() => push(&mut cur, &mut quoted, &mut out),
            '|' => {
                push(&mut cur, &mut quoted, &mut out);
                out.push(Tok { text: "|".into(), quoted: false });
            }
            '"' => {}
            c => cur.push(c),
        }
    }
    push(&mut cur, &mut quoted, &mut out);
    out
}

fn term(tok: &str, now: DateTime<Local>) -> Pred {
    let lc = tok.to_lowercase();
    let word = || Pred::Word(lc.replace('\\', "/"));
    let Some((key, val)) = lc.split_once(':') else {
        return match lc.strip_prefix("*.") {
            Some(e) if !e.is_empty() => Pred::Ext(vec![e.to_string()]),
            _ => word(),
        };
    };
    let parsed = match key {
        "ext" => {
            let v: Vec<String> = val.split(',').map(|s| s.trim().trim_start_matches('.').to_string()).filter(|s| !s.is_empty()).collect();
            (!v.is_empty()).then_some(Pred::Ext(v))
        }
        "type" | "kind" | "is" => match val {
            "folder" | "dir" | "directory" => Some(Pred::Dir),
            "file" => Some(Pred::File),
            v => kind_exts(v).map(Pred::Kind),
        },
        "size" => parse_size_filter(val).map(|(a, b)| Pred::Size(a, b)),
        "modified" | "date" | "dm" | "changed" => parse_date_filter(val, now).map(|(a, b)| Pred::Modified(a, b)),
        "tag" | "tags" if !val.is_empty() => Some(Pred::Tag(val.to_string())),
        "age" => parse_age(val, now).map(|(a, b)| Pred::Modified(a, b)),
        _ => None,
    };
    parsed.unwrap_or_else(word)
}

/// "5", "5mb", "1.5 GB" → bytes, plus the size of one unit (for "about this size").
pub fn parse_bytes(s: &str) -> Option<(u64, u64)> {
    let s = s.trim().to_lowercase();
    let split = s.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(s.len());
    let (num, unit) = s.split_at(split);
    let n: f64 = num.parse().ok()?;
    let mul: u64 = match unit.trim() {
        "" | "b" | "bytes" | "byte" => 1,
        "k" | "kb" | "kib" => 1 << 10,
        "m" | "mb" | "mib" => 1 << 20,
        "g" | "gb" | "gib" => 1 << 30,
        "t" | "tb" | "tib" => 1 << 40,
        _ => return None,
    };
    if !n.is_finite() || n < 0.0 {
        return None;
    }
    Some(((n * mul as f64).round() as u64, mul))
}

fn parse_size_filter(v: &str) -> Option<(u64, u64)> {
    if v == "empty" || v == "0" {
        return Some((0, 0));
    }
    if let Some((a, b)) = v.split_once("..") {
        let lo = if a.is_empty() { 0 } else { parse_bytes(a)?.0 };
        let hi = if b.is_empty() { u64::MAX } else { parse_bytes(b)?.0 };
        return (lo <= hi).then_some((lo, hi));
    }
    if let Some(r) = v.strip_prefix(">=") {
        return Some((parse_bytes(r)?.0, u64::MAX));
    }
    if let Some(r) = v.strip_prefix("<=") {
        return Some((0, parse_bytes(r)?.0));
    }
    if let Some(r) = v.strip_prefix('>') {
        return Some((parse_bytes(r)?.0.saturating_add(1), u64::MAX));
    }
    if let Some(r) = v.strip_prefix('<') {
        return Some((0, parse_bytes(r)?.0.saturating_sub(1)));
    }
    // "5mb" = from 5 MB up to (not including) 6 MB.
    let (n, unit) = parse_bytes(v)?;
    Some((n, n.saturating_add(unit).saturating_sub(1)))
}

fn ms(d: NaiveDate) -> i64 {
    let dt = d.and_hms_opt(0, 0, 0).expect("midnight");
    Local.from_local_datetime(&dt).earliest().map(|t| t.timestamp_millis()).unwrap_or_else(|| dt.and_utc().timestamp_millis())
}

fn add_months(d: NaiveDate, n: i32) -> NaiveDate {
    let m0 = d.year() * 12 + d.month0() as i32 + n;
    NaiveDate::from_ymd_opt(m0.div_euclid(12), m0.rem_euclid(12) as u32 + 1, 1).expect("valid month")
}

/// A date or named period → `[from, to)` as dates.
fn period(v: &str, today: NaiveDate) -> Option<(NaiveDate, NaiveDate)> {
    let day = Duration::days(1);
    let week_start = today - Duration::days(today.weekday().num_days_from_monday() as i64);
    let month_start = today.with_day(1)?;
    let year_start = NaiveDate::from_ymd_opt(today.year(), 1, 1)?;
    Some(match v {
        "today" => (today, today + day),
        "yesterday" => (today - day, today),
        "thisweek" | "this-week" => (week_start, week_start + Duration::days(7)),
        "lastweek" | "last-week" => (week_start - Duration::days(7), week_start),
        "thismonth" | "this-month" => (month_start, add_months(month_start, 1)),
        "lastmonth" | "last-month" => (add_months(month_start, -1), month_start),
        "thisyear" | "this-year" => (year_start, NaiveDate::from_ymd_opt(today.year() + 1, 1, 1)?),
        "lastyear" | "last-year" => (NaiveDate::from_ymd_opt(today.year() - 1, 1, 1)?, year_start),
        v => {
            let parts: Vec<&str> = v.split('-').collect();
            let num = |s: &str| s.parse::<u32>().ok();
            match parts.as_slice() {
                [y] if y.len() == 4 => {
                    let y = num(y)? as i32;
                    (NaiveDate::from_ymd_opt(y, 1, 1)?, NaiveDate::from_ymd_opt(y + 1, 1, 1)?)
                }
                [y, m] if y.len() == 4 => {
                    let s = NaiveDate::from_ymd_opt(num(y)? as i32, num(m)?, 1)?;
                    (s, add_months(s, 1))
                }
                [y, m, d] if y.len() == 4 => {
                    let s = NaiveDate::from_ymd_opt(num(y)? as i32, num(m)?, num(d)?)?;
                    (s, s + day)
                }
                _ => return None,
            }
        }
    })
}

/// `age:>30d` (older than 30 days), `age:<2w` (newer than 2 weeks); units
/// h, d, w, m (30 days), y (365 days). Rules use it (A14.9).
fn parse_age(v: &str, now: DateTime<Local>) -> Option<(i64, i64)> {
    let (older, rest) = match v.as_bytes().first()? {
        b'>' => (true, &v[1..]),
        b'<' => (false, &v[1..]),
        _ => (true, v),
    };
    let rest = rest.trim_start_matches('=');
    let split = rest.find(|c: char| !c.is_ascii_digit())?;
    let n: i64 = rest[..split].parse().ok()?;
    let hours = match &rest[split..] {
        "h" | "hour" | "hours" => 1,
        "d" | "day" | "days" => 24,
        "w" | "week" | "weeks" => 24 * 7,
        "m" | "month" | "months" => 24 * 30,
        "y" | "year" | "years" => 24 * 365,
        _ => return None,
    };
    let edge = now.timestamp_millis().checked_sub(n.checked_mul(hours * 3_600_000)?)?;
    Some(if older { (i64::MIN, edge) } else { (edge, i64::MAX) })
}

fn parse_date_filter(v: &str, now: DateTime<Local>) -> Option<(i64, i64)> {
    let today = now.date_naive();
    if let Some((a, b)) = v.split_once("..") {
        let lo = if a.is_empty() { i64::MIN } else { ms(period(a, today)?.0) };
        let hi = if b.is_empty() { i64::MAX } else { ms(period(b, today)?.1) };
        return (lo < hi).then_some((lo, hi));
    }
    for (op, f) in [(">=", 0u8), ("<=", 1), (">", 2), ("<", 3)] {
        if let Some(r) = v.strip_prefix(op) {
            let (s, e) = period(r, today)?;
            return Some(match f {
                0 => (ms(s), i64::MAX),
                1 => (i64::MIN, ms(e)),
                2 => (ms(e), i64::MAX),
                _ => (i64::MIN, ms(s)),
            });
        }
    }
    let (s, e) = period(v, today)?;
    Some((ms(s), ms(e)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Local> {
        // Wednesday 2026-03-18 15:00 local.
        Local.with_ymd_and_hms(2026, 3, 18, 15, 0, 0).unwrap()
    }
    fn q(s: &str) -> Query {
        Query::parse_at(s, now())
    }
    fn subj<'a>(name: &'a str, key: &'a str, size: u64, mtime: i64) -> Subject<'a> {
        Subject { name, key, is_dir: false, size, mtime }
    }
    fn matches(q: &Query, s: &Subject) -> bool {
        q.clauses.iter().all(|c| c.iter().any(|t| q.term_matches(t, s).is_some()))
    }
    fn day(y: i32, m: u32, d: u32) -> i64 {
        ms(NaiveDate::from_ymd_opt(y, m, d).unwrap())
    }

    #[test]
    fn age_filter() {
        let n = now().timestamp_millis();
        let day = 86_400_000;
        let old = q("age:>30d");
        assert!(matches(&old, &subj("a.txt", "a.txt", 1, n - 31 * day)));
        assert!(!matches(&old, &subj("a.txt", "a.txt", 1, n - 29 * day)));
        let new = q("age:<2w");
        assert!(matches(&new, &subj("a.txt", "a.txt", 1, n - 13 * day)));
        assert!(!matches(&new, &subj("a.txt", "a.txt", 1, n - 15 * day)));
        assert!(matches!(q("age:soon").clauses[0][0].pred, Pred::Word(_)));
    }

    #[test]
    fn parses_and_or_not() {
        let x = q("report OR invoice -draft NOT old ext:pdf");
        assert_eq!(x.clauses.len(), 4);
        assert_eq!(x.clauses[0].len(), 2);
        assert!(x.clauses[1][0].neg && x.clauses[2][0].neg);
        assert_eq!(x.clauses[3][0].pred, Pred::Ext(vec!["pdf".into()]));
        let a = subj("invoice-march.pdf", "t:/a/invoice-march.pdf", 10, 0);
        let b = subj("invoice-draft.pdf", "t:/a/invoice-draft.pdf", 10, 0);
        let c = subj("invoice.docx", "t:/a/invoice.docx", 10, 0);
        assert!(matches(&x, &a));
        assert!(!matches(&x, &b));
        assert!(!matches(&x, &c));
        assert!(q("a|b").clauses[0].len() == 2);
        assert!(q("-only").is_empty());
        assert!(q("OR").is_empty());
    }

    #[test]
    fn quoted_phrases_stay_whole() {
        let x = q("\"tax return\" 2025");
        assert_eq!(x.clauses[0][0].pred, Pred::Word("tax return".into()));
        assert_eq!(x.text(), "\"tax return\" 2025");
        // OR keeps its group for the document index; filters drop out.
        assert_eq!(q("a OR b c ext:pdf -d").text(), "(a OR b) c");
    }

    #[test]
    fn sizes() {
        assert_eq!(q("size:>5MB").clauses[0][0].pred, Pred::Size(5 * 1048576 + 1, u64::MAX));
        assert_eq!(q("size:<1kb").clauses[0][0].pred, Pred::Size(0, 1023));
        assert_eq!(q("size:1mb..2mb").clauses[0][0].pred, Pred::Size(1048576, 2097152));
        assert_eq!(q("size:empty").clauses[0][0].pred, Pred::Size(0, 0));
        assert_eq!(q("size:1.5gb").clauses[0][0].pred, Pred::Size(1610612736, 1610612736 + (1 << 30) - 1));
        // Bad value: a plain word, never an error.
        assert_eq!(q("size:huge").clauses[0][0].pred, Pred::Word("size:huge".into()));
        let mut dir = subj("photos", "t:/photos", 0, 0);
        dir.is_dir = true;
        assert!(!matches(&q("size:empty"), &dir));
    }

    #[test]
    fn dates() {
        let r = |s: &str| match &q(s).clauses[0][0].pred {
            Pred::Modified(a, b) => (*a, *b),
            p => panic!("{s}: {p:?}"),
        };
        assert_eq!(r("modified:today"), (day(2026, 3, 18), day(2026, 3, 19)));
        assert_eq!(r("date:yesterday"), (day(2026, 3, 17), day(2026, 3, 18)));
        assert_eq!(r("modified:thisweek"), (day(2026, 3, 16), day(2026, 3, 23)));
        assert_eq!(r("modified:lastweek"), (day(2026, 3, 9), day(2026, 3, 16)));
        assert_eq!(r("modified:lastmonth"), (day(2026, 2, 1), day(2026, 3, 1)));
        assert_eq!(r("modified:thisyear"), (day(2026, 1, 1), day(2027, 1, 1)));
        assert_eq!(r("modified:2025"), (day(2025, 1, 1), day(2026, 1, 1)));
        assert_eq!(r("modified:2025-12"), (day(2025, 12, 1), day(2026, 1, 1)));
        assert_eq!(r("modified:>2026-01-15"), (day(2026, 1, 16), i64::MAX));
        assert_eq!(r("modified:<2026-01-15"), (i64::MIN, day(2026, 1, 15)));
        assert_eq!(r("modified:2025-01..2025-03"), (day(2025, 1, 1), day(2025, 4, 1)));
        assert_eq!(q("modified:someday").clauses[0][0].pred, Pred::Word("modified:someday".into()));
    }

    #[test]
    fn kinds_and_tags() {
        let x = q("type:image tag:work");
        let mut x2 = x.clone();
        let img = subj("a.jpg", "t:/a.jpg", 1, 0);
        assert!(!matches(&x, &img)); // tag unknown
        x2.tagged.insert("work".into(), HashSet::from(["t:/a.jpg".to_string()]));
        assert!(matches(&x2, &img));
        assert!(!matches(&x2, &subj("a.mp4", "t:/a.mp4", 1, 0)));
        assert_eq!(x.tag_names(), vec!["work".to_string()]);
        assert!(matches(&q("type:photos"), &img));
    }

    #[test]
    fn document_filters() {
        let x = q("budget ext:xlsx modified:2025");
        let s = subj("plan.xlsx", "t:/plan.xlsx", 5, day(2025, 6, 1));
        assert!(x.matches_filters(&s)); // "budget" is the index's job
        let s2 = subj("plan.xlsx", "t:/plan.xlsx", 5, day(2024, 6, 1));
        assert!(!x.matches_filters(&s2));
        assert!(!q("budget -plan").matches_filters(&s));
    }
}
