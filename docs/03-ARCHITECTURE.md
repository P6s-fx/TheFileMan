# P6 Architecture

## 1. Tech stack decision

### Options compared (2026-12)
| Option | Idle memory | UI speed | Effort for P6's feature set | Linux and Windows |
|---|---|---|---|---|
| Native Rust GUI (iced, Slint, gpui, egui) | ~30–60 MB | Fastest | **Very high.** The terminal emulator, rich chat text, IME text input, drag and drop, context menus and accessibility would all be hand-built. | Varies by toolkit |
| **Tauri 2 + Rust core + vanilla TypeScript UI** | ~80–120 MB (system WebView) | Instant for this workload | **Low.** xterm.js terminal; HTML text, IME and accessibility for free | Yes: WebView2 on Windows, WebKitGTK on Linux |
| Tauri + a UI framework (React, Svelte, Solid) | Same, plus the framework | Same | Low | Yes |
| Electron | 200–400 MB | Slower start | Low | Yes |
| Qt (C++) or .NET (Avalonia/WinUI) | ~60–120 MB | Fast | Medium to high; a different language from the rest of the stack | Qt and Avalonia: yes; WinUI: no |

### Decision: Tauri 2, Rust core, vanilla TypeScript UI, no UI framework
- Every heavy operation runs in **Rust**: directory scans, indexing, search ranking, text extraction, file operations, the PTY and the AI client. That is where speed matters, and Rust gives native speed with no garbage-collector pauses.
- The UI never draws more than about 60 rows (virtual scrolling) and holds no business logic. A framework would add weight and no speed, so the UI is plain TypeScript modules, hand-written DOM updates and one CSS file. The goal is under 100 KB of JavaScript (excluding xterm.js).
- Tauri uses the OS's WebView, not a bundled Chromium. That keeps the installer small (target < 15 MB) and lets the OS patch the browser engine for security.
- **Trade-off we accept:** about 50–60 MB more memory than a pure-native GUI, in exchange for months less work and a reliable terminal and chat. If memory ever becomes the main complaint, the Rust core is UI-independent and can be put behind a native GUI later.

### Libraries
| Area | Library | Why |
|---|---|---|
| App shell, IPC, windows, native drop | `tauri` 2 | Small, secure capability system |
| Folder picker dialogs | `tauri-plugin-dialog` | Native dialogs |
| Full-text search | `tantivy` 0.27 | Lucene-class engine in Rust: BM25, phrase queries, snippets, memory-mapped |
| Parallelism | `rayon` | Parallel name search and extraction |
| Directory walking | `walkdir` with `filter_entry` pruning | Skips excluded folders *before* descending into them |
| Change detection | `notify` (ReadDirectoryChangesW on Windows, inotify on Linux) | Live index updates |
| PDF | `pdf-extract` (each file in a panic-guarded thread with a time limit) | Pure Rust, no DLLs |
| DOCX, PPTX, ODT | `zip` + `quick-xml` | Fast streaming XML |
| XLSX, XLS, ODS | `calamine` | Pure Rust |
| Recycle Bin / Trash | `trash` | Windows Recycle Bin; freedesktop Trash on Linux |
| Terminal | `portable-pty` (ConPTY / Unix PTY) + `@xterm/xterm` | A real shell |
| HTTP for AI | `reqwest` with native TLS (SChannel / OpenSSL) | No extra crypto toolchain needed |
| Secrets | `keyring` 3 | Windows Credential Manager, Linux Secret Service |
| Persistence | `bincode` (name index), JSON (settings) | Fast load |

## 2. Process and module layout

```
┌──────────────── WebView (UI, vanilla TS) ────────────────┐
│ main.ts  layout · tree.ts · list.ts · menu.ts ·          │
│ panels/index.ts · panels/search.ts · panels/chat.ts ·    │
│ terminal.ts · settings.ts · theme.ts · api.ts (typed IPC)│
└───────────────▲──────────────────────────┬───────────────┘
        events  │ (progress, fs-change,    │ invoke(command, args)
                │  pty-output, chat-step)  ▼
┌──────────────────────── Rust core ───────────────────────┐
│ commands.rs   thin Tauri command layer, input validation │
│ fsops.rs      list, places, create, rename, copy, move,  │
│               trash, permission guard                    │
│ names.rs      in-memory filename index + ranking         │
│ content.rs    tantivy full-text index                    │
│ extract.rs    text extraction (pdf/docx/xlsx/pptx/odt/txt)│
│ indexer.rs    index jobs, progress, cancel, watcher      │
│ pty.rs        terminal sessions                          │
│ ai/           provider client, tools, agent loop, plans  │
│ secrets.rs    OS keychain                                │
│ config.rs     settings + indexed roots (JSON)            │
│ journal.rs    move log + undo (Phase 5)                  │
│ mcp.rs        MCP stdio server (Phase 6)                 │
└──────────────────────────────────────────────────────────┘
```

Data directory (`dirs::data_local_dir()/p6`):
- Windows: `%LOCALAPPDATA%\p6`
- Linux: `~/.local/share/p6`

Contents:
- `config.json`: indexed roots, exclusions, AI provider settings (no keys)
- `names.bin`: filename index
- `content/`: tantivy index
- `content-state.bin`: path → mtime of each content-indexed file, so unchanged files are skipped
- `journal/`: organiser move logs (Phase 5)
- `chats/`: chat history (local only)

## 3. Indexing design

**Stage 1: names (seconds).**
1. Walk each indexed root with `walkdir` + `filter_entry`. Excluded directories are pruned, never entered. Hidden files and folders are skipped unless the user opts in.
2. For each entry, store `{path, lowercase path, name offset, is_dir, size, mtime}`.
3. Swap the result atomically into the `NameIndex` and save `names.bin`.

**Stage 2: contents (background).**
1. Take the files whose extension is supported and size ≤ 60 MB, and that are not sensitive (see S5).
2. Skip any file whose `(path, mtime)` matches `content-state.bin`, so re-indexing only touches changed files.
3. Extract text in parallel (rayon, cores − 1). Each file runs in a panic-guarded, time-limited worker.
4. Write tantivy documents `{path (raw, stored), name (text), body (text, stored, ≤ 200k chars), mtime (fast)}`. Commit every 500 docs or 5 s, so search improves while indexing runs.
5. Emit `index-progress` events about 4 times a second: phase, done/total, current file, files/s.

**Live updates.** A `notify` watcher runs on every root, with events debounced for 1 s:
- create/modify → upsert the name, then re-extract the content
- remove → remove the tree from both indexes
- rename → remove the old path and add the new one

If the watcher overflows (Windows buffer overflow), P6 schedules an incremental re-scan of that root.

**Startup.** Load `names.bin` (~100 ms for 100k entries) and open tantivy (memory-mapped, instant). Then run a quick incremental scan that compares mtimes.

## 4. Search algorithm

**Name search.** The query is split into words plus filters (`ext:`, `*.x`, `type:`). Every word must occur in the lowercase path. All entries are scanned in parallel on all cores, and the top-K are selected (`select_nth_unstable`, O(n)).

Scoring per word:

| Where the word matches | Points |
|---|---|
| In the file name | +40 |
| At the start of the name | +30 |
| At a word boundary in the name | +15 |
| Only in a parent folder name | +8 |

Additional adjustments:

| Condition | Adjustment |
|---|---|
| The whole query equals the name, or the name without its extension | +200 |
| Long names and deep paths | Small penalty |
| Folder | +3 |
| Modified in the last 7 days / 90 days | +6 / +3 |

A linear scan over packed strings is faster in practice than a trie at this scale (< 2M entries). It also supports substring matches, which tries do not.

**Content search.**
- Tantivy BM25 over `name^2` and `body`, with phrase support for `"quoted text"`.
- The top 50 hits get snippets from `SnippetGenerator`, with highlights returned as offsets, never as HTML.

**Merged view.** The UI shows "Files" (name hits) first, then "Inside documents" (content hits). The two queries run in parallel from one keystroke.

## 5. AI design

- **One client:** the OpenAI-compatible `/chat/completions` API with `tools`.

  | Preset | Base URL |
  |---|---|
  | Gemini | `generativelanguage.googleapis.com/v1beta/openai/` |
  | OpenRouter | `openrouter.ai/api/v1` |
  | Groq | `api.groq.com/openai/v1` |
  | Ollama | `localhost:11434/v1` |
  | LM Studio | `localhost:1234/v1` |
  | Custom | User-supplied |

  The Anthropic Messages API is an optional second adapter.
- **Agent loop in Rust:** system prompt → model → tool calls → results → model, with at most 8 steps. Each step is emitted to the UI so the user sees what the assistant is doing ("Searching names: 'GST'…").
- **Read tools** (run automatically):
  - `search_names(query, folder?)`
  - `search_content(query, folder?)`
  - `list_folder(path)`
  - `read_file(path, max_chars)`
  - `index_stats()`
- **Write tools** (proposals only): `propose_moves([{from, to_folder, reason}])` returns a plan for the UI. Execution happens **only** when the user clicks Approve, and then through `fsops::transfer`, not through the model.
- **Grounding check:** before display, every path in the answer is checked against the file system. Unknown paths are shown struck through and marked "not found".
- **Models without tool calling:** fall back to "retrieve then answer". P6 runs name and content search for the question itself and passes the top results as context.

## 6. IPC contract (summary)

| Area | Commands | Events |
|---|---|---|
| Files | `places`, `list_dir`, `list_subdirs`, `create_folder`, `create_file`, `rename`, `delete`, `transfer`, `open_path`, `reveal_path`, `properties` | `fs-changed {dir}` |
| Index | `index_add_root`, `index_remove_root`, `index_roots`, `index_pause`, `index_resume`, `index_cancel`, `index_rescan` | `index-progress {...}` |
| Search | `search_names`, `search_content` | — |
| Terminal | `pty_open`, `pty_write`, `pty_resize`, `pty_close` | `pty-output {id, data}`, `pty-exit {id}` |
| AI | `ai_get_config`, `ai_set_config`, `ai_set_key` (write-only), `ai_test`, `ai_chat`, `ai_stop`, `ai_history_get`, `ai_history_set`, `index_private_set` | `ai-step {text}` |
| Organiser | `org_plan`, `org_execute` (only after the user presses Move), `org_journal`, `org_undo` | `org-progress {done, total}` |
| Viewer and archives | `view_open`, `view_close`, `view_text`, `view_sheets`, `view_doc`, `extract`, `compress`, `archive_list`, `job_cancel`, `drag_out` | `job-progress`, `job-done` |
| App | `startup_path`, `mcp_command`, `list_shells` | `open-path` (second launch) |

**MCP mode.** `p6 --mcp` runs no window. It serves the read-only tools `search`, `read`, `list_folder` and `index_stats` over stdio (JSON-RPC 2.0), opening the saved index without a writer and using the same guard as the chat.

All commands validate their arguments in Rust (path normalisation, protected-location guard, size limits). The UI is treated as untrusted input; see [05-SECURITY.md](05-SECURITY.md).

## 7. Performance budget

| Item | Budget |
|---|---|
| JS bundle (excluding xterm) | ≤ 100 KB minified |
| CSS | ≤ 20 KB |
| `list_dir` 10k entries | ≤ 60 ms Rust + ≤ 40 ms render |
| DOM rows in the file list | ≤ visible + 20 |
| Name-index memory | ≈ 2.5× total path bytes (≈ 120 MB for 500k paths) |
| No work on the UI thread > 16 ms | Long operations run in Rust and stream results via events |
