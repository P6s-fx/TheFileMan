# Changelog

Notable changes to P6 File Manager. Versions follow [Semantic Versioning](https://semver.org). Dates are YYYY-MM-DD.

## [Unreleased]

## [0.16.0] - 2026-12-19

Phase 16: servers, network drives and devices.

### Added
- **Connect to server**: SFTP, FTP, FTPS and WebDAV (http or https) open like folders, in tabs and in a new **Network** section of the tree. Add one from the tree ("Connect to server…"), the palette, or by typing `sftp://user@host`, `ftp://…`, `dav://…` in the address bar.
- On a server you can browse, preview, open, copy in and out (also straight between two servers), move, rename, make folders, delete (it asks first: servers have no Recycle Bin) and see Properties. Copies never overwrite: a clashing name gets " (2)".
- **SFTP sign-in** uses your key file, your SSH agent or your usual `~/.ssh` keys before asking for a password. P6 shows a new server's fingerprint once and refuses to connect if it later changes.
- **Passwords**: SFTP passwords are kept only until P6 closes. FTP and WebDAV can remember theirs in the system keychain; "Forget password" and "Remove server" delete it.
- **Network drives (Windows)**: mapped drives and WSL distros in the tree, `\\server` lists its shares, and "Map network drive…" / "Disconnect" from the tree or palette.
- **Linux**: network mounts (SMB, NFS, SSHFS) and GVFS places show in the Network section.
- **Phones and cameras (Windows)**: connected devices show under Devices; browse them, copy photos off, copy files on, delete.
- "Copy path" on a server item gives a link such as `sftp://user@host:2222/docs`, which the address bar opens again.

### Changed
- A server that doesn't answer reports so within about 10 seconds, and the list and tree never wait on it.
- The address bar, splitter dragging and drag-and-drop from other apps now load on demand, keeping start-up small.

### Fixed
- Alt+Enter in the file list opened the file instead of showing Properties.

## [0.15.0] - 2026-12-18

Phase 15: power and developer tools.

### Added
- **Git**: a Git column (Modified, Added, Untracked, Ignored, Conflict), the branch with commits ahead/behind and the number of changes in the status bar, and Commit (pick the files), Pull, Push, Fetch and "Compare with the last commit" from the palette, the status-bar Git menu and the right-click menu.
- **Disk usage** (palette, or right-click a folder or drive): a map of what takes the space plus a sorted list. Enter goes in, Backspace goes up, Delete sends to the Recycle Bin.
- **Find duplicates**: true duplicates only (same content, checked in three steps), keep the newest, the oldest or the shortest path, and one copy in every group always stays. Ctrl+Z puts them all back.
- **Sync folders**: one way or both ways, optional mirror (remove what the other side doesn't have) and content check. You see the plan first and can untick lines; one Ctrl+Z undoes the whole sync.
- **Rules organiser**: "files matching … → move to / rename to / recycle", for example `ext:pdf age:>30d` → `Archive\{year}`. Preview first; one Ctrl+Z undoes the run.
- **Search filter `age:`**: `age:>30d`, `age:<2w` (h, d, w, m, y).
- **Your own shortcuts**: Settings → Shortcuts gives any command its own keys; it asks before taking keys another command uses.
- **Search in Settings**: a box above the sections finds any setting.
- **Custom actions**: run a program of yours on the selection from the right-click menu, the palette or an optional toolbar button (Settings → Custom actions).
- **Address bar**: `@home`, `@desktop`, `@documents`, `@downloads`, `@temp` and your own aliases (Settings → Files), `%APPDATA%`, `$HOME`, `~`, and `>command` to run a command in the open folder.

### Fixed
- Settings: the "Reset appearance" button showed on every page; it now shows only on Appearance.

## [0.14.0] - 2026-12-18

Phase 14: archives as folders, richer previews.

### Added
- **Archives open like folders**: ZIP, 7z, RAR, tar (also .tgz, .tbz2, .txz, .tar.zst), single .gz / .bz2 / .xz / .zst files, ISO images, comic books (.cbz, .cbr, .cb7, .cbt) and split archives (.zip.001, .7z.001). A 1 GB archive opens in well under a second. Open, preview or drag out a single item without extracting everything; copy items out, or "Extract to…". Settings → Files → "Open archives as folders" turns it off.
- **Change ZIP files in place**: paste or drop files in, rename or remove items. Ctrl+Z puts the archive back exactly as it was. Other formats are read-only and say so.
- **Compress to…** ZIP, 7z or tar.zst (right-click menu and palette).
- **Extract smartly**: an archive with one top folder becomes that folder, a single file lands beside the archive, anything else goes in a new folder. No more `name\name\`.
- **Viewer**: syntax colours with line numbers and Wrap for about 25 languages; rendered Markdown with a Source toggle (links open on click, pictures are not loaded); a hex view for any file (H); mail (.eml) with sender, recipients and attachments; certificates (subject, issuer, validity, fingerprints); programs (.exe, .dll: description, version, maker, signature present); fonts with samples at several sizes.
- **Compare two files** (Ctrl+Shift+D, or one file in each pane): text side by side with changed words marked and F7 / Shift+F7 to jump between changes; pictures side by side or one over the other with a slider.

### Fixed
- After undoing new changes, Ctrl+Y could redo an older change from before them.

## [0.13.0] - 2026-12-18

Phase 13: search nobody else has.

### Added
- **Search language** in the search box, smart folders and the AI's file search: every word must match; `OR` (or `|`) for either; `-word` or `NOT word` to exclude; filters `ext:pdf,docx`, `*.png`, `type:image|video|audio|document|archive|code|folder|file`, `size:>5MB`, `size:<100KB`, `size:1MB..10MB`, `size:empty`, `modified:today|yesterday|thisweek|lastweek|thismonth|lastmonth|thisyear|lastyear`, `modified:2025-03`, `modified:>2026-01-15` (`date:` works too) and `tag:name`. Filters now also apply to matches inside documents.
- **Plain-English filters**: "PDFs from last month over 5 MB", "photos from 2025", "videos bigger than 1 GB" are understood on this computer (no AI). The search shows "Interpreted as …" and offers "Search the words instead".
- **Tags**: 8 colours, each with a name you can change. Ctrl+G (or "Tags…" in the right-click menu) tags many items at once; keys 1–8 tick a tag. Tagged items show coloured dots; a Tags column is available; the tree lists your tags under TAGS. Tags are kept in P6's own data, never in the files, and follow items renamed or moved, in P6 or in another program. Settings → Tags renames, removes and exports them (JSON).
- **Smart folders**: "Save as smart folder" in the search panel keeps any search (words, filters, tags) as a folder in the tree, with a Folder column. It updates as the index and tags change. Edit or delete it from its right-click menu; "New smart folder…" is in the palette.
- **Faster start after changes** (Windows, NTFS): P6 reads the drive's change journal and updates only what changed while it was closed. No admin rights needed. Drives without a change journal keep the old rule.
- **Text in pictures and scanned PDFs** (Settings → Indexing, off by default): read with Windows' own OCR (tesseract on Linux) in the background, then searchable like any document.
- **Search by meaning** (Settings → Indexing, off by default): finds documents about what you typed even when they use other words. Downloads a 30 MB open model once (checked by SHA-256), then runs on this computer only. Results appear as "Related documents".

### Fixed
- The Index tab showed no indexed folders after a restart until something changed.
- After updating P6, the status bar could still offer the version you had just installed.
- The Folder column keeps the end of a long path in view.

## [0.12.0] - 2026-12-18

Phase 12: views people expect.

### Added
- **Each folder remembers its view**: layout, sort, groups and columns. Folders you never changed use the default; the View menu has "Make this the default view" and "Reset this folder's view". Settings → Files → "Remember the view of each folder" turns it off.
- **Sort by several columns**: click a column header to sort by it (again to reverse); Shift+click adds it as the next key, shown as ▲1 ▼2. Also in the palette ("Then sort by …", "Reverse sort").
- **Groups** in every view: by name, type, kind (Pictures, Videos, Music, Documents…), date modified (Today, Yesterday, Last week…) or size. Each group has a header with its count; click it to select the group.
- **More columns** in Details: date created, dimensions, duration, date taken, authors / artist, title, album, camera. Right-click the header to choose. Values come from the Windows Property System (the same as Explorer) or the file's own header, read only for the rows on screen. When the columns don't fit, the list scrolls sideways.
- **Folder sizes in the list**: View menu → Calculate folder sizes (Ctrl+Shift+B). Sorting by size then includes folders. Settings → Files can count them automatically on this computer's drives (never on network folders).
- **Shelf**: collect files and folders from many places (Ctrl+Shift+S, the right-click menu, or drag them onto the Shelf button in the status bar), then **Copy here** or **Move here** into the folder you are in. Open it with Ctrl+Alt+S. It survives a restart and marks items that are gone.
- Thumbnails in Tiles and Large icons, and a new **Photos** view (Ctrl+Shift+3) with big previews. On Windows they come from the system (photos, videos, PDF, Office, camera files); on Linux from the desktop's thumbnail cache or made from the picture. They are cached on this computer, and the ones on screen load first. Settings → Files → Show thumbnails turns them off.
- **Filter this folder**: / or Ctrl+Shift+F opens a box that keeps only names containing what you type (Esc clears). Settings → Files → Typing in the list can make plain typing filter instead of jumping to a name.
- Tabs: **Ctrl+Shift+T** reopens the last closed tab with its history. Right-click a tab to pin it, duplicate it, or close the others or those to the right. Pinned tabs show only their icon, stay first, and come back next time.
- **Dual pane**: Ctrl+\ (or the toolbar button) shows two file lists side by side; "one above the other" is in the palette. Each pane has its own folder, selection and back/forward history, and the second pane opens where it was last time. The active pane is marked, and the address bar, folder tree and status bar follow it. F6 moves between them.
  - **Alt+F5 / Alt+F6** copy or move the selection to the other pane (also in the right-click menu). Dragging onto the other pane's empty space copies or moves into its folder.
  - **Compare panes** (Ctrl+Shift+\): marks items that are only on one side, newer, older or a different size, and selects what is missing or newer, so Alt+F5 copies just that across.
- **Update notices** (docs/07-UPDATES.md). When a new version is out, P6 says so once ("What's new", "Later", "Skip this version") and shows "Update available" in the status bar. It never updates by itself.
  - **Settings → Software updates** lists every newer version with its notes (New, Improved, Fixed, Security), marks the latest **Recommended**, and lets you pick any version to download. Stable or Beta channel; checking can be turned off.
  - P6 sends only its version, the system (Windows or Linux) and the channel, at most once a day. Downloads open only from the project's GitHub releases.
- **Release service** (`server/`): a small Rust service (axum + SQLite, Docker) that keeps every release's notes. Publishing a GitHub release sends that version's CHANGELOG section to it; the app and the website's Releases page read from it. Deployed to the server by GitHub Actions.
- **Sessions**: save the open tabs under a name and open them again later (palette: "Save tabs as session…", "Open saved session…").

### Changed
- Start-up code is smaller again: the Index and Search tabs, the terminal panel and the command palette's list load the first time they are used.
- Start-up code is 16 KB smaller: P6 calls the few window functions it needs directly instead of loading Tauri's whole window library.
- Tabs can be used from the keyboard: Tab reaches the current tab, ← → Home End move between tabs, Enter opens one, Delete closes it, and the Menu key (or Shift+F10) opens its menu. The current tab is easier to see.
- With more tabs than fit, an **All tabs** button lists them all, and the + (new tab) button stays visible.
- The dividers beside the folder tree, the right panel and the terminal can be focused with Tab and moved with the arrow keys (Shift for bigger steps).

### Fixed
- In a small window the side panels, terminal and status bar no longer squeeze the file list or push the window buttons off-screen: the side panels and terminal give way to the list, and long status text is cut short with "…".
- In a deep folder the address bar keeps the current folder in view and fades out the start of the path instead of cutting off its end.
- Dialogs and menus never grow taller than the window: their middle part scrolls, so Close and OK stay reachable.
- The size of a file under 1 KB reads "1 byte", not "1 B (1 bytes)".
- P6 no longer starts with an open but empty terminal panel.
- In a narrow right panel the Index, Search and Chat tabs drop their icons instead of being cut off.

## [0.11.0] - 2026-12-14

### Added
- New copy and move engine. Every copy or move runs in the status bar with a progress bar, speed, the current file, **Pause/Resume** and **Cancel**. Small files are copied 4 at a time; big files in 1 MB blocks. A move on the same drive is a rename (instant); across drives, each source is removed only after its copy is complete.
- **Name clash dialog.** When a name is already taken it shows both sides (size, date, which is newer or larger) and asks: Replace, Skip or Keep both (folders: Merge). "Do this for the other clashes" applies one choice to all. A replaced file goes to the Recycle Bin, never lost.
- Settings → Copy and move: when names clash (Ask, Keep both, Skip); check copies (Off, Quick, Full); one copy at a time.
- **Crash-safe transfers.** If P6 stops in the middle of a copy or move, the next start offers to resume it (finished files are not copied again) or discard the unfinished part.
- **Undo and redo for every change, kept across restarts.** Ctrl+Z / Ctrl+Y cover rename, batch rename, move, copy, delete to Recycle Bin, and new folder or file. Undo never overwrites: anything that changed since is skipped with a reason.
- **History** (palette and folder menu): the last 200 changes, each with Undo or Redo, and a link to the sorting history.
- **Checksums** in Properties: MD5, SHA-1, SHA-256 or CRC32, with progress, Copy, and "Compare with clipboard".
- "In use by …": when a file is open in another program, the error names the program (Windows Restart Manager; Linux /proc).

### Changed
- Opening a slow folder never freezes the window: "Opening …" appears after 400 ms, and clicking somewhere else wins.
- A network folder (`\\server\share` or a mapped drive) whose server does not answer reports "Can't reach …" within about 2 seconds instead of hanging.
- The drive list is read without touching any drive, so a disconnected network drive can't slow start-up.
- Properties loads on demand (smaller start-up bundle).

## [0.10.0] - 2026-12-10

### Added
- Peek: Ctrl+Space shows a quick preview of the focused file, like PowerToys Peek. ← and → go to the next file; Esc closes. Settings → Files can make Ctrl+Space add or remove the item instead.
- Sorting a folder now shows what it is doing, with a Cancel button, and the result lists where every file went. "Run in background" (or Esc) moves the progress to the status bar; a notice tells you when the plan is ready to review.
- Ctrl+Z also undoes the last move (drag and drop, or cut and paste).
- More commands in the palette: Extract to…, Open in new tab, Index this folder.

### Changed
- The organiser no longer guesses the library for a folder outside your indexed folders: you choose it.
- Plans flag odd destinations (junk, temp, code or program folders, or very deep folders) for you to check.
- Every dialog has a ✕ in its title bar; Tab stays inside the dialog.
- Settings has a gear icon instead of a sun.
- Opening more than 10 files at once asks first.
- Folder tree: clicking the folder that is already open collapses it (click again to expand); the first click still opens and expands it.
- "New chat" can be undone for a few seconds.

### Fixed
- Undoing a sort gives a file its original name back if the move had added " (2)".
- The "Planning…" note of the organiser was invisible.
- Holding Ctrl+V or Delete repeated the action; a copy, move or delete can no longer be started twice.
- In "Delete permanently" and other danger dialogs, Enter now cancels instead of confirming.
- Pause and Cancel in the index progress lost focus and could miss clicks.
- In a narrow window the Size column header spilled over the right panel and the list scrolled sideways. The list now hides Type, then Modified, when there is not enough room.
- Indexed drive roots showed as "\:P" instead of "P:\" (also the current file while indexing).

## [0.9.0] - 2026-12-09

### Added
- Command palette (Ctrl+Shift+P): type a few letters to find and run any action.
- Recent files (Ctrl+P): files you opened from P6, newest first. Enter opens one, Ctrl+Enter shows it in its folder. Settings → Files can turn this off or clear the list.
- Batch rename: select several items and press F2. Find and replace (with regular expressions if you like), change case, add numbers; a live preview flags clashes before anything changes.
- Ctrl+Z undoes the last rename, single or batch.
- Properties on a folder now counts its size, files and subfolders, updating as it goes.
- Name search forgives typos when few files match exactly; exact matches still come first.

### Changed
- New logo and app icon: an orange folder in front of a white one, with dark pages between.

## [0.8.0] - 2026-12-09

### Added
- Pinned folders at the top of the tree: "Pin to tree" or Ctrl+D, Unpin, and Move pin up/down.
- Copy and paste with the system clipboard: files copied or cut in P6 paste in Explorer (or a Linux file manager), and files copied there paste in P6.
- Password-protected archives (zip, 7z, rar) ask for the password and ask again if it is wrong. The password is never saved.
- Chat answers stream in as they are written.
- Content search forgives typos: when few documents match exactly, words one letter off also match. Exact matches still come first; put a word in quotes to turn this off.

### Changed
- Faster start: the viewer and the chat panel load the first time they are needed, so the start-up script shrank from 97 KB to 89 KB.

### Fixed
- A job that ended within a few milliseconds could stay "running" in the status bar forever.
- A wrong 7z password now says "Wrong password" instead of asking as if none had been given.
- Linux build: three clippy warnings in Linux-only code (terminal shell order, drag-out, editor detection) failed CI.

### Project
- Leaner CI: runs on pull requests and `main` only (not twice per PR), skips docs-only changes, cancels superseded runs, checks the frontend once, and keeps the Rust cache within GitHub's limit. Dependency audits and the third-party notices check moved to a weekly workflow that also runs when a lockfile changes.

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
- New README: animated app preview, pipeline diagram, and a contributor map with the initiator in the centre. The map redraws itself after every push to `main` (`scripts/contributors-map.mjs`, `Contributor map` workflow).
- Published as open source under the MIT License, by P6s: README, contributing guide (DCO), code of conduct, security policy, install guide and release process.
- Release builds attach `SHA256SUMS.txt`; the app is now named "P6 File Manager" (the executable stays `p6`).
- New app icon (the P6 logo); logo files in `branding/`.

### Fixed
- The Rust tests now pass on Linux, so CI and the release build Linux installers again. The organiser also finds a new folder's parent the same way on every system.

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

[Unreleased]: https://github.com/P6s-fx/TheFileMan/compare/v0.8.0...HEAD
[0.8.0]: https://github.com/P6s-fx/TheFileMan/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/P6s-fx/TheFileMan/releases/tag/v0.7.0
[0.6.0]: (internal build, no tag)
