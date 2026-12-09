//! In-memory filename index ("Everything"-style).
//!
//! Every indexed path is kept in RAM with a lowercase copy. A query is split into
//! words; every word must appear somewhere in the path. Matching runs in parallel
//! over all CPU cores, so even several hundred thousand entries answer in a few ms.

use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Item {
    pub path: String,
    /// Lowercased path with `/` separators (match target).
    lc: String,
    /// Byte offset in `lc` where the file name starts.
    name_at: u32,
    pub is_dir: bool,
    pub size: u64,
    pub mtime: i64,
}

impl Item {
    pub fn new(path: String, is_dir: bool, size: u64, mtime: i64) -> Self {
        let lc = path.replace('\\', "/").to_lowercase();
        let name_at = lc.trim_end_matches('/').rfind('/').map(|i| i + 1).unwrap_or(0) as u32;
        Item { path, lc, name_at, is_dir, size, mtime }
    }

    fn name_lc(&self) -> &str {
        &self.lc[self.name_at as usize..]
    }

    pub fn name(&self) -> &str {
        let p = self.path.trim_end_matches(['/', '\\']);
        p.rsplit(['/', '\\']).next().unwrap_or(p)
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct Hit {
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: i64,
    pub score: i32,
}

#[derive(Default, Serialize, Deserialize)]
pub struct NameIndex {
    items: Vec<Item>,
    #[serde(skip)]
    by_path: HashMap<String, usize>,
    #[serde(skip)]
    free: Vec<usize>,
}

/// Case-insensitive lookup key with `/` separators.
pub fn key(path: &str) -> String {
    path.replace('\\', "/").to_lowercase()
}

/// `key(dir)` + "/", for "is under this folder" checks.
pub fn dir_prefix(dir: &str) -> String {
    format!("{}/", key(dir).trim_end_matches('/'))
}

/// Parsed query: plain words plus optional filters.
pub struct Query {
    words: Vec<String>,
    exts: Vec<String>,
    only_dirs: bool,
    only_files: bool,
}

impl Query {
    pub fn parse(q: &str) -> Query {
        let mut out = Query { words: vec![], exts: vec![], only_dirs: false, only_files: false };
        for tok in q.split_whitespace() {
            let t = tok.to_lowercase();
            if let Some(e) = t.strip_prefix("ext:") {
                out.exts.extend(e.split(',').map(|s| s.trim_start_matches('.').to_string()));
            } else if let Some(e) = t.strip_prefix("*.") {
                out.exts.push(e.to_string());
            } else if t == "type:folder" || t == "type:dir" {
                out.only_dirs = true;
            } else if t == "type:file" {
                out.only_files = true;
            } else {
                out.words.push(t.replace('\\', "/"));
            }
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty() && self.exts.is_empty()
    }
}

fn is_boundary(s: &str, at: usize) -> bool {
    at == 0 || s[..at].chars().next_back().map(|c| !c.is_alphanumeric()).unwrap_or(true)
}

/// True when `a` and `b` differ by at most one insert, delete or substitution.
fn within_one(a: &str, b: &str) -> bool {
    if a.is_ascii() && b.is_ascii() {
        // Fast path (most names): no allocation.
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
        true // equal, or one extra char at the end
    } else if short.len() == long.len() {
        short[i + 1..] == long[i + 1..]
    } else {
        short[i..] == long[i + 1..]
    }
}

/// Typo fallback: some word of the name is within one edit of `w`.
fn fuzzy_word(name: &str, w: &str) -> bool {
    // Byte lengths more than 4 apart can never be one edit away (a char is at most 4 bytes).
    w.chars().count() >= 4 && name.split(|c: char| !c.is_alphanumeric()).any(|x| x.len().abs_diff(w.len()) <= 4 && within_one(x, w))
}

fn score(item: &Item, q: &Query, now_ms: i64, fuzzy: bool) -> Option<i32> {
    if item.path.is_empty() {
        return None; // tombstone
    }
    if q.only_dirs && !item.is_dir || q.only_files && item.is_dir {
        return None;
    }
    let name = item.name_lc();
    if !q.exts.is_empty() {
        let ext = name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
        if item.is_dir || !q.exts.iter().any(|e| e == ext) {
            return None;
        }
    }
    let mut s: i32 = 0;
    for w in &q.words {
        if let Some(pos) = name.find(w.as_str()) {
            s += 40;
            if pos == 0 {
                s += 30;
            } else if is_boundary(name, pos) {
                s += 15;
            }
        } else if item.lc.contains(w.as_str()) {
            s += 8; // matched a parent folder name
        } else if fuzzy && fuzzy_word(name, w) {
            s += 20;
        } else {
            return None;
        }
    }
    if !q.words.is_empty() {
        let joined = q.words.join(" ");
        let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name);
        if name == joined || stem == joined {
            s += 200;
        }
    }
    // Prefer short names and shallow paths, folders slightly, and recent files.
    s -= (name.len() as i32 / 8).min(10);
    s -= (item.lc.matches('/').count() as i32).min(12);
    if item.is_dir {
        s += 3;
    }
    let age_days = (now_ms - item.mtime).max(0) / 86_400_000;
    s += match age_days {
        0..=7 => 6,
        8..=90 => 3,
        _ => 0,
    };
    Some(s)
}

impl NameIndex {
    pub fn len(&self) -> usize {
        self.items.len() - self.free.len()
    }

    pub fn rebuild_lookup(&mut self) {
        self.by_path = self.items.iter().enumerate().filter(|(_, it)| !it.path.is_empty()).map(|(i, it)| (key(&it.path), i)).collect();
        self.free = self.items.iter().enumerate().filter(|(_, it)| it.path.is_empty()).map(|(i, _)| i).collect();
    }

    pub fn upsert(&mut self, item: Item) {
        let k = key(&item.path);
        if let Some(&i) = self.by_path.get(&k) {
            self.items[i] = item;
        } else if let Some(i) = self.free.pop() {
            self.items[i] = item;
            self.by_path.insert(k, i);
        } else {
            self.items.push(item);
            self.by_path.insert(k, self.items.len() - 1);
        }
    }

    fn drop_slot(&mut self, k: &str) -> Option<bool> {
        let i = self.by_path.remove(k)?;
        let was_dir = self.items[i].is_dir;
        self.items[i].path.clear();
        self.items[i].lc.clear();
        self.free.push(i);
        Some(was_dir)
    }

    /// Remove a path and everything below it.
    pub fn remove_tree(&mut self, path: &str) {
        let k = key(path);
        // A known file: no need to scan for children.
        if self.drop_slot(&k) == Some(false) {
            return;
        }
        let prefix = format!("{}/", k.trim_end_matches('/'));
        let doomed: Vec<String> = self.by_path.keys().filter(|p| **p == k || p.starts_with(&prefix)).cloned().collect();
        for p in doomed {
            if let Some(i) = self.by_path.remove(&p) {
                self.items[i].path.clear();
                self.items[i].lc.clear();
                self.free.push(i);
            }
        }
    }

    /// Replace everything under `root` with `items` (used after a full scan).
    pub fn replace_root(&mut self, root: &str, items: Vec<Item>) {
        self.remove_tree(root);
        for it in items {
            self.upsert(it);
        }
        if self.free.len() > 4096 && self.free.len() * 4 > self.items.len() {
            self.compact();
        }
    }

    /// (files, folders, total bytes) under `root`.
    pub fn stats_under(&self, root: &str) -> (u64, u64, u64) {
        let prefix = dir_prefix(root);
        self.items
            .par_iter()
            .filter(|it| !it.path.is_empty() && it.lc.starts_with(&prefix))
            .map(|it| if it.is_dir { (0, 1, 0) } else { (1, 0, it.size) })
            .reduce(|| (0, 0, 0), |a, b| (a.0 + b.0, a.1 + b.1, a.2 + b.2))
    }

    /// Copies of every entry under `root` (resume text indexing without a disk walk).
    pub fn items_under(&self, root: &str) -> Vec<Item> {
        let prefix = dir_prefix(root);
        self.items.par_iter().filter(|it| !it.path.is_empty() && it.lc.starts_with(&prefix)).cloned().collect()
    }

    pub fn get(&self, path: &str) -> Option<&Item> {
        self.by_path.get(&key(path)).map(|&i| &self.items[i])
    }

    /// Drop tombstones and rebuild lookups (after big removals).
    pub fn compact(&mut self) {
        self.items.retain(|it| !it.path.is_empty());
        self.rebuild_lookup();
    }

    /// Exact substring matching first; only when it finds fewer than
    /// `FEW` results, add matches allowing one typo per word (so the fast
    /// path stays fast). Exact results always come first.
    pub fn search(&self, q: &Query, scope: Option<&str>, limit: usize) -> Vec<Hit> {
        const FEW: usize = 5;
        let mut hits = self.search_with(q, scope, limit, false);
        if hits.len() < FEW.min(limit) && q.words.iter().any(|w| w.chars().count() >= 4) {
            let seen: std::collections::HashSet<String> = hits.iter().map(|h| h.path.clone()).collect();
            let more = self.search_with(q, scope, limit, true);
            hits.extend(more.into_iter().filter(|h| !seen.contains(&h.path)).take(limit - hits.len()));
        }
        hits
    }

    fn search_with(&self, q: &Query, scope: Option<&str>, limit: usize, fuzzy: bool) -> Vec<Hit> {
        if q.is_empty() {
            return vec![];
        }
        let scope_lc = scope.map(|s| format!("{}/", key(s).trim_end_matches('/')));
        let now = chrono::Utc::now().timestamp_millis();
        let mut hits: Vec<(i32, usize)> = self
            .items
            .par_iter()
            .enumerate()
            .filter(|(_, it)| scope_lc.as_ref().map(|s| it.lc.starts_with(s.as_str())).unwrap_or(true))
            .filter_map(|(i, it)| score(it, q, now, fuzzy).map(|s| (s, i)))
            .collect();
        let cmp = |a: &(i32, usize), b: &(i32, usize)| b.0.cmp(&a.0).then_with(|| self.items[a.1].path.len().cmp(&self.items[b.1].path.len()));
        if hits.len() > limit {
            hits.select_nth_unstable_by(limit, cmp);
            hits.truncate(limit);
        }
        hits.sort_by(cmp);
        hits.into_iter()
            .map(|(s, i)| {
                let it = &self.items[i];
                Hit { path: it.path.clone(), name: it.name().to_string(), is_dir: it.is_dir, size: it.size, modified: it.mtime, score: s }
            })
            .collect()
    }

    pub fn save(&self, file: &std::path::Path) -> anyhow::Result<()> {
        let tmp = file.with_extension("tmp");
        let w = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
        bincode::serialize_into(w, self)?;
        std::fs::rename(tmp, file)?;
        Ok(())
    }

    pub fn load(file: &std::path::Path) -> Option<NameIndex> {
        let r = std::io::BufReader::new(std::fs::File::open(file).ok()?);
        let mut idx: NameIndex = bincode::deserialize_from(r).ok()?;
        idx.rebuild_lookup();
        Some(idx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn idx() -> NameIndex {
        let mut n = NameIndex::default();
        for (p, d) in [
            ("T:\\01_Company-Legal\\Registration-Certificates\\GST Certificate.pdf", false),
            ("T:\\01_Company-Legal\\Registration-Certificates\\PAN Card.pdf", false),
            ("T:\\07_Contracts-NDAs\\NDAs\\Acme\\NDA signed.pdf", false),
            ("T:\\02_Design\\Logo\\logo.svg", false),
            ("T:\\02_Design\\Logo", true),
        ] {
            n.upsert(Item::new(p.into(), d, 1, 0));
        }
        n
    }

    #[test]
    fn all_words_must_match() {
        let n = idx();
        let r = n.search(&Query::parse("nda acme"), None, 10);
        assert_eq!(r.len(), 1);
        assert!(r[0].path.ends_with("NDA signed.pdf"));
    }

    #[test]
    fn exact_name_ranks_first() {
        let n = idx();
        let r = n.search(&Query::parse("logo"), None, 10);
        assert_eq!(r[0].name, "Logo");
    }

    #[test]
    fn ext_filter_and_scope() {
        let n = idx();
        let r = n.search(&Query::parse("ext:pdf"), Some("T:\\01_Company-Legal"), 10);
        assert_eq!(r.len(), 2);
    }

    #[test]
    fn remove_tree_drops_children() {
        let mut n = idx();
        n.remove_tree("T:\\02_Design");
        assert!(n.search(&Query::parse("logo"), None, 10).is_empty());
        assert_eq!(n.len(), 3);
    }

    #[test]
    fn one_typo_fallback() {
        assert!(within_one("adhar", "aadhar"));
        assert!(within_one("certificat", "certificate"));
        assert!(within_one("cerrificate", "certificate"));
        assert!(!within_one("cert", "certificate"));
        let n = idx();
        // Strict match first; the typo pass adds results only when exact hits are few.
        assert_eq!(n.search(&Query::parse("nda signd"), None, 10).len(), 1);
        assert!(n.search(&Query::parse("gst certifcate"), None, 10)[0].name.starts_with("GST"));
        assert!(n.search(&Query::parse("pdf xyz"), None, 10).is_empty());
    }

    #[test]
    fn few_exact_hits_add_typo_matches_after() {
        let mut n = NameIndex::default();
        n.upsert(Item::new("T:\\a\\invoice.pdf".into(), false, 1, 0));
        n.upsert(Item::new("T:\\a\\invoise.pdf".into(), false, 1, 0));
        let r = n.search(&Query::parse("invoice"), None, 10);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].name, "invoice.pdf"); // exact first
        assert_eq!(r[1].name, "invoise.pdf");
    }
}

#[cfg(test)]
mod bench {
    use super::*;

    /// p95 name search over 500k synthetic entries must be < 30 ms (Phase 3 gate).
    /// Run: cargo test --release bench_500k -- --ignored --nocapture
    #[test]
    #[ignore]
    fn bench_500k() {
        let words = ["invoice", "report", "gst", "contract", "photo", "budget", "nda", "minutes", "tender", "resume", "pan", "salary"];
        let dirs = ["Finance", "Legal", "HR", "Projects", "Clients", "Archive", "Design", "Sales"];
        let mut n = NameIndex::default();
        let mut seed: u64 = 42;
        let mut rnd = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for i in 0..500_000u64 {
            let r = rnd();
            let path = format!(
                "T:/{}/{}/{} {} {}.{}",
                dirs[(r % 8) as usize],
                dirs[((r >> 8) % 8) as usize],
                words[((r >> 16) % 12) as usize],
                words[((r >> 24) % 12) as usize],
                i,
                ["pdf", "docx", "xlsx", "jpg"][((r >> 32) % 4) as usize]
            );
            n.upsert(Item::new(path, false, r % 100_000, (r % 1_000_000) as i64));
        }
        let queries = ["gst", "invoice 2024", "nda contract", "ext:pdf budget", "finance report", "zzz-nothing", "photo", "legal pan", "12345", "salary hr"];
        let mut times = Vec::new();
        for _ in 0..5 {
            for q in queries {
                let t = std::time::Instant::now();
                let _ = n.search(&Query::parse(q), None, 100);
                times.push(t.elapsed().as_secs_f64() * 1000.0);
            }
        }
        times.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let p95 = times[(times.len() as f64 * 0.95) as usize - 1];
        println!("500k entries: median {:.1} ms, p95 {:.1} ms, max {:.1} ms", times[times.len() / 2], p95, times[times.len() - 1]);
        assert!(p95 < 30.0, "p95 {p95:.1} ms");
    }
}
