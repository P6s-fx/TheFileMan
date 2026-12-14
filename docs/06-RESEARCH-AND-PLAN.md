# Competitive research and the plan to make P6 the best file manager on Windows and Linux

Researched 2026-12-14. Sources: the RustyFiles website and repository (read only), its release notes, issues and discussions, and a scan of the wider market (Windows and Linux file managers, and AI file tools). Items marked *(unverified)* came from weak or conflicting sources.

**Licence note.** RustyFiles is MIT, so we may study its code and even reuse parts with attribution (keep their copyright notice in `THIRD-PARTY-NOTICES`). The plan below takes **ideas**, not code, unless a later decision says otherwise. Xplorer (AGPL) and Sigma (GPL) stay ideas-only, as CLAUDE.md requires.

---

## 1. RustyFiles in one page

| | |
|---|---|
| What | "A fast file manager that never freezes" for Windows (and a macOS beta) |
| Repo | github.com/gelenmedya/rustyfiles, MIT. Created 2026-11-07; v1.2.2 on 2026-12-13 (113 releases in 5 weeks); ~9.7k stars, ~600 open issues |
| Who | One developer (Özer Güzel), openly written with AI coding tools. ~185k lines of UI code plus ~151k lines of Windows code; ~6,000 tests |
| Stack | Rust + **GPUI** (the Zed editor's GPU UI framework) through their own fork; DirectX 11 + DirectComposition; HLSL shaders. macOS is a separate Swift/AppKit app over a shared Rust core |
| Platforms | Windows 11 (x64, ARM64); Windows 10 untested; macOS 26 beta. **Linux: none.** `crates/rf-linux` is self-described "scaffolding" with stubs, and the app calls Windows code ~2,900 times |
| Price | Free; donations |
| Privacy | No telemetry; network only for update checks, the add-on catalogue, and opt-in features |
| Signing | Set up through **SignPath Foundation** (free for open source) with manual approval per release, but the certificate is still pending, so builds are unsigned and antivirus tools flag them |

### Where RustyFiles is strong
1. **Speed, measured and published.** It opens a 100k-file folder in 101 ms (Explorer: 1,148 ms) and uses 52 MB for it. It recycles 20k files in 0.02 s, extracts a 10k-file ZIP in 3.2 s (Windows: 26 s), and copies 10k small files in 1.0 s (Explorer: 17 s). It ships a built-in **speed test** against other file managers.
2. **Never blocks the UI.** Each folder load runs on its own thread in batches of 512 with cancel and a "generation" counter. Shell/COM calls run on dedicated threads with timeouts. Before touching a network path it does a 2-second TCP check of the SMB port, so a sleeping NAS does not freeze it for 21 s.
3. **Breadth.** Six layouts, any Windows property as a column, grouping, dual pane, pane compare, a "Shelf", thumbnails for PSD/RAW/Figma/etc., a disk-usage treemap with a duplicate finder, Git, archives as folders (with editing), a fast pure-Rust RAR reader, a converter (images, audio, video, documents), SFTP/FTP, phones (MTP), WSL, LAN file transfer ("Ferry"), colour tags, a rules organiser, undo/redo, rebindable shortcuts, a command palette, 49 languages, screen-reader support.
4. **Deep Windows integration.** It can become the default file manager (per user, no admin), catch Explorer windows that other apps open, use the real Explorer context menu, replace other apps' Open/Save dialogs, and even replace the taskbar and desktop (experimental).
5. **Shipping machinery.** Velopack auto-update with delta packages, winget/Scoop/Homebrew, a VirusTotal scan per release, an MSIX package for the Store, and a portable mode.

### Where RustyFiles is weak (our openings)
1. **No Linux.** Users ask for it (issue #2, Flatpak/RPM requests); a community port PR was closed.
2. **No content search of its own.** It relies on Windows Search for text inside files. **No AI** at all.
3. **No integrated terminal** (only "Open in Terminal" and an experimental add-on).
4. **Undo lives in memory only** (50 steps); it is lost on restart.
5. **Scope creep and instability.** The Dock, desktop, weather, brightness control, Start menu and the Open/Save dialog replacement are the source of many bug reports (crashes in other apps: #589, #1162, #1802, #1890).
6. **Trust.** Unsigned builds, antivirus false positives (#1200, #817), and a fake copy site that spread a crypto-miner (#1204).
7. **Maintainability.** Single files of 11–12k lines; Turkish source strings as translation keys; CI that does not run on every push.
8. **Missing asks:** a sequential copy queue (#1845), custom context-menu entries (#285), more than two panes (#1015), phone thumbnails (#1192), Everything integration beyond folder sizes.

---

## 2. Feature comparison: RustyFiles and P6 today

✅ = has it · ◐ = partly · ❌ = no

| Area | Feature | RustyFiles | P6 (v0.10) |
|---|---|---|---|
| **Platforms** | Windows | ✅ | ✅ |
| | Linux | ❌ | ✅ |
| | macOS | ◐ beta, separate app | ❌ |
| **Navigation** | Tabs (reopen closed, drag, tear out) | ✅ + pinned, named, tab search | ◐ tabs, per-tab history |
| | Saved sessions / workspaces | ✅ | ❌ |
| | Dual pane, pane compare | ✅ | ❌ |
| | Shelf (collect from many folders) | ✅ | ❌ |
| | Folder aliases (`@name`), visited-folder jump (Ctrl+P) | ✅ | ◐ recent *files* in Ctrl+P, pins |
| | Address bar runs commands (`cmd`, `code .`) | ✅ | ❌ |
| **List & views** | Layouts | 6 (details, grid, columns, cards, list, photos) | 3 (details, tiles, large icons) |
| | Any property as a column; multi-sort; grouping | ✅ | ❌ (4 fixed columns) |
| | Thumbnails (images, video, PSD, RAW…) with disk cache | ✅ | ❌ |
| | Folder sizes in the list | ✅ cached | ◐ in Properties only |
| | Disk-usage treemap + duplicates | ✅ | ❌ |
| | Type-to-filter (match anywhere) | ✅ | ◐ type-ahead jumps to name start |
| **File operations** | Own fast copy engine, thread count by disk type | ✅ | ❌ (one blocking transfer call) |
| | Conflict dialog (replace / skip / keep both / compare) | ✅ | ❌ always "name (2)" |
| | Pause, speed cap, verify, resume after crash | ✅ | ❌ |
| | Undo/redo | ✅ in memory, 50 | ◐ last rename/move; organiser journal persists |
| | Shows which program locks a file | ✅ | ❌ |
| | Checksums (MD5…SHA-512, CRC32) | ✅ | ❌ |
| | Batch rename with preview | ✅ | ✅ |
| | Converter (image/audio/video/docs) | ✅ | ❌ |
| | Rules organiser (conditions → action, preview, undo) | ✅ | ❌ (P6 has the AI/similarity organiser instead) |
| **Search** | Name index, all drives | ✅ USN catch-up, 61 MB per 4.8M | ✅ per indexed folder, watcher, incremental |
| | Content search inside PDF/Office | ◐ via Windows Search | ✅ own index, typo-tolerant, snippets |
| | AI chat over files | ❌ | ✅ grounded, cited, local or cloud |
| | Global quick launcher (Alt+Space) | ✅ | ❌ |
| **Preview** | Quick look on Space; ←/→ | ✅ separate process | ✅ (Space / Ctrl+Space) |
| | Syntax highlighting, Markdown, fonts, certificates, EXE info, e-mail, hex | ✅ | ❌ (plain text) |
| | Windows preview handlers (Office layout) | ✅ | ❌ |
| | Compare two files | ✅ | ❌ |
| **Archives** | Extract / compress, passwords | ✅ | ✅ (compress: ZIP only) |
| | Browse as a folder; edit inside | ✅ | ❌ (listing in the viewer) |
| | ISO, comic, split archives | ✅ | ❌ |
| **Dev tools** | Integrated terminal | ❌ | ✅ (xterm, tabs) |
| | Git status column, pull/push/branches | ✅ | ❌ |
| | Open in editor | ✅ | ✅ |
| | Scripting / automation surface | ◐ read-only state JSON | ✅ MCP server (search, propose) |
| **Remote** | SMB shares, map drive | ✅ | ◐ paths work; no probe, no sidebar section |
| | SFTP / FTP | ✅ | ❌ |
| | Phones (MTP), WSL | ✅ | ❌ |
| | LAN transfer (Ferry) | ✅ | ❌ |
| **Organise** | Colour tags | ✅ (app database) | ❌ |
| | Pins / bookmarks | ✅ | ✅ pins |
| **Customise** | Themes | ✅ theme files + ~1,950-theme catalogue | ◐ built-in themes, accent, density |
| | Add-ons | ✅ separate programs, SHA-256 pinned | ❌ |
| | Rebindable shortcuts | ✅ | ❌ |
| | Settings search | ✅ | ❌ |
| **Integration** | Default file manager | ✅ | ❌ |
| | Explorer context menu inside the app | ✅ real shell menu | ❌ own menu |
| | Replace Open/Save dialogs | ✅ (crash-prone) | ❌ |
| **Shipping** | Auto-update | ✅ | ❌ (blocked on updater key) |
| | winget / Scoop / Store / portable | ✅ | ❌ (MSI, NSIS, deb, AppImage on GitHub) |
| | Code signing | ◐ pending | ❌ |
| | Languages | 49 | English only |
| | Screen readers | ✅ UI Automation | ◐ ARIA roles, keyboard-first |
| **Privacy** | No telemetry | ✅ | ✅ |
| | Keys in the OS keychain | n/a | ✅ |

**Summary.** RustyFiles is far ahead on everyday file-manager breadth and raw speed on Windows. P6 is ahead on Linux, content search, AI (chat, organiser, MCP), the integrated terminal and privacy design. To be "the best on Windows and Linux", P6 needs RustyFiles-class basics (speed, file operations, views, thumbnails) **and** to keep its lead on search, AI and Linux.

---

## 3. What the wider market adds

From Directory Opus, Total Commander, XYplorer, OneCommander, Files, Dolphin, Nautilus, Nemo, Thunar, Double Commander, yazi, Spacedrive, and the AI tools:

1. **Never freezing is the #1 complaint about Explorer** (Microsoft admitted in Nov 2026 that network and disk checks ran on the UI thread) and about Linux file managers with SMB and phones.
2. **Most-praised capabilities**, beyond what RustyFiles has: folder compare **and sync**, a copy **queue** with pause and retry, **smart folders / saved searches**, per-folder view memory, saved layouts, scripting and custom actions on the selection, Miller columns, folder notes (OneCommander), portable mode, "cd here on exit" for terminal users (yazi).
3. **Gaps nobody solves well:**
   - **Tags that survive moves outside the app.** Databases lose them (OneCommander, XYplorer); xattr/ADS are stripped by FAT, email and cloud.
   - **The same power tool, same keys, on Windows and Linux.** Only Double Commander comes close, and it looks dated.
   - **Disk usage, duplicates and cleanup inside the file manager** instead of WizTree/WinDirStat/Filelight.
   - **Undo for everything**, including bulk and AI-proposed changes.
   - **One search box for names, contents and meaning**, offline, on any hardware. Windows semantic search needs a Copilot+ PC; Spotlight-style tools are Mac-only.
   - **WSL and Linux paths on Windows** (no product owns this *(inferred)*).
4. **AI: what users accept and reject.**
   - Rejected: AI pushed into menus. Microsoft pulled 8 Copilot actions from Explorer in Oct 2026 after a backlash; Recall had to become opt-in.
   - Accepted: opt-in, local or bring-your-own-key, **search first**, and **approve-before-change with undo** (Folio, Google Drive "Organize", NameQuick).
   - Close rivals with AI: **Xplorer** (AGPL, Tauri + React, AI chat, semantic search, Git; alpha, no stated data policy) and **Sigma v2** (GPL, Tauri, Windows + Linux). "Tauri + AI file manager" alone is no longer unique. P6 must win on **trust, privacy disclosure, undo, MCP, licence (MIT), speed and keyboard design**.

---

## 4. What to adopt, what to skip

### Adopt (high value, fits P6's rules)
| Idea | From | Why |
|---|---|---|
| Batch listing on a worker thread with cancel + generation counter; placeholder only after 400 ms | RF | Big folders and slow drives stay smooth |
| Network probe (TCP 445/139, 2 s) before touching `\\server`; cached result | RF | Cheapest fix for network freezes |
| Every shell/OS call with a timeout on its own thread | RF | A bad shell extension or device can't hang P6 |
| Copy engine: parallel copy tuned by disk type, temp-then-swap replace, pause, verify, crash-resume journal | RF, TeraCopy | Faster and safer than one blocking call |
| Conflict dialog: Replace / Skip / Keep both / compare size and date, "do this for all" | RF, Explorer | Users expect it; "name (2)" every time surprises |
| A real job queue (sequential option) | asked of RF (#1845), TC | RF doesn't have it: we can lead |
| Persistent undo journal for every change (move, copy, rename, recycle, organise) | P6's organiser + RF | RF's is in memory only: we can lead |
| "Which program has this file open" (Restart Manager; `/proc` scan on Linux) | RF | Turns a cryptic error into an answer |
| Thumbnails: OS thumbnailer + embedded camera previews + disk cache keyed by path/size/mtime/size asked | RF | Photo folders are unusable without them |
| Dual pane + compare panes + Shelf | RF, DO, TC | Most-cited reason to leave Explorer |
| Columns from metadata, multi-sort, grouping, per-folder view memory | RF, DO, Files | Power-user staple |
| Type-to-filter, matching anywhere | RF, DO, OC | Explorer and Nautilus lack it |
| Disk usage treemap + duplicate finder | RF, DO | Replaces WizTree/WinDirStat |
| Archives as folders (read; then add/delete for ZIP) | RF, TC | Very common action |
| Syntax-highlighted code, rendered Markdown, fonts, hex, file compare in the viewer | RF | Cheap wins in the existing viewer |
| Git status column and branch in the status bar | RF, Explorer (2026), Dolphin | Developers are a core audience |
| Rebindable shortcuts and settings search | RF | Fits keyboard-first |
| USN journal catch-up (Windows) and a lighter name index (interned names, struct of arrays) | RF | Faster restart; fits "never redo work" |
| Settings saved as a per-key merge, so several windows don't overwrite each other | RF | P6 has multiple windows |
| Add-ons as separate SHA-256-pinned programs, with side-by-side versions | RF | Safe extension model without in-process plugins |
| Built-in speed test and published benchmarks | RF | Makes "fast" provable |
| SignPath signing pipeline (binaries, then installers; manual approval) | RF | Same route recommended in RELEASING.md |
| winget / Scoop / Flatpak / AUR packages, portable mode | RF, XY | Reach and trust |

### Skip (not worth it, or against P6's rules)
| Idea | Why not |
|---|---|
| Replacing the taskbar, desktop, Start menu, Alt+Tab ("shell mode") | Huge scope; source of most RF instability; not a file manager |
| Replacing other apps' Open/Save dialogs (COM DLL) | Crashes host apps (RF issues #589, #1162, #1802, #1890). Offer "copy path" / "send to dialog" hotkeys instead |
| Writing Recycle Bin `$I`/`$R` records directly | Undocumented internals; fragile. Use the OS API, batched |
| Own video decoder, own JPEG XL encoder, GPU "glass" effects | Not our users' problem; breaks the flat-UI rule |
| A 1,950-theme catalogue | Low value; theme *files* are enough |
| Using Turkish-style source strings as i18n keys | Use stable English keys |

---

## 5. Beyond RustyFiles: what only P6 can be

These build on what P6 already has and nobody else combines.

1. **One search box for name, content and meaning.** Names (instant), contents (already built), then local embeddings for "documents about onboarding" (A6.7), with natural-language filters ("PDFs from last month over 5 MB" turned into `ext:pdf modified:>… size:>5MB`). Works offline on any PC, on Windows and Linux.
2. **Trustworthy AI.** Read-only by default; every change is a reviewed plan with a persisted undo journal; a per-message "what was sent" view (already built); local models first-class. This is exactly what users reward and what Xplorer and Microsoft got wrong.
3. **Undo for everything, across restarts.** One journal for moves, copies, renames, recycles and organiser runs, with a "History" view. Neither RustyFiles nor Explorer does this.
4. **Durable tags.** A database as the source of truth, re-linked after outside moves by file ID + size + partial hash (and the USN journal or inotify), optionally mirrored to xattr/ADS and XMP, exportable as JSON. Tags become search filters and smart folders.
5. **Smart folders / saved searches.** Any search (including tags and content) saved as a folder in the tree, updated live by the watcher.
6. **Folder compare and sync** with a preview and undo (RustyFiles only compares).
7. **Same app, same keys, Windows and Linux.** First-class Linux packages (Flatpak, AppImage, deb, rpm), freedesktop trash and thumbnails, xdg default file manager, SMB/SFTP through native Rust.
8. **AI helpers with approval:** rename suggestions from content ("Invoice_Acme_2026-11.pdf"), "summarise this folder", "find near-duplicate documents" (same text, different file), "explain this file". Each is opt-in and undoable.
9. **MCP as the automation surface.** Let Claude Code and other agents search, tag and *propose* plans; approvals stay in P6.
10. **WSL-aware on Windows:** browse `\\wsl$` with Linux permissions and symlinks shown properly, and open a WSL terminal there.

---

## 6. The plan

Phases continue the roadmap (Phase 10 = v0.10.0). Each phase gets its own detailed spec in `04-ROADMAP.md` (deliverables + exit criteria) before any code, as usual. Rules that apply to every phase:
- Heavy work stays in Rust.
- The main JS bundle stays under 100 KB: new screens load lazily.
- Every feature is on the F1 sheet and in the command palette.
- Every new behaviour choice goes in Settings.
- Linux and Windows reach parity in the same phase unless stated.

Value: ★★★ = users switch for it. Effort: S < 3 days, M ≈ 1 week, L ≈ 2+ weeks (one developer with AI help).

### Phase 11 · Never freezes, safe file operations (v0.11) ★★★ · L
- Folder listing in batches on a worker thread, cancel + generation counter, placeholder after 400 ms.
- Network probe for UNC/SMB paths (Windows) and timeouts for slow mounts (Linux GVFS/CIFS); never wait on the UI.
- **Transfer engine in Rust:**
  - parallel copy tuned by disk type;
  - temp-then-swap replace;
  - pause / resume / cancel;
  - optional verify;
  - crash-resume journal;
  - shown as status-bar jobs with a queue (parallel or one after another).
- **Conflict dialog:** Replace / Skip / Keep both / compare, "apply to all".
- **Persistent undo journal** for move, copy, rename, recycle and organise; Ctrl+Z / Ctrl+Y; a History view (merges today's "Move history").
- "In use by …" for locked files.
- Checksums in Properties, with compare against the clipboard.
- Exit: 100k-file folder opens without a frame over 50 ms on the UI thread; a dead NAS path answers within 3 s; copy of 10k small files within 2× robocopy; every operation is undoable after a restart.

### Phase 12 · Views people expect (v0.12) ★★★ · L
- **Thumbnails** in Tiles/Icons (+ a Photos layout):
  - Windows thumbnail API and embedded camera previews;
  - freedesktop thumbnails on Linux;
  - a disk cache; newest-first workers.
- **Dual pane** (side by side / stacked), F6 to switch, F5/F6 copy/move to the other pane; **compare panes**; **Shelf**.
- Columns: choose from metadata (dimensions, duration, author, EXIF date…), multi-sort, grouping; per-folder view memory.
- **Type-to-filter** (match anywhere) next to the existing type-ahead.
- Folder sizes in the list (on demand, cached).
- **Sessions:** save and restore a set of tabs and panes; pinned tabs; reopen closed tab.
- Exit: scrolling a 10k-photo folder stays at 60 fps with thumbnails loading; all of it keyboard-usable.

### Phase 13 · Search that nobody else has (v0.13) ★★★ · M–L
- Windows USN-journal catch-up at start (no admin); lighter name index (interned names); optional "index whole drives".
- **Saved searches / smart folders** in the tree.
- **Durable tags** (colour + name), tag filters in search (`tag:client AND ext:pdf`), re-link after outside moves, optional xattr/ADS mirroring, JSON export.
- **Semantic search** with local embeddings (A6.7) and natural-language filters; OCR for scanned PDFs and images (A5.10), local only.
- Exit: restart after a day's changes catches up in under 1 s on a 300k-file drive; "documents about X" finds relevant files with no cloud call.

### Phase 14 · Archives and previews (v0.14) ★★ · M
- **Archives as folders:** browse ZIP/7z/RAR/tar/ISO like a folder; open or drag out single items; add/delete inside ZIP; create 7z and tar.zst; split archives; "extract smartly" (no double folder).
- Viewer:
  - syntax highlighting;
  - rendered Markdown;
  - fonts, hex view, e-mail (.eml);
  - certificates and EXE/DLL info;
  - **compare two files** (text diff, image side-by-side).
- Windows preview handlers (out of process, with a timeout) for layout-exact Office, as an option.
- Exit: opening a 1 GB archive as a folder takes under 1 s; no preview can freeze the app.

### Phase 15 · Power and developer tools (v0.15) ★★ · M–L
- **Git:** status column, branch in the status bar, basic pull/push/commit from the palette.
- **Disk usage:** treemap of the current folder or drive, with a duplicate finder (size → partial hash → full hash) that recycles extras through the undo journal.
- **Folder compare and sync** with a preview plan and undo.
- **Rebindable shortcuts**, settings search, custom actions/toolbar buttons that run a program on the selection.
- **Rules organiser:** deterministic rules (name, type, size, age → move/rename/recycle), preview, undo; complements the AI organiser.
- Address bar: `@alias`, environment variables, run a command in this folder.
- Exit: a developer can work a repo without leaving P6 except for the editor.

### Phase 16 · Remote and devices (v0.16) ★★ · L
- SFTP (key/agent auth, known_hosts check) and FTP as tabs; WebDAV.
- SMB section in the sidebar (shares, map/disconnect on Windows; GVFS/CIFS mounts on Linux).
- Phones and cameras (MTP) without freezing; WSL distros on Windows.
- Optional LAN transfer between P6 installs (encrypted, pairing code), off by default.
- Exit: a slow or dropped remote never blocks the UI; credentials only in the OS keychain.

### Phase 17 · Platform, trust and reach (v1.0) ★★★ · M
- **Code signing** through SignPath Foundation (or Certum): sign binaries, then installers; manual approval per release (see RELEASING.md).
- **Auto-update** (updater key, delta updates if possible) with an off switch.
- Packages:
  - winget and Scoop;
  - Flatpak and AUR (plus the existing deb and AppImage);
  - a portable mode (settings next to the exe).
- **Default file manager** option (Windows per-user registry, reversible; Linux `xdg-mime inode/directory`); "Open in P6" in Explorer's menu.
- **Translations** with English keys; first languages by user demand.
- Accessibility audit with Narrator/NVDA/Orca.
- Built-in **speed test** and published benchmarks (P6 vs Explorer, Files, Dolphin, Nautilus, RustyFiles).
- VirusTotal scan per release; one official download domain, stated on the site (protects against fake copies).
- Exit: a fresh Windows PC installs P6 with no "unknown publisher" warning; P6 updates itself; it is installable from winget and Flathub.

### Later / only if users ask
Converter (images, audio, documents) · Miller columns · folder notes · Everything integration · add-on catalogue (separate SHA-256-pinned programs) · theme files and a small curated theme list · macOS build.

---

## 7. Order and why

1. **Phase 11 first.** Speed and safe operations are what users judge a file manager by, and every later feature (thumbnails, archives, sync, duplicates) needs the job engine and the undo journal.
2. **Phase 12 next.** Thumbnails and dual pane are the most visible gaps against RustyFiles and Explorer.
3. **Phase 13 is our moat.** Search plus tags plus semantic search is where P6 is unique on both systems.
4. Phases 14–16 widen coverage.
5. **Phase 17 (v1.0)** makes P6 trustworthy to install. Signing can start sooner in parallel, because it only needs the account and the CI step.

## 8. Sources
- RustyFiles: https://rustyfiles.com, https://rustyfiles.com/features, https://rustyfiles.com/privacy, https://rustyfiles.com/code-signing, https://github.com/gelenmedya/rustyfiles (README, docs/, crates/, .signpath/, .github/workflows/, releases, issues, discussions).
- Explorer slowness: https://windowslatest.com/2026/11/29/loading-loading-loading-microsoft-reveals-why-windows-11s-file-explorer-kept-hanging-and-says-it-now-opens-substantially-faster
- Copilot actions removed from Explorer: https://www.windowslatest.com/2026/10/21/microsoft-is-now-scaling-back-copilot-in-windows-11-amid-microslop-backlash-pulling-8-ai-actions-from-file-explorer-and-calling-it-simplifying/
- Windows semantic indexing: https://www.windowscentral.com/software-apps/windows-11/how-to-get-started-with-semantic-indexing-on-windows-11
- Dolphin 26.12: https://alternativeto.net/news/2026/12/kde-ships-gear-26-12-with-enhancements-to-dolphin-kate-kdenlive-okular-and-other-apps/
- Nautilus complaints: https://randthoughts.github.io/little-rant-about-gnomes-file-manager-aka-nautilus
- Tag durability: https://groups.google.com/g/onecommander/c/umZo_EGbBuU , https://eclecticlight.co/2018/01/12/which-file-systems-and-cloud-services-preserve-extended-attributes/
- Xplorer v1 alpha: https://github.com/kimlimjustin/xplorer
- Sigma File Manager v2: https://newreleases.io/project/github/aleksey-hoffman/sigma-file-manager/release/v2.2.0
- Files v4: https://files.community/blog/posts/v4-0-0
- Directory Opus: https://www.xda-developers.com/reasons-everyone-should-try-directory-opus/
- AI organisers: https://www.producthunt.com/products/folio-3b8335cf-35a3-481f-97f0-8042035e0a84 , https://every.to/p/introducing-sparkle , https://github.com/iyaja/llama-fs
