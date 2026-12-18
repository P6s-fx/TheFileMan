//! What a release looks like, and the checks every write must pass.

use serde::{Deserialize, Serialize};

/// One line of release notes, with optional sub-points.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Note {
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<String>,
}

/// One download of a release.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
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

/// The body of `PUT /v1/releases/{version}`: everything but the version and yank state.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ReleaseIn {
    pub date: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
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

/// The body of `PATCH /v1/releases/{version}`.
#[derive(Deserialize, Debug, Default)]
#[serde(deny_unknown_fields)]
pub struct ReleasePatch {
    /// An empty string removes the summary.
    pub summary: Option<String>,
    pub yanked: Option<bool>,
    pub yank_reason: Option<String>,
}

/// A release as the API returns it.
#[derive(Serialize, Clone, Debug)]
pub struct Release {
    pub version: String,
    pub channel: &'static str,
    #[serde(flatten)]
    pub body: ReleaseIn,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub yanked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub yank_reason: Option<String>,
    #[serde(skip)]
    pub semver: semver::Version,
}

pub const OSES: &[&str] = &["windows", "linux", "macos"];
pub const KINDS: &[&str] = &["setup", "msi", "appimage", "deb", "rpm", "dmg", "other"];

const MAX_NOTES: usize = 200;
const MAX_DETAILS: usize = 20;
const MAX_TEXT: usize = 1000;
const MAX_SUMMARY: usize = 300;
const MAX_ASSETS: usize = 30;

/// A version as the API accepts it: SemVer without build metadata.
pub fn parse_version(v: &str) -> Result<semver::Version, String> {
    let s = semver::Version::parse(v).map_err(|_| format!("not a version: {v}"))?;
    if !s.build.is_empty() {
        return Err("build metadata (+…) is not allowed".into());
    }
    Ok(s)
}

pub fn channel_of(v: &semver::Version) -> &'static str {
    if v.pre.is_empty() {
        "stable"
    } else {
        "beta"
    }
}

/// Plain text only: no control characters (notes are shown as text, never HTML).
fn check_text(what: &str, s: &str, max: usize) -> Result<(), String> {
    if s.trim().is_empty() {
        return Err(format!("{what} is empty"));
    }
    if s.chars().count() > max {
        return Err(format!("{what} is longer than {max} characters"));
    }
    if s.chars().any(char::is_control) {
        return Err(format!("{what} contains control characters"));
    }
    Ok(())
}

fn check_date(d: &str) -> Result<(), String> {
    let b = d.as_bytes();
    let ok = b.len() == 10 && b[4] == b'-' && b[7] == b'-' && b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit());
    let month: u32 = d.get(5..7).and_then(|m| m.parse().ok()).unwrap_or(0);
    let day: u32 = d.get(8..10).and_then(|m| m.parse().ok()).unwrap_or(0);
    if ok && (1..=12).contains(&month) && (1..=31).contains(&day) {
        Ok(())
    } else {
        Err(format!("date must be YYYY-MM-DD: {d}"))
    }
}

/// Every write passes these checks before it is stored.
pub fn validate(r: &ReleaseIn, url_prefix: &str) -> Result<(), String> {
    check_date(&r.date)?;
    if let Some(s) = &r.summary {
        check_text("summary", s, MAX_SUMMARY)?;
    }
    for (name, list) in [("added", &r.added), ("changed", &r.changed), ("fixed", &r.fixed), ("security", &r.security)] {
        if list.len() > MAX_NOTES {
            return Err(format!("{name}: more than {MAX_NOTES} notes"));
        }
        for n in list {
            check_text(name, &n.text, MAX_TEXT)?;
            if n.details.len() > MAX_DETAILS {
                return Err(format!("{name}: a note has more than {MAX_DETAILS} details"));
            }
            for d in &n.details {
                check_text(name, d, MAX_TEXT)?;
            }
        }
    }
    if r.assets.len() > MAX_ASSETS {
        return Err(format!("more than {MAX_ASSETS} assets"));
    }
    for a in &r.assets {
        if !OSES.contains(&a.os.as_str()) {
            return Err(format!("unknown os: {}", a.os));
        }
        if !KINDS.contains(&a.kind.as_str()) {
            return Err(format!("unknown kind: {}", a.kind));
        }
        check_text("asset name", &a.name, 200)?;
        if a.name.contains(['/', '\\']) {
            return Err("asset name must be a file name".into());
        }
        // Downloads only from where the project publishes them.
        let rest = a.url.strip_prefix(url_prefix).ok_or_else(|| format!("asset url must start with {url_prefix}"))?;
        if rest.is_empty() || rest.contains("..") || a.url.chars().any(|c| c.is_whitespace() || c.is_control()) || a.url.len() > 500 {
            return Err(format!("bad asset url: {}", a.url));
        }
        if !(a.sha256.is_empty() || (a.sha256.len() == 64 && a.sha256.bytes().all(|c| c.is_ascii_hexdigit()))) {
            return Err(format!("sha256 must be 64 hex characters: {}", a.name));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREFIX: &str = "https://github.com/P6s-fx/TheFileMan/releases/download/";

    fn good() -> ReleaseIn {
        ReleaseIn {
            date: "2026-12-18".into(),
            summary: Some("Views".into()),
            added: vec![Note { text: "Dual pane".into(), details: vec!["Alt+F5".into()] }],
            assets: vec![Asset {
                os: "windows".into(),
                kind: "setup".into(),
                name: "P6_0.12.0_x64-setup.exe".into(),
                url: format!("{PREFIX}v0.12.0/P6_0.12.0_x64-setup.exe"),
                size: 1,
                sha256: "a".repeat(64),
            }],
            ..Default::default()
        }
    }

    #[test]
    fn accepts_a_good_release() {
        assert_eq!(validate(&good(), PREFIX), Ok(()));
    }

    #[test]
    fn refuses_links_elsewhere() {
        let mut r = good();
        r.assets[0].url = "https://evil.example/P6.exe".into();
        assert!(validate(&r, PREFIX).is_err());
        r.assets[0].url = format!("{PREFIX}../../x");
        assert!(validate(&r, PREFIX).is_err());
    }

    #[test]
    fn refuses_bad_fields() {
        let mut r = good();
        r.date = "18-12-2026".into();
        assert!(validate(&r, PREFIX).is_err());
        let mut r = good();
        r.added[0].text = "bell\u{7}".into();
        assert!(validate(&r, PREFIX).is_err());
        let mut r = good();
        r.assets[0].sha256 = "xyz".into();
        assert!(validate(&r, PREFIX).is_err());
        let mut r = good();
        r.assets[0].os = "dos".into();
        assert!(validate(&r, PREFIX).is_err());
    }

    #[test]
    fn versions() {
        assert!(parse_version("0.12.0").is_ok());
        assert_eq!(channel_of(&parse_version("0.13.0-beta.1").unwrap()), "beta");
        assert!(parse_version("v0.12.0").is_err());
        assert!(parse_version("0.12.0+build").is_err());
    }
}
