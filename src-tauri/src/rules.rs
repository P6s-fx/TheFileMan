//! Rules organiser (docs/02-FEATURES.md A14.9).
//!
//! A rule is "items matching this search → move / rename / recycle". `plan`
//! runs the rules over a folder (first matching rule wins) and keeps the plan
//! here; `apply` carries out the lines the user left ticked as one undoable
//! change. Deterministic: no AI involved.

use crate::query::{Query, Subject};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const ITEMS_MAX: usize = 100_000;

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Rule {
    /// Search language (A12.1), e.g. `ext:pdf age:>30d`.
    pub query: String,
    /// "move" | "rename" | "recycle".
    pub action: String,
    /// Move: a folder (absolute, or relative to the folder the rules run in).
    /// Rename: a name pattern. Both take {name} {ext} {date} {year} {month} {n} {parent}.
    #[serde(default)]
    pub target: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct Line {
    pub rule: usize,
    pub action: String,
    pub from: String,
    /// Where it goes (empty for recycle).
    pub to: String,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Plan {
    pub id: u64,
    pub dir: String,
    pub lines: Vec<Line>,
    pub looked_at: usize,
}

struct Item {
    path: PathBuf,
    is_dir: bool,
    size: u64,
    mtime: i64,
}

fn items(dir: &Path, deep: bool) -> Result<Vec<Item>, String> {
    if !dir.is_dir() {
        return Err("That folder no longer exists.".into());
    }
    let walk = walkdir::WalkDir::new(dir).follow_links(false).min_depth(1).max_depth(if deep { usize::MAX } else { 1 });
    let mut out = Vec::new();
    for e in walk.into_iter().filter_map(Result::ok) {
        let ft = e.file_type();
        // Deep runs take files only: moving a folder and its contents both would clash.
        if !(ft.is_file() || (ft.is_dir() && !deep)) {
            continue;
        }
        let Ok(md) = e.metadata() else { continue };
        out.push(Item { path: e.into_path(), is_dir: ft.is_dir(), size: if ft.is_dir() { 0 } else { md.len() }, mtime: crate::fsops::mtime_ms(&md) });
        if out.len() > ITEMS_MAX {
            return Err(format!("More than {ITEMS_MAX} items here: run the rules on a smaller folder."));
        }
    }
    out.sort_by(|a, b| crate::fsops::natural_cmp(&a.path.to_string_lossy(), &b.path.to_string_lossy()));
    Ok(out)
}

fn fill(pattern: &str, it: &Item, n: usize) -> String {
    let name = it.path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let (stem, ext) = if it.is_dir {
        (name.clone(), String::new())
    } else {
        match name.rsplit_once('.') {
            Some((s, e)) if !s.is_empty() => (s.to_string(), e.to_string()),
            _ => (name.clone(), String::new()),
        }
    };
    let t = chrono::DateTime::from_timestamp_millis(it.mtime).map(|t| t.with_timezone(&chrono::Local));
    let date = t.map(|t| t.format("%Y-%m-%d").to_string()).unwrap_or_default();
    let year = t.map(|t| t.format("%Y").to_string()).unwrap_or_default();
    let month = t.map(|t| t.format("%m").to_string()).unwrap_or_default();
    let parent = it.path.parent().and_then(|p| p.file_name()).map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    pattern
        .replace("{name}", &stem)
        .replace("{ext}", &ext)
        .replace("{date}", &date)
        .replace("{year}", &year)
        .replace("{month}", &month)
        .replace("{parent}", &parent)
        .replace("{n}", &n.to_string())
}

/// A file or folder name the OS accepts.
fn check_name(n: &str) -> Result<(), String> {
    let bad = |c: char| c == '/' || c == '\\' || c.is_control() || (cfg!(windows) && "<>:\"|?*".contains(c));
    if n.is_empty() || n == "." || n == ".." || n.chars().any(bad) || (cfg!(windows) && (n.ends_with('.') || n.ends_with(' '))) {
        return Err(format!("\"{n}\" is not a valid name"));
    }
    Ok(())
}

/// `want`, or "name (2).ext" … when it is taken on disk or by an earlier line.
fn free(want: PathBuf, taken: &HashSet<String>) -> PathBuf {
    let k = |p: &Path| crate::names::key(&p.to_string_lossy());
    if !want.exists() && !taken.contains(&k(&want)) {
        return want;
    }
    let dir = want.parent().map(Path::to_path_buf).unwrap_or_default();
    let name = want.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (name.clone(), String::new()),
    };
    (2..10_000).map(|i| dir.join(format!("{stem} ({i}){ext}"))).find(|p| !p.exists() && !taken.contains(&k(p))).unwrap_or(want)
}

pub fn plan(dir: &Path, deep: bool, rules: &[Rule], prepare: &dyn Fn(&mut Query)) -> Result<Plan, String> {
    let mut qs = Vec::new();
    for (i, r) in rules.iter().enumerate() {
        let mut q = Query::parse(&r.query);
        if q.clauses.is_empty() {
            return Err(format!("Rule {} has no condition. Type what items it is for, e.g. ext:pdf.", i + 1));
        }
        match r.action.as_str() {
            "move" | "rename" if r.target.trim().is_empty() => return Err(format!("Rule {} needs a {}.", i + 1, if r.action == "move" { "folder" } else { "name pattern" })),
            "move" | "rename" | "recycle" => {}
            _ => return Err(format!("Rule {}: unknown action", i + 1)),
        }
        prepare(&mut q);
        qs.push(q);
    }
    let all = items(dir, deep)?;
    let mut counters = vec![0usize; rules.len()];
    let mut taken: HashSet<String> = HashSet::new();
    let mut lines = Vec::new();
    for it in &all {
        let path_s = crate::fsops::to_string(&it.path);
        let name_lc = it.path.file_name().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        let key = crate::names::key(&path_s);
        let s = Subject { name: &name_lc, key: &key, is_dir: it.is_dir, size: it.size, mtime: it.mtime };
        let Some(ri) = qs.iter().position(|q| q.matches(&s)) else { continue };
        let r = &rules[ri];
        counters[ri] += 1;
        let to = match r.action.as_str() {
            "recycle" => String::new(),
            "rename" => {
                let n = fill(r.target.trim(), it, counters[ri]);
                check_name(&n).map_err(|e| format!("Rule {}: {e}", ri + 1))?;
                let want = it.path.with_file_name(&n);
                if want == it.path {
                    continue;
                }
                crate::fsops::to_string(&free(want, &taken))
            }
            _ => {
                let folder = fill(r.target.trim(), it, counters[ri]);
                let f = PathBuf::from(&folder);
                if f.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
                    return Err(format!("Rule {}: the folder may not contain \"..\"", ri + 1));
                }
                let f = if f.is_absolute() { f } else { dir.join(f) };
                if f.starts_with(&it.path) {
                    continue; // a folder into itself
                }
                let want = f.join(it.path.file_name().unwrap_or_default());
                if want == it.path {
                    continue;
                }
                crate::fsops::to_string(&free(want, &taken))
            }
        };
        if !to.is_empty() {
            taken.insert(crate::names::key(&to));
        }
        lines.push(Line { rule: ri, action: r.action.clone(), from: path_s, to });
    }
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    Ok(Plan { id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed), dir: crate::fsops::to_string(dir), lines, looked_at: all.len() })
}

static PLAN: Mutex<Option<Plan>> = Mutex::new(None);

pub fn keep(p: &Plan) {
    *PLAN.lock() = Some(p.clone());
}

pub fn take(id: u64) -> Result<Plan, String> {
    let mut g = PLAN.lock();
    match g.take() {
        Some(p) if p.id == id => Ok(p),
        other => {
            *g = other;
            Err("That preview is out of date. Preview again.".into())
        }
    }
}

#[derive(Serialize, Default, Debug)]
pub struct Outcome {
    pub done: usize,
    pub failed: Vec<String>,
}

/// Carry out the lines not in `skip`, as one History entry.
pub fn apply(plan: &Plan, skip: &[usize]) -> Result<Outcome, String> {
    let chosen: Vec<&Line> = plan.lines.iter().enumerate().filter(|(i, _)| !skip.contains(i)).map(|(_, l)| l).collect();
    let mut out = Outcome::default();
    let mut made = Vec::new();
    let mut moved = Vec::new();
    let mut bin = Vec::new();
    for l in &chosen {
        let from = Path::new(&l.from);
        if let Err(e) = crate::fsops::guard_writable(from, false) {
            out.failed.push(format!("{}: {e}", l.from));
            continue;
        }
        if l.action == "recycle" {
            bin.push(l.from.clone());
            continue;
        }
        let to = Path::new(&l.to);
        if let Err(e) = crate::fsops::guard_writable(to, false) {
            out.failed.push(format!("{}: {e}", l.from));
            continue;
        }
        if !from.exists() {
            out.failed.push(format!("{} is no longer there", l.from));
            continue;
        }
        if to.exists() {
            out.failed.push(format!("Something is already at {}", l.to));
            continue;
        }
        // Folders this creates are part of the change (undo removes them if empty).
        if let Some(parent) = to.parent() {
            let missing: Vec<PathBuf> = parent.ancestors().take_while(|a| !a.exists()).map(Path::to_path_buf).collect();
            for m in missing.into_iter().rev() {
                match std::fs::create_dir(&m) {
                    Ok(()) => made.push(("dir".to_string(), crate::fsops::to_string(&m))),
                    Err(e) => out.failed.push(crate::fsops::friendly(e, &m)),
                }
            }
        }
        match crate::undo::move_to(&l.from, &l.to) {
            Ok(()) => {
                moved.push((l.from.clone(), l.to.clone()));
                out.done += 1;
            }
            Err(e) => out.failed.push(format!("{}: {e}", l.from)),
        }
    }
    let mut recycled = Vec::new();
    if !bin.is_empty() {
        match trash::delete_all(&bin) {
            Ok(()) => {
                out.done += bin.len();
                recycled = bin;
            }
            Err(e) => out.failed.push(format!("Could not move to the Recycle Bin: {e}")),
        }
    }
    crate::undo::record_batch(
        format!("Ran rules on \"{}\" ({})", crate::undo::folder_label(&plan.dir), crate::undo::count(out.done, "item")),
        vec![
            crate::undo::part(crate::undo::Kind::Create, made, vec![]),
            crate::undo::part(crate::undo::Kind::Move, moved, vec![]),
            crate::undo::part(crate::undo::Kind::Recycle, recycled.into_iter().map(|p| (p, String::new())).collect(), vec![]),
        ],
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn plans_and_applies_rules_as_one_change() {
        let _s = crate::undo::tests::SERIAL.lock();
        let d = std::env::temp_dir().join(format!("p6-rules-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        for n in ["a.pdf", "b.pdf", "scan.jpg", "old.tmp", "keep.txt"] {
            fs::write(d.join(n), n).unwrap();
        }
        fs::create_dir_all(d.join("Docs")).unwrap();
        fs::write(d.join("Docs").join("a.pdf"), "already here").unwrap();
        let rules = vec![
            Rule { query: "ext:pdf".into(), action: "move".into(), target: "Docs".into() },
            Rule { query: "ext:jpg".into(), action: "rename".into(), target: "photo-{n}.{ext}".into() },
            Rule { query: "ext:tmp".into(), action: "recycle".into(), target: String::new() },
        ];
        let p = plan(&d, false, &rules, &|_| {}).unwrap();
        let got: Vec<(String, String)> = p
            .lines
            .iter()
            .map(|l| (Path::new(&l.from).file_name().unwrap().to_string_lossy().to_string(), l.to.replace(&crate::fsops::to_string(&d), "").replace('\\', "/")))
            .collect();
        assert_eq!(
            got,
            vec![("a.pdf".into(), "/Docs/a (2).pdf".into()), ("b.pdf".into(), "/Docs/b.pdf".into()), ("old.tmp".into(), "".into()), ("scan.jpg".into(), "/photo-1.jpg".into()),]
        );
        assert!(plan(&d, false, &[Rule { query: "".into(), action: "recycle".into(), target: String::new() }], &|_| {}).is_err());
        assert!(plan(&d, false, &[Rule { query: "ext:pdf".into(), action: "rename".into(), target: "a/b".into() }], &|_| {}).is_err());
        assert!(plan(&d, false, &[Rule { query: "ext:pdf".into(), action: "move".into(), target: "../out".into() }], &|_| {}).is_err());

        let o = apply(&p, &[]).unwrap();
        assert_eq!(o.done, 4, "{:?}", o.failed);
        assert!(d.join("Docs").join("a (2).pdf").exists() && d.join("photo-1.jpg").exists() && !d.join("old.tmp").exists());
        crate::undo::undo(None).unwrap();
        for n in ["a.pdf", "b.pdf", "scan.jpg", "old.tmp"] {
            assert!(d.join(n).exists(), "{n} not back");
        }
        assert_eq!(fs::read_to_string(d.join("Docs").join("a.pdf")).unwrap(), "already here");
        crate::undo::tests::drop_newest();
        let _ = fs::remove_dir_all(&d);
    }
}
