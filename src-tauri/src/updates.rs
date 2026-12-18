//! Update notices (docs/07-UPDATES.md): asks the release service which newer
//! versions exist. Sends only this version, the OS and the channel. Downloads
//! are opened only if they are on the project's GitHub releases.

use serde::{Deserialize, Serialize};
use std::time::Duration;

/// The release service, fixed at build time (`P6_UPDATES_URL`). A build without
/// it never makes a request.
const SERVICE: Option<&str> = option_env!("P6_UPDATES_URL");
/// The only places a download or release page may be opened from.
const ALLOWED: &[&str] = &["https://github.com/P6s-fx/TheFileMan/releases/download/", "https://github.com/P6s-fx/TheFileMan/releases/tag/"];
const MAX_BYTES: usize = 1 << 20;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Note {
    pub text: String,
    #[serde(default)]
    pub details: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Asset {
    pub os: String,
    pub kind: String,
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub sha256: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Release {
    pub version: String,
    pub date: String,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub added: Vec<Note>,
    #[serde(default)]
    pub changed: Vec<Note>,
    #[serde(default)]
    pub fixed: Vec<Note>,
    #[serde(default)]
    pub security: Vec<Note>,
    #[serde(default)]
    pub assets: Vec<Asset>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Updates {
    pub current: String,
    pub latest: Option<String>,
    pub recommended: Option<String>,
    pub behind: usize,
    #[serde(default)]
    pub current_yanked: bool,
    #[serde(default)]
    pub current_yank_reason: Option<String>,
    pub releases: Vec<Release>,
}

pub fn allowed(url: &str) -> bool {
    ALLOWED.iter().any(|p| url.strip_prefix(p).is_some_and(|rest| !rest.is_empty() && !rest.contains(".."))) && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Drop anything the app would refuse anyway: downloads from elsewhere, and
/// versions that are not newer than this one.
fn sanitise(mut u: Updates, current: &semver::Version) -> Updates {
    u.releases.retain(|r| semver::Version::parse(&r.version).is_ok_and(|v| v > *current));
    for r in &mut u.releases {
        r.assets.retain(|a| allowed(&a.url));
    }
    u.behind = u.releases.len();
    if u.recommended.as_ref().is_some_and(|v| !u.releases.iter().any(|r| &r.version == v)) {
        u.recommended = u.releases.first().map(|r| r.version.clone());
    }
    u.current = current.to_string();
    u
}

pub fn configured() -> bool {
    SERVICE.is_some_and(|s| s.starts_with("https://") || s.starts_with("http://127.0.0.1"))
}

fn os() -> &'static str {
    match std::env::consts::OS {
        "windows" => "windows",
        "macos" => "macos",
        _ => "linux",
    }
}

pub async fn check(channel: &str) -> Result<Updates, String> {
    let Some(base) = SERVICE.filter(|_| configured()) else {
        return Err("Update checks are not set up in this build.".into());
    };
    let channel = if channel == "beta" { "beta" } else { "stable" };
    let current = semver::Version::parse(env!("CARGO_PKG_VERSION")).map_err(|e| e.to_string())?;
    let url = format!("{}/v1/updates?from={current}&os={}&channel={channel}", base.trim_end_matches('/'), os());
    let client = reqwest::Client::builder()
        .user_agent(concat!("P6-File-Manager/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|e| e.to_string())?;
    let mut res = client.get(&url).send().await.map_err(|_| "Could not reach the update service.".to_string())?;
    if !res.status().is_success() {
        return Err(format!("The update service answered {}.", res.status().as_u16()));
    }
    let mut body = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|e| e.to_string())? {
        body.extend_from_slice(&chunk);
        if body.len() > MAX_BYTES {
            return Err("The update service sent too much data.".into());
        }
    }
    let u: Updates = serde_json::from_slice(&body).map_err(|_| "The update service sent something unreadable.".to_string())?;
    Ok(sanitise(u, &current))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rel(v: &str, url: &str) -> Release {
        Release {
            version: v.into(),
            date: "2026-12-18".into(),
            summary: None,
            added: vec![],
            changed: vec![],
            fixed: vec![],
            security: vec![],
            assets: vec![Asset { os: "windows".into(), kind: "setup".into(), name: "x.exe".into(), url: url.into(), size: 0, sha256: String::new() }],
        }
    }

    #[test]
    fn only_project_links() {
        assert!(allowed("https://github.com/P6s-fx/TheFileMan/releases/download/v0.12.0/P6.exe"));
        assert!(allowed("https://github.com/P6s-fx/TheFileMan/releases/tag/v0.12.0"));
        assert!(!allowed("https://github.com/someone/else/releases/download/v1/x.exe"));
        assert!(!allowed("https://github.com/P6s-fx/TheFileMan/releases/download/../../x"));
        assert!(!allowed("https://evil.example/https://github.com/P6s-fx/TheFileMan/releases/download/x"));
        assert!(!allowed("https://github.com/P6s-fx/TheFileMan/releases/download/"));
    }

    #[test]
    fn sanitise_drops_old_versions_and_bad_links() {
        let good = "https://github.com/P6s-fx/TheFileMan/releases/download/v0.13.0/x.exe";
        let u = Updates {
            current: "x".into(),
            latest: Some("0.13.0".into()),
            recommended: Some("0.9.0".into()),
            behind: 9,
            current_yanked: false,
            current_yank_reason: None,
            releases: vec![rel("0.13.0", good), rel("0.12.0", "https://evil.example/x.exe"), rel("0.9.0", good), rel("garbage", good)],
        };
        let s = sanitise(u, &semver::Version::parse("0.11.0").unwrap());
        assert_eq!(s.behind, 2);
        assert_eq!(s.recommended.as_deref(), Some("0.13.0"));
        assert_eq!(s.releases[0].assets.len(), 1);
        assert!(s.releases[1].assets.is_empty());
        assert_eq!(s.current, "0.11.0");
    }
}
