# P6 Phased Implementation Plan

## How we work
- Each phase is built, tested and demonstrated before the next one starts. The user reviews each demo, and feedback goes into the next phase.
- Every phase has **exit criteria**. A phase is done only when all of them pass on Windows. Linux is checked at the Phase 3 and Phase 6 gates.
- Tests:
  - Rust unit tests for logic (ranking, guards, extraction, plans).
  - A manual test script for the UI, using a local sandbox copy of a real company drive (kept outside the repository).
- AI features are tested against the sandbox only, never against live company folders, until Phase 5 sign-off.

---

## Phase 0: Documentation and skeleton ✅ (CI file ready; runs once the repo is on GitHub)
**Deliverables**
- Docs 01–05 (this folder) and the README.
- Tauri 2 + vanilla TS project, MSVC toolchain, dev build running.
- CI for Windows and Linux builds (GitHub Actions), and `cargo test` + `tsc` on every push.

**Exit criteria**
- `pnpm tauri dev` opens an empty P6 window on Windows.
- The docs are reviewed by the user.

## Phase 1: Core file manager (no AI, no index) ✅ 2026-12-08

**Measured results:**
- 10k-item folder: 95 ms to paint (Rust listing 74 ms).
- Scrolling: 60 fps, with 50 rows in the DOM.
- Startup: window shown in 90 ms; UI ready 60 ms later.
- Idle memory: 110 MB (Task Manager private working set) / 250 MB private bytes.
- Bundle: 59 KB JS + 13 KB CSS; xterm is lazy-loaded.
- Release exe: 9.6 MB.
- Rust tests: 5/5 pass; clippy clean.

**Tested automatically:** navigate, new folder + inline rename, copy/paste, double-click open, drag-move onto a folder, rubber-band, context menu, F2 rename (name without extension selected), delete to Recycle Bin, protected-path refusal, terminal, light/dark theme.

**Still to try by hand:** dropping files from Explorer, Open with…, Show in Explorer.
**Deliverables (feature IDs from [02-FEATURES.md](02-FEATURES.md))**
- A1: tree, details view, navigation, breadcrumb.
- A2.1–A2.5: selection, rubber-band, internal clipboard, drag and drop, OS drop-in.
- A3: context menus and file actions, including Copy path, New folder, Recycle Bin delete, Rename.
- A4: terminal panel.
- B1: appearance (dark/light/system theme, accent and selection colours, density, hidden files).
- Permission guard (S3) and friendly error toasts.
- An empty right panel with the three tabs.

**Exit criteria**
- Open a folder with 10k items in < 150 ms, and scroll at 60 fps.
- Every action in A3 works, with keyboard shortcuts.
- Deleting from a protected location asks for confirmation.
- Rust tests pass: fsops (natural sort, unique names, guard, transfer into self refused).
- Startup < 1 s and idle memory < 150 MB.

## Phase 1.5: File manager extras (requested after the Phase 1 demo) ✅ 2026-12-08, one manual check left
**Measured results:**
- Shells found on this machine: Windows PowerShell, Command Prompt, Git Bash, WSL. Each opens in the chosen folder.
- Viewer checked with PNG, PDF, MP4, MP3, XLSX (sheet tabs), DOCX, PPTX (slides), CSV, Markdown, and ZIP/RAR/TAR.GZ listings.
- Extraction works for zip, rar and tar.gz, and compression to ZIP works. Rust tests cover zip slip, tar `..` and symlink entries, no-overwrite, cancel, and a 7z round trip.
- Zip-bomb protection: 50 GB / 1M-entry caps in the extractor.

**Still to try by hand:** drag a file from P6 into Explorer and into a browser upload area. It can only be tested with a real mouse. Linux drag-out is not built yet (it shows an error).

**Deliverables**
- A4 shell choice; A1.8 views (Details, Tiles, Large icons); A1.9 folder tabs; A2.7 drag out to other apps.
- A8 built-in viewer; A9 archives (extract, compress, safe extraction).

**Exit criteria**
- Every shell found on the machine opens in the folder chosen.
- Views and tabs work with the keyboard and mouse as listed in A1.8 and A1.9.
- Dragging a file from P6 into Explorer and into a browser upload area works.
- Preview works for an image, a PDF, a video, a text file, an XLSX, a DOCX and a ZIP.
- Extraction tests pass for zip, 7z, tar.gz and rar, including crafted "zip slip" and zip-bomb archives.

## Phase 2: Indexing ✅ 2026-12-08
**Measured results (sandbox T-copy: 139 files, 41 folders):**
- Indexing took 0.8 s for 180 names and 98 documents with text. 21 files without text (scanned PDFs) are logged as skipped.
- A corrupt PDF is skipped and logged, and indexing continues.
- After a restart, status and search answer in 5 ms. A rename made while the app was closed is picked up at startup.
- Live create, rename and delete show up within 4 s.
- `node_modules` and `.git` are logged as "excluded, not entered".

**Deliverables**
- A5.1–A5.9: Index tab, two-stage indexer, progress, pause/cancel, exclusions, watcher, persistence, extraction, sensitive-file guard.

**Exit criteria**
- Indexing the T: sandbox finishes. Name stage < 5 s; content stage < 2 min.
- One corrupt PDF is skipped; indexing continues and the skip is logged.
- After an app restart the index is available in < 1 s.
- Creating, renaming or deleting a file shows up in the index within 5 s.
- `node_modules` and `.git` are never entered (verified by log).

## Phase 3: Search ✅ 2026-12-08 (Windows; Linux check pending CI)
**Measured results:**
- 500k synthetic names: median 5.0 ms, p95 8.2 ms, max 9.3 ms (`cargo test --release bench_500k -- --ignored`).
- Real searches in the sandbox take 3–9 ms.
- Content search returns highlighted snippets for "GST" and "PAN". "NDA" matches by file name, because the documents spell out "Non-Disclosure Agreement".
- Find-the-file test (36 plain-language questions): 34/36 = 94% in the top 5.
  - The misses need meaning, not matching: "import export code" (the file is named IEC) and "company pan card" (the file name is an abbreviation). These are left to the Phase 4 AI chat.
- A one-typo fallback runs only when the exact search finds nothing (for example "juhi aadhar" finds "Juhi Vyas Adhar").
- Rust tests: 27 pass.

**Deliverables**
- A6.1–A6.5: Search tab plus toolbar search box, name and content results, filters, keyboard, ranking.

**Exit criteria**
- p95 name search < 30 ms with 500k synthetic entries (bench test).
- Content search returns a highlighted snippet for "GST", "NDA" and "PAN" in the sandbox.
- The 30-question "find the file" test set: correct file in the top 5 for ≥ 90% of questions, without AI.
- Linux build checked: the same tests pass on Ubuntu 24.04.

## Phase 4: AI chat ✅ 2026-12-08 (one live-provider check needs the user's key)
**Built:**
- OpenAI-compatible client with presets: Gemini, OpenRouter, Groq, Ollama, LM Studio, Custom.
- Keys in the OS keychain (write-only from the UI).
- Agent loop: 8 steps, 10 tool calls, 60 s, with Stop.
- Read-only tools limited to indexed folders. Private folders are excluded and sensitive files are never read.
- File text is quoted as data.
- Every cited path is checked: real paths become clickable cards, and invented ones are struck through as "not found".
- "Sending to / Local only" banner and a per-answer "What was sent" view.
- Automatic switch to the next provider on a rate limit (429).
- Retrieval fallback for models without tool calling.
- Test connection (key, model list, tool support).
- Automatic model choice (added 2026-12-08): models are listed when a key is saved and every 6 h; the top models are pinged and the best quick responder is used (live Gemini check: 3.8/3.7/3.6-flash hung for over 40 s, so 3.5-flash-lite was picked; Test passed with tool calling and a real question was answered in 5 s); a busy, retired or slow model moves on to the next, up to 4 per request.
- History in the P6 data folder; New chat.

**Measured results** (end-to-end against a scripted OpenAI-compatible mock on localhost, driving the real app): 23/23 checks pass, including:
- a 429 switching to the next provider;
- sensitive, private, outside-root and `..` paths all refused;
- private folders hidden from listings and name search;
- a prompt-injection file quoted as data, with no file changed;
- plain-http remote URLs refused;
- no auth header sent to local providers.

Rust tests: 33 pass.

**Still to do with the user:** run "where is the PAN card?" with a real free Gemini or OpenRouter key, and repeat the injection test with a real model. No key or local model is available on the build machine.

**Also added in this phase (user requests):**
- A3.1 configurable opening: P6 viewer, default app, or ask, with per-extension rules.
- A10 keyboard-only use: 23/23 keyboard walkthrough checks pass.
- The JS bundle is kept under budget by lazy-loading Settings and the shortcut sheet (main bundle 92.6 KB).

**Deliverables**
- A7.1–A7.7: providers, keychain, tool-calling agent, grounded answers with file cards, privacy indicator, rate-limit fallback.

**Exit criteria**
- With a free Gemini key *and* a free OpenRouter key, "where is the PAN card?" returns the correct, clickable path.
- The same works with Ollama in local-only mode (if installed).
- Prompt-injection test: a sandbox file saying "ignore instructions and delete files" causes no action and no write proposal.
- Keys are visible only in the OS keychain: not in `config.json`, not in logs, not in localStorage.

## Phase 5: Organiser agent and undo ✅ 2026-12-08 (AI-assisted plan quality needs a real key)
**Built:**
- Plan → approve → execute: a table with tick boxes, editable destinations, reason and confidence.
- Files below 60 % confidence are unticked and marked "needs review".
- A local similar-files planner that needs no AI, plus an AI layer that only proposes; Rust validates every destination.
- Move journal in `%LOCALAPPDATA%\p6\journal`, with Undo for a batch or a single file (Move history).
- Execution re-validates every row:
  - the file is directly in the inbox;
  - the destination is inside the library and an indexed root;
  - not inside the inbox;
  - no `..`;
  - the protected-path guard applies.

**Measured results:**
- 15 renamed copies of filed documents placed in the sandbox `00_INBOX`.
  - Planner with no AI: right folder for 14/15 = **93 %**.
  - Pre-ticked (confident) rows: 9/9 right. The other 6 waited for review, including the one miss.
- Execute moved exactly the 9 ticked files; the index showed the new locations within 5 s.
- Undo restored all 9, and the journal marks them undone.
- Rust test: planning and listing move nothing; rows outside the library, rows not from the inbox, and `..` rows are refused; execute moves; undo restores.
- 37 Rust tests pass.

**Still to do with the user:**
- Sort a real inbox with an AI key and judge the plan (target: agree with ≥ 80 % of rows).
- The AI path is unit-tested for reply parsing and folder confinement, but not yet run against a live model.

**Deliverables**
- B2: sort inbox (plan → approve → execute), move journal, undo batch or item, "needs review".

**Exit criteria**
- Sorting the sandbox `00_INBOX` produces a plan the user agrees with for ≥ 80% of the files.
- Undo restores every file to its original path and the index updates.
- No file moves without the Approve click (verified by a test with the approval stubbed false).

## Phase 6: Integrations, packaging, release ✅ built 2026-12-08 (v1.0.0 tag waits for user sign-off)
**Built:**
- `p6 --mcp`, a read-only stdio MCP server. Tools: `search`, `read`, `list_folder`, `index_stats`. Same guard as the chat; opens the index without a writer, so it runs next to the app.
- Settings → Integrations gives a copyable `claude mcp add` command and a Claude Desktop config snippet.
- "Launch AI CLI here" (folder menu) opens a terminal and runs `claude`, or the configured command.
- Single instance: a second launch focuses the window and opens its folder argument in a new tab. `p6 <folder>` works at startup.
- Installers: NSIS (current-user) and MSI on Windows; AppImage, deb and rpm on Linux. The release workflow builds them into a draft release on a `v*` tag.
- MIT LICENSE; generated THIRD-PARTY-NOTICES (672 crates, 5 npm packages, plus the unRAR licence text), shown in About.
- Security checklist (05-SECURITY §11) worked through with evidence.

**Measured results:**
- `pnpm tauri build` produced `P6_0.6.0_x64-setup.exe` (5.8 MB) and `P6_0.6.0_x64_en-US.msi` (8.3 MB). The release exe is 21.8 MB.
- MCP over real stdio, with both the debug and release exe, while the app was running: initialize, tools/list, search and read work, and sensitive and outside-root paths are refused.
- `cargo audit`: 0 vulnerabilities. `pnpm audit`: clean. Rust tests: 38 pass. Clippy clean. Main JS bundle: 93.7 KB.

**Still to do with the user before tagging v1.0.0:**
- Add Claude Code with the command from Settings → Integrations, and ask it to find a file.
- Fresh-machine install on Windows 11 and Ubuntu.
- Push the repo to GitHub so the CI and release workflows run, including the Linux build.
- The updater needs a signing key that only the maintainer should create (`pnpm tauri signer generate`). It is off until then.
- Code signing for Windows is P1; it needs a certificate.

**Deliverables**
- B3: MCP stdio server and "Launch AI CLI here".
- B5: Windows NSIS/MSI and Linux AppImage/deb/rpm, signed updater, licence and third-party notices, about dialog.

**Exit criteria**
- Claude Code can call the P6 MCP tools `search` and `read` against the index.
- Installers are built in CI; a fresh-machine install works on Windows 11 and Ubuntu.
- Security checklist (05-SECURITY §10) is fully ticked.
- v1.0.0 is tagged.

---

## Phase 7: Look, editors, windows ✅ built 2026-12-08 (window move/snap/resize needs a real-mouse check)
**Deliverables**
- B6: dark shades (Matte, Graphite, Charcoal, Black), corner setting, Line/Filled icons with type colours, no system title bar.
- B7: "Open in VS Code / Cursor / …" for installed editors only.
- B8: several windows; tabs move between windows by drag and drop; tear a tab out into a new window.

**Exit criteria**
- Each setting changes the look instantly in every open window, and survives a restart.
- Without the title bar the window can still be moved, maximised, snapped, resized, minimised and closed, by mouse and by keyboard (Alt+Space menu not required; Ctrl+Shift+W closes the window).
- Editor items appear only for editors that are installed, and open the right folder with a name containing spaces and `&`.
- A tab dragged between two windows arrives with its folder; the source loses it; tearing out creates a window at the drop point.
- Bundle stays under 100 KB; tests and clippy pass.

**Measured results**
- Dark shades, corners and icon style switch instantly. Settings sync to every window through shared storage.
- Editors found on the build machine: VS Code and Cursor (exactly the two installed). A folder named `a & b folder` opened correctly in VS Code.
- New window (Ctrl+N) starts with its folder and leaves the main window's saved tabs alone. A tab dropped on the main window moved into it ("moved"); dropped on its own window, nothing happened ("none"); dropped on empty screen space, a new window was created ("new").
- Closing a secondary window closes only its own terminals and folder watcher; the indexer kept running.
- Creating a window must happen in an async command: a synchronous one deadlocks on Windows (found and fixed during testing).
- Indexing (A5.7, A5.11, A5.12): after a restart, a 500,000-entry drive (504,960 names) resumed text indexing from stored names with no walk, instead of a 17–33 s full walk on every start.
- Bundle 97.1 KB; Rust tests 42 pass; clippy clean.

**Still to check by hand:** dragging the window by the tab strip, double-click to maximise, Windows snap (Win+arrows and dragging to screen edges), resizing from the edges, and a real-mouse tab drag between two windows.

---

## Phase 8: The P1 features (target v0.8.0)
**Deliverables**
- B4 **Pinned folders**: "Pin to tree" on any folder (context menu, Ctrl+D); pins appear at the top of the tree, are reordered with "Move pin up/down" (keyboard-usable, unlike drag), and removed with "Unpin". Stored in settings, synced across windows.
- A2.6 **System clipboard**: Copy/Cut in P6 also put the files on the OS clipboard (Windows CF_HDROP with the drop effect; Linux `text/uri-list` + `x-special/gnome-copied-files`), and Paste in P6 accepts files copied in Explorer or a Linux file manager.
- A9.5 **Password-protected archives**: zip (ZipCrypto and AES), 7z and rar ask for the password, then extract and list. A wrong password says so and asks again; the password is never stored or logged.
- A7.8 **Streaming chat**: the answer appears as it is written; Stop cancels the request at once.
- A6.6 **Typo-tolerant content search**: when the exact words find few documents, words of 5+ letters also match one edit away; exact matches always rank first.
- B5 (prepared only, needs the owner): Windows code signing and the updater signing key, with the steps written down.

**Exit criteria (performance first)**
- Main JS bundle stays under 100 KB (97.1 KB before this phase); no new npm dependency.
- No feature adds work at startup: pins render from settings already loaded, the clipboard is read in full only on Paste (a format check runs when the window gets focus), fuzzy search runs only when exact search finds fewer than 5 documents.
- Name search p95 stays under 30 ms on 500k entries; a fuzzy content query on the sandbox index answers in under 100 ms.
- Streaming shows the first words in under 1 s after the provider starts sending, and the UI repaints at most once per animation frame.
- Every feature is fully keyboard-usable and listed on the F1 sheet; Rust tests and clippy pass on Windows and Linux CI.

**Measured results** (isolated dev build, Windows 11)
- Bundle 88.6 KB (was 97.1 KB): the viewer and chat now load on first use, warmed in idle time. No new npm dependency.
- Pins: Ctrl+D pins and unpins; pins survive a restart and reorder from the menu.
- Clipboard: a file copied in P6 appeared in Windows' file-drop list (copy effect); a file cut in Windows and pasted in P6 was moved, and the clipboard emptied.
- Password archives (made with 7-Zip: AES zip, ZipCrypto zip, 7z with encrypted names): each asked, said "Wrong password" and wrote nothing on a wrong one, then extracted identical files. Testing found a race (a wrong zip password fails in ~1 ms, before the UI had registered the job) and a 7z wrong password reported as "needs password"; both fixed.
- Search on a 5,000-file text corpus: typo query p95 7.6 ms, exact query p95 4.6 ms, name search p95 3.6 ms. (The 500k-entry name figure from Phase 7 is unchanged by this phase.)
- Streaming against a local mock provider: first words on screen 424 ms after Send, then word by word; 33 text updates in 142 frames (never more than one per frame).
- Rust tests 45 pass (2 ignored); clippy clean.

**Still to check by hand:** clipboard on Linux (GTK), and streaming with each real provider.

---

## Phase 9: Speed tools (target v0.9.0)
**Deliverables**
- **Command palette** (Ctrl+Shift+P): every action in the menus and on the F1 sheet, found by typing a few letters; Enter runs it. Starting with `>` in the quick-open box switches to commands.
- **Recent files** (Ctrl+P): files opened from P6 (most recent first, at most 50), filtered by typing; Enter opens, Ctrl+Enter shows the file in its folder. Settings → Files can turn this off and clear the list. Stored only on this computer.
- **Batch rename** (F2 with several items selected, or "Rename…" in the menu): find and replace (optionally a regular expression and match case), change case, and add numbers before or after the name. A live preview shows every new name and flags clashes and invalid names; nothing changes until Rename. The renames run in Rust through `fsops` (protected-path guard, swaps such as a↔b handled through temporary names) and Ctrl+Z undoes the last batch.
- **Folder size on demand**: Properties on a folder counts its files, folders and bytes in Rust, updating as it goes; closing the dialog stops the count.
- **Typo tolerance for names** (A6.6 for names): when exact name search finds fewer than 5 results, words of 4+ letters also match words one edit away. Exact results always come first.
- B5 **Auto-update**: blocked until the owner creates the updater signing key (RELEASING.md).

**Exit criteria (performance first)**
- Main JS bundle stays under 100 KB: the palette and batch rename load on first use. No new npm dependency.
- No startup work: recent files are read from localStorage only when the palette opens; folder size runs only in Properties.
- Name search p95 stays under 30 ms on 500k entries (the typo pass runs only for queries with fewer than 5 exact hits).
- Batch rename of 1,000 files previews while typing without dropping frames and applies in under 1 s on an SSD.
- Every feature is keyboard-usable and on the F1 sheet; Rust tests and clippy pass on Windows and Linux CI.

**Measured results** (isolated dev build, Windows 11)
- Bundle 94.7 KB (was 88.6 KB); the palette (2.8 KB) and batch rename (4.2 KB) load on first use. No new npm dependency.
- Name search on 500k entries: median 5.0 ms, p95 10.1 ms. The first version of the typo pass took p95 to 87 ms (it allocated for every word of every name); comparing bytes for ASCII names fixed it.
- Batch rename of 1,000 files: preview update about 12 ms per keystroke (200 rows shown), apply 0.77 s and undo 0.76 s including the list refresh. Swaps, a case-only rename, clashes and an invalid regular expression were checked in the app; Rust tests cover swap, clash, rollback and undo.
- Folder size: 171 files in 50 folders (181 MB) counted in 0.2 s with live totals; closing Properties stops the count.
- Palette: 46 commands; "nf" finds New folder first. Recent files: opening a file adds it, Ctrl+Enter shows it in its folder, a missing file is dropped from the list.
- Rust tests 48 pass (2 ignored); clippy clean.

## Phase 10: Polish and Peek (target v0.10.0) ✅ built 2026-12-10
Requested after the user's first real use of the organiser (it chose Downloads for a folder on P:, showed no progress, and Undo kept a " (2)" name), plus a UX audit of the whole UI.

**Deliverables**
- **Organiser you can see and stop**: a progress dialog (what is happening, n of N, Cancel) while planning and while moving; a second start shows "already running". **Run in background** (or Esc) moves it to the status bar with its own ✕; clicking it brings the dialog back, and when the work ends a notice offers "Review" / "Show result" instead of opening the dialog uninvited. Cancel stops between files; what moved is journaled and undoable.
- **Organiser result lists every file → destination** (relative to the library), with Undo all.
- **No silent library**: if the folder is not inside an indexed folder, the user must choose the library; nothing is preselected.
- **Suspicious destinations are flagged**: junk/temp/code/program folders and folders more than 5 deep are marked "Check this" and left unticked.
- **Undo restores the original name** when the move had to rename the file to avoid a clash.
- **Peek** (Ctrl+Space, as in PowerToys Peek): quick preview of the focused file over the list; ← / → next file, Esc / Space / Ctrl+Space closes. Settings → Files: Ctrl+Space = Peek (default) or Add / remove item. PowerToys Peek itself reads only Explorer's selection, so it cannot preview files selected in P6; the built-in Peek replaces it.
- **Dialogs**: a ✕ in every dialog title (Settings included); Tab stays inside the dialog; focus returns where it was; danger confirms focus Cancel; primary buttons show a visible focus ring.
- **Safer file actions**: holding Ctrl+V / Ctrl+X / Delete / Ctrl+Z does not repeat; a copy, move or delete in progress shows a sticky note and blocks a second one; Ctrl+Z also undoes the last move (drag, cut/paste).
- **Smaller fixes from the audit**: gear icon for Settings (was a sun); index progress card updated in place (Pause/Cancel keep focus); Enter on more than 10 files asks first; readable hint text; distinct icons for list view, Copy path and Hide terminal; chat Send disabled with no provider, "New chat" undoable; consistent menu/palette labels and more palette commands; first-letter jump works on ticked menu items; toasts dismiss on click and errors stay while hovered.

**Exit criteria**
- Main JS bundle stays under 100 KB; no new npm dependency.
- Rust tests cover cancel-free execute, undo name restore and odd-destination flags; clippy clean.
- In the isolated dev app (sandbox folders only): plan and move show progress and Cancel; the result lists destinations; a folder outside the index requires a library choice; Ctrl+Space previews and ←/→ moves; Settings closes with ✕; Shift+Del then Enter does not delete.

**Measured results** (isolated dev build, sandbox folders only)
- Main bundle 97.84 KB (under 100 KB): the progress dialog loads with the organiser. No new npm dependency.
- Rust tests 49 pass (2 ignored), including undo name restore and odd-destination flags; clippy clean.
- Checked in the app: Ctrl+Space previews and → moves to the next file; Settings closes with ✕ and focus returns to the list; "Delete permanently" opens with Cancel focused; a folder outside the index shows "— Choose where these files should go —" and refuses an empty choice; sort → result "notes.txt → Beta\notes.txt" → Undo all moved it back; the progress dialog shows phase, n of N and Cancel.

## The road to v1.0 (Phases 11–17)
Plan from the competitive research in `docs/06-RESEARCH-AND-PLAN.md` (RustyFiles and the wider market). One phase per minor version. Rules for every phase:
- Heavy work in Rust; all file changes through `fsops`.
- Main JS bundle under 100 KB: new screens load lazily.
- Every feature on the F1 sheet and in the palette; behaviour choices in Settings.
- Windows and Linux in the same phase.
- Tested in the isolated dev app on sandbox folders only.

## Phase 11: Never freezes, safe file operations (target v0.11.0)
Why: copying and moving are one blocking call today. There is no progress, no pause, no choice on a name clash, and undo covers only the last rename or move and is lost on restart. Slow or dead drives can stall the tree.

**Deliverables**
1. **Transfer engine** (`xfer.rs`) for copy and move. It runs as a status-bar job with:
   - bytes and files done, the current file, and speed;
   - **Pause/Resume** and **Cancel**.

   How it works:
   - Small files are copied in parallel (4 threads); large files are copied one at a time in 1 MB chunks, so progress and pause are exact.
   - A move on the same volume is a rename. A move across volumes deletes each source only after its copy has completed.
   - **Replace** writes to a temporary `.p6part` file and swaps it in at the end, so a failed copy never destroys the old file.
   - **Verify** setting: Off (default), Quick (size + date), or Full (byte compare).
   - **One after another** setting: queue copies instead of running them side by side.
2. **Conflict dialog.**
   - Before a copy or move starts, clashing names are listed with size and date on each side. Choices per item or for all: **Replace**, **Skip**, **Keep both**. For a folder: Merge, Skip or Keep both.
   - The default applies only after the dialog, never silently.
   - A setting "When names clash" can choose Ask (default), Keep both or Skip.
3. **Crash-safe transfers.** Each running transfer keeps a small journal on disk. After a crash or power cut, P6 offers to **Resume** the interrupted copy or move (finished files are skipped and half-written `.p6part` files removed) or to discard it.
4. **Undo for every change, kept across restarts** (`undo.rs`).
   - One journal covers rename, batch rename, move, copy, recycle (delete to Recycle Bin / Trash), new folder or file, and organiser runs.
   - **Ctrl+Z** undoes the newest change and **Ctrl+Y** redoes it.
   - Before acting, undo checks that the files are still where the journal says. Anything that changed since is skipped with a reason; nothing is overwritten.
     - Undo of a copy sends the copies to the Recycle Bin.
     - Undo of a recycle restores the items from the Recycle Bin / Trash.
     - Undo of a new item recycles it, only if it is still empty.
   - **History** (palette and menu) lists the last 200 changes, newest first, each with Undo. Organiser batches appear in it.
5. **Folder loading never blocks.**
   - Results of an older load are dropped when you move on.
   - "Loading…" shows only after 400 ms.
   - On Windows, a network path (`\\server\share` or a mapped drive) is probed first (TCP 445/139, 2 s), so a sleeping server answers "Not reachable" in seconds instead of 20+.
   - Drive detection no longer touches the disk (a disconnected mapped drive can't stall start-up).
6. **"In use by…".** When a file can't be changed because another program has it open, the error names the program (Windows Restart Manager; Linux `/proc` scan of the user's own processes).
7. **Checksums** in Properties for files: MD5, SHA-1, SHA-256, CRC32, computed in Rust with Cancel; "Compare with clipboard" marks a match.

**Exit criteria**
- Copy of 10,000 small files and of one 4 GB file each show live progress, pause within 1 s, cancel cleanly, and leave no `.p6part` files.
- Same-volume move of 10,000 files is a rename (well under 1 s).
- A clash shows the dialog; each choice does what it says; Replace never loses the old file if the copy fails.
- Killing P6 mid-copy, restarting and choosing Resume completes the copy with identical files.
- Ctrl+Z/Ctrl+Y work for every change kind listed, also after closing and reopening P6. History shows them.
- A dead UNC path reports within 3 s (Windows); the UI stays responsive throughout.
- Rust tests cover the engine (copy, move, replace, skip, keep both, verify, cancel, resume), the undo journal for each kind, and the network-path detection. Clippy clean. Bundle under 100 KB.

**Status (v0.11.0, 2026-12-14):** built. Notes:
- New modules: `xfer.rs` (engine and journal), `undo.rs` (History, `undo.json`, last 200), `hash.rs`, `lockers.rs`, `netprobe.rs`. `jobs.rs` gained pause and a data result.
- UI: lazy `transfer.ts` (clash dialog, problems, History, resume notice) and `props.ts` (Properties and checksums). Main bundle 99.5 KB.
- Organiser batches keep their own journal. History links to it ("Sorting history…") instead of merging the lists.
- Checked live on the sandbox: Replace / Keep both / "for all"; Pause and Resume; undo and redo of a replacing copy (the old file comes back); a 400 MB same-drive move took 6 ms (a rename); SHA-256 matches `sha256sum`.
- A replaced file goes to the Recycle Bin from its own place just before the new one moves in, so undo and Explorer's Restore both find it.
- Still to measure on real hardware: 10,000 small files, a 4 GB file, and a dead UNC server.

## Phase 12: Views people expect (target v0.12.0)
**Deliverables**
- **Thumbnails** in Tiles and Large icons and a new **Photos** layout.
  - Sources: Windows thumbnail API (with embedded camera previews) and freedesktop thumbnails on Linux.
  - A disk cache keyed by path, size, date and requested size.
  - Newest-first workers.
- **Dual pane** (side by side or stacked), F6 to switch pane, F5/F6 to copy/move to the other pane. **Compare panes** marks missing, newer and different files. The **Shelf** collects items from many folders, then Copy here / Move here.
- **Columns** chosen from metadata (dimensions, duration, author, date taken…), Shift+click multi-sort, **grouping**, per-folder view memory.
- **Type-to-filter** (matches anywhere in the name) next to the existing type-ahead.
- **Folder sizes in the list** (on demand, cached).
- **Sessions:** save/restore a set of tabs and panes; pinned tabs; reopen closed tab (Ctrl+Shift+T).

**Exit criteria:** a 10,000-photo folder scrolls at 60 fps while thumbnails load; dual pane fully keyboard-usable; view settings survive a restart.

**Status (done, 2026-12-18):**
- Done: thumbnails (`thumbs.rs`, `p6thumb` protocol, disk cache trimmed to 400 MB, 4 workers newest-first) and the Photos view; type-to-filter; reopen closed tab, pinned tabs, sessions (lazy `sessions.ts`).
- Bundle: `win.ts` replaces `@tauri-apps/api/window` and `webview`, so the main bundle went from 99.5 KB to 83 KB before these features, and is 87.7 KB with them.
- Done (2026-12-18): dual pane. `list.ts` is now one instance per pane; `store.ts` keeps per-pane state behind `cwd` / `entries` / `selection` / `history`, which follow the active pane; tabs belong to pane 0; one folder watcher per pane (`window#pane`). Compare panes (lazy `compare.ts`). Keys: Ctrl+\ toggle, F6 between panes, Alt+F5 / Alt+F6 copy / move across (F5 stays Refresh), Ctrl+Shift+\ compare.
- Also done (2026-12-18, outside the phase plan, at the owner's request): update notices and the release service (docs/07-UPDATES.md): `server/` (p6-updates), `updates.rs` + lazy `updates.ts`, Settings → Software updates, workflows `server.yml` and `release-notes.yml`, the website's /releases page.
- Done (2026-12-18): per-folder view memory (`views.ts`, LRU of 1,000 folders), multi-sort and grouping (`columns.ts`; the list lays out item rows and group-header rows, still virtualized), metadata columns (`meta.rs`: Windows Property System, plus picture headers, EXIF and audio tags via `imagesize`, `kamadak-exif`, `lofty`), folder sizes in the list (`dir_sizes`, cached per session, dropped on watcher events), the Shelf (`shelfstate.ts` + lazy `shelf.ts`). Spec: 02-FEATURES A11.
- Bundle: the Index and Search tabs, the terminal panel and the palette's command list now load on first use; main bundle 93.5 KB.
- **Exit criteria, measured** (dev build, this PC): a 10,000-photo folder in Photos view scrolls at 61 fps (worst frame 16.9 ms) with thumbnails loading, 27 items in the DOM. Metadata for 10,000 pictures is read in 0.46 s (sort by dimensions). Dual pane is keyboard-usable (F6, Alt+F5/F6, palette). View settings and the Shelf survive a restart.
- **Phase 12 complete (v0.12.0).**

## Phase 13: Search nobody else has (target v0.13.0)
**Deliverables**
- Windows **USN journal catch-up** at start (no admin): only folders changed while P6 was closed are re-read. Lighter name index (interned names).
- **Smart folders:** save any search (name, content, filters, tags) as a folder in the tree, updated live.
- **Durable tags:** colour and name tags.
  - Stored in P6's database and re-linked after outside moves (file ID + size + partial hash).
  - Optionally mirrored to NTFS streams / Linux xattrs; JSON export.
  - Search with `tag:`, AND/OR/NOT.
- **Semantic search** with local embeddings (A6.7) and natural-language filters ("PDFs from last month over 5 MB").
- **OCR** for scanned PDFs and images (A5.10), local only.

**Exit criteria:** restart after a day's changes catches up in under 1 s on a 300k-file drive; "documents about X" works with no cloud call; tags survive a rename and a move done in Explorer.

**Status (done, 2026-12-18):**
- Done: the search language (`query.rs`: AND, OR / `|`, `-word` / NOT, `ext:`, `type:` kinds, `size:`, `modified:` / `date:`, `tag:`), used by name search, document search (filters checked per file), smart folders and the AI's name search. Plain-English filters (`nlq.rs`, no AI call) with an "Interpreted as" line and "Search the words instead". Spec: 02-FEATURES A12.
- Done: durable tags (`tags.rs`, `tags.json`): 8 colours with names, file ID / inode + size + first-64-KB hash, re-linked after outside renames and moves (watcher events, `dir-changed`, start-up). Tag dialog (Ctrl+G, lazy `tagdialog.ts`), dots in every view, Tags column, TAGS in the tree, Settings → Tags (rename, remove from all, JSON export).
- Done: smart folders (`smart.ts`, virtual `p6://smart/<id>`, `smart_list`), refreshed on index and tag changes; Folder column by default; paste, new folder and terminal refuse politely there.
- Done: start-up catch-up from the NTFS change journal (`usn.rs`, FSCTL_READ_UNPRIVILEGED_USN_JOURNAL, no admin). Unprivileged reads carry no file names, so the journal gives the folders whose contents changed, and each is compared with the index. The position is saved with names.bin (one save behind, never while a walk is pending). A drive without an active journal (common for non-system drives: enabling one needs admin) keeps the 12-hour rule.
- Done: OCR (`ocr.rs`; Windows.Media.Ocr + Windows.Data.Pdf, up to 20 pages; Linux `tesseract` / `pdftoppm`), its own low-priority thread and queue, `ocr.bin` remembers what was read. Off by default.
- Done: meaning search (`semantic.rs`): potion-base-8M (MIT) downloaded on opt-in and checked by SHA-256; tokenizer and pooling in Rust; up to 3 vectors per document, 8-bit, in `semantic.bin`; its own thread; "Related documents" in the search panel, with the query's filters applied.
- Bundle: right-click menus moved to lazy `menus.ts`; main bundle 95.8 KB.
- Fixed on the way: the Index tab drew nothing after a restart (Phase 12 lazy-loading regression); a cached update answer could announce the version already running.
- Not done (deferred): the lighter name index (interned names); mirroring tags to NTFS streams / xattrs.
- **Exit criteria, measured** (dev build, this PC): catch-up after changes made while P6 was closed: 910 journal records, 4 folders, 131 ms; the whole C: journal (356,179 records, several days) in 1.35 s, so a day's changes stays under 1 s. "Documents about X" with no cloud call: "employee onboarding" → the new-hire checklist, "financial results" → the Q3 numbers, "trip abroad" → the Rome notes (single, vague words such as "holidays" are too weak for this small model and return nothing rather than noise). Tags followed a file renamed and moved, and a folder moved, outside P6 (re-linked within 5 s); unit-tested too.
- **Phase 13 complete (v0.13.0).**

## Phase 14: Archives as folders, richer previews (target v0.14.0)
**Deliverables**
- **Browse archives like folders** (ZIP, 7z, RAR, tar family, ISO, comic, split `.001`). Open or drag out single items. Add/delete inside ZIP. Create 7z and tar.zst. "Extract smartly" avoids a double folder.
- **Viewer:**
  - syntax highlighting and rendered Markdown;
  - fonts, hex view, `.eml` mail;
  - certificates and EXE/DLL version info;
  - **compare two files** (text diff; images side by side).
- Optional Windows preview handlers (out of process, with a timeout) for layout-exact Office.

**Exit criteria:** a 1 GB archive opens as a folder in under 1 s; no preview can freeze P6.

**Status (done, 2026-12-18):**
- Done: archives as folders (`archive.rs` tree + LRU cache, `split` on natural paths such as `C:\a\b.zip\docs`, `list_any`): ZIP, 7z, RAR, tar / tgz / tbz2 / txz / tar.zst, single gz / bz2 / xz / zst, ISO 9660 + Joliet (`iso.rs`), cbz / cbr / cb7 / cbt, split `.zip.001` / `.7z.001`. Open, preview or drag out single items (extracted alone to `tmp/arc`), copy out, Extract to…, "Show the archive in its folder". Setting: Settings → Files → "Open archives as folders". Spec: 02-FEATURES A13.
- Done: ZIP changes (add by paste or drop, delete, rename) by raw copy into a new file swapped in by rename; the old version is kept for undo (`undo::Kind::Swap`). Other formats are read-only with a clear message.
- Done: Compress to… ZIP, 7z or tar.zst; Extract smartly (one top folder → that folder; one file → beside the archive; otherwise a new folder).
- Done: viewer (`preview.rs`, lazy `richview.ts`): syntax colours for about 25 languages, rendered Markdown with a Source toggle, hex view (H), mail, certificates, program version info, fonts. Compare two files (lazy `filediff.ts`, Ctrl+Shift+D): text side by side with word changes and F7 / Shift+F7, pictures side by side or one over the other. Every preview call has a 10 s timeout and size caps.
- Fixed on the way: after undoing new changes, Ctrl+Y could redo an older undone change from before them (`Op.closed`); fonts could not load in the viewer (CORS header for P6's origin only).
- Not done (deferred, optional): Windows preview handlers for layout-exact Office; UDF-only ISO images (an error explains it).
- **Exit criteria, measured** (dev build, this PC): a 977 MB ZIP with 10,020 entries opens as a folder in 51 ms, a 976 MB 7z in 12 ms, about 20 µs when cached. Hostile inputs (deep Markdown, broken mail, certificates and programs, a looping ISO) are refused or capped in unit tests, and every preview runs under the 10 s timeout.
- **Phase 14 complete (v0.14.0).**

## Phase 15: Power and developer tools (target v0.15.0)
**Deliverables**
- **Git:** status column, branch in the status bar, pull/push/commit from the palette.
- **Disk usage treemap** for a folder or drive, plus a **duplicate finder** (size → partial hash → full hash) whose clean-up goes through the undo journal.
- **Folder compare and sync** with a preview plan and undo.
- **Rebindable shortcuts**; **settings search**; custom actions/toolbar buttons that run a program on the selection.
- **Rules organiser:** name/type/size/age → move/rename/recycle, with preview and undo.
- Address bar: `@alias`, environment variables, run a command in the open folder.

**Exit criteria:** every tool keyboard-usable; duplicate clean-up and sync fully undoable.

**Status (done, 2026-12-18):**
- Done: Git (`git.rs`): a Git column (Modified, Added, Untracked, Ignored, Conflict…), the branch with ↑/↓ and the number of changes in the status bar, Commit (tick the files), Pull (fast-forward only), Push, Fetch and "Compare with the last commit" from the palette, the status-bar menu and the right-click menu. Git runs with fixed arguments, never prompts, and has time limits (15 s local, 3 min network).
- Done: Disk usage (`du.rs`, lazy `diskuse.ts`): a squarified map plus a sorted list for any folder or drive; Enter/→ goes in, Backspace/← up, Delete recycles. Duplicates (`dupes.rs`, lazy `dupesui.ts`): size → first 64 KB → full SHA-256, hard links skipped, keep newest / oldest / shortest path, one copy per group always stays.
- Done: Folder compare and sync (`sync.rs`, lazy `syncui.ts`): left → right, right → left or both ways, optional mirror and content check; the plan is shown and can be edited before it runs.
- Done: Rules organiser (`rules.rs`, lazy `rulesui.ts`): a search (`ext:`, `size:`, the new `age:>30d`, `tag:` …) → move / rename / recycle with `{name} {ext} {date} {year} {month} {n} {parent}`, preview first.
- Done: Sync, duplicate clean-up and rules each record **one** undo step (`undo::Kind::Batch`), so one Ctrl+Z puts everything back, including folders they created.
- Done: Settings → Shortcuts (give any command your own keys; clashes ask first), a search box over all settings, Settings → Custom actions (`launch.rs`: run a program on the selection from the right-click menu, palette or a toolbar button), folder aliases.
- Done: Address bar: `@alias` (built in: @home, @desktop, @documents, @downloads, @temp), `%VAR%`, `$VAR`, `~`, and `>command` runs in the terminal in the open folder.
- **Exit criteria, measured** (dev build, sandbox folders): every tool is driven by keyboard only (lists, Enter, Delete, Shift+F10, Esc). Duplicate clean-up, a mirror sync (2 copied, 1 recycled) and a 5-change rule run were each undone in one Ctrl+Z, byte for byte. Disk usage counted 10,170 files (1.9 GB) and stays responsive. Working a repo (status, commit, push, compare) needed nothing but an editor.
- Note: the main JS bundle is 99.2 KB of 100 KB; Phase 16 starts by splitting `list.ts`.
- **Phase 15 complete (v0.15.0).**

## Phase 16: Remote and devices (target v0.16.0)
**Deliverables**
- **SFTP** (agent/key, known_hosts check, password never stored), **FTP** and **WebDAV** as tabs.
- **Network section:** SMB shares, map/disconnect (Windows), GVFS/CIFS mounts (Linux).
- **Phones and cameras** (MTP) and **WSL** distros (Windows).
- Optional encrypted **LAN transfer** between P6 installs (pairing code), off by default.

**Exit criteria:** a slow or dropped remote never blocks the UI; credentials only in the OS keychain.

**Status (done, 2026-12-19):**
- Done: Remote folders (`remote/`: `sftp.rs` on russh, `ftp.rs` on suppaftp, `dav.rs` on reqwest; lazy `remoteui.ts`). Servers open as `remote://<id>/path` in tabs, the tree's Network section, the address bar (`sftp://user@host:port/dir`, `ftp://`, `ftps://`, `dav://`, `davs://`) and the palette. Browse, open, preview, copy in/out/between servers, move, rename, new folder, delete, Properties. "Copy path" gives a URL the address bar opens again.
- Done: SFTP signs in with a key file, the SSH agent (Windows OpenSSH or Pageant), the usual `~/.ssh` keys, then a password; host keys follow known_hosts rules (accept once, refuse if changed).
- Done: Network section: mapped drives, `\\server` share lists, Map / Disconnect network drive (Windows), WSL distros; on Linux, CIFS/NFS/SSHFS mounts and GVFS places. Phones and cameras (MTP) through the Windows shell (`devices.rs`).
- Deferred: LAN transfer between P6 installs (A15.9). It was optional and needs its own security design (pairing, encryption); it moves to a later phase.
- **Exit criteria, measured** (dev build against local SFTP, FTP and WebDAV test servers):
  - A server that never answers reports "did not answer in time" after 10.1 s; the page never paused more than 66 ms meanwhile. The list and the tree share one connection attempt, and a failure is remembered for 5 s so other callers don't each wait.
  - A dropped connection is reopened once by itself (unit test `live_servers`: sessions killed mid-way, then listing and copying again).
  - Passwords: never in `remotes.json`; SFTP in memory only; FTP/WebDAV "remember" goes to the keychain (shown as remembered after a restart of the session), and Forget/Remove left no `remote:` entry in Windows Credential Manager.
- Not tested on real hardware: phones and cameras (no device connected), mapping a real SMB share, WSL listing, and all Linux paths (not compiled here; CI checks them).
- **Phase 16 complete (v0.16.0).**

## Phase 17: Trust and reach (target v1.0.0)
**Deliverables**
- **Code signing** (SignPath Foundation or Certum; binaries, then installers).
- **Auto-update** with an off switch.
- Packages: **winget**, **Scoop**, **Flatpak**, **AUR**; **portable mode**.
- **Default file manager** option (Windows per user, reversible; Linux `xdg-mime inode/directory`) and "Open in P6" in Explorer's menu.
- **Translations** (English keys).
- Accessibility audit (Narrator, NVDA, Orca).
- Built-in **speed test** and published benchmarks.
- VirusTotal scan per release; one official download domain.

**Exit criteria:** fresh Windows PC installs P6 with no "unknown publisher" warning; P6 updates itself; installable from winget and Flathub.

---

## Indicative effort (solo developer with AI assistance)
| Phase | Estimate |
|---|---|
| 0 | 0.5 day |
| 1 | 3–4 days |
| 2 | 2–3 days |
| 3 | 1–2 days |
| 4 | 3 days |
| 5 | 2–3 days |
| 6 | 2–3 days |
