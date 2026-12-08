# Changelog

Notable changes to P6 File Manager. Versions follow [Semantic Versioning](https://semver.org). Dates are YYYY-MM-DD.

## [Unreleased]

### Project
- New README: animated app preview, pipeline diagram, and a contributor map with the initiator in the centre. The map redraws itself after every push to `main` (`scripts/contributors-map.mjs`, `Contributor map` workflow).

### Fixed
- The Rust tests now pass on Linux, so CI and the release build Linux installers again. The organiser also finds a new folder's parent the same way on every system.

## [0.7.0] - 2026-12-08

First public release.

### Added
- Dark shades: Matte (new default), Graphite, Charcoal and Black.
- Corner style (Square, Soft, Round) and icon style (Line, Filled with type colours).
- Own title bar: the tab strip moves the window, and the window buttons sit beside it.
- "Open in VS Code / Cursor / …" for editors installed on the computer (Ctrl+Shift+E).
- Several windows (Ctrl+N): drag a tab onto another window to move it, or out of the window to make a new one.
- Automatic AI model choice: P6 lists the provider's models, tests which ones answer, and switches when a model is busy, retired or slow.

### Changed
- Start-up indexing is incremental: recently checked folders are not walked again, and interrupted text indexing resumes from the stored list.
- A folder inside an indexed folder offers "Re-index this folder", which refreshes only that folder.

### Project
- Published as open source under the MIT License, by P6s: README, contributing guide (DCO), code of conduct, security policy, install guide and release process.
- Release builds attach `SHA256SUMS.txt`; the app is now named "P6 File Manager" (the executable stays `p6`).
- New app icon (layered folders); logo files in `branding/`.

### Security
- Closing a window now closes only that window's terminals; background indexing stops only with the last window.

## [0.6.0] - 2026-12-08

First complete build (internal, not published).

### Added
- File manager: tree, file list (details, tiles, icons), tabs, clipboard, drag and drop, recycle-bin delete, properties, archives (ZIP, 7z, RAR, TAR).
- Built-in viewer for PDF, images, video, audio, Office documents, CSV, text and code.
- Integrated terminal with shell detection.
- Indexing of names and document text, with live updates, exclusions, private folders and a sensitive-file guard.
- Name and full-text search.
- AI chat with your own key or a local model: read-only tools, checked citations, "What was sent" view, provider fallback on rate limits.
- Organiser: plan, approve, move, undo.
- Read-only MCP server (`p6 --mcp`) for Claude Code and Claude Desktop.
- Keyboard-only use throughout (F1 shows every shortcut).
- Installers: NSIS and MSI on Windows; AppImage, .deb and .rpm on Linux.

[Unreleased]: https://github.com/P6s-fx/TheFileMan/compare/v0.7.0...HEAD
[0.7.0]: https://github.com/P6s-fx/TheFileMan/releases/tag/v0.7.0
[0.6.0]: (internal build, no tag)
