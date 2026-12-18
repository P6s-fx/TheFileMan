//! Custom actions and address-bar expansion (docs/02-FEATURES.md A14.8, A14.10).
//!
//! Custom actions are kept here, in P6's data folder, not in the page: the UI
//! can only ask to run an action by its id on some paths. The program is
//! started directly (no shell), and every placeholder becomes whole arguments,
//! so a file name can never add a command or an option of its own.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

const ACTIONS_MAX: usize = 50;
const PATHS_MAX: usize = 1000;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Action {
    pub id: String,
    pub name: String,
    /// Full path of the program.
    pub program: String,
    /// Argument template: `{path}` (each item as its own argument), `{first}`,
    /// `{name}`, `{folder}`. Split like a command line: quotes group words.
    #[serde(default)]
    pub args: String,
    #[serde(default)]
    pub toolbar: bool,
}

fn file() -> PathBuf {
    crate::indexer::data_dir().join("actions.json")
}

pub fn load() -> Vec<Action> {
    std::fs::read(file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save(list: Vec<Action>) -> Result<Vec<Action>, String> {
    if list.len() > ACTIONS_MAX {
        return Err(format!("At most {ACTIONS_MAX} custom actions."));
    }
    for a in &list {
        if a.name.trim().is_empty() || a.name.len() > 80 {
            return Err("Each action needs a short name.".into());
        }
        let p = Path::new(&a.program);
        if !p.is_absolute() || !p.is_file() {
            return Err(format!("\"{}\": pick the program file with Browse.", a.name));
        }
        if a.args.len() > 2000 || a.id.is_empty() || a.id.len() > 40 {
            return Err(format!("\"{}\": the arguments are too long.", a.name));
        }
        split(&a.args).map_err(|e| format!("\"{}\": {e}", a.name))?;
    }
    let dir = crate::indexer::data_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(file(), serde_json::to_vec_pretty(&list).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    Ok(list)
}

/// Split a template into words; `"…"` groups words, `""` inside quotes is one quote.
fn split(t: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut any = false;
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cur.push('"');
            }
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => cur.push(c),
        }
    }
    if quoted {
        return Err("a quote is not closed".into());
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    Ok(out)
}

/// The argument list for `paths` run from `folder`.
pub fn argv(template: &str, paths: &[String], folder: &str) -> Result<Vec<String>, String> {
    let first = paths.first().cloned().unwrap_or_default();
    let name = Path::new(&first).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let mut out = Vec::new();
    let words = split(template)?;
    let has_path = words.iter().any(|w| w.contains("{path}"));
    for w in words {
        if w == "{path}" {
            out.extend(paths.iter().cloned());
        } else if w.contains("{path}") {
            // "--file={path}": one argument per item.
            out.extend(paths.iter().map(|p| w.replace("{path}", p)));
        } else {
            out.push(w.replace("{first}", &first).replace("{name}", &name).replace("{folder}", folder));
        }
    }
    // No placeholder at all: the items go at the end, as most programs expect.
    if !has_path && !template.contains("{first}") && !template.contains("{name}") && !template.contains("{folder}") {
        out.extend(paths.iter().cloned());
    }
    Ok(out)
}

pub fn run(id: &str, paths: &[String], folder: &str) -> Result<String, String> {
    if paths.len() > PATHS_MAX {
        return Err(format!("At most {PATHS_MAX} items at once."));
    }
    let a = load().into_iter().find(|a| a.id == id).ok_or("That action no longer exists.")?;
    let prog = Path::new(&a.program);
    if !prog.is_absolute() || !prog.is_file() {
        return Err(format!("\"{}\": the program {} is not there any more.", a.name, a.program));
    }
    let args = argv(&a.args, paths, folder)?;
    let mut cmd = Command::new(prog);
    cmd.args(&args);
    if Path::new(folder).is_dir() {
        cmd.current_dir(folder);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        cmd.creation_flags(DETACHED_PROCESS);
    }
    cmd.spawn().map(drop).map_err(|e| format!("Could not start {}: {e}", a.name))?;
    Ok(format!("Started {}", a.name))
}

/// Expand environment variables and `~` in an address-bar path:
/// `%APPDATA%`, `$HOME`, `${XDG_CONFIG_HOME}`. Unknown variables stay as typed.
pub fn expand(text: &str) -> String {
    let var = |n: &str| std::env::var(n).ok();
    let mut s = text.trim().to_string();
    if (s == "~" || s.starts_with("~/") || s.starts_with("~\\"))
        && let Some(h) = dirs::home_dir()
    {
        s = format!("{}{}", h.to_string_lossy(), &s[1..]);
    }
    let mut out = String::new();
    let b: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == '%' {
            if let Some(j) = b[i + 1..].iter().position(|&x| x == '%') {
                let name: String = b[i + 1..i + 1 + j].iter().collect();
                if !name.is_empty()
                    && name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '(' || c == ')')
                    && let Some(v) = var(&name)
                {
                    out.push_str(&v);
                    i += j + 2;
                    continue;
                }
            }
        } else if c == '$' {
            let (name, used): (String, usize) = if b.get(i + 1) == Some(&'{') {
                match b[i + 2..].iter().position(|&x| x == '}') {
                    Some(j) => (b[i + 2..i + 2 + j].iter().collect(), j + 3),
                    None => (String::new(), 0),
                }
            } else {
                let n: String = b[i + 1..].iter().take_while(|c| c.is_alphanumeric() || **c == '_').collect();
                let l = n.chars().count();
                (n, l + 1)
            };
            if !name.is_empty()
                && let Some(v) = var(&name)
            {
                out.push_str(&v);
                i += used;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_never_split_names() {
        let paths = vec![r"C:\a b\x & y.txt".to_string(), r#"C:\q\"quote".txt"#.to_string()];
        assert_eq!(argv("{path}", &paths, r"C:\a b").unwrap(), paths);
        assert_eq!(argv("--open \"{first}\" -v", &paths, "").unwrap(), vec!["--open".to_string(), paths[0].clone(), "-v".into()]);
        assert_eq!(argv("--file={path}", &paths, "").unwrap(), vec![format!("--file={}", paths[0]), format!("--file={}", paths[1])]);
        assert_eq!(argv("-n", &paths, "").unwrap(), vec!["-n".to_string(), paths[0].clone(), paths[1].clone()]);
        assert_eq!(argv("{folder}", &paths, "D:\\w").unwrap(), vec!["D:\\w".to_string()]);
        assert_eq!(split("a \"b c\" \"\" d\"\"e").unwrap(), vec!["a", "b c", "", "de"]);
        assert!(split("\"open").is_err());
    }

    #[test]
    fn expands_variables_and_home() {
        // SAFETY: tests set a variable only P6 reads, before reading it.
        unsafe { std::env::set_var("P6_TEST_VAR", "X") };
        assert_eq!(expand("%P6_TEST_VAR%\\a"), "X\\a");
        assert_eq!(expand("$P6_TEST_VAR/a"), "X/a");
        assert_eq!(expand("${P6_TEST_VAR}b"), "Xb");
        assert_eq!(expand("%NOPE_P6_NOT_SET%"), "%NOPE_P6_NOT_SET%");
        assert_eq!(expand("100%"), "100%");
        assert!(!expand("~").starts_with('~'));
    }
}
