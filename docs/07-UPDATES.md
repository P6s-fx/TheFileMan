# 07. Update notices and the release service

P6 tells people when a new version is out and what it changes. It never updates by itself, never nags, and never forces an update. This document is the spec for:

1. **`p6-updates`**: a small self-hosted service that keeps a record of every release (`server/`);
2. the **release pipeline**, which fills that record from `CHANGELOG.md`;
3. the **notice and Settings → Software updates** in the app;
4. the **Releases page** on the website.

## 1. Principles

- **Informed choice.** One quiet notice per new version, with "What's new", "Later" and "Skip this version". Settings shows every newer version with plain-language notes; the latest is marked **Recommended**, and the user may pick an older one.
- **One source of truth.** Release notes are written once, in `CHANGELOG.md` (Added / Changed / Fixed, plain language). The pipeline copies them to the service; nobody types them twice.
- **Private.** The app sends only its version, OS and channel. There is no ID, no cookie and no telemetry, and the service does not log IP addresses. Checking can be turned off.
- **Safe even if the service is compromised.** The service only describes releases. Downloads come from the project's GitHub releases (the app accepts no other link), and in-app installs (once the updater key exists, RELEASING.md B5) are verified against the public key built into P6. Notes are shown as plain text, never HTML.

## 2. The service (`server/`)

| | |
| --- | --- |
| Language | Rust (same toolchain as P6) |
| HTTP | axum + tokio |
| Storage | SQLite (one file in a Docker volume), backed up daily with `VACUUM INTO` |
| Image | static musl binary on `scratch`, about 10 MB, runs as an unprivileged user with a read-only root file system |
| Front | Caddy (automatic HTTPS), optional when the server already has a reverse proxy |

### Data: one row per release

| Field | Meaning |
| --- | --- |
| `version` | SemVer, e.g. `0.12.0` or `0.13.0-beta.1` (key) |
| `channel` | `stable`, or `beta` for a version with a pre-release suffix |
| `date` | release date, `YYYY-MM-DD` |
| `summary` | optional one-line description |
| `added`, `changed`, `fixed`, `security` | lists of notes; each note has `text` and optional `details` (sub-points) |
| `assets` | downloads: `os` (`windows`, `linux`), `kind` (`setup`, `msi`, `appimage`, `deb`, `rpm`), `name`, `url`, `size`, `sha256` |
| `yanked`, `yank_reason` | a pulled release: hidden from the app and the website, kept for the record |

### API

All read endpoints are public, cacheable (`Cache-Control: public, max-age=300`) and return JSON.

| Method and path | Purpose |
| --- | --- |
| `GET /healthz` | liveness |
| `GET /v1/releases?channel=stable\|beta` | every release, newest first (beta also lists stable ones) |
| `GET /v1/releases/{version}` | one release |
| `GET /v1/updates?from={version}&os={os}&channel={channel}` | what the app asks: every newer release, newest first, with `latest` and `recommended` set, and `behind` (how many versions) |
| `PUT /v1/releases/{version}` | create or replace a release (token) |
| `PATCH /v1/releases/{version}` | change `summary`, `yanked`, `yank_reason` (token) |

Writes need `Authorization: Bearer <token>`. The token is at least 32 characters, compared in constant time, and lives only in the server's `.env` and a GitHub Actions secret.

Checks on every write: the version is valid SemVer; text fields have length limits; every asset URL starts with the allowed prefix (`https://github.com/P6s-fx/TheFileMan/releases/download/` by default); bodies over 256 KB are refused.

### Configuration (environment)

| Variable | Default | |
| --- | --- | --- |
| `P6U_TOKEN` | (none: writes disabled) | write token |
| `P6U_DB` | `/data/releases.db` | database file |
| `P6U_BIND` | `0.0.0.0:8080` | listen address |
| `P6U_URL_PREFIX` | GitHub releases of TheFileMan | allowed download links |
| `P6U_BACKUPS` | `14` | daily backups kept |

## 3. Pipeline

- **`server.yml`** (changes under `server/`): test, build the image, push it to `ghcr.io/p6s-fx/p6-updates`, then deploy over SSH. The deploy key on the server is limited to one command (`deploy.sh`: `docker compose pull && docker compose up -d`).
- **`release-notes.yml`** (a GitHub release is **published**): `scripts/release-notes.mjs` reads that version's section of `CHANGELOG.md`, adds the release's assets and their SHA-256, and `PUT`s it to the service. Run by hand (workflow dispatch) to re-send any version.

## 4. In the app

- A check at most once a day, 10 s after start, when **Settings → Software updates → Check for updates** is on (default on). Offline or a failed check is silent.
- A new version shows one notice ("P6 0.13.0 is available"), once, plus an "Update available" item in the status bar. "Skip this version" hides it until a newer one arrives.
- **Settings → Software updates:** the current version, Check now, the on/off switch, Stable or Beta, and a card for every newer version (date, summary, Added / Changed / Fixed, security notes first). The latest is **Recommended**.
- **Get this version** opens that version's download for the user's OS (only GitHub release links are accepted). When the updater key exists it installs in P6 instead, after asking, with the signature checked.
- The service address is fixed in the build; the request goes through Rust (not the WebView), with a 5 s timeout and a 1 MB response limit.

## 5. Website

`/releases` lists every version (newest first) with its notes and downloads; each version has its own anchor (`/releases#v0.12.0`). The page is built from `GET /v1/releases` and refreshed every 10 minutes. If the service is down, the page keeps the last copy it got.
