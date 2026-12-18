//! SQLite storage. Every release is kept in memory too (there are only a few
//! hundred), so reads never touch the disk; writes update both.

use crate::model::{channel_of, parse_version, Release, ReleaseIn, ReleasePatch};
use rusqlite::{params, Connection};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

pub struct Store {
    db: Mutex<Connection>,
    path: PathBuf,
    /// Every release, newest first.
    cache: RwLock<Arc<Vec<Release>>>,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let db = Connection::open(path).map_err(|e| e.to_string())?;
        db.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS releases (
               version     TEXT PRIMARY KEY,
               data        TEXT NOT NULL,
               yanked      INTEGER NOT NULL DEFAULT 0,
               yank_reason TEXT,
               updated_at  INTEGER NOT NULL
             );",
        )
        .map_err(|e| e.to_string())?;
        let store = Store { db: Mutex::new(db), path: path.to_path_buf(), cache: RwLock::new(Arc::new(Vec::new())) };
        store.reload()?;
        Ok(store)
    }

    /// Every release, newest first.
    pub fn all(&self) -> Arc<Vec<Release>> {
        self.cache.read().expect("cache lock").clone()
    }

    fn reload(&self) -> Result<(), String> {
        let db = self.db.lock().expect("db lock");
        let mut stmt = db.prepare("SELECT version, data, yanked, yank_reason FROM releases").map_err(|e| e.to_string())?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, Option<String>>(3)?))).map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            let (version, data, yanked, yank_reason) = row.map_err(|e| e.to_string())?;
            // A row that no longer parses is skipped, not fatal.
            let (Ok(semver), Ok(body)) = (parse_version(&version), serde_json::from_str::<ReleaseIn>(&data)) else {
                eprintln!("skipping unreadable release row {version}");
                continue;
            };
            out.push(Release { channel: channel_of(&semver), version, body, yanked: yanked != 0, yank_reason, semver });
        }
        out.sort_by(|a, b| b.semver.cmp(&a.semver));
        drop(stmt);
        drop(db);
        *self.cache.write().expect("cache lock") = Arc::new(out);
        Ok(())
    }

    /// Create or replace a release. Its yank state is kept.
    pub fn put(&self, version: &str, body: &ReleaseIn) -> Result<bool, String> {
        let data = serde_json::to_string(body).map_err(|e| e.to_string())?;
        let created = {
            let db = self.db.lock().expect("db lock");
            let existed: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM releases WHERE version = ?1)", [version], |r| r.get(0)).map_err(|e| e.to_string())?;
            db.execute(
                "INSERT INTO releases (version, data, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(version) DO UPDATE SET data = excluded.data, updated_at = excluded.updated_at",
                params![version, data, now()],
            )
            .map_err(|e| e.to_string())?;
            !existed
        };
        self.reload()?;
        Ok(created)
    }

    /// Change the summary or the yank state. `Ok(false)` when there is no such release.
    pub fn patch(&self, version: &str, p: &ReleasePatch) -> Result<bool, String> {
        let Some(mut rel) = self.all().iter().find(|r| r.version == version).cloned() else {
            return Ok(false);
        };
        if let Some(s) = &p.summary {
            rel.body.summary = (!s.trim().is_empty()).then(|| s.clone());
        }
        if let Some(y) = p.yanked {
            rel.yanked = y;
            if !y {
                rel.yank_reason = None;
            }
        }
        if let Some(r) = &p.yank_reason {
            rel.yank_reason = (!r.trim().is_empty()).then(|| r.clone());
        }
        let data = serde_json::to_string(&rel.body).map_err(|e| e.to_string())?;
        {
            let db = self.db.lock().expect("db lock");
            db.execute(
                "UPDATE releases SET data = ?2, yanked = ?3, yank_reason = ?4, updated_at = ?5 WHERE version = ?1",
                params![version, data, rel.yanked as i64, rel.yank_reason, now()],
            )
            .map_err(|e| e.to_string())?;
        }
        self.reload()?;
        Ok(true)
    }

    /// Copy the database to `backups/releases-YYYY-MM-DD.db` and keep the newest `keep`.
    pub fn backup(&self, keep: usize) -> Result<PathBuf, String> {
        let dir = self.path.parent().unwrap_or(Path::new(".")).join("backups");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let file = dir.join(format!("releases-{}.db", today()));
        let _ = std::fs::remove_file(&file); // VACUUM INTO needs a new file
        {
            let db = self.db.lock().expect("db lock");
            db.execute("VACUUM INTO ?1", [file.to_string_lossy()]).map_err(|e| e.to_string())?;
        }
        let mut old: Vec<PathBuf> = std::fs::read_dir(&dir)
            .map_err(|e| e.to_string())?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("releases-") && n.ends_with(".db")))
            .collect();
        old.sort(); // dates sort by name
        let extra = old.len().saturating_sub(keep.max(1));
        for p in &old[..extra] {
            let _ = std::fs::remove_file(p);
        }
        Ok(file)
    }
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Today's UTC date as YYYY-MM-DD (civil-from-days, no date library needed).
pub fn today() -> String {
    let days = now().div_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Note;

    fn temp_db(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("p6u-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("releases.db")
    }

    fn rel(date: &str) -> ReleaseIn {
        ReleaseIn { date: date.into(), added: vec![Note { text: "x".into(), details: vec![] }], ..Default::default() }
    }

    #[test]
    fn put_patch_and_order() {
        let path = temp_db("order");
        let s = Store::open(&path).unwrap();
        assert!(s.put("0.9.0", &rel("2026-11-01")).unwrap());
        assert!(s.put("0.10.0", &rel("2026-12-10")).unwrap());
        assert!(s.put("0.10.0-beta.1", &rel("2026-12-01")).unwrap());
        assert!(!s.put("0.9.0", &rel("2026-11-02")).unwrap()); // replaced
        let v: Vec<_> = s.all().iter().map(|r| r.version.clone()).collect();
        assert_eq!(v, ["0.10.0", "0.10.0-beta.1", "0.9.0"]);
        assert!(s.patch("0.9.0", &ReleasePatch { yanked: Some(true), yank_reason: Some("bad".into()), ..Default::default() }).unwrap());
        assert!(!s.patch("1.0.0", &ReleasePatch::default()).unwrap());
        // Survives a restart, and a re-put keeps the yank.
        drop(s);
        let s = Store::open(&path).unwrap();
        s.put("0.9.0", &rel("2026-11-03")).unwrap();
        let r = s.all().iter().find(|r| r.version == "0.9.0").cloned().unwrap();
        assert!(r.yanked);
        assert_eq!(r.yank_reason.as_deref(), Some("bad"));
        assert_eq!(r.body.date, "2026-11-03");
    }

    #[test]
    fn backups_are_trimmed() {
        let path = temp_db("backup");
        let s = Store::open(&path).unwrap();
        s.put("0.1.0", &rel("2026-01-01")).unwrap();
        let dir = path.parent().unwrap().join("backups");
        std::fs::create_dir_all(&dir).unwrap();
        for d in ["2020-01-01", "2020-01-02", "2020-01-03"] {
            std::fs::write(dir.join(format!("releases-{d}.db")), b"old").unwrap();
        }
        let f = s.backup(2).unwrap();
        assert!(f.exists());
        let left = std::fs::read_dir(&dir).unwrap().count();
        assert_eq!(left, 2);
    }

    #[test]
    fn today_is_a_date() {
        let t = today();
        assert_eq!(t.len(), 10);
        assert!(t.starts_with("20"));
    }
}
