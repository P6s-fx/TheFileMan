//! Search by meaning (docs/02-FEATURES.md A12.7), fully local.
//!
//! Model: potion-base-8M (MIT, by Minish Lab), a static embedding model: each
//! WordPiece token has a 256-number vector; a text's vector is the mean of its
//! tokens' vectors, scaled to length 1. No neural network runs, so embedding a
//! document takes microseconds. The tokenizer (BERT normalizer, pre-tokenizer
//! and WordPiece) is implemented here; the two model files are downloaded once,
//! on request, and checked against fixed SHA-256 hashes.
//!
//! Each indexed document gets up to `CHUNKS` vectors (its name plus the start of
//! its text, then the next parts), stored as 8-bit numbers in `semantic.bin`.

use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use unicode_normalization::UnicodeNormalization;

pub const MODEL_NAME: &str = "potion-base-8M";
/// (file, URL, SHA-256, size in bytes)
pub const FILES: [(&str, &str, &str, u64); 2] = [
    (
        "model.safetensors",
        "https://huggingface.co/minishlab/potion-base-8M/resolve/main/model.safetensors",
        "f65d0f325faadc1e121c319e2faa41170d3fa07d8c89abd48ca5358d9a223de2",
        30_236_760,
    ),
    ("tokenizer.json", "https://huggingface.co/minishlab/potion-base-8M/resolve/main/tokenizer.json", "e67e803f624fb4d67dea1c730d06e1067e1b14d830e2c2202569e3ef0f70bb50", 683_666),
];

const CHUNKS: usize = 3;
const CHUNK_CHARS: usize = 1500;
/// Below this cosine similarity a document isn't "related".
const MIN_SCORE: f32 = 0.30;

// ── Tokenizer ───────────────────────────────────────────────────────────────

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0x20000..=0x2A6DF | 0x2A700..=0x2B73F | 0x2B740..=0x2B81F | 0x2B820..=0x2CEAF | 0xF900..=0xFAFF | 0x2F800..=0x2FA1F)
}

fn is_punct(c: char) -> bool {
    c.is_ascii_punctuation() || (!c.is_alphanumeric() && !c.is_whitespace() && !c.is_control() && (c as u32) > 127 && unicode_punct(c))
}

/// Unicode punctuation (categories P*), approximated by the common blocks.
fn unicode_punct(c: char) -> bool {
    matches!(c as u32, 0x2010..=0x2027 | 0x2030..=0x205E | 0x3000..=0x303F | 0xFF01..=0xFF0F | 0xFF1A..=0xFF20 | 0xFF3B..=0xFF40 | 0xFF5B..=0xFF65 | 0x00A1 | 0x00A7 | 0x00AB | 0x00B6 | 0x00B7 | 0x00BB | 0x00BF)
}

/// BertNormalizer (clean text, CJK spacing, lowercase, strip accents) and
/// BertPreTokenizer (split on whitespace and punctuation).
fn pre_tokenize(text: &str) -> Vec<String> {
    let mut clean = String::with_capacity(text.len());
    for c in text.chars() {
        if c == '\0' || c == '\u{fffd}' || (c.is_control() && !c.is_whitespace()) {
            continue;
        }
        if c.is_whitespace() {
            clean.push(' ');
        } else if is_cjk(c) {
            clean.push(' ');
            clean.push(c);
            clean.push(' ');
        } else {
            clean.push(c);
        }
    }
    let lower: String = clean.to_lowercase().nfd().filter(|c| !unicode_normalization::char::is_combining_mark(*c)).collect();
    let mut out = vec![];
    for w in lower.split(' ').filter(|w| !w.is_empty()) {
        let mut cur = String::new();
        for c in w.chars() {
            if is_punct(c) {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                out.push(c.to_string());
            } else {
                cur.push(c);
            }
        }
        if !cur.is_empty() {
            out.push(cur);
        }
    }
    out
}

pub struct Model {
    vocab: HashMap<String, u32>,
    emb: Vec<f32>,
    dim: usize,
    unk: Option<u32>,
}

impl Model {
    pub fn load(dir: &Path) -> anyhow::Result<Model> {
        let tok: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("tokenizer.json"))?)?;
        let vocab: HashMap<String, u32> = tok["model"]["vocab"]
            .as_object()
            .ok_or_else(|| anyhow::anyhow!("tokenizer has no vocabulary"))?
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), v.as_u64()? as u32)))
            .collect();
        let unk = vocab.get("[UNK]").copied();
        let bytes = std::fs::read(dir.join("model.safetensors"))?;
        anyhow::ensure!(bytes.len() > 8, "model file too short");
        let hlen = u64::from_le_bytes(bytes[..8].try_into()?) as usize;
        anyhow::ensure!(8 + hlen <= bytes.len(), "model header is damaged");
        let header: serde_json::Value = serde_json::from_slice(&bytes[8..8 + hlen])?;
        let t = header.as_object().and_then(|o| o.iter().find(|(k, _)| *k != "__metadata__")).map(|(_, v)| v).ok_or_else(|| anyhow::anyhow!("model has no tensor"))?;
        anyhow::ensure!(t["dtype"] == "F32", "unexpected model number type");
        let shape: Vec<usize> = t["shape"].as_array().map(|a| a.iter().filter_map(|x| x.as_u64().map(|n| n as usize)).collect()).unwrap_or_default();
        anyhow::ensure!(shape.len() == 2 && shape[0] >= vocab.len(), "unexpected model shape");
        let off: Vec<usize> = t["data_offsets"].as_array().map(|a| a.iter().filter_map(|x| x.as_u64().map(|n| n as usize)).collect()).unwrap_or_default();
        anyhow::ensure!(off.len() == 2 && off[1] - off[0] == shape[0] * shape[1] * 4, "model data size mismatch");
        let data = &bytes[8 + hlen + off[0]..8 + hlen + off[1]];
        let emb: Vec<f32> = data.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect();
        Ok(Model { vocab, emb, dim: shape[1], unk })
    }

    pub fn dim(&self) -> usize {
        self.dim
    }

    /// WordPiece token ids of `text`, without special or unknown tokens.
    fn tokens(&self, text: &str) -> Vec<u32> {
        let mut ids = vec![];
        for word in pre_tokenize(text) {
            let chars: Vec<char> = word.chars().collect();
            if chars.len() > 100 {
                continue; // [UNK]
            }
            let mut pieces = vec![];
            let mut start = 0;
            let mut ok = true;
            while start < chars.len() {
                let mut end = chars.len();
                let mut found = None;
                while start < end {
                    let s: String = chars[start..end].iter().collect();
                    let s = if start > 0 { format!("##{s}") } else { s };
                    if let Some(&id) = self.vocab.get(&s) {
                        found = Some(id);
                        break;
                    }
                    end -= 1;
                }
                match found {
                    Some(id) => {
                        pieces.push(id);
                        start = end;
                    }
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                ids.extend(pieces.into_iter().filter(|id| Some(*id) != self.unk));
            }
        }
        ids
    }

    /// Mean of the token vectors, scaled to length 1. None for text with no known word.
    pub fn embed(&self, text: &str) -> Option<Vec<f32>> {
        let ids = self.tokens(text);
        if ids.is_empty() {
            return None;
        }
        let mut v = vec![0f32; self.dim];
        for id in &ids {
            let row = &self.emb[*id as usize * self.dim..(*id as usize + 1) * self.dim];
            for (a, b) in v.iter_mut().zip(row) {
                *a += b;
            }
        }
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        if norm <= f32::EPSILON {
            return None;
        }
        v.iter_mut().for_each(|x| *x /= norm);
        Some(v)
    }
}

// ── Store ───────────────────────────────────────────────────────────────────

#[derive(Serialize, Deserialize, Clone)]
struct Doc {
    path: String,
    mtime: i64,
    /// `CHUNKS`-or-fewer vectors, 8-bit, `dim` each.
    q: Vec<i8>,
    scale: Vec<f32>,
    /// Start of each chunk's text (for the result snippet).
    snip: String,
}

#[derive(Serialize, Deserialize, Default)]
struct Store {
    dim: usize,
    docs: HashMap<String, Doc>,
}

#[derive(Serialize, Clone)]
pub struct Hit {
    pub path: String,
    pub name: String,
    pub modified: i64,
    pub snippet: String,
    pub score: f32,
}

#[derive(Serialize, Clone, Default)]
pub struct Status {
    pub enabled: bool,
    pub model: bool,
    pub docs: usize,
    /// Download progress 0..1 while the model is being fetched.
    pub downloading: Option<f32>,
    pub error: Option<String>,
}

pub struct Semantic {
    dir: PathBuf,
    model: Mutex<Option<std::sync::Arc<Model>>>,
    store: RwLock<Store>,
    pub status: Mutex<Status>,
    dirty: std::sync::atomic::AtomicBool,
}

fn quantize(v: &[f32]) -> (Vec<i8>, f32) {
    let m = v.iter().fold(0f32, |m, x| m.max(x.abs())).max(1e-9);
    let s = m / 127.0;
    (v.iter().map(|x| (x / s).round().clamp(-127.0, 127.0) as i8).collect(), s)
}

/// Up to `CHUNKS` pieces: the name with the start of the text, then the next parts.
fn chunks(name: &str, body: &str) -> Vec<String> {
    let mut out = vec![];
    let mut rest = body.trim();
    for i in 0..CHUNKS {
        if rest.is_empty() {
            break;
        }
        let mut end = rest.len().min(CHUNK_CHARS);
        while !rest.is_char_boundary(end) {
            end -= 1;
        }
        if end < rest.len()
            && let Some(sp) = rest[..end].rfind(char::is_whitespace)
            && sp > CHUNK_CHARS / 2
        {
            end = sp;
        }
        let part = &rest[..end];
        out.push(if i == 0 { format!("{} {}", name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name).replace(['_', '-'], " "), part) } else { part.to_string() });
        rest = rest[end..].trim_start();
    }
    if out.is_empty() {
        out.push(name.replace(['_', '-', '.'], " "));
    }
    out
}

impl Semantic {
    pub fn open(data: &Path) -> Semantic {
        let dir = data.join("models").join(MODEL_NAME);
        let store: Store = std::fs::File::open(data.join("semantic.bin")).ok().and_then(|f| bincode::deserialize_from(std::io::BufReader::new(f)).ok()).unwrap_or_default();
        let st = Status { docs: store.docs.len(), model: FILES.iter().all(|(f, _, _, size)| std::fs::metadata(dir.join(f)).is_ok_and(|m| m.len() == *size)), ..Default::default() };
        Semantic { dir, model: Mutex::new(None), store: RwLock::new(store), status: Mutex::new(st), dirty: Default::default() }
    }

    fn file(&self) -> PathBuf {
        self.dir.parent().and_then(Path::parent).map(|d| d.join("semantic.bin")).unwrap_or_default()
    }

    /// The model, loaded on first use.
    pub fn model(&self) -> Option<std::sync::Arc<Model>> {
        let mut m = self.model.lock();
        if m.is_none() && self.status.lock().model {
            match Model::load(&self.dir) {
                Ok(x) => *m = Some(std::sync::Arc::new(x)),
                Err(e) => self.status.lock().error = Some(format!("The model could not be read: {e}")),
            }
        }
        m.clone()
    }

    /// Paths and modified times already embedded.
    pub fn known(&self) -> HashMap<String, i64> {
        self.store.read().docs.iter().map(|(k, d)| (k.clone(), d.mtime)).collect()
    }

    pub fn upsert(&self, model: &Model, path: &str, name: &str, body: &str, mtime: i64) {
        let mut q = vec![];
        let mut scale = vec![];
        let parts = chunks(name, body);
        for c in &parts {
            if let Some(v) = model.embed(c) {
                let (qi, s) = quantize(&v);
                q.extend(qi);
                scale.push(s);
            }
        }
        if scale.is_empty() {
            return;
        }
        let mut snip: String = body.trim().chars().take(200).collect();
        if snip.is_empty() {
            snip = name.to_string();
        }
        let mut st = self.store.write();
        st.dim = model.dim();
        st.docs.insert(crate::names::key(path), Doc { path: path.to_string(), mtime, q, scale, snip });
        self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn remove(&self, keys: &[String]) {
        let mut st = self.store.write();
        for k in keys {
            st.docs.remove(k);
        }
        self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn save(&self) {
        if !self.dirty.swap(false, std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let f = self.file();
        let tmp = f.with_extension("tmp");
        let st = self.store.read();
        self.status.lock().docs = st.docs.len();
        if let Ok(w) = std::fs::File::create(&tmp)
            && bincode::serialize_into(std::io::BufWriter::new(w), &*st).is_ok()
        {
            let _ = std::fs::rename(&tmp, &f);
        }
    }

    /// Forget everything (model files and vectors).
    pub fn wipe(&self) {
        *self.model.lock() = None;
        *self.store.write() = Store::default();
        let _ = std::fs::remove_file(self.file());
        let _ = std::fs::remove_dir_all(&self.dir);
        let mut s = self.status.lock();
        s.model = false;
        s.docs = 0;
    }

    /// Documents whose meaning is closest to `query`.
    pub fn search(&self, query: &str, scope: Option<&str>, limit: usize) -> Vec<Hit> {
        let Some(m) = self.model() else { return vec![] };
        let Some(qv) = m.embed(query) else { return vec![] };
        let pre = scope.map(crate::names::dir_prefix);
        let st = self.store.read();
        if st.dim != qv.len() {
            return vec![];
        }
        let dim = st.dim;
        let mut hits: Vec<(f32, &Doc)> = st
            .docs
            .iter()
            .filter(|(k, _)| pre.as_ref().is_none_or(|p| k.starts_with(p.as_str())))
            .filter_map(|(_, d)| {
                let best =
                    d.scale.iter().enumerate().map(|(i, s)| d.q[i * dim..(i + 1) * dim].iter().zip(&qv).map(|(a, b)| *a as f32 * b).sum::<f32>() * s).fold(f32::MIN, f32::max);
                (best >= MIN_SCORE).then_some((best, d))
            })
            .collect();
        hits.sort_by(|a, b| b.0.total_cmp(&a.0));
        hits.into_iter()
            .take(limit)
            .map(|(s, d)| Hit {
                name: Path::new(&d.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                path: d.path.clone(),
                modified: d.mtime,
                snippet: d.snip.clone(),
                score: s,
            })
            .collect()
    }

    /// Fetch the model files, checking each one's SHA-256 before it is used.
    pub fn download(&self, on_progress: impl Fn(f32)) -> Result<(), String> {
        use sha2::{Digest, Sha256};
        use std::io::Read;
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let total: u64 = FILES.iter().map(|f| f.3).sum();
        let mut done = 0u64;
        let client = reqwest::blocking::Client::builder().timeout(std::time::Duration::from_secs(600)).build().map_err(|e| e.to_string())?;
        for (name, url, sha, size) in FILES {
            let dest = self.dir.join(name);
            let mut resp = client.get(url).send().and_then(|r| r.error_for_status()).map_err(|e| format!("Download failed: {e}"))?;
            let tmp = dest.with_extension("part");
            let mut out = std::io::BufWriter::new(std::fs::File::create(&tmp).map_err(|e| e.to_string())?);
            let mut hasher = Sha256::new();
            let mut buf = vec![0u8; 1 << 16];
            let mut got = 0u64;
            loop {
                let n = resp.read(&mut buf).map_err(|e| format!("Download failed: {e}"))?;
                if n == 0 {
                    break;
                }
                got += n as u64;
                if got > size {
                    break;
                }
                hasher.update(&buf[..n]);
                std::io::Write::write_all(&mut out, &buf[..n]).map_err(|e| e.to_string())?;
                on_progress((done + got) as f32 / total as f32);
            }
            drop(out);
            let hex: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
            if got != size || hex != sha {
                let _ = std::fs::remove_file(&tmp);
                return Err(format!("{name} did not match its expected checksum; nothing was used."));
            }
            std::fs::rename(&tmp, &dest).map_err(|e| e.to_string())?;
            done += size;
        }
        self.status.lock().model = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bert_style_pieces() {
        assert_eq!(pre_tokenize("Héllo, WORLD!  naïve—test"), ["hello", ",", "world", "!", "naive", "—", "test"]);
        assert_eq!(pre_tokenize("日本x"), ["日", "本", "x"]);
        let c = chunks("Q3_budget-plan.xlsx", &"word ".repeat(1000));
        assert_eq!(c.len(), CHUNKS);
        assert!(c[0].starts_with("Q3 budget plan word"));
        assert_eq!(chunks("empty.txt", ""), ["empty txt"]);
    }

    /// Needs the model files: set P6_POTION to a folder holding them.
    #[test]
    #[ignore]
    fn meaning_ranks_related_text_first() {
        let dir = PathBuf::from(std::env::var("P6_POTION").expect("P6_POTION"));
        let m = Model::load(&dir).unwrap();
        assert_eq!(m.dim(), 256);
        assert_eq!(m.tokens("unaffable").len(), 3); // un ##aff ##able
        let d = std::env::temp_dir().join(format!("p6-sem-{}", std::process::id()));
        std::fs::create_dir_all(d.join("models").join(MODEL_NAME)).unwrap();
        for (f, ..) in FILES {
            std::fs::copy(dir.join(f), d.join("models").join(MODEL_NAME).join(f)).unwrap();
        }
        let s = Semantic::open(&d);
        let mm = s.model().unwrap();
        s.upsert(&mm, r"T:\hr\welcome.docx", "welcome.docx", "First day checklist for new hires: laptop setup, payroll forms, meet your buddy, HR policies and training plan.", 1);
        s.upsert(&mm, r"T:\fin\q3.xlsx", "q3.xlsx", "Quarterly revenue, operating expenses, gross margin and cash flow forecast.", 2);
        s.upsert(&mm, r"T:\trip\rome.txt", "rome.txt", "Flights to Rome, hotel near the Colosseum, pasta restaurants and museum tickets.", 3);
        let top = |q: &str| s.search(q, None, 3).first().map(|h| h.name.clone()).unwrap_or_default();
        assert_eq!(top("employee onboarding"), "welcome.docx");
        assert_eq!(top("financial results"), "q3.xlsx");
        assert_eq!(top("vacation in italy"), "rome.txt");
        s.save();
        let s2 = Semantic::open(&d);
        assert_eq!(s2.known().len(), 3);
        let _ = std::fs::remove_dir_all(&d);
    }
}
