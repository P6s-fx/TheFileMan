//! p6-updates: the release notes service for P6 File Manager (docs/07-UPDATES.md).
//!
//! Public, read-only JSON about every release, for the app's update notice and
//! the website's Releases page. Writes (from the release pipeline) need a token.
//! No request logging and no IP addresses are kept.

mod model;
mod store;

use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use model::{parse_version, validate, Release, ReleaseIn, ReleasePatch, OSES};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use store::Store;

pub struct Config {
    pub token: Option<String>,
    pub url_prefix: String,
}

#[derive(Clone)]
struct App {
    store: Arc<Store>,
    cfg: Arc<Config>,
}

const DEFAULT_PREFIX: &str = "https://github.com/P6s-fx/TheFileMan/releases/download/";
const MAX_BODY: usize = 256 * 1024;

// ── Responses ────────────────────────────────────────────────────────────────

/// Public JSON: cacheable, readable from any site (it is public data).
fn public_json<T: Serialize>(v: &T) -> Response {
    let mut r = Json(v).into_response();
    let h = r.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=300"));
    h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    r
}

fn error(code: StatusCode, msg: impl Into<String>) -> Response {
    #[derive(Serialize)]
    struct E {
        error: String,
    }
    let mut r = (code, Json(E { error: msg.into() })).into_response();
    r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

/// Constant-time comparison, so the token can't be guessed byte by byte from timing.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn authorised(app: &App, headers: &HeaderMap) -> Result<(), Response> {
    let Some(token) = &app.cfg.token else {
        return Err(error(StatusCode::SERVICE_UNAVAILABLE, "writes are disabled (no P6U_TOKEN)"));
    };
    let given = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).unwrap_or("");
    if same(given.as_bytes(), token.as_bytes()) {
        Ok(())
    } else {
        Err(error(StatusCode::UNAUTHORIZED, "wrong or missing token"))
    }
}

// ── Reads ────────────────────────────────────────────────────────────────────

#[derive(Deserialize)]
struct ListQuery {
    channel: Option<String>,
}

/// Is this release offered on `channel`? Beta also gets stable releases.
fn on_channel(r: &Release, channel: &str) -> bool {
    channel == "beta" || r.channel == "stable"
}

fn channel_param(c: Option<&str>) -> Result<&'static str, Response> {
    match c.unwrap_or("stable") {
        "stable" => Ok("stable"),
        "beta" => Ok("beta"),
        other => Err(error(StatusCode::BAD_REQUEST, format!("unknown channel: {other}"))),
    }
}

async fn list(State(app): State<App>, Query(q): Query<ListQuery>) -> Response {
    let channel = match channel_param(q.channel.as_deref()) {
        Ok(c) => c,
        Err(e) => return e,
    };
    let all = app.store.all();
    let out: Vec<&Release> = all.iter().filter(|r| !r.yanked && on_channel(r, channel)).collect();
    public_json(&out)
}

async fn one(State(app): State<App>, Path(version): Path<String>) -> Response {
    match app.store.all().iter().find(|r| r.version == version) {
        Some(r) => public_json(r),
        None => error(StatusCode::NOT_FOUND, "no such release"),
    }
}

#[derive(Deserialize)]
struct UpdatesQuery {
    from: String,
    os: Option<String>,
    channel: Option<String>,
}

#[derive(Serialize)]
struct Updates {
    current: String,
    /// The newest release on the channel (may be the current one).
    latest: Option<String>,
    /// What the app should suggest: the newest release newer than `current`.
    recommended: Option<String>,
    /// How many releases newer than `current` there are.
    behind: usize,
    /// The current version was pulled: the app should say so.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    current_yanked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    current_yank_reason: Option<String>,
    /// Every release newer than `current`, newest first, with only this OS's downloads.
    releases: Vec<Release>,
}

async fn updates(State(app): State<App>, Query(q): Query<UpdatesQuery>) -> Response {
    let from = match parse_version(&q.from) {
        Ok(v) => v,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let channel = match channel_param(q.channel.as_deref()) {
        Ok(c) => c,
        Err(e) => return e,
    };
    if let Some(os) = q.os.as_deref() {
        if !OSES.contains(&os) {
            return error(StatusCode::BAD_REQUEST, format!("unknown os: {os}"));
        }
    }
    let all = app.store.all();
    let offered: Vec<&Release> = all.iter().filter(|r| !r.yanked && on_channel(r, channel)).collect();
    let newer: Vec<Release> = offered
        .iter()
        .filter(|r| r.semver > from)
        .map(|r| {
            let mut r = (*r).clone();
            if let Some(os) = q.os.as_deref() {
                r.body.assets.retain(|a| a.os == os);
            }
            r
        })
        .collect();
    let cur = all.iter().find(|r| r.semver == from);
    public_json(&Updates {
        current: from.to_string(),
        latest: offered.first().map(|r| r.version.clone()),
        recommended: newer.first().map(|r| r.version.clone()),
        behind: newer.len(),
        current_yanked: cur.is_some_and(|r| r.yanked),
        current_yank_reason: cur.and_then(|r| r.yank_reason.clone()),
        releases: newer,
    })
}

// ── Writes (token) ───────────────────────────────────────────────────────────

/// The JSON body, or a 400 that says what is wrong (axum's own rejection says it less clearly).
fn parse_body<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, Response> {
    serde_json::from_slice(body).map_err(|e| error(StatusCode::BAD_REQUEST, format!("bad JSON: {e}")))
}

async fn put(State(app): State<App>, Path(version): Path<String>, headers: HeaderMap, body: axum::body::Bytes) -> Response {
    if let Err(e) = authorised(&app, &headers) {
        return e;
    }
    if let Err(e) = parse_version(&version) {
        return error(StatusCode::BAD_REQUEST, e);
    }
    let rel: ReleaseIn = match parse_body(&body) {
        Ok(r) => r,
        Err(e) => return e,
    };
    if let Err(e) = validate(&rel, &app.cfg.url_prefix) {
        return error(StatusCode::UNPROCESSABLE_ENTITY, e);
    }
    let store = app.store.clone();
    let v = version.clone();
    match tokio::task::spawn_blocking(move || store.put(&v, &rel)).await {
        Ok(Ok(created)) => {
            eprintln!("{} release {version}", if created { "added" } else { "updated" });
            let code = if created { StatusCode::CREATED } else { StatusCode::OK };
            (code, Json(serde_json::json!({ "version": version }))).into_response()
        }
        Ok(Err(e)) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn patch(State(app): State<App>, Path(version): Path<String>, headers: HeaderMap, body: axum::body::Bytes) -> Response {
    if let Err(e) = authorised(&app, &headers) {
        return e;
    }
    let p: ReleasePatch = match parse_body(&body) {
        Ok(p) => p,
        Err(e) => return e,
    };
    for (what, s, max) in [("summary", &p.summary, 300), ("yank_reason", &p.yank_reason, 300)] {
        if s.as_ref().is_some_and(|s| s.chars().count() > max || s.chars().any(char::is_control)) {
            return error(StatusCode::UNPROCESSABLE_ENTITY, format!("bad {what}"));
        }
    }
    let store = app.store.clone();
    let v = version.clone();
    match tokio::task::spawn_blocking(move || store.patch(&v, &p)).await {
        Ok(Ok(true)) => {
            eprintln!("changed release {version}");
            (StatusCode::OK, Json(serde_json::json!({ "version": version }))).into_response()
        }
        Ok(Ok(false)) => error(StatusCode::NOT_FOUND, "no such release"),
        Ok(Err(e)) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

// ── App ──────────────────────────────────────────────────────────────────────

fn router(store: Arc<Store>, cfg: Config) -> Router {
    let app = App { store, cfg: Arc::new(cfg) };
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/v1/releases", get(list))
        .route("/v1/releases/{version}", get(one).put(put).patch(patch))
        .route("/v1/updates", get(updates))
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .with_state(app)
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// `p6-updates healthcheck`: for Docker's HEALTHCHECK (the image has no curl).
fn healthcheck(bind: &str) -> i32 {
    use std::io::{Read, Write};
    let port = bind.rsplit(':').next().unwrap_or("8080");
    let Ok(mut s) = std::net::TcpStream::connect(format!("127.0.0.1:{port}")) else {
        return 1;
    };
    let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
    if s.write_all(b"GET /healthz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").is_err() {
        return 1;
    }
    let mut buf = String::new();
    let _ = s.read_to_string(&mut buf);
    i32::from(!buf.starts_with("HTTP/1.1 200"))
}

async fn shutdown() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = term => {} }
}

#[tokio::main]
async fn main() {
    let bind = env("P6U_BIND").unwrap_or_else(|| "0.0.0.0:8080".into());
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        std::process::exit(healthcheck(&bind));
    }
    let db = env("P6U_DB").unwrap_or_else(|| "/data/releases.db".into());
    let keep: usize = env("P6U_BACKUPS").and_then(|v| v.parse().ok()).unwrap_or(14);
    let token = env("P6U_TOKEN");
    if token.as_ref().is_some_and(|t| t.len() < 32) {
        eprintln!("P6U_TOKEN must be at least 32 characters");
        std::process::exit(2);
    }
    if token.is_none() {
        eprintln!("P6U_TOKEN is not set: the service is read-only");
    }
    let cfg = Config { token, url_prefix: env("P6U_URL_PREFIX").unwrap_or_else(|| DEFAULT_PREFIX.into()) };
    let store = match Store::open(std::path::Path::new(&db)) {
        Ok(s) => Arc::new(s),
        Err(e) => {
            eprintln!("cannot open {db}: {e}");
            std::process::exit(1);
        }
    };

    // A backup at start and then once a day.
    let bk = store.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(24 * 3600));
        loop {
            tick.tick().await;
            let s = bk.clone();
            match tokio::task::spawn_blocking(move || s.backup(keep)).await {
                Ok(Ok(f)) => eprintln!("backup: {}", f.display()),
                Ok(Err(e)) => eprintln!("backup failed: {e}"),
                Err(e) => eprintln!("backup failed: {e}"),
            }
        }
    });

    let listener = match tokio::net::TcpListener::bind(&bind).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("cannot listen on {bind}: {e}");
            std::process::exit(1);
        }
    };
    eprintln!("p6-updates {} listening on {bind}, {} releases", env!("CARGO_PKG_VERSION"), store.all().len());
    if let Err(e) = axum::serve(listener, router(store, cfg)).with_graceful_shutdown(shutdown()).await {
        eprintln!("server error: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef";

    fn app(name: &str) -> Router {
        let dir = std::env::temp_dir().join(format!("p6u-api-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Arc::new(Store::open(&dir.join("r.db")).unwrap());
        router(store, Config { token: Some(TOKEN.into()), url_prefix: DEFAULT_PREFIX.into() })
    }

    async fn call(app: &Router, method: &str, uri: &str, token: Option<&str>, body: Option<serde_json::Value>) -> (StatusCode, serde_json::Value) {
        let mut req = Request::builder().method(method).uri(uri);
        if let Some(t) = token {
            req = req.header("authorization", format!("Bearer {t}"));
        }
        let req = match body {
            Some(b) => req.header("content-type", "application/json").body(Body::from(b.to_string())).unwrap(),
            None => req.body(Body::empty()).unwrap(),
        };
        let res = app.clone().oneshot(req).await.unwrap();
        let code = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), 1 << 20).await.unwrap();
        (code, serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null))
    }

    fn release(v: &str) -> serde_json::Value {
        serde_json::json!({
            "date": "2026-12-18",
            "summary": format!("Release {v}"),
            "added": [{ "text": "Something new" }],
            "fixed": [{ "text": "A bug", "details": ["in detail"] }],
            "assets": [
                { "os": "windows", "kind": "setup", "name": format!("P6_{v}_x64-setup.exe"), "url": format!("{DEFAULT_PREFIX}v{v}/P6_{v}_x64-setup.exe") },
                { "os": "linux", "kind": "appimage", "name": format!("P6_{v}_amd64.AppImage"), "url": format!("{DEFAULT_PREFIX}v{v}/P6_{v}_amd64.AppImage") }
            ]
        })
    }

    #[tokio::test]
    async fn writes_need_the_token() {
        let a = app("auth");
        assert_eq!(call(&a, "PUT", "/v1/releases/0.12.0", None, Some(release("0.12.0"))).await.0, StatusCode::UNAUTHORIZED);
        assert_eq!(call(&a, "PUT", "/v1/releases/0.12.0", Some("wrong"), Some(release("0.12.0"))).await.0, StatusCode::UNAUTHORIZED);
        assert_eq!(call(&a, "PUT", "/v1/releases/0.12.0", Some(TOKEN), Some(release("0.12.0"))).await.0, StatusCode::CREATED);
        assert_eq!(call(&a, "PUT", "/v1/releases/0.12.0", Some(TOKEN), Some(release("0.12.0"))).await.0, StatusCode::OK);
        assert_eq!(call(&a, "PATCH", "/v1/releases/0.12.0", None, Some(serde_json::json!({"yanked": true}))).await.0, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn bad_input_is_refused() {
        let a = app("bad");
        assert_eq!(call(&a, "PUT", "/v1/releases/v1", Some(TOKEN), Some(release("1"))).await.0, StatusCode::BAD_REQUEST);
        let mut r = release("0.12.0");
        r["assets"][0]["url"] = "https://evil.example/x.exe".into();
        assert_eq!(call(&a, "PUT", "/v1/releases/0.12.0", Some(TOKEN), Some(r)).await.0, StatusCode::UNPROCESSABLE_ENTITY);
        let mut r = release("0.12.0");
        r["extra"] = 1.into();
        assert_eq!(call(&a, "PUT", "/v1/releases/0.12.0", Some(TOKEN), Some(r)).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(call(&a, "GET", "/v1/updates?from=nope", None, None).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(call(&a, "GET", "/v1/updates?from=0.1.0&os=dos", None, None).await.0, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn updates_lists_newer_versions() {
        let a = app("updates");
        for v in ["0.10.0", "0.11.0", "0.12.0", "0.13.0-beta.1", "0.12.1"] {
            assert!(call(&a, "PUT", &format!("/v1/releases/{v}"), Some(TOKEN), Some(release(v))).await.0.is_success());
        }
        // 0.12.1 was pulled.
        let (c, _) = call(&a, "PATCH", "/v1/releases/0.12.1", Some(TOKEN), Some(serde_json::json!({"yanked": true, "yank_reason": "Broke copying"}))).await;
        assert_eq!(c, StatusCode::OK);

        let (c, u) = call(&a, "GET", "/v1/updates?from=0.10.0&os=windows", None, None).await;
        assert_eq!(c, StatusCode::OK);
        assert_eq!(u["behind"], 2);
        assert_eq!(u["recommended"], "0.12.0");
        assert_eq!(u["latest"], "0.12.0");
        let vs: Vec<_> = u["releases"].as_array().unwrap().iter().map(|r| r["version"].as_str().unwrap().to_string()).collect();
        assert_eq!(vs, ["0.12.0", "0.11.0"]);
        // Only this OS's downloads.
        assert_eq!(u["releases"][0]["assets"].as_array().unwrap().len(), 1);
        assert_eq!(u["releases"][0]["assets"][0]["os"], "windows");

        // Beta sees the beta; an up-to-date app sees nothing newer.
        let (_, u) = call(&a, "GET", "/v1/updates?from=0.12.0&channel=beta", None, None).await;
        assert_eq!(u["recommended"], "0.13.0-beta.1");
        let (_, u) = call(&a, "GET", "/v1/updates?from=0.12.0", None, None).await;
        assert_eq!(u["behind"], 0);
        assert!(u["recommended"].is_null());

        // Someone on the pulled version is told.
        let (_, u) = call(&a, "GET", "/v1/updates?from=0.12.1", None, None).await;
        assert_eq!(u["current_yanked"], true);
        assert_eq!(u["current_yank_reason"], "Broke copying");

        // The website's list hides pulled releases and betas.
        let (_, l) = call(&a, "GET", "/v1/releases", None, None).await;
        let vs: Vec<_> = l.as_array().unwrap().iter().map(|r| r["version"].as_str().unwrap().to_string()).collect();
        assert_eq!(vs, ["0.12.0", "0.11.0", "0.10.0"]);
        let (c, r) = call(&a, "GET", "/v1/releases/0.11.0", None, None).await;
        assert_eq!(c, StatusCode::OK);
        assert_eq!(r["fixed"][0]["details"][0], "in detail");
        assert_eq!(call(&a, "GET", "/v1/releases/9.9.9", None, None).await.0, StatusCode::NOT_FOUND);
    }

    #[test]
    fn constant_time_compare() {
        assert!(same(b"abc", b"abc"));
        assert!(!same(b"abc", b"abd"));
        assert!(!same(b"abc", b"abcd"));
    }
}
