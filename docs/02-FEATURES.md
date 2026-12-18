# P6 Features

Priority:
- **P0**: must ship in v1.0
- **P1**: should ship in v1.0
- **P2**: later

The *Phase* column refers to [04-ROADMAP.md](04-ROADMAP.md).

## Layout

```
┌───────────────────────────────────────────────────────────────────────────┐
│ ◀ ▶ ↑ ⟳   T:\ › 01_Company-Legal › Registration-Certificates        ⚙   │  toolbar + breadcrumb
├─────────────┬────────────────────────────────────────┬────────────────────┤
│ TREE        │ Name                 Modified     Size │ [Index][Search][Chat]
│ ▾ T:\       │ 📄 GST Certificate   12-03-24   220 KB │                    │
│  ▸ 00_INBOX │ 📄 PAN Card.pdf      02-01-23    88 KB │  right panel       │
│  ▾ 01_Comp… │ 📁 _old              …                 │  (one tab at a     │
│ ▸ P:\       │                                        │   time)            │
├─────────────┴────────────────────────────────────────┴────────────────────┤
│ TERMINAL  PS T:\01_Company-Legal>                                  (toggle)│
├───────────────────────────────────────────────────────────────────────────┤
│ 3 items · 1 selected · 220 KB         Index ✓ 14,611 files       Gemini ● │  status bar
└───────────────────────────────────────────────────────────────────────────┘
```

---

## A. Key features

### A1. Tree + folder view (P0, Phase 1)
| # | Feature | Acceptance criteria |
|---|---|---|
| A1.1 | Left **tree**: places (Home, Desktop, Documents, Downloads), drives and mounts, then lazy-loaded folders | Expanding a folder loads only its direct subfolders. A 1,000-folder level renders in < 50 ms. |
| A1.2 | Clicking a **folder** in the tree opens it in the centre view | Single click opens it. The arrow only expands or collapses. |
| A1.3 | Clicking a **file** in the tree opens it in its default app | Uses the OS default handler (ShellExecute on Windows, xdg-open on Linux). |
| A1.4 | Centre **details view**: Name, Modified, Type, Size (more columns: A11.4); sort by any column (several: A11.2); folders first; natural sort (file2 < file10) | Virtual scrolling: only visible rows exist in the DOM. 100k-item folders scroll smoothly. |
| A1.5 | Double-clicking a folder enters it; double-clicking a file opens it | Enter key does the same. |
| A1.6 | Back, forward, up, refresh; editable breadcrumb (click a segment, or type or paste a path) | Alt+← / Alt+→ / Alt+↑ / F5; Ctrl+L focuses the path. |
| A1.7 | The tree follows the current folder: it reveals and highlights it | — |
| A1.8 | **Views**: Details, Tiles (icon with name, type and size) and Large icons; switch from the View button, Ctrl+mouse wheel, or Ctrl+Shift+6 / 7 / 2 | All three are virtualized. Rubber-band, keyboard, rename and drag work in every view. |
| A1.9 | **Folder tabs** like Windows 11: each tab keeps its folder, back/forward history, selection and scroll | Ctrl+T new, Ctrl+W close, Ctrl+Tab / Ctrl+Shift+Tab cycle, Ctrl+1..9 jump, middle-click a folder opens it in a background tab, middle-click a tab closes it, drag tabs to reorder, drop files on a tab to move them there. Tabs are restored on restart. |

### A2. Selection, clipboard, drag and drop (P0, Phase 1)
| # | Feature | Acceptance criteria |
|---|---|---|
| A2.1 | Click, Ctrl+click, Shift+click, Ctrl+A, Esc | Same as Windows Explorer. |
| A2.2 | **Rubber-band (click-and-drag) selection** on empty space | Ctrl adds to the selection. Auto-scrolls at the edges. |
| A2.3 | **Copy, cut, paste** (Ctrl+C/X/V) inside P6, including between folders | Name clashes become "name (2).ext". Cutting and pasting into the same folder does nothing. |
| A2.4 | **Drag and drop** items onto a folder (in the list or in the tree) to move them; hold Ctrl to copy | The drop target is highlighted. A folder can't be dropped into itself. |
| A2.5 | Drop files from the OS (Explorer, Desktop) into P6 to copy them into the current folder | Uses the Tauri native drop event. |
| A2.7 | **Drag files out of P6 into other apps** (Explorer, Desktop, mail, chat apps, browser upload areas) | Windows: the Shell's own drag loop (same data as Explorer). Moves out of protected locations are refused. Linux: at the Phase 3 Linux gate. |
| A2.6 | **Copy and paste with the OS clipboard** (copy in P6, paste in Explorer, and the reverse) | Phase 8. Windows: CF_HDROP plus "Preferred DropEffect" (copy or move). Linux: `x-special/gnome-copied-files`, `text/uri-list` and plain paths. On Paste the system clipboard wins, as in Explorer. A cut of protected paths becomes a copy. |

### A3. Context menu and file actions (P0, Phase 1)
Right-click on a file or folder (or Shift+F10 / the Menu key):
- Open: folders open in place. Files open the configured way (A3.1).
- **Open in P6** (Space): built-in viewer, see A8
- Open in default app
- Open with… (Windows: the system "choose an app" dialog)
- Open in new tab (folders)
- Open in Terminal
- **Extract here / Extract to…** (archives), **Compress to ZIP**, see A9
- Cut / Copy / Paste
- Rename (F2)
- Delete (Del → Recycle Bin / Trash; Shift+Del → permanent, with confirmation)
- **Copy path** (Ctrl+Shift+C)
- Copy name
- Reveal in system file manager
- Index this folder
- Properties

Right-click on empty space:
- New folder (Ctrl+Shift+N)
- New text file
- Paste
- Open in Terminal
- Refresh
- Index this folder

### A4. Terminal (P0, Phase 1)
- A bottom panel with a real shell, opened in the current folder. Toggle with Ctrl+\`.
- "Open in Terminal" starts a new terminal in the chosen folder. Several tabs are allowed.
- **Shell choice**: P6 detects installed shells (Windows: PowerShell 7, Windows PowerShell, Command Prompt, Git Bash, WSL; Linux: bash, zsh, fish, sh). The ⌄ button opens any of them; Settings → Terminal sets the default. The UI sends only a shell id; the program path is resolved in Rust from that fixed list.

**A3.1 How files open (configurable).** Double-click, Enter, the tree, search results and chat file cards all use one rule set, chosen in Settings → Opening files:
- Files P6 can show (A8) open **in P6** by default, or in the default app.
- Other files **ask** by default ("Open in default app", "Choose app…", and "Always do this for .ext files"), or open in the default app.
- Per-extension rules (Open in P6 / Default app / Ask every time) take precedence over both settings.

### A10. Keyboard-only use (P0)
Everything works without a mouse, and the shortcut sheet opens with F1 (or Ctrl+/).
| # | Feature | Acceptance criteria |
|---|---|---|
| A10.1 | F6 / Shift+F6 cycle the panes (tree, files, right panel, terminal); Alt+1/2/3 open Index, Search and Chat; Esc returns to the file list | Verified by the keyboard walkthrough test (real key events, no mouse). |
| A10.2 | Context menus from the keyboard (Shift+F10, Menu key); arrows, Home/End and first letters inside menus; focus returns where it was | — |
| A10.3 | Address bar with Alt+D or Ctrl+L; tree with arrows, Home/End, →/← to expand or collapse; type-ahead in the list | — |
| A10.4 | Every dialog opens with focus on a button, and Esc cancels | — |
| A10.5 | Focus rings appear for keyboard navigation only (:focus-visible) | — |

### A11. Views, columns, folder sizes and the Shelf (P1, Phase 12)
| # | Feature | Acceptance criteria |
|---|---|---|
| A11.1 | **Per-folder view memory**: each folder keeps its own layout, sort, grouping and Details columns | Changing any of them in a folder saves them for that folder only; folders never changed use the default. View menu: "Make this the default view", "Reset this folder's view". Settings → Files → "Remember the view of each folder" (on by default; off = one view everywhere). Up to 1,000 folders are remembered (least recently used dropped). Survives a restart. Each pane follows its own folder's view. |
| A11.2 | **Multi-sort**: click a column header to sort by it (again to reverse); Shift+click adds it as the next key (again: reverse, third time: remove) | Up to 3 keys, shown as ▲1 ▼2. Folders stay first. Palette: "Sort by …", "Then sort by …", "Reverse sort". |
| A11.3 | **Grouping**: none, Type, Kind (Folders, Pictures, Videos, Music, Documents, Archives, Code, Other), Date modified (Today, Yesterday, Earlier this week, Last week, Earlier this month, Last month, Earlier this year, Older), Size (Empty, Tiny < 16 KB, Small < 1 MB, Medium < 128 MB, Large < 1 GB, Huge), Name (first letter) | Works in every layout and stays virtualized: a group starts on a new row under a header with its name and count. Clicking a header (or Enter on it) selects the group. Arrow keys, Page Up/Down, Shift-selection and the rubber band cross groups. Group order follows the sort when the sort key is the grouping key. |
| A11.4 | **Columns** in Details, chosen by right-clicking the header (or "Columns…" in the palette / View menu): Date modified, Type, Size, Date created, Dimensions, Duration, Date taken, Authors / Artist, Title, Album, Camera | Name is always shown. Metadata is read in Rust only for the rows on screen (or for the whole folder when sorting or grouping by it), cached by path, size and date. Windows: the Windows Property System (the same values as Explorer). Linux, and as a fallback: picture dimensions from the file header, EXIF date taken and camera, audio tags (duration, artist, title, album). Unknown values stay blank and sort last. |
| A11.5 | **Folder sizes in the list**: "Calculate folder sizes" (View menu, folder background menu, palette, Ctrl+Shift+B) counts every subfolder in Rust, in parallel | Sizes appear as each folder finishes ("Counting…" before). Moving to another folder stops the count. Cached for the session; a change P6 makes inside a folder, or one its watcher reports, drops that folder's entry. Settings → Files → "Folder sizes in the list": "When I ask" (default) or "Always, on local drives". Sorting by size uses the counted sizes (folders still first). |
| A11.6 | **Shelf**: collect files and folders from many places, then Copy here / Move here into the active pane's folder | "Add to Shelf" (context menu, Ctrl+Shift+S, or drop onto the Shelf button). The status-bar Shelf button (Ctrl+Alt+S) shows the count and opens the Shelf: name and folder of each item, Remove (Del), Show in folder, Clear. Copy/Move go through the transfer engine (conflict dialog, undo); moved items leave the Shelf. The Shelf survives a restart; items that no longer exist are marked and skipped. Fully keyboard-usable. |

### A8. Built-in viewer (P0, Phase 1.5)
| # | Feature | Acceptance criteria |
|---|---|---|
| A8.1 | **Preview / Peek** a file inside P6 (Space, Ctrl+Space as in PowerToys Peek, context menu, or the Preview button); ←/→ move to the previous/next file; Esc closes. Settings → Files can give Ctrl+Space back to "add / remove item" | Opens in < 300 ms for files < 20 MB. |
| A8.2 | Images (png, jpg, gif, webp, bmp, svg, ico, avif), zoom to fit / 100 % | SVG is shown as an image (scripts never run). |
| A8.3 | PDF | Windows: the WebView's built-in PDF viewer. Linux: extracted text until the Phase 3 Linux gate. |
| A8.4 | Audio and video (mp3, wav, ogg, flac, m4a, mp4, webm, mkv*) with seeking | Served with HTTP range support. *Codec support depends on the OS. |
| A8.5 | Text and code (any UTF-8 text up to 5 MB), CSV/TSV as a table | Binary files are detected and not shown as text. |
| A8.6 | Office documents: XLSX/XLS/ODS as sheet tables; DOCX/ODT/PPTX as readable text (paragraphs, slides) | Layout-exact Office rendering (Windows preview handlers) is P2. |
| A8.7 | Archives: list the contents (name, size, date) | Phase 14: archives open as folders (A13.1). |
| A8.8 | Files are served to the viewer only through one-time tokens from Rust; the viewer has no general file access | See S7. |

### A9. Archives (P0, Phase 1.5)
| # | Feature | Acceptance criteria |
|---|---|---|
| A9.1 | **Extract here** (into a new folder named after the archive) and **Extract to…** (choose a folder) | Formats: zip, 7z, rar, tar, tar.gz/tgz, tar.bz2, tar.xz, gz. |
| A9.2 | **Compress to ZIP** for any selection | Name clashes become "name (2).zip". |
| A9.3 | Progress in the status bar, with Cancel | Large archives never block the UI. |
| A9.4 | **Safe extraction**: entries with absolute paths, `..`, or drive prefixes are skipped ("zip slip"); symlinks are not created; total size and file count are capped (zip-bomb guard); nothing is overwritten | Unit-tested with crafted archives. |
| A9.5 | **Password-protected archives** ask for the password (zip ZipCrypto and AES, 7z including encrypted names, rar) | Phase 8. A wrong password says so and asks again, and writes nothing. The password is kept only in memory for that one extraction: never stored or logged. |

### A5. Indexing: right panel, tab 1 (P0, Phase 2)
| # | Feature | Acceptance criteria |
|---|---|---|
| A5.1 | **Index this folder** from the context menu, the Index tab, or the toolbar | The folder is added to "Indexed folders" and indexing starts immediately. |
| A5.2 | Two-stage index: **names** first (seconds), then **contents** (background) | Name search works as soon as stage 1 finishes. |
| A5.3 | Live progress: phase, files done / total, current file, speed. Pause, resume, cancel. | — |
| A5.4 | List of indexed folders with file count, size, last update; Re-index and Remove buttons | — |
| A5.5 | **Exclusions**: built-in (node_modules, .git, build output, system folders) plus user patterns | Excluded folders are never entered during the scan. |
| A5.6 | **Live updates**: file-system watcher keeps both indexes current | Create, rename, move or delete shows up in search within 5 s. |
| A5.7 | The index persists on disk and the app reopens with it instantly | Startup does not walk a root checked in the last 12 hours (the live watcher kept it current). Interrupted text indexing resumes from the stored names, with no disk walk. Only stale or never-finished roots are walked again. |
| A5.11 | **Incremental**: Re-index reads only files that are new or changed | Each file's modified time is stored; unchanged files are skipped, and deleted ones are dropped from the index. |
| A5.12 | **Covered folders**: a folder inside an indexed root (e.g. `P:\Docs` when `P:\` is indexed) is never indexed twice | The menu and the Index tab say "Re-index this folder", which refreshes only that subtree. Adding a parent of indexed roots replaces them. |
| A5.8 | Content extracted from PDF, DOCX, XLSX/XLS/ODS, PPTX, ODT/ODP, and text and code files. Every file is searchable by **name**. | A broken file is skipped and logged and never stops indexing. |
| A5.9 | **Sensitive-file guard**: `.env`, keys, certificates, password databases and similar are indexed by name only, never by content | See the security document, section S5. |
| A5.10 | OCR for scanned PDFs and images | P2, using a local engine only. |

### A6. Search: right panel, tab 2, plus the global box (P0, Phase 3)
| # | Feature | Acceptance criteria |
|---|---|---|
| A6.1 | **Instant name search** while typing (debounced 60 ms) | < 30 ms for 500k entries. Results show icon, name, folder and date. |
| A6.2 | **Content search** for words or phrases inside documents, with a highlighted snippet | Runs together with name search, in a separate result group. |
| A6.3 | Filters: `ext:pdf`, `*.docx`, `type:folder`, `type:file`, quoted "exact phrase", scope "this folder only" | — |
| A6.4 | Keyboard: ↑/↓ to move, Enter to open, Ctrl+Enter to reveal in folder, Ctrl+Shift+C to copy path | — |
| A6.5 | Ranking: exact name > name prefix > word start > substring > parent folder; recent files get a small boost | Unit-tested. |
| A6.6 | **Typo tolerance for content search**: when the exact words find fewer than 5 documents, words of 5+ letters also match words one edit away (the 4 most common matches each). Exact matches rank first; a quoted query stays exact. | Phase 8. Names (Phase 9): when exact name search finds fewer than 5 results, words of 4+ letters also match one edit away, listed after the exact results. |
| A6.7 | Semantic search ("documents about employee onboarding") using local embeddings | Phase 13: see A12.7. |

### A7. AI chat: right panel, tab 3 (P0, Phase 4)
| # | Feature | Acceptance criteria |
|---|---|---|
| A7.1 | Ask in plain language: "where is…", "find all…", "what does the supplier NDA say about…" | Answers cite **real file paths** as clickable cards (Open, Reveal, Copy path). |
| A7.2 | **Grounded in the index**: the AI uses tools (`search_names`, `search_content`, `list_folder`, `read_file`, `index_stats`) and never invents paths | Every path in an answer is checked to exist before it is shown. |
| A7.3 | **Providers**: Gemini (free tier), OpenRouter (free models), Groq, Ollama and LM Studio (local), and any OpenAI-compatible endpoint; Anthropic API key optional | One OpenAI-compatible client. Presets fill in the base URL and a suggested free model. |
| A7.4 | A "Test connection" button checks key, model and tool support | — |
| A7.5 | Keys are stored in the **OS keychain** (Windows Credential Manager / Linux Secret Service), never in plain files | — |
| A7.6 | **Privacy indicator**: a banner shows the provider; "Local only" mode when using Ollama; a per-message "what was sent" view | — |
| A7.7 | Rate-limit handling: a clear message, plus automatic fallback to the next configured provider | — |
| A7.7a | **Automatic model choice** (on by default, "Pick automatically" per provider): saving a key lists the provider's models straight away and ranks the chat models (current, fast, tool-capable; embedding, image, audio and similar models are skipped), then pings the top 6 in parallel and uses the best one that answers within 10 s (a model's name does not say whether it is overloaded today). Lists are re-checked in the background every 6 hours. A request that finds a model busy (5xx), retired (404) or slow (20 s) moves to the next ranked model, up to 4, and the model that answered is kept. Typing a model by hand turns auto off. | "Check models" button; the card shows the model in use and when the list was checked. |
| A7.8 | **Streaming answers**; Stop button; chat history saved locally; "New chat" | Streaming: Phase 8 (OpenAI-compatible SSE; a provider that answers in one piece still works). |

---

### A12. Search language, tags, smart folders, catch-up, OCR and meaning search (P1, Phase 13)
| # | Feature | Acceptance criteria |
|---|---|---|
| A12.1 | **Search language.** Every space-separated part must match (AND). `OR` or `\|` between parts means either. `-word` or `NOT word` excludes. Filters: `ext:pdf,docx`, `*.png`, `type:folder\|file\|image\|video\|audio\|document\|archive\|code`, `size:>5MB`, `size:<100KB`, `size:1MB..10MB`, `size:empty`, `modified:today\|yesterday\|thisweek\|lastweek\|thismonth\|lastmonth\|thisyear\|lastyear`, `modified:2026-03`, `modified:2025`, `modified:>2026-01-15`, `modified:<2026-01-15` (`date:` is the same), `tag:name` | Same rules for name search, content search (filters apply to the file of each document hit), smart folders and the AI's search tool. Unit-tested. A bad filter value is treated as a plain word. |
| A12.2 | **Plain-English filters.** Phrases such as "PDFs from last month over 5 MB", "photos from 2025", "videos bigger than 1 GB", "documents edited yesterday" are turned into the filters above, locally (no AI call) | Only when the text contains a time or size phrase, or a kind word together with "from/since/over/under/bigger/smaller/edited/modified". The search shows an "Interpreted as …" line with the filters, and "Search the words instead" undoes it. |
| A12.3 | **Tags.** Up to 8 colours (red, orange, yellow, green, blue, purple, grey, pink), each with a name the user can change. Assign with Ctrl+G or "Tags…" in the right-click menu (many items at once). Tagged items show coloured dots after the name, and a Tags column is available. | Stored in P6's data folder (`tags.json`), never in the files. Survive renames and moves done in P6 at once, and those done outside P6 (Explorer, `mv`) at the next start or when the index notices: P6 finds the file again by its file ID (Windows) or inode (Linux) plus size. Settings → Tags: rename, recolour, remove, export as JSON. |
| A12.4 | **Smart folders.** "Save as smart folder…" in the search panel stores the query (with its scope). Smart folders are listed in the tree under SMART FOLDERS and open like a folder whose items are the results, with a Folder column. | Updated when the index changes or tags change. Paste, New folder and Terminal are not offered there. Rename or delete from the tree's right-click menu. |
| A12.5 | **Catch-up at start (Windows, NTFS).** P6 keeps the position of each indexed drive's change journal. At start it reads what changed while P6 was closed and updates only those entries. | No admin rights needed. When the journal was reset or wrapped, or the drive isn't NTFS, P6 falls back to the old rule (rescan a root not checked within 12 h). |
| A12.6 | **OCR (off by default).** Settings → Index → "Read text in pictures and scanned PDFs". Windows uses the built-in Windows OCR; Linux uses `tesseract` if installed. | Local only. Runs after normal text indexing, at low priority, up to 20 pages per PDF. Text found this way is searchable like any other document text. |
| A12.7 | **Meaning search (off by default).** Settings → Index → "Search by meaning". The first time, P6 downloads a 30 MB open model (potion-base-8M, MIT), checking its SHA-256. "Documents about X" then also finds documents that use different words. | Runs on this computer only; no text leaves it. Results appear as a third group "Related documents", after exact matches. The model can be removed in Settings. |

### A13. Archives as folders, richer previews, compare (P1, Phase 14)
| # | Feature | Acceptance criteria |
|---|---|---|
| A13.1 | **Browse an archive like a folder.** Double-click (or Enter on) a ZIP, 7z, RAR, TAR (plain, .gz, .bz2, .xz, .zst), ISO (ISO 9660 / Joliet), comic book (.cbz, .cbr, .cb7, .cbt) or split archive (`.zip.001`, `.7z.001`) opens it in the list. Its path reads `…\photos.zip\2024\`, so the address bar, crumbs, Back, Up, tabs and sessions work as usual. Settings → Files → "Open archives as folders" (on) can turn it off. | A 1 GB ZIP or 7z opens in under 1 s. Listings are cached while the archive is unchanged (size and time). TAR streams (.tar.gz etc.) must be read to the end, so they show "Opening…" while that runs. Nothing inside is extracted to show the list. |
| A13.2 | **Use items inside an archive.** Open, Preview, Copy and drag out (to a P6 folder or to Explorer) single items or folders. Copy/paste or drag into a real folder extracts the selection there. | Uses the same safe extraction as A9.4 (no zip slip, caps, nothing overwritten). Open and Preview extract only that item, to P6's temporary folder, which is emptied at start. Items over 2 GB are not previewed. |
| A13.3 | **Change a ZIP.** Paste or drop files into a ZIP folder adds them; Delete removes the selected items; F2 renames one item. | Only ZIP (and .cbz/.jar-style ZIPs); other formats say they are read-only. The archive is rewritten next to itself and swapped in only when complete. Ctrl+Z puts the previous archive back (P6 keeps it in its data folder until the History entry is dropped). Password-protected ZIPs are read-only. Other changes (New folder, Cut, Tags, Terminal) are not offered inside archives. |
| A13.4 | **Create 7z and tar.zst.** "Compress to" offers ZIP, 7z and tar.zst. | Progress and Cancel as A9.3; a cancelled archive is removed. |
| A13.5 | **Extract smartly.** "Extract here" never makes a double folder: when everything in the archive is inside one top-level folder, that folder is extracted as it is; when there is only one file, the file is extracted on its own; otherwise a folder named after the archive is made. | Names that clash become "name (2)". Unit-tested. |
| A13.6 | **Code with colours.** Source files (C-family, Rust, Go, Python, JS/TS, shell, PowerShell, SQL, JSON, YAML, TOML, INI, XML/HTML, CSS, Markdown and more) are shown with syntax colours and line numbers; "Wrap" toggles line wrapping. | Highlighting is done in Rust and capped (first 1 MB); larger files are shown plainly. Colours come from theme variables. |
| A13.7 | **Markdown rendered.** `.md` files show headings, lists, tables, quotes, code blocks, links and task boxes; a "Source" button shows the text. | Built from a parsed tree with DOM calls (never HTML strings). Links open in the browser only after a click and only for http(s)/mailto; images are not loaded from the internet. |
| A13.8 | **Fonts** (.ttf, .otf, .woff, .woff2): name, style, version, glyph count, and the alphabet, digits and a sample sentence at several sizes. | Loaded through a one-time viewer URL (A8.8). |
| A13.9 | **Hex view** for any file (button "Hex", or automatically for binary files): offset, bytes, and printable characters, 16 per row. | Scrolls through files of any size; only the visible part is read. |
| A13.10 | **Mail** (.eml): From, To, Cc, Date, Subject, the text of the message, and the list of attachments with sizes. | HTML-only mail is shown as text. Remote images and scripts are never loaded. |
| A13.11 | **Certificates** (.cer, .crt, .pem, .der): subject, issuer, valid from/to (with "expired"), serial, key, alternative names, SHA-256 and SHA-1 fingerprints. **Programs** (.exe, .dll, .sys, .msi is excluded): description, company, product, file and product versions, copyright, original name, 32/64-bit, build time, whether it carries a signature. | The signature's presence is reported, not verified (no network). |
| A13.12 | **Compare two files.** Select two files and choose "Compare" (or the palette). Text: side-by-side diff with changed words marked, next/previous change (F7 / Shift+F7), counts of added and removed lines. Images: side by side, or one over the other with a slider. | Diff runs in Rust; files over 20 MB or 200,000 lines are refused with a note. |
| A13.13 | **No preview can freeze P6.** Every preview is prepared in Rust off the UI thread; if it takes over 10 s the viewer says so and stays usable; large results are capped or shown in parts. | Checked with very large, broken and hostile files. |

### A14. Power and developer tools (P1, Phase 15)

| ID | Requirement | Acceptance |
| --- | --- | --- |
| A14.1 | **Git status.** In a folder inside a Git work tree, the status bar shows the branch, how far it is ahead of or behind its upstream, and how many files changed. A **Git** column (Details view) shows each item's state: modified, added, deleted, renamed, untracked, ignored, conflicted; a folder shows the strongest state inside it. P6 runs the `git` found on PATH with fixed arguments and no shell; without Git the feature stays out of the way. | Status of a 10,000-file repo shows in under 1 s; refreshes after changes. |
| A14.2 | **Git actions** (palette, and the branch in the status bar): Commit… (message, pick files, stage and commit), Pull (fast-forward only), Push, Fetch, and "Compare with the last commit" for a file (opens Compare, A13.12). Git never waits for a password (`GIT_TERMINAL_PROMPT=0`); network actions run as jobs with Cancel and a time limit, and Git's own message is shown when they fail. | A repo can be committed, pulled and pushed without leaving P6 except for the editor. |
| A14.3 | **Disk usage.** "Disk usage…" on a folder or drive counts it in the background (job with Cancel) and shows a treemap plus a list of the largest items beside it. Click or Enter goes into a folder, Backspace goes back, a right-click or the list offers Open, Show in P6 and Recycle. | 100,000 files counted in a few seconds; the map stays responsive. |
| A14.4 | **Duplicate finder.** Finds identical files under a folder: same size → same first 64 KB (hash) → same full content (hash). Hard links to the same file are not duplicates. Groups are shown biggest waste first; "Keep the newest / oldest / shortest path in each group" ticks the rest; ticked files go to the Recycle Bin as one undoable change. | Clean-up fully undoable (Ctrl+Z restores every file). |
| A14.5 | **Folder compare and sync.** Compare two folders (the two panes, or picked) recursively by date and size (2 s tolerance) or by content. Choose Left → Right, Right → Left or both ways (newer wins); optionally recycle items only on the target (mirror, one-way only). A preview lists every action before anything happens; the sync runs as a job and is one undoable change (copies removed, replaced and recycled files restored). | Sync fully undoable; nothing changes before the preview is accepted. |
| A14.6 | **Rebindable shortcuts.** Settings → Shortcuts lists every command of the palette with its key. Press "Change" and the new keys; a clash names the command that has them. Your keys take precedence over built-in ones; Reset brings back the default. | Every palette command can be given a key. |
| A14.7 | **Settings search.** A box at the top of Settings shows only the settings whose text matches. | Typing a word finds the setting in any section. |
| A14.8 | **Custom actions.** Settings → Custom actions: a name, a program (picked from disk), and arguments with placeholders `{path}` (each selected item as its own argument), `{first}`, `{name}`, `{folder}` (the open folder). Shown in the right-click menu and palette, optionally on the toolbar, and can have a key (A14.6). P6 starts the program directly, never through a shell, so names cannot inject commands. | A user action runs on the selection; names with spaces, quotes and `&` arrive as single arguments. |
| A14.9 | **Rules organiser.** Rules are "when an item matches this search (A12.1, plus `age:>30d`) → move to a folder / rename with a pattern (`{name}`, `{ext}`, `{date}`, `{n}`) / recycle". Run the rules on the open folder (optionally its subfolders): a preview lists every change, Apply makes them as one undoable change. Rules are deterministic; the AI organiser (B2) stays separate. | Every applied run is undone by one Ctrl+Z. |
| A14.10 | **Address bar extras.** `@name` opens a folder alias (built in: `@home`, `@desktop`, `@documents`, `@downloads`, `@temp`; your own in Settings → Files); environment variables (`%APPDATA%`, `$HOME`, `${XDG_CONFIG_HOME}`) and `~` expand; `>command` runs the command in the open folder in the terminal panel. | Each form works from the address bar and is listed in the shortcut sheet. |

### A15. Remote folders and devices (P1, Phase 16)

| ID | Requirement | Acceptance |
| --- | --- | --- |
| A15.1 | **Connect to a server.** "Connect to server…" (palette, NETWORK in the tree, or typing `sftp://user@host`, `ftp://…`, `ftps://…`, `dav://…` / `davs://…` in the address bar) asks for the kind (SFTP, FTP, FTPS, WebDAV over http or https), host, port, user, start folder and a name. Saved connections appear under NETWORK in the tree and open in a tab like any folder. Connections are stored in P6's data folder without any secret. A remote folder's path is `remote://<connection>/<folder>`; the address bar shows the connection's name. | A saved server opens from the tree after a restart. |
| A15.2 | **Working in a remote folder.** List, sort, filter, open (the file is downloaded to P6's temporary folder, then opened), preview, Properties, copy and paste between the computer and the server in both directions (transfer jobs with progress and Cancel), rename, new folder, delete. Remote changes cannot be undone: delete asks first and says that it is permanent. Thumbnails, Git, tags, indexing and the AI are not used on remote folders. | 1,000 items list in under 2 s on a LAN; a 1 GB copy shows progress and can be cancelled. |
| A15.3 | **SFTP sign-in.** In order: the SSH agent (Windows OpenSSH agent, Pageant; `SSH_AUTH_SOCK` on Linux), a key file (passphrase asked, never stored), a password (asked each time, never stored). The server's host key is checked against `~/.ssh/known_hosts` and P6's own list: an unknown key shows its SHA-256 fingerprint and asks once; a **changed** key is refused with a warning and never accepted from P6. | A host key change blocks the connection; no SFTP password or passphrase is ever written to disk. |
| A15.4 | **FTP, FTPS, WebDAV.** FTPS and https use TLS with normal certificate checks. Plain FTP and http say "not encrypted" in the connect dialog and the status bar. A password may be remembered, only in the OS keychain (Credential Manager, Secret Service). | Passwords are found only in the keychain. |
| A15.5 | **Never blocks.** Every remote call runs off the UI thread with a time limit (connect 10 s, list 30 s; transfers have Cancel). A dropped connection reconnects once, then shows "Can't reach <name>" with Retry. | Pulling the network cable never freezes P6. |
| A15.6 | **Network shares.** Windows: NETWORK lists mapped drives; `\\server` lists that server's shares as folders; "Map network drive…" (letter, `\\server\share`, optional other user, reconnect at sign-in) and "Disconnect" on a mapped drive. Linux: NETWORK lists GVFS, CIFS/SMB, NFS and SSHFS mounts. | A share opens from NETWORK; map and disconnect work without Explorer. |
| A15.7 | **Phones and cameras.** Windows: devices connected over MTP/PTP (phones, cameras) appear under DEVICES and can be browsed; files copy from and to them as jobs. Listing runs in the background with a time limit, so a locked phone cannot freeze P6. Linux: GVFS `mtp:` and `gphoto2:` mounts appear under DEVICES. | Photos copy off a phone without Explorer. |
| A15.8 | **WSL.** Windows: each installed WSL distribution appears under NETWORK as `\\wsl.localhost\<name>` (read from the registry; WSL is not started until opened). | A distro's home folder opens from the tree. |
| A15.9 | **LAN transfer between P6 installs** (optional, off by default): deferred to a later phase. | |

## B. Other features

### B1. Appearance (P0, Phase 1)
- Theme: **Dark**, **Light**, or **System** (follows the OS).
- **Accent colour** and **selection colour** pickers, with presets and a custom hex value.
- Density: Compact or Comfortable. UI font size: 12–16 px.
- Show or hide hidden files and file extensions.
- Flat, minimal visual language:
  - no glow, blur, gradients or focus rings on mouse click;
  - a thin focus outline only for keyboard navigation (accessibility);
  - 1 px borders, system font; corner radius is a setting (B6).

### B6. Look and window (P0, Phase 7)
- **Dark shades**: Dark has several tones, picked in Settings → Appearance:
  - **Matte** (default): soft warm-neutral greys, low contrast, no pure black;
  - **Graphite**: cool, slightly blue grey;
  - **Charcoal**: neutral, a little deeper;
  - **Black**: near-black panels for OLED screens and dark rooms.
- **Corners**: Square (2 px), Soft (6 px, default) or Round (10 px). Applies to buttons, inputs, tabs, menus, dialogs, cards and selection.
- **Icon style**: **Line** (outline) or **Filled**. Filled folders and files are colour-coded by type (folder, document, sheet, slides, PDF, image, video, audio, archive, code).
- **No system title bar**: the tab strip is the title bar. Drag it to move the window; double-click empty space to maximise; minimise, maximise and close buttons sit at the right. Edges still resize the window and Windows snap works.

### B7. Open in editor (P0, Phase 7)
- "Open in VS Code" and "Open in Cursor" (also VS Code Insiders, VSCodium, Windsurf, Zed) in the folder and file context menus and on the toolbar's terminal button menu.
- Only editors **installed on this computer** are shown. Rust finds them on PATH and in their standard install folders.
- The folder (or the file) is passed as one argument. No shell is involved, so names with spaces or symbols are safe.
- Shortcut: **Ctrl+Shift+E** opens the current folder in the first installed editor (Settings → Integrations picks which).

### B8. Several windows (P0, Phase 7)
- **Ctrl+N** or the tab menu opens a new window.
- **Drag a tab out** of the tab strip and drop it outside every P6 window: it becomes a new window there.
- **Drag a tab onto another P6 window's tab strip**: it moves into that window (merging windows). A window whose last tab leaves closes.
- Launching P6 again while it runs opens the folder in a new tab of the last-used window (single instance).
- Settings changed in one window apply to all of them at once. The main window restores its tabs on the next start.

### B2. Organiser agent (P1, Phase 5)
- **Sort inbox:** pick an inbox folder and a library folder. The AI proposes a destination for each file, based on the existing folder structure, similar files already filed, and file contents.
- **Plan → approve → execute.** The plan is shown as a table (file → destination, with a reason). You can untick or edit any row before running it.
- **Move log and Undo:** every executed plan is logged, and the whole batch or single items can be undone.
- Files whose placement it isn't confident about stay in the inbox, flagged "needs review".
- **Works without AI:** a local planner sends each file to the folder that already holds files with similar names. The AI, when configured, gets these as hints plus the folder list and a 700-character excerpt per file (never from private folders or sensitive files).
- Only files directly in the inbox are sorted. Hidden files and names starting with "_" (notes) stay.
- Destinations must be inside the library: an existing folder, or one new level under an existing folder.
- Started from the folder context menu: "Sort into library…" / "Sort this folder into library…". "Move history…" lists every batch with Undo for the batch or for each file.
- **Visible and stoppable** (Phase 10): planning and moving show a progress dialog with Cancel and "Run in background" (status bar item; a notice says when the plan or move is done); a second start is refused. The result lists every file → destination.
- **No guessed library** (Phase 10): if the inbox is not inside an indexed folder, the user must choose the library.
- **Odd destinations flagged** (Phase 10): junk, temp, code or program folders, or folders more than 5 deep, are marked "Check this" and left unticked.
- **Undo restores the original name** when the move had renamed the file to avoid a clash.
- Optional rules (P2): a "Folder guide" note per library that tells the AI the conventions, for example "`_old` holds superseded versions".

### B3. Integrations (P1, Phase 6)
- **Claude Code / Claude Desktop via MCP.** P6 runs a local MCP server (stdio), so a user's own Claude subscription can search the index and propose organisation plans. Writes still need approval inside P6. P6 never handles Claude login credentials.
- **Launch an AI CLI here:** opens the terminal in the current folder and runs `claude` (or another CLI the user configures).
- Settings show these under "Integrations", instead of an extensions marketplace.

### B4. Quality of life
| Feature | Priority |
|---|---|
| Properties dialog (size, folder size on demand, dates, attributes) | Done (folder size: Phase 9) |
| **Pinned folders** at the top of the tree: "Pin to tree" / Ctrl+D, Unpin, Move pin up/down (keyboard-friendly instead of drag) | Done (Phase 8) |
| **Command palette** (Ctrl+Shift+P): every menu and keyboard action, found by typing | Done (Phase 9) |
| **Batch rename** (F2 with several selected): find/replace (regex, match case), case, numbering; live preview with clash checks; runs in Rust via `fsops`; Ctrl+Z undoes the last rename | Done (Phase 9) |
| **Folder size** in Properties: counted in parallel in Rust, live total, stops when the dialog closes | Done (Phase 9) |
| **Recent files** (Ctrl+P): the last 50 files opened from P6, local only; can be turned off and cleared in Settings → Files | Done (Phase 9) |

### B5. Packaging and updates (Phase 6)
- Windows: NSIS installer and MSI, code-signed (P1). Linux: AppImage, .deb and .rpm.
- Signed auto-update from GitHub Releases. It can be turned off, and the user is asked before installing.
- **Update notices** (spec: [07-UPDATES.md](07-UPDATES.md)): a quiet notice when a new version is out, never forced; Settings → Software updates lists every newer version with plain-language notes, recommends the latest and lets the user pick one. Release notes come from a small self-hosted service (`server/`), which also feeds the website's Releases page.

---

## C. Removed, compared with the Xplorer fork we evaluated

The following are deliberately absent:
- extension marketplace and billing
- performance dashboard
- Git, Docker and Google Drive panels
- tours
- six overlapping search engines
- glass/blur theme
- around 30 chat sub-features (branching, sharing, slash-command packs)

One search engine, one chat, one layout.
