# P6 File Manager: working rules

Read `docs/` first. The docs are the spec: build the current phase in `docs/04-ROADMAP.md` only, and check its exit criteria before moving on.

## Stack
- Tauri 2 shell.
- Rust core in `src-tauri/src/`.
- Vanilla TypeScript UI in `src/`. No UI frameworks, no Tailwind, no component kits.
- Rust toolchain: stable **MSVC** on Windows.

## Commands
```
pnpm tauri dev                 # run
pnpm typecheck                 # tsc --noEmit
cd src-tauri && cargo test     # Rust tests
cd src-tauri && cargo clippy
```

## Rules
- Heavy work (I/O, indexing, search, extraction, AI HTTP) belongs in Rust, never in the WebView.
- Security (docs/05-SECURITY.md) is a requirement, not a guideline:
  - never `innerHTML` with dynamic data;
  - re-validate every IPC argument in Rust;
  - mutating file operations go through `fsops` (protected-path guard);
  - the AI gets read-only tools, and writes are proposals executed only after user approval;
  - API keys only in the OS keychain.
- UI style: flat and minimal. No glow, blur, gradients, or focus rings on mouse click (`:focus-visible` only). Colours come from CSS variables, so themes work.
- The file list must stay virtualized (render visible rows only).
- Keep the JS bundle under 100 KB excluding xterm.
- P6 is MIT licensed: never copy code from GPL/AGPL projects (for example other file managers such as Xplorer); ideas only.
