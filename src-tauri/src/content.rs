//! Full-text content index (tantivy, BM25). See docs/03-ARCHITECTURE.md §3–4.
//!
//! Documents: {path (raw term, stored), name (text), body (text, stored), mtime}.
//! `state` remembers the mtime of every indexed path, so a re-index only
//! touches changed files and a removed folder can be deleted by prefix.

use parking_lot::Mutex;
use serde::Serialize;
use std::collections::HashMap;
use std::path::Path;
use tantivy::collector::TopDocs;
use tantivy::query::QueryParser;
use tantivy::schema::{FAST, Field, INDEXED, STORED, STRING, Schema, TEXT, Value};
use tantivy::snippet::SnippetGenerator;
use tantivy::{Index, IndexReader, IndexWriter, ReloadPolicy, TantivyDocument, Term, doc};

const SCHEMA_VERSION: &str = "1";
const WRITER_HEAP: usize = 64 * 1024 * 1024;

pub struct ContentIndex {
    index: Index,
    reader: IndexReader,
    /// None when opened read-only (the MCP server runs next to the app).
    writer: Option<Mutex<IndexWriter>>,
    f_path: Field,
    f_name: Field,
    f_body: Field,
    f_mtime: Field,
    /// path → mtime of what is indexed (persisted as content-state.bin).
    state: Mutex<HashMap<String, i64>>,
    state_file: std::path::PathBuf,
}

#[derive(Serialize, Clone, Debug)]
pub struct ContentHit {
    pub path: String,
    pub name: String,
    pub score: f32,
    /// Plain-text excerpt; `highlights` are byte ranges inside it. Never HTML.
    pub snippet: String,
    pub highlights: Vec<(usize, usize)>,
    pub modified: i64,
}

fn schema() -> (Schema, [Field; 4]) {
    let mut sb = Schema::builder();
    let p = sb.add_text_field("path", STRING | STORED);
    let n = sb.add_text_field("name", TEXT | STORED);
    let b = sb.add_text_field("body", TEXT | STORED);
    let m = sb.add_i64_field("mtime", INDEXED | STORED | FAST);
    (sb.build(), [p, n, b, m])
}

impl ContentIndex {
    /// Open (or create) the index in `dir`. A damaged or old-format index is rebuilt.
    pub fn open(dir: &Path) -> anyhow::Result<ContentIndex> {
        let idx_dir = dir.join("content");
        let ver_file = idx_dir.join("p6-schema-version");
        if idx_dir.exists() && std::fs::read_to_string(&ver_file).ok().as_deref() != Some(SCHEMA_VERSION) {
            let _ = std::fs::remove_dir_all(&idx_dir);
        }
        std::fs::create_dir_all(&idx_dir)?;
        let (schema, [f_path, f_name, f_body, f_mtime]) = schema();
        let index = match Index::open_in_dir(&idx_dir) {
            Ok(i) => i,
            Err(_) => {
                let _ = std::fs::remove_dir_all(&idx_dir);
                std::fs::create_dir_all(&idx_dir)?;
                Index::create_in_dir(&idx_dir, schema)?
            }
        };
        std::fs::write(&ver_file, SCHEMA_VERSION)?;
        let writer = index.writer(WRITER_HEAP)?;
        let reader = index.reader_builder().reload_policy(ReloadPolicy::OnCommitWithDelay).try_into()?;
        let state_file = dir.join("content-state.bin");
        let mut state: HashMap<String, i64> = std::fs::File::open(&state_file).ok().and_then(|f| bincode::deserialize_from(std::io::BufReader::new(f)).ok()).unwrap_or_default();
        // If the index was rebuilt, the remembered state is stale.
        if reader.searcher().num_docs() == 0 {
            state.clear();
        }
        Ok(ContentIndex { index, reader, writer: Some(Mutex::new(writer)), f_path, f_name, f_body, f_mtime, state: Mutex::new(state), state_file })
    }

    /// Open an existing index for searching only: no writer, no lock, no repair.
    pub fn open_read_only(dir: &Path) -> anyhow::Result<ContentIndex> {
        let idx_dir = dir.join("content");
        if std::fs::read_to_string(idx_dir.join("p6-schema-version")).ok().as_deref() != Some(SCHEMA_VERSION) {
            anyhow::bail!("content index missing or from another version");
        }
        let (_, [f_path, f_name, f_body, f_mtime]) = schema();
        let index = Index::open_in_dir(&idx_dir)?;
        let reader = index.reader_builder().reload_policy(ReloadPolicy::OnCommitWithDelay).try_into()?;
        let state_file = dir.join("content-state.bin");
        let state: HashMap<String, i64> = std::fs::File::open(&state_file).ok().and_then(|f| bincode::deserialize_from(std::io::BufReader::new(f)).ok()).unwrap_or_default();
        Ok(ContentIndex { index, reader, writer: None, f_path, f_name, f_body, f_mtime, state: Mutex::new(state), state_file })
    }

    fn w(&self) -> anyhow::Result<parking_lot::MutexGuard<'_, IndexWriter>> {
        self.writer.as_ref().map(|w| w.lock()).ok_or_else(|| anyhow::anyhow!("content index is read-only"))
    }

    /// True if `path` is indexed with this exact mtime.
    pub fn is_current(&self, path: &str, mtime: i64) -> bool {
        self.state.lock().get(path) == Some(&mtime)
    }

    pub fn upsert(&self, path: &str, name: &str, body: &str, mtime: i64) -> anyhow::Result<()> {
        let w = self.w()?;
        w.delete_term(Term::from_field_text(self.f_path, path));
        w.add_document(doc!(
            self.f_path => path,
            self.f_name => name,
            self.f_body => body,
            self.f_mtime => mtime,
        ))?;
        self.state.lock().insert(path.to_string(), mtime);
        Ok(())
    }

    /// Mark a file as checked with no text (so it is not retried until it changes).
    pub fn mark_empty(&self, path: &str, mtime: i64) {
        if let Ok(w) = self.w() {
            w.delete_term(Term::from_field_text(self.f_path, path));
        }
        self.state.lock().insert(path.to_string(), mtime);
    }

    pub fn remove(&self, path: &str) {
        if let Ok(w) = self.w() {
            w.delete_term(Term::from_field_text(self.f_path, path));
        }
        self.state.lock().remove(path);
    }

    /// Remove a path and everything under it.
    pub fn remove_tree(&self, root: &str) {
        let prefix = crate::names::dir_prefix(root);
        let doomed: Vec<String> =
            self.state.lock().keys().filter(|p| crate::names::key(p) == crate::names::key(root) || crate::names::key(p).starts_with(&prefix)).cloned().collect();
        for p in doomed {
            self.remove(&p);
        }
    }

    /// Paths under `root` that are indexed (for detecting deletions).
    /// Every document path with its modified time (including ones without text).
    pub fn docs(&self) -> HashMap<String, i64> {
        self.state.lock().clone()
    }

    pub fn paths_under(&self, root: &str) -> Vec<String> {
        let prefix = crate::names::dir_prefix(root);
        self.state.lock().keys().filter(|p| crate::names::key(p).starts_with(&prefix)).cloned().collect()
    }

    pub fn count_under(&self, root: &str) -> usize {
        let prefix = crate::names::dir_prefix(root);
        self.state.lock().keys().filter(|p| crate::names::key(p).starts_with(&prefix)).count()
    }

    pub fn commit(&self) -> anyhow::Result<()> {
        self.w()?.commit()?;
        let tmp = self.state_file.with_extension("tmp");
        bincode::serialize_into(std::io::BufWriter::new(std::fs::File::create(&tmp)?), &*self.state.lock())?;
        std::fs::rename(tmp, &self.state_file)?;
        Ok(())
    }

    /// BM25 search over name (boosted) and body. Supports "quoted phrases".
    /// Typo tolerance (A6.6): when the exact words find fewer than
    /// `FUZZY_BELOW` documents, words of 5+ letters also match indexed words one
    /// edit away. Exact hits always come first; the extra pass never runs otherwise.
    pub fn search(&self, query: &str, scope: Option<&str>, limit: usize) -> anyhow::Result<Vec<ContentHit>> {
        let clean = sanitize_query(query.trim());
        if clean.is_empty() {
            return Ok(vec![]);
        }
        let mut hits = self.run(&clean, scope, limit)?;
        if hits.len() < FUZZY_BELOW.min(limit)
            && !clean.contains('"')
            && let Some(wide) = self.widen(&clean)
        {
            for h in self.run(&wide, scope, limit)? {
                if hits.len() >= limit {
                    break;
                }
                if !hits.iter().any(|x| x.path == h.path) {
                    hits.push(h);
                }
            }
        }
        Ok(hits)
    }

    /// Rewrite `word` as `(word OR near1 OR near2 …)` for each 5+ letter word,
    /// using indexed words within one edit (the commonest first). None when
    /// nothing changes. The FST walk is fast and touches no documents.
    fn widen(&self, clean: &str) -> Option<String> {
        let searcher = self.reader.searcher();
        let mut changed = false;
        let parts: Vec<String> = clean
            .split_whitespace()
            .map(|w| {
                let lw = w.to_lowercase();
                if lw.chars().count() < 5 || !lw.chars().all(char::is_alphabetic) {
                    return w.to_string();
                }
                let mut near: HashMap<String, u32> = HashMap::new();
                let Ok(aut) = tantivy::query::FuzzyTermQuery::new(Term::from_field_text(self.f_body, &lw), 1, true).automaton() else { return w.to_string() };
                for seg in searcher.segment_readers() {
                    let Ok(inv) = seg.inverted_index(self.f_body) else { continue };
                    let Ok(mut st) = inv.terms().search(&aut).into_stream() else { continue };
                    while st.advance() {
                        if let Ok(t) = std::str::from_utf8(st.key())
                            && t != lw
                        {
                            *near.entry(t.to_string()).or_default() += st.value().doc_freq;
                        }
                    }
                }
                if near.is_empty() {
                    return w.to_string();
                }
                let mut near: Vec<(String, u32)> = near.into_iter().collect();
                near.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                changed = true;
                let alts: Vec<String> = near.into_iter().take(4).map(|(t, _)| t).collect();
                format!("({w} OR {})", alts.join(" OR "))
            })
            .collect();
        changed.then(|| parts.join(" "))
    }

    fn run(&self, clean: &str, scope: Option<&str>, limit: usize) -> anyhow::Result<Vec<ContentHit>> {
        let searcher = self.reader.searcher();
        let mut qp = QueryParser::for_index(&self.index, vec![self.f_name, self.f_body]);
        qp.set_field_boost(self.f_name, 2.0);
        qp.set_conjunction_by_default();
        let (q, _errors) = qp.parse_query_lenient(clean);
        let scope_prefix = scope.map(crate::names::dir_prefix);
        // Fetch extra when filtering by folder.
        let fetch = if scope_prefix.is_some() { limit * 8 } else { limit };
        let top = searcher.search(&q, &TopDocs::with_limit(fetch.max(1)).order_by_score())?;
        let mut snip = SnippetGenerator::create(&searcher, &*q, self.f_body)?;
        snip.set_max_num_chars(220);
        let mut out = Vec::new();
        for (score, addr) in top {
            let d: TantivyDocument = searcher.doc(addr)?;
            let path = d.get_first(self.f_path).and_then(|v| v.as_str()).unwrap_or("").to_string();
            if scope_prefix.as_ref().is_some_and(|pre| !crate::names::key(&path).starts_with(pre.as_str())) {
                continue;
            }
            let s = snip.snippet_from_doc(&d);
            // Matched on the name only: show the start of the text instead.
            let (snippet, highlights) = if s.fragment().trim().is_empty() {
                let body = d.get_first(self.f_body).and_then(|v| v.as_str()).unwrap_or("");
                let mut end = body.len().min(200);
                while !body.is_char_boundary(end) {
                    end -= 1;
                }
                (body[..end].trim().to_string(), vec![])
            } else {
                (s.fragment().to_string(), s.highlighted().iter().map(|r| (r.start, r.end)).collect())
            };
            out.push(ContentHit {
                name: d.get_first(self.f_name).and_then(|v| v.as_str()).unwrap_or("").to_string(),
                modified: d.get_first(self.f_mtime).and_then(|v| v.as_i64()).unwrap_or(0),
                snippet,
                highlights,
                score,
                path,
            });
            if out.len() >= limit {
                break;
            }
        }
        Ok(out)
    }

    pub fn num_docs(&self) -> u64 {
        self.reader.searcher().num_docs()
    }

    /// Body text stored for a path, if indexed.
    pub fn stored_text(&self, path: &str) -> Option<String> {
        let searcher = self.reader.searcher();
        let q = tantivy::query::TermQuery::new(Term::from_field_text(self.f_path, path), tantivy::schema::IndexRecordOption::Basic);
        let top = searcher.search(&q, &TopDocs::with_limit(1).order_by_score()).ok()?;
        let (_, addr) = top.first()?;
        let d: TantivyDocument = searcher.doc(*addr).ok()?;
        d.get_first(self.f_body).and_then(|v| v.as_str()).map(str::to_string)
    }
}

/// The query syntax is for people, not tantivy's full grammar: keep words and
/// "phrases", drop characters that would make the parser fail.
/// Fewer exact hits than this → also try words one typo away.
const FUZZY_BELOW: usize = 5;

fn sanitize_query(q: &str) -> String {
    let quotes = q.matches('"').count();
    q.chars()
        .map(|c| match c {
            '"' if quotes.is_multiple_of(2) => '"',
            c if c.is_alphanumeric() || c.is_whitespace() || c == '-' || c == '_' || c == '.' => c,
            _ => ' ',
        })
        .collect::<String>()
        .split_whitespace()
        // A leading '-' would mean NOT in tantivy; treat it as text.
        .map(|w| w.trim_start_matches('-'))
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_search_snippet_and_remove() {
        let d = std::env::temp_dir().join(format!("p6-content-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let c = ContentIndex::open(&d).unwrap();
        let a = r"T:\Legal\gst.pdf";
        c.upsert(a, "gst.pdf", "Goods and Services Tax registration certificate GSTIN 24ABCDE", 1).unwrap();
        c.upsert(r"T:\Legal\nda.docx", "nda.docx", "Mutual non disclosure agreement with Acme", 2).unwrap();
        c.upsert(r"T:\Other\notes.txt", "notes.txt", "registration renewal reminder", 3).unwrap();
        c.commit().unwrap();
        c.reader.reload().unwrap();
        let r = c.search("registration certificate", None, 10).unwrap();
        assert_eq!(r[0].path, a);
        assert!(!r[0].highlights.is_empty());
        let (s, e) = r[0].highlights[0];
        assert!(r[0].snippet[s..e].eq_ignore_ascii_case("registration") || r[0].snippet[s..e].eq_ignore_ascii_case("certificate"));
        assert_eq!(c.search("\"disclosure agreement\"", None, 10).unwrap().len(), 1);
        assert_eq!(c.search("registration", Some(r"T:\Other"), 10).unwrap().len(), 1);
        assert!(c.is_current(a, 1) && !c.is_current(a, 9));
        // Odd input must not error.
        assert!(c.search("AND OR ( ] :: \"", None, 10).is_ok());
        // Typo tolerance (A6.6): one wrong letter per long word still finds it, highlighted.
        let t = c.search("registraton certficate", None, 10).unwrap();
        assert_eq!(t.first().map(|h| h.path.as_str()), Some(a));
        assert!(!t[0].highlights.is_empty());
        // Exact matches rank before near ones; short words are never widened.
        assert_eq!(c.search("renewal", None, 10).unwrap()[0].path, r"T:\Other\notes.txt");
        assert!(c.search("acmx", None, 10).unwrap().is_empty());
        c.remove_tree(r"T:\Legal");
        c.commit().unwrap();
        c.reader.reload().unwrap();
        assert!(c.search("acme", None, 10).unwrap().is_empty());
        assert_eq!(c.num_docs(), 1);
        drop(c);
        // Reopen: state persists.
        let c2 = ContentIndex::open(&d).unwrap();
        assert!(c2.is_current(r"T:\Other\notes.txt", 3));
        drop(c2);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn sanitize() {
        assert_eq!(sanitize_query("gst (cert) AND:"), "gst cert AND");
        assert_eq!(sanitize_query("\"a b\" -x"), "\"a b\" x");
        assert_eq!(sanitize_query("odd \" quote"), "odd quote");
    }
}
