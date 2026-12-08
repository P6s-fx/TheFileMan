# P6 File Manager

**A fast, minimal desktop file manager for Windows and Linux, with a built-in librarian.**

An open-source project by [P6s](https://p6s.in). MIT licensed.

- **Index** the folders that matter. File names are searchable in seconds; the text inside PDF, Word, Excel and PowerPoint files follows in the background.
- **Search** by name or by the words inside your documents, instantly (about 8 ms on 500,000 files).
- **Chat** with an AI to find and understand files. Use your own free key (Gemini, OpenRouter, Groq) or a local model (Ollama, LM Studio). Answers cite real, clickable file paths.
- **Organise** a messy folder: P6 proposes a plan, nothing moves until you approve it, and every move can be undone.

> **Status:** v0.7, the first public release (pre-1.0). Built and tested on Windows; Linux builds come from CI. See the [roadmap](docs/04-ROADMAP.md) and the [changelog](CHANGELOG.md).

## Download

Get the latest installer from **[Releases](https://github.com/P6s-fx/TheFileMan/releases/latest)**: `x64-setup.exe` for Windows, `.AppImage`, `.deb` or `.rpm` for Linux. Step-by-step instructions, including the Windows SmartScreen notice and checksum verification: **[docs/INSTALL.md](docs/INSTALL.md)**.

## Features

### File management

- Tree, file list (details, tiles, large icons), tabs and several windows. Drag a tab onto another window to move it, or out of the window to make a new one.
- Copy, move, rename, delete to the recycle bin, drag and drop in and out, compress and extract (ZIP, 7z, RAR, TAR).
- Built-in viewer for PDF, images, video, audio, Office documents, CSV, text and code, and archives.
- Integrated terminal, "Open in VS Code / Cursor" for editors you have installed, and a launcher for AI command-line tools.
- Themes: light, and four dark shades (Matte, Graphite, Charcoal, Black). Accent and selection colours, corner style, line or filled icons.

**Keyboard first.** Everything works from the keyboard. Press **F1** for every shortcut. F6 moves between panes; Alt+1/2/3 open Index, Search and Chat; Shift+F10 opens the context menu.

### Index, search, chat

- Incremental indexing with live updates: only new or changed files are read again, and a folder inside an indexed drive is never indexed twice.
- Name and full-text search with filters (`ext:pdf`, folder scope).
- AI chat grounded in your index. It uses read-only tools, every cited path is checked to exist, and a "What was sent" view shows exactly what left your computer. P6 picks a working model automatically and switches when one is busy.

**For developers.** `p6 --mcp` runs a read-only [MCP](https://modelcontextprotocol.io) server, so Claude Code or Claude Desktop can search and read your P6 index. Settings → Integrations shows the command.

## Privacy

P6 has no servers, no accounts and no telemetry. Your files and index stay on your computer. AI features send only the excerpts needed for an answer, and only to the provider *you* configure; a local model keeps everything offline. API keys live in your operating system's keychain. Folders you mark private and sensitive files (`.env`, keys, certificates, password databases) are never sent. Free AI tiers may use prompts for training, so use a local model for personal data. Details: [05-SECURITY](docs/05-SECURITY.md).

## Build from source

Prerequisites: Rust (stable; MSVC toolchain on Windows), Node 20+ and pnpm. On Windows also Visual Studio Build Tools (C++) and WebView2 (preinstalled on Windows 11). On Linux:

```sh
sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev libssl-dev libsecret-1-dev
```

Then:

```sh
pnpm install
pnpm tauri dev                       # run in development
pnpm typecheck                       # TypeScript checks
cd src-tauri && cargo test           # Rust tests
pnpm tauri build                     # installers in src-tauri/target/release/bundle
```

`pnpm tauri build` produces NSIS and MSI installers on Windows, and an AppImage, .deb and .rpm on Linux. Pushing a `v*` tag builds both platforms in GitHub Actions and attaches the installers to a draft release.

## Documentation

| Doc | What it covers |
| --- | --- |
| [01-PRODUCT](docs/01-PRODUCT.md) | Vision, users, principles, non-goals |
| [02-FEATURES](docs/02-FEATURES.md) | Every feature, with acceptance criteria |
| [03-ARCHITECTURE](docs/03-ARCHITECTURE.md) | Stack, modules, indexing and search, AI design |
| [04-ROADMAP](docs/04-ROADMAP.md) | Phased plan, exit criteria and measured results |
| [05-SECURITY](docs/05-SECURITY.md) | Threat model, permissions, AI safety, privacy |
| [INSTALL](docs/INSTALL.md) | Installing, verifying and removing P6 |
| [RELEASING](RELEASING.md) | Versioning and the release process (maintainers) |

**Stack:** Tauri 2 · Rust core (tantivy, rayon, notify, portable-pty, keyring) · vanilla TypeScript and CSS, no UI framework.

## Contributing

Contributions are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) first: the docs are the spec, and every commit needs a `Signed-off-by` line ([DCO](https://developercertificate.org)). Please follow the [Code of Conduct](CODE_OF_CONDUCT.md). Report security problems privately as described in [SECURITY.md](SECURITY.md), never in a public issue.

## Licence and trademarks

The code is released under the [MIT License](LICENSE). Copyright (c) 2026 Param Suthar, trading as P6s, and P6 File Manager contributors.

Third-party components keep their own licences; see [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md). RAR extraction uses UnRAR by Alexander Roshal under its own licence.

"P6s", "P6 File Manager" and their logos are trademarks of P6s. The MIT License covers the code, not the names: a fork or redistribution must use a different name and must not suggest it is made or endorsed by P6s.
