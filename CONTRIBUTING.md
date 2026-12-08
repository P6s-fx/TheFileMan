# Contributing to P6 File Manager

Thank you for helping. P6 File Manager is an open-source project by [P6s](https://p6s.in), released under the [MIT License](LICENSE). This page explains how the project works and what a good contribution looks like.

## Before you start

- **The docs are the spec.** Read [docs/](docs/) first, especially [02-FEATURES](docs/02-FEATURES.md) (what to build, with acceptance criteria) and [04-ROADMAP](docs/04-ROADMAP.md) (what is being built now). A change in behaviour starts with a change to the docs, in the same pull request.
- **Open an issue first** for anything bigger than a small fix, so we can agree on the approach before you spend time on it.
- **Security problems** go through [SECURITY.md](SECURITY.md), never a public issue.

## Set up

See [Build from source](README.md#build-from-source). In short:

```sh
pnpm install
pnpm tauri dev
```

## Rules that keep P6 small, fast and safe

| Rule | Why |
| --- | --- |
| Heavy work (disk I/O, indexing, search, extraction, AI HTTP) lives in Rust (`src-tauri/src/`), never in the WebView | The UI must stay responsive on drives with hundreds of thousands of files |
| UI is vanilla TypeScript and CSS (`src/`). No UI frameworks, no Tailwind, no component kits | Start-up speed and a bundle under 100 KB (excluding the terminal) |
| Never set `innerHTML` from dynamic data. Re-validate every IPC argument in Rust | The WebView is treated as untrusted ([05-SECURITY](docs/05-SECURITY.md)) |
| Every file change goes through `fsops` (it guards protected paths) | One place to get deletes, moves and renames right |
| AI tools are read-only. Anything that changes files is a proposal the user approves | Users must stay in control of their files |
| API keys live only in the OS keychain | Never in files, logs or local storage |
| Work is incremental: never redo a scan, a walk or an extraction that is still valid | P6 must stay fast on large drives |
| Every feature works from the keyboard and appears in the F1 sheet; behaviour choices go in Settings | Keyboard-first is a core principle |
| Flat, minimal look; colours come from CSS variables | Themes and dark shades must keep working |
| The file list stays virtualised (only visible rows are rendered) | Folders with 100,000 entries |

## Before you push

```sh
pnpm typecheck
pnpm build                                     # bundle must stay under 100 KB
cd src-tauri
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

If you add or update a dependency, run `node scripts/notices.mjs` and commit the updated `THIRD-PARTY-NOTICES.md`. CI fails if it is out of date. Prefer no new dependency; if you need one, say why in the pull request and name its licence. Copyleft licences (GPL, AGPL) cannot be added, because P6 is MIT licensed.

## Pull requests

- Branch from `main`. One concern per pull request.
- Describe **why**, not just what; the diff already shows what changed. Link the issue and the section of the docs it implements.
- Include tests for Rust logic. For UI changes, add a screenshot or a short description of what you checked by hand.
- Do not commit secrets, `.env` files, real personal data or files from your own drives (use made-up test data).

## Sign your commits (DCO)

Contributions are accepted under the project's MIT License ("inbound = outbound"). You keep the copyright in your contribution. To confirm you have the right to submit it, every commit must carry a sign-off line, as described by the [Developer Certificate of Origin](https://developercertificate.org):

```text
Signed-off-by: Your Name <you@example.com>
```

`git commit -s` adds it for you. Use your real name. If your employer may have rights in your work, make sure you are allowed to contribute it.

## Names and logos

"P6s", "P6 File Manager" and their logos are trademarks of P6s. Contributing does not grant rights to use them, and forks must use a different name (see the [README](README.md#licence-and-trademarks)).

## Questions

Open a [discussion or issue](https://github.com/P6s-fx/TheFileMan/issues), or write to info@p6s.in.
