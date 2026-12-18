//! Git status and basic actions (docs/02-FEATURES.md A14.1–A14.2).
//!
//! P6 runs the `git` found on PATH with fixed arguments, never through a shell.
//! Git is told never to ask for a password (`GIT_TERMINAL_PROMPT=0`), status
//! runs without taking Git's locks (`GIT_OPTIONAL_LOCKS=0`), and every call has
//! a time limit. Without Git, every call here fails quietly and the UI hides
//! the Git parts.

use parking_lot::Mutex;
use serde::Serialize;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Status and other local reads.
const LOCAL_LIMIT: Duration = Duration::from_secs(15);
/// Pull, push, fetch.
pub const NETWORK_LIMIT: Duration = Duration::from_secs(180);
/// A status this fresh is reused (both panes, quick refreshes).
const FRESH: Duration = Duration::from_millis(1500);
/// Largest file "Compare with the last commit" takes from Git.
const SHOW_MAX: usize = 20 * 1024 * 1024;

/// The work tree `dir` is in: the nearest folder upward holding `.git`.
pub fn root_of(dir: &Path) -> Option<PathBuf> {
    dir.ancestors().find(|d| d.join(".git").exists()).map(Path::to_path_buf)
}

/// Run git in `root`. `cancel` stops it early. Returns stdout; a failure
/// carries Git's own message.
pub fn run(root: &Path, args: &[&str], limit: Duration, cancel: Option<&AtomicBool>) -> Result<Vec<u8>, String> {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(root)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        // No credential window from a helper either.
        .env("GCM_INTERACTIVE", "never")
        .env("GIT_ASKPASS", "")
        .env("SSH_ASKPASS", "")
        .env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound { "Git is not installed (git was not found on PATH).".to_string() } else { format!("Could not start git: {e}") }
    })?;
    // Read both pipes on threads so a chatty git never blocks on a full pipe.
    let mut out = child.stdout.take().ok_or("git: no output")?;
    let mut err = child.stderr.take().ok_or("git: no output")?;
    let t_out = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = out.read_to_end(&mut b);
        b
    });
    let t_err = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = err.read_to_end(&mut b);
        b
    });
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
            break s;
        }
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Cancelled".into());
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("git took longer than {} s and was stopped.", limit.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(15));
    };
    let stdout = t_out.join().unwrap_or_default();
    let stderr = t_err.join().unwrap_or_default();
    if status.success() {
        Ok(stdout)
    } else {
        let msg = String::from_utf8_lossy(&stderr).trim().to_string();
        let msg = if msg.is_empty() { String::from_utf8_lossy(&stdout).trim().to_string() } else { msg };
        Err(if msg.is_empty() { format!("git failed ({status})") } else { msg.chars().take(2000).collect() })
    }
}

/// One changed path, relative to the work tree, with `/` separators.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Change {
    pub path: String,
    /// M modified, A added, D deleted, R renamed, ? untracked, ! ignored, U conflicted.
    pub code: char,
    /// Staged already (the index differs from HEAD).
    pub staged: bool,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Status {
    pub root: String,
    pub branch: String,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    /// Changed files, not counting ignored ones.
    pub changed: u32,
    pub changes: Vec<Change>,
}

/// The state shown for one XY pair of porcelain v2.
fn code_of(xy: &str) -> (char, bool) {
    let b = xy.as_bytes();
    let (x, y) = (b.first().copied().unwrap_or(b'.') as char, b.get(1).copied().unwrap_or(b'.') as char);
    let staged = x != '.';
    let c = if x == 'R' || y == 'R' || x == 'C' {
        'R'
    } else if x == 'A' {
        'A'
    } else if x == 'D' || y == 'D' {
        'D'
    } else {
        'M'
    };
    (c, staged)
}

/// Parse `git status --porcelain=v2 --branch -z`.
pub fn parse(root: &str, raw: &[u8]) -> Status {
    let mut st = Status { root: root.to_string(), ..Default::default() };
    let text = String::from_utf8_lossy(raw);
    let mut recs = text.split('\0');
    let mut oid = String::new();
    while let Some(r) = recs.next() {
        if let Some(h) = r.strip_prefix("# ") {
            if let Some(v) = h.strip_prefix("branch.head ") {
                st.branch = v.to_string();
            } else if let Some(v) = h.strip_prefix("branch.oid ") {
                oid = v.chars().take(8).collect();
            } else if let Some(v) = h.strip_prefix("branch.upstream ") {
                st.upstream = Some(v.to_string());
            } else if let Some(v) = h.strip_prefix("branch.ab ") {
                for p in v.split(' ') {
                    if let Some(n) = p.strip_prefix('+') {
                        st.ahead = n.parse().unwrap_or(0);
                    } else if let Some(n) = p.strip_prefix('-') {
                        st.behind = n.parse().unwrap_or(0);
                    }
                }
            }
            continue;
        }
        let mut f = r.splitn(2, ' ');
        let (tag, rest) = (f.next().unwrap_or(""), f.next().unwrap_or(""));
        let change = match tag {
            // 1 XY sub mH mI mW hH hI path
            "1" => rest.splitn(8, ' ').collect::<Vec<_>>().get(..8).map(|p| {
                let (code, staged) = code_of(p[0]);
                Change { path: p[7].to_string(), code, staged }
            }),
            // 2 XY sub mH mI mW hH hI Xscore path \0 origPath
            "2" => {
                let c = rest.splitn(9, ' ').collect::<Vec<_>>().get(..9).map(|p| Change { path: p[8].to_string(), code: 'R', staged: code_of(p[0]).1 });
                recs.next(); // the original path
                c
            }
            // u XY sub m1 m2 m3 mW h1 h2 h3 path
            "u" => rest.splitn(10, ' ').nth(9).map(|p| Change { path: p.to_string(), code: 'U', staged: false }),
            "?" => Some(Change { path: rest.to_string(), code: '?', staged: false }),
            "!" => Some(Change { path: rest.to_string(), code: '!', staged: false }),
            _ => None,
        };
        if let Some(c) = change {
            if c.code != '!' {
                st.changed += 1;
            }
            st.changes.push(c);
        }
    }
    if st.branch == "(detached)" && !oid.is_empty() && oid != "(initial" {
        st.branch = oid;
    }
    st
}

static CACHE: Mutex<Option<HashMap<PathBuf, (Instant, Status)>>> = Mutex::new(None);

/// Status of the work tree holding `dir`, reused for a moment. None outside Git.
pub fn status(dir: &Path, fresh: bool) -> Result<Option<Status>, String> {
    let Some(root) = root_of(dir) else { return Ok(None) };
    if !fresh
        && let Some((at, st)) = CACHE.lock().get_or_insert_with(HashMap::new).get(&root)
        && at.elapsed() < FRESH
    {
        return Ok(Some(st.clone()));
    }
    let raw = run(&root, &["status", "--porcelain=v2", "--branch", "-z", "--untracked-files=normal", "--ignored=matching"], LOCAL_LIMIT, None)?;
    let st = parse(&crate::fsops::to_string(&root), &raw);
    let mut c = CACHE.lock();
    let map = c.get_or_insert_with(HashMap::new);
    if map.len() > 16 {
        map.clear();
    }
    map.insert(root, (Instant::now(), st.clone()));
    Ok(Some(st))
}

/// Forget cached status (after a commit, pull, or file change).
pub fn forget() {
    *CACHE.lock() = None;
}

/// How strongly a state shows on a folder holding it.
fn rank(c: char) -> u8 {
    match c {
        'U' => 6,
        'M' | 'R' => 5,
        'D' => 4,
        'A' => 3,
        '?' => 2,
        '!' => 1,
        _ => 0,
    }
}

/// For the items directly in `dir`: name → state (folders get the strongest inside).
pub fn states_in(st: &Status, dir: &Path) -> HashMap<String, char> {
    let root = Path::new(&st.root);
    let rel = dir.strip_prefix(root).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_default();
    let prefix = if rel.is_empty() { String::new() } else { format!("{}/", rel.trim_end_matches('/')) };
    let ci = cfg!(windows);
    let mut out: HashMap<String, char> = HashMap::new();
    for c in &st.changes {
        let p = c.path.trim_end_matches('/');
        let under = if ci { p.to_lowercase().starts_with(&prefix.to_lowercase()) } else { p.starts_with(&prefix) };
        if !under || p.len() <= prefix.len() {
            // An ignored or untracked folder that holds `dir` itself.
            let holder = format!("{p}/");
            if !p.is_empty() && (c.code == '!' || c.code == '?') && (if ci { prefix.to_lowercase().starts_with(&holder.to_lowercase()) } else { prefix.starts_with(&holder) }) {
                out.insert(String::new(), c.code);
            }
            continue;
        }
        let rest = &p[prefix.len()..];
        let (first, deeper) = match rest.split_once('/') {
            Some((a, _)) => (a, true),
            None => (rest, false),
        };
        // Inside a folder, ignored and untracked items show as that folder's state
        // only when nothing stronger is there.
        let code = if deeper && c.code == '!' { continue } else { c.code };
        let e = out.entry(first.to_string()).or_insert(code);
        if rank(code) > rank(*e) {
            *e = code;
        }
    }
    out
}

/// A path inside the work tree as Git spells it (relative, `/`).
pub fn rel(root: &Path, p: &Path) -> Result<String, String> {
    let r = p.strip_prefix(root).map_err(|_| "That file is not in this repository.")?;
    let s = r.to_string_lossy().replace('\\', "/");
    // Paths always follow `--` or `HEAD:`, so a leading `-` cannot become an option.
    if s.is_empty() {
        return Err("Bad path".into());
    }
    Ok(s)
}

/// Stage `files` (relative paths that Git reported as changed) and commit them.
pub fn commit(root: &Path, message: &str, files: &[String]) -> Result<String, String> {
    let message = message.trim();
    if message.is_empty() {
        return Err("Write a commit message first.".into());
    }
    if message.len() > 20_000 {
        return Err("That commit message is too long.".into());
    }
    if files.is_empty() {
        return Err("Pick at least one file to commit.".into());
    }
    let st = status(root, true)?.ok_or("This folder is not in a Git repository.")?;
    for f in files {
        if !st.changes.iter().any(|c| &c.path == f && c.code != '!') {
            return Err(format!("{f} has no changes to commit."));
        }
    }
    let mut add: Vec<&str> = vec!["add", "-A", "--"];
    add.extend(files.iter().map(String::as_str));
    run(root, &add, LOCAL_LIMIT, None)?;
    let mut ci: Vec<&str> = vec!["commit", "-m", message, "--"];
    ci.extend(files.iter().map(String::as_str));
    let out = run(root, &ci, LOCAL_LIMIT, None);
    forget();
    let out = out?;
    let first = String::from_utf8_lossy(&out).lines().next().unwrap_or("").trim().to_string();
    Ok(if first.is_empty() { "Committed".into() } else { first })
}

/// Pull (fast-forward only), push or fetch.
pub fn remote(root: &Path, op: &str, cancel: &AtomicBool) -> Result<String, String> {
    let args: &[&str] = match op {
        "pull" => &["pull", "--ff-only"],
        "push" => &["push"],
        "fetch" => &["fetch", "--prune"],
        _ => return Err("Unknown Git action".into()),
    };
    let out = run(root, args, NETWORK_LIMIT, Some(cancel));
    forget();
    out?;
    Ok(match op {
        "pull" => "Pulled".into(),
        "push" => "Pushed".into(),
        _ => "Fetched".into(),
    })
}

/// The file as it was in the last commit, written to `dest` (for Compare).
pub fn show_head(root: &Path, file: &Path, dest: &Path) -> Result<(), String> {
    let r = rel(root, file)?;
    let spec = format!("HEAD:{r}");
    let out = run(root, &["show", "--no-textconv", &spec], LOCAL_LIMIT, None)
        .map_err(|e| if e.contains("does not exist") || e.contains("exists on disk, but not in") { "This file is not in the last commit.".to_string() } else { e })?;
    if out.len() > SHOW_MAX {
        return Err("That file is too large to compare.".into());
    }
    std::fs::write(dest, out).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_porcelain_v2() {
        let raw = b"# branch.oid 1234567890abcdef\0# branch.head main\0# branch.upstream origin/main\0# branch.ab +2 -1\0\
1 .M N... 100644 100644 100644 aaa bbb src/a.rs\0\
1 A. N... 000000 100644 100644 000 ccc src/new.rs\0\
2 R. N... 100644 100644 100644 ddd eee R100 docs/b.md\0docs/old.md\0\
u UU N... 100644 100644 100644 100644 f1 f2 f3 conflict.txt\0\
? notes/todo.txt\0\
! target/\0";
        let st = parse("C:/r", raw);
        assert_eq!(st.branch, "main");
        assert_eq!(st.upstream.as_deref(), Some("origin/main"));
        assert_eq!((st.ahead, st.behind), (2, 1));
        assert_eq!(st.changed, 5);
        let codes: Vec<(String, char, bool)> = st.changes.iter().map(|c| (c.path.clone(), c.code, c.staged)).collect();
        assert_eq!(
            codes,
            vec![
                ("src/a.rs".into(), 'M', false),
                ("src/new.rs".into(), 'A', true),
                ("docs/b.md".into(), 'R', true),
                ("conflict.txt".into(), 'U', false),
                ("notes/todo.txt".into(), '?', false),
                ("target/".into(), '!', false),
            ]
        );
        let top = states_in(&st, Path::new("C:/r"));
        assert_eq!(top.get("src"), Some(&'M'));
        assert_eq!(top.get("docs"), Some(&'R'));
        assert_eq!(top.get("conflict.txt"), Some(&'U'));
        assert_eq!(top.get("notes"), Some(&'?'));
        assert_eq!(top.get("target"), Some(&'!'));
        let src = states_in(&st, Path::new("C:/r/src"));
        assert_eq!(src.get("a.rs"), Some(&'M'));
        assert_eq!(src.get("new.rs"), Some(&'A'));
        // Inside an ignored folder, everything is ignored.
        let t = states_in(&st, Path::new("C:/r/target/debug"));
        assert_eq!(t.get(""), Some(&'!'));
    }

    #[test]
    fn detached_head_shows_the_commit() {
        let st = parse("/r", b"# branch.oid 0123456789abcdef\0# branch.head (detached)\0");
        assert_eq!(st.branch, "01234567");
    }

    /// Needs git on PATH; skipped quietly without it.
    #[test]
    fn status_commit_and_show_head_on_a_real_repo() {
        let d = std::env::temp_dir().join(format!("p6-git-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        if run(&d, &["init", "-q"], LOCAL_LIMIT, None).is_err() {
            return;
        }
        run(&d, &["config", "user.email", "p6@example.invalid"], LOCAL_LIMIT, None).unwrap();
        run(&d, &["config", "user.name", "P6 Test"], LOCAL_LIMIT, None).unwrap();
        run(&d, &["config", "commit.gpgsign", "false"], LOCAL_LIMIT, None).unwrap();
        std::fs::write(d.join("a b & c.txt"), "one").unwrap();
        let st = status(&d, true).unwrap().unwrap();
        assert_eq!(st.changes.len(), 1);
        assert_eq!(st.changes[0].code, '?');
        assert!(commit(&d, "", &["a b & c.txt".into()]).is_err());
        assert!(commit(&d, "first", &["not-changed.txt".into()]).is_err());
        commit(&d, "first", &["a b & c.txt".into()]).unwrap();
        std::fs::write(d.join("a b & c.txt"), "two").unwrap();
        let st = status(&d, true).unwrap().unwrap();
        assert_eq!(st.changes[0].code, 'M');
        let out = d.join("head.txt");
        show_head(&d, &d.join("a b & c.txt"), &out).unwrap();
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "one");
        let _ = std::fs::remove_dir_all(&d);
    }
}
