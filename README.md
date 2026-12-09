<div align="center">

<img src="branding/p6-logo.png" width="120" alt="P6 File Manager logo: an orange folder in front of a white one, with dark pages between">

# P6 File Manager

**Find any file, by its name or by what is inside it.**<br>
A fast, keyboard-first file manager for Windows and Linux, with a built-in librarian.

<p>
  <a href="https://github.com/P6s-fx/TheFileMan/releases/latest"><img src="https://img.shields.io/github/v/release/P6s-fx/TheFileMan?include_prereleases&style=flat-square&label=release&color=f2b33d" alt="Latest release"></a>
  <a href="https://github.com/P6s-fx/TheFileMan/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/P6s-fx/TheFileMan/ci.yml?branch=main&style=flat-square&label=CI" alt="CI status"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-3d8bfd?style=flat-square" alt="MIT License"></a>
  <img src="https://img.shields.io/badge/Windows%20%C2%B7%20Linux-1b1b1e?style=flat-square" alt="Windows and Linux">
  <img src="https://img.shields.io/badge/Tauri%202%20%C2%B7%20Rust-1b1b1e?style=flat-square&logo=rust" alt="Built with Tauri 2 and Rust">
  <a href="#contributors"><img src="https://img.shields.io/badge/PRs-welcome-3fb950?style=flat-square" alt="Pull requests welcome"></a>
</p>

[**Download**](#download) · [Features](#features) · [How it works](#how-it-works) · [Privacy](#privacy) · [Build](#build-from-source) · [Docs](#documentation) · [**Contributors**](#contributors)

</div>

<br>

<p align="center">
  <img src=".github/readme/banner.svg" width="100%" alt="P6 File Manager: a search for 'invoice march ext:pdf' finds three files in 8 ms, and the chat answers with a checked file path">
</p>

```powershell
PS C:\> p6 --about
```

```yaml
name:       P6 File Manager
by:         P6s  (https://p6s.in), an open-source product
initiator:  Param Suthar  (@P6s-fx)
licence:    MIT, free forever, no accounts, no telemetry
runs on:    Windows 10/11, Linux (AppImage · .deb · .rpm)
status:     v0.7, first public release (pre-1.0)
idea:       a file manager that has read your files, so you never hunt for one again
```

## Download

```powershell
PS C:\> p6 install --latest
```

| You have | Get this from [**Releases**](https://github.com/P6s-fx/TheFileMan/releases/latest) | Notes |
| --- | --- | --- |
| Windows 10 / 11 | `P6 File Manager_x.y.z_x64-setup.exe` | Installs for your user only, no admin needed. `.msi` also offered. |
| Linux | `.AppImage`, `.deb` or `.rpm` | AppImage runs anywhere; `.deb` / `.rpm` for Debian/Ubuntu and Fedora. |

Every release has a `SHA256SUMS.txt`. The full guide, including the Windows SmartScreen notice and how to verify a download, is in **[docs/INSTALL.md](docs/INSTALL.md)**.

## Features

```powershell
PS C:\> p6 features --top
```

<table>
<tr>
<td width="50%" valign="top">

**📇 Index**<br>
Point P6 at the drives that matter. Names are searchable in seconds; the text inside PDF, Word, Excel and PowerPoint follows in the background. Re-indexing reads only new or changed files, and a folder inside an indexed drive is never indexed twice.

</td>
<td width="50%" valign="top">

**🔎 Search**<br>
By name or by the words inside your documents, about **8 ms on 500,000 files**. Filters such as `ext:pdf` and folder scope. Live updates as files change.

</td>
</tr>
<tr>
<td valign="top">

**💬 Chat**<br>
Ask in plain words. Answers cite real, clickable paths, each one checked to exist. Bring a free key (Gemini, OpenRouter, Groq) or a local model (Ollama, LM Studio). P6 picks a working model and switches when one is busy.

</td>
<td valign="top">

**🗂️ Organise**<br>
Point at a messy folder and P6 proposes a plan. Nothing moves until you approve it, and every move can be undone.

</td>
</tr>
</table>

<details>
<summary><b>Everything else a file manager should do</b></summary>
<br>

- Tree, file list (details, tiles, large icons), tabs and several windows. Drag a tab onto another window to move it, or out of the window to make a new one.
- Copy, move, rename, delete to the recycle bin, drag and drop in and out, compress and extract (ZIP, 7z, RAR, TAR).
- Built-in viewer for PDF, images, video, audio, Office documents, CSV, text and code, and archives.
- Integrated terminal, "Open in VS Code / Cursor" for editors you have installed, and a launcher for AI command-line tools.
- Own title bar; light theme and four dark shades (Matte, Graphite, Charcoal, Black); accent colour, corner style, line or filled icons.

</details>

```powershell
PS C:\> p6 keys
```

```yaml
F1:            every shortcut, on one sheet
F6:            move between panes
Alt+1 / 2 / 3: Index · Search · Chat
Shift+F10:     context menu
Ctrl+N:        new window
Ctrl+Shift+E:  open the folder in your code editor
```

Everything works from the keyboard. Behaviour you might want differently lives in **Settings**.

## How it works

<p align="center">
  <img src=".github/readme/flow.svg" width="100%" alt="Your folders are walked in parallel into a name index, text is extracted into a full-text index, and both feed search, AI chat and the organiser">
</p>

The heavy lifting (walking, indexing, search, text extraction, AI requests) happens in a Rust core; the interface is plain TypeScript and CSS with no UI framework, so the app stays small (installer about 6 MB) and quick to start.

**For developers:** `p6 --mcp` runs a read-only [MCP](https://modelcontextprotocol.io) server, so Claude Code or Claude Desktop can search and read your P6 index. Settings → Integrations shows the exact command.

## Privacy

```powershell
PS C:\> p6 privacy --show
```

```yaml
servers:        none. P6 has no backend
accounts:       none
telemetry:      none
your files:     stay on your computer, and so does the index
AI requests:    only the excerpts an answer needs, only to the provider you chose
                (a local model keeps everything offline)
what was sent:  shown under every answer
API keys:       in your operating system's keychain, never in a file
never sent:     folders you mark private, .env files, keys, certificates, password databases
```

Free AI tiers may use prompts for training, so use a local model for personal data. Threat model and details: [docs/05-SECURITY.md](docs/05-SECURITY.md).

## Build from source

<details>
<summary><b>Prerequisites and commands</b></summary>
<br>

You need Rust (stable; the MSVC toolchain on Windows), Node 20+ and pnpm. On Windows also Visual Studio Build Tools (C++) and WebView2 (preinstalled on Windows 11). On Linux:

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

`pnpm tauri build` makes NSIS and MSI installers on Windows, and an AppImage, .deb and .rpm on Linux. Pushing a `v*` tag builds both platforms in GitHub Actions and attaches the installers to a draft release ([RELEASING.md](RELEASING.md)).

</details>

## Documentation

| Doc | What it covers |
| --- | --- |
| [01 · Product](docs/01-PRODUCT.md) | Vision, users, principles, non-goals |
| [02 · Features](docs/02-FEATURES.md) | Every feature, with acceptance criteria |
| [03 · Architecture](docs/03-ARCHITECTURE.md) | Stack, modules, indexing and search, AI design |
| [04 · Roadmap](docs/04-ROADMAP.md) | Phased plan, exit criteria and measured results |
| [05 · Security](docs/05-SECURITY.md) | Threat model, permissions, AI safety, privacy |
| [Install](docs/INSTALL.md) | Installing, verifying and removing P6 |
| [Changelog](CHANGELOG.md) | What changed in each version |

## Contributors

<p align="center">
  <img src=".github/readme/contributors.svg" width="100%" alt="Contributor map: the initiator, @P6s-fx, in the centre, with every contributor on the orbits around them">
</p>

P6 was started by **[Param Suthar (@P6s-fx)](https://github.com/P6s-fx)** at [P6s](https://p6s.in). Everyone whose work lands in `main` takes a seat on the map above; it redraws itself after every merge.

```powershell
PS C:\> p6 contribute --first-time
```

```yaml
1. read:     CONTRIBUTING.md (the docs in docs/ are the spec)
2. pick:     an issue, or open one to discuss your idea first
3. branch:   git switch -c fix/short-description
4. commit:   git commit -s   (the -s sign-off is the DCO, required)
5. open:     a pull request; CI runs typecheck, fmt, clippy and tests
6. merged:   your avatar joins the orbit
```

Please follow the [Code of Conduct](CODE_OF_CONDUCT.md). Report security problems privately as [SECURITY.md](SECURITY.md) describes, never in a public issue. The full list is on [GitHub's contributor graph](https://github.com/P6s-fx/TheFileMan/graphs/contributors).

## Licence

The code is released under the [MIT License](LICENSE). Copyright (c) 2026 Param Suthar, trading as P6s, and P6 File Manager contributors. Third-party components keep their own licences: see [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md). RAR extraction uses UnRAR by Alexander Roshal under its own licence.

"P6s", "P6 File Manager" and their logos are trademarks of P6s. The MIT License covers the code, not the names: a fork or redistribution must use a different name and logo, and must not suggest it is made or endorsed by P6s.

```powershell
PS C:\> exit
```

<p align="center"><sub>Made by <a href="https://p6s.in">P6s</a> · Zero To One</sub></p>
