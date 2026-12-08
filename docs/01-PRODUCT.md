# P6 File Manager: Product Document

**Status:** Draft v0.1 · 2026-12-07
**Platforms:** Windows 10/11 and Linux (x64). macOS later.
**Licence:** MIT

---

## 1. The problem

Windows Search is slow and unreliable. Linux file search tools are fragmented. Neither understands what is *inside* your documents. Organisations that keep years of files on a shared drive (proposals, HR records, contracts, tenders, designs) lose time every day asking "where is that file?".

A real example that shaped this project: a small consultancy's shared drive with about 2,000 business documents in a numbered folder structure. Finding a file there still needed a hand-made index script and an AI assistant run from a code editor.

## 2. The product

**P6 is a fast, minimal desktop file manager with a built-in librarian.**

You point it at the folders that matter and click **Index**. From then on:
- **Search** finds any file by name in milliseconds, or by the words inside it (PDF, Word, Excel, PowerPoint, text).
- **Chat** answers questions such as "where is our GST certificate?" or "which proposals did we send to Uganda?", with clickable file paths. It answers from the index, using a free AI key you provide.
- **Organise.** You ask "sort my inbox folder" and P6 proposes where each file should go. Nothing moves until you approve the plan, and every move can be undone.

The model is a library: the index is the catalogue, and the AI is the librarian who finds and reshelves books.

## 3. Who it is for

| User | Need |
|---|---|
| Office and admin staff in small companies | Find a document in seconds while the boss or a client waits |
| Freelancers, consultants, students | Organise years of downloads and project files |
| Developers and power users | A fast, keyboard-friendly file manager with a terminal built in |

## 4. Product principles

1. **Speed is the feature.** The app starts in under 1 second, folders open instantly, and name search returns while you type.
2. **Minimal by default.** One clean layout and no clutter: no glow, blur, focus rings or feature sprawl. It should look like a well-made developer tool, not a website.
3. **Index first.** Search and AI work only on folders you have chosen to index. That makes results fast, complete and private by design.
4. **Free to run.** No subscription and no P6 cloud. AI uses the user's own key from a free tier (Gemini, OpenRouter, Groq) or a fully local model (Ollama).
5. **The user stays in control.** The AI reads and suggests; it never changes files without explicit approval. Every change can be undone.
6. **Private by default.** No telemetry and no accounts. Files never leave the machine unless the user sends them to an AI provider they configured, and the app shows exactly what is sent.

## 5. Non-goals (deliberately out of scope)

- Plugin or extension marketplace, themes store, paid tiers.
- Cloud sync, Google Drive or OneDrive clients, Git, Docker or database panels.
- Image, video or code editors. P6 opens files in the user's default apps.
- Indexing the whole computer by default.

## 6. Success measures (v1.0)

| Measure | Target |
|---|---|
| Cold start to usable window | < 1.0 s |
| Open a folder with 10,000 items | < 150 ms to first paint |
| Name search over 500,000 indexed files | < 30 ms (p95) |
| Content search over 20,000 documents | < 100 ms (p95) |
| Index 2,000 office documents (T: drive size) | < 2 min first time; changes picked up in < 5 s |
| Idle memory (window open, 100k files indexed) | < 200 MB |
| Installer size | < 15 MB |
| "Where is X?" answered correctly in chat (T: drive test set of 30 questions) | ≥ 90% |

## 7. Name and branding

- Product name: **P6 File Manager** (short: P6). Executable: `p6`. App identifier: `com.p6.filemanager`.
- P6 is an original product. It does not copy any existing file manager's name, logo or design.
