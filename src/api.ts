// Typed wrappers around the Rust commands (src-tauri/src/lib.rs).
import { Channel, invoke } from '@tauri-apps/api/core';

export interface Entry {
  name: string;
  path: string;
  is_dir: boolean;
  size: number;
  modified: number;
  /** Created time in ms (0 = unknown). */
  created: number;
  ext: string;
  hidden: boolean;
}

export interface CodeView {
  text: string;
  /** Flat triples: start, length (UTF-16), colour class. */
  spans: number[];
  lang: string;
  truncated: boolean;
  binary: boolean;
}

export interface MdNode {
  t: string;
  text?: string;
  href?: string;
  n?: number;
  c?: MdNode[];
}

export interface MailView {
  subject: string;
  from: string;
  to: string;
  cc: string;
  date: string;
  text: string;
  attachments: { name: string; size: number; mime: string }[];
}

export interface DetailSection {
  title: string;
  rows: [string, string][];
  warn: string | null;
}

export interface DiffRow {
  /** 0 same, 1 removed, 2 added, 3 changed. */
  k: number;
  ln?: number;
  rn?: number;
  l?: string;
  r?: string;
  lw?: number[];
  rw?: number[];
}

export interface DiffView {
  rows: DiffRow[];
  added: number;
  removed: number;
  same: boolean;
  binary: boolean;
}

export interface Place {
  name: string;
  path: string;
  kind: 'drive' | 'home' | 'folder';
}

export interface Transfer {
  from: string;
  to: string;
}

export interface ShellInfo {
  id: string;
  name: string;
  short: string;
}

export interface ArchiveListing {
  entries: { name: string; size: number; is_dir: boolean }[];
  truncated: boolean;
}
export interface TextView {
  text: string;
  truncated: boolean;
  binary: boolean;
}
export interface Sheet {
  name: string;
  rows: string[][];
  truncated: boolean;
}

export interface RootStatus {
  path: string;
  files: number;
  folders: number;
  bytes: number;
  content_docs: number;
  last_indexed: number;
  state: 'queued' | 'names' | 'content' | 'idle' | 'missing';
}
export interface IndexProgress {
  root: string;
  phase: 'names' | 'content';
  done: number;
  total: number;
  current: string;
  rate: number;
  paused: boolean;
}
export interface IndexStatus {
  roots: RootStatus[];
  progress: IndexProgress | null;
  paused: boolean;
  total_names: number;
  total_docs: number;
  content_available: boolean;
  exclude: string[];
  sensitive: string[];
  include_hidden: boolean;
  builtin_excludes: string[];
  private: string[];
  /** Text in pictures and scanned PDFs (A12.6). */
  ocr: boolean;
  ocr_available: boolean;
  ocr_pending: number;
  /** Search by meaning (A12.7). */
  semantic: { enabled: boolean; model: boolean; docs: number; downloading: number | null; error: string | null };
}
export interface SemanticHit {
  path: string;
  name: string;
  modified: number;
  snippet: string;
  score: number;
}
export interface NameHit {
  path: string;
  name: string;
  is_dir: boolean;
  size: number;
  modified: number;
  score: number;
}
export interface ContentHit {
  path: string;
  name: string;
  score: number;
  snippet: string;
  highlights: [number, number][];
  modified: number;
}

/** An installed code editor (B7). */
export interface EditorInfo {
  id: string;
  name: string;
}

export interface AiProvider {
  id: string;
  preset: string;
  name: string;
  base_url: string;
  model: string;
  /** Pick and switch models automatically from the provider's live list. */
  auto: boolean;
}

export interface AiPreset {
  id: string;
  name: string;
  base_url: string;
  model: string;
  needs_key: boolean;
  warn: string;
}

export interface AiConfigView {
  providers: (AiProvider & { has_key: boolean; local: boolean; models: number; checked_at: number })[];
  active: string;
  fallback: boolean;
  presets: AiPreset[];
}

export interface AiTest {
  ok: boolean;
  message: string;
  models: string[];
  tools: boolean;
}

export interface AiSent {
  provider: string;
  model: string;
  host: string;
  local: boolean;
  question_chars: number;
  history_turns: number;
  items: { what: string; paths: string[]; chars: number }[];
}

export interface AiCited {
  path: string;
  exists: boolean;
  is_dir: boolean;
}

export interface AiAnswer {
  text: string;
  cited: AiCited[];
  sent: AiSent[];
  mode: 'tools' | 'retrieval';
}

export interface PlanRow {
  from: string;
  name: string;
  to_folder: string;
  reason: string;
  confidence: number;
  source: 'similar' | 'ai' | 'none';
  review: boolean;
  new_folder: boolean;
}

export interface OrgPlan {
  inbox: string;
  library: string;
  rows: PlanRow[];
  folders: string[];
  sent: AiSent | null;
  note: string;
}

/** File metadata (meta.rs); blank values are absent. */
export interface Meta {
  w?: number;
  h?: number;
  /** Seconds. */
  dur?: number;
  /** ms since the epoch. */
  taken?: number;
  author?: string;
  title?: string;
  album?: string;
  camera?: string;
}

export interface DirSize {
  files: number;
  dirs: number;
  bytes: number;
  skipped: number;
}

export interface OrgBatch {
  id: string;
  at: number;
  inbox: string;
  library: string;
  items: { from: string; to: string; undone: boolean }[];
  failed: [string, string][];
}

export type Choice = 'replace' | 'skip' | 'both';
export interface Side { size: number; modified: number; is_dir: boolean }
export interface Clash { src: string; dest: string; name: string; from: Side; to: Side }
export interface XferData { select: string[]; dest: string; skipped: string[]; failed: [string, string][]; lostOld: number }
export interface Pending { id: string; at: number; is_move: boolean; dest: string; items: number; left: number }
export interface UndoReport { label: string; done: number; skipped: string[]; paths: string[] }
export interface HistoryRow {
  id: string;
  at: number;
  kind: 'rename' | 'move' | 'copy' | 'recycle' | 'create';
  label: string;
  items: [string, string][];
  undone: boolean;
  can_undo: boolean;
  can_redo: boolean;
}

/** Update notices (docs/07-UPDATES.md). */
export interface UpdNote {
  text: string;
  details: string[];
}
export interface UpdAsset {
  os: string;
  kind: string;
  name: string;
  url: string;
  size: number;
  sha256: string;
}
export interface UpdRelease {
  version: string;
  date: string;
  summary: string | null;
  added: UpdNote[];
  changed: UpdNote[];
  fixed: UpdNote[];
  security: UpdNote[];
  assets: UpdAsset[];
}
export interface Updates {
  current: string;
  latest: string | null;
  recommended: string | null;
  behind: number;
  current_yanked: boolean;
  current_yank_reason: string | null;
  releases: UpdRelease[];
}

export const api = {
  updatesCheck: (channel: string) => invoke<Updates>('updates_check', { channel }),
  updatesConfigured: () => invoke<boolean>('updates_configured'),
  updatesOpen: (url: string) => invoke<void>('updates_open', { url }),
  places: () => invoke<Place[]>('places'),
  listDir: (path: string, showHidden: boolean) => invoke<Entry[]>('list_dir', { path, showHidden }),
  /** A folder, or a folder inside an archive (`archive` is then the archive file). */
  listAny: (path: string, showHidden: boolean) => invoke<{ entries: Entry[]; archive: string | null }>('list_any', { path, showHidden }),
  listSubdirs: (path: string, showHidden: boolean) =>
    invoke<Entry[]>('list_subdirs', { path, showHidden }),
  stat: (path: string) => invoke<Entry>('stat', { path }),
  isProtected: (path: string) => invoke<boolean>('is_protected', { path }),
  createFolder: (parent: string, name: string) => invoke<Entry>('create_folder', { parent, name }),
  createFile: (parent: string, name: string) => invoke<Entry>('create_file', { parent, name }),
  rename: (path: string, newName: string) => invoke<Entry>('rename', { path, newName }),
  renameBatch: (items: [string, string][], force = false) => invoke<Transfer[]>('rename_batch', { items, force }),
  /** Folder size on demand; `onProgress` gets running totals; cancel with dirSizeCancel(id). */
  dirSize: (id: number, path: string, onProgress: (s: DirSize) => void) => {
    const ch = new Channel<DirSize>();
    ch.onmessage = onProgress;
    return invoke<DirSize>('dir_size', { id, path, onProgress: ch });
  },
  dirSizeCancel: (id: number) => invoke<void>('dir_size_cancel', { id }),
  /** Folder sizes in the list: each folder's total arrives on `onEach`; cancel with dirSizeCancel(id). */
  dirSizes: (id: number, paths: string[], onEach: (path: string, s: DirSize) => void) => {
    const ch = new Channel<[string, DirSize]>();
    ch.onmessage = ([p, s]) => onEach(p, s);
    return invoke<void>('dir_sizes', { id, paths, onEach: ch });
  },
  isRemote: (path: string) => invoke<boolean>('is_remote', { path }),
  /** Metadata for the extra Details columns (up to 500 files a call). */
  metaRead: (paths: string[]) => invoke<Meta[]>('meta_read', { paths }),
  /** A file checksum (md5, sha1, sha256, crc32); cancel with dirSizeCancel(id). */
  fileHash: (id: number, path: string, algo: string, onProgress: (p: [number, number]) => void) => {
    const ch = new Channel<[number, number]>();
    ch.onmessage = onProgress;
    return invoke<string>('file_hash', { id, path, algo, onProgress: ch });
  },
  delete: (paths: string[], permanent: boolean, force = false) =>
    invoke<void>('delete', { paths, permanent, force }),
  xferClashes: (paths: string[], dest: string, isMove: boolean) => invoke<Clash[]>('xfer_clashes', { paths, dest, isMove }),
  xferStart: (paths: string[], dest: string, isMove: boolean, choices: Record<string, Choice>, verify: string, queue: boolean, force = false) =>
    invoke<number>('xfer_start', { paths, dest, isMove, choices, verify, queue, force }),
  xferInterrupted: () => invoke<Pending[]>('xfer_interrupted'),
  xferResume: (id: string, force = false) => invoke<number>('xfer_resume', { id, force }),
  xferDiscard: (id: string) => invoke<void>('xfer_discard', { id }),
  jobPause: (id: number, paused: boolean) => invoke<void>('job_pause', { id, paused }),
  undo: (id: string | null = null) => invoke<UndoReport>('undo_last', { id }),
  redo: (id: string | null = null) => invoke<UndoReport>('redo_last', { id }),
  history: (limit = 200) => invoke<HistoryRow[]>('history', { limit }),
  openPath: (path: string) => invoke<void>('open_path', { path }),
  openWith: (path: string) => invoke<void>('open_with', { path }),
  revealPath: (path: string) => invoke<void>('reveal_path', { path }),
  watchDir: (path: string, pane = 0) => invoke<void>('watch_dir', { path, pane }),
  platform: () => invoke<string>('platform'),
  /** Hand files to the OS drag loop; resolves when dropped or cancelled. */
  clipSet: (paths: string[], cut: boolean) => invoke<void>('clip_set', { paths, cut }),
  clipHas: () => invoke<boolean>('clip_has'),
  clipGet: () => invoke<{ paths: string[]; cut: boolean } | null>('clip_get'),
  clipClear: () => invoke<void>('clip_clear'),
  dragOut: (paths: string[]) => invoke<'copy' | 'move' | 'link' | 'cancelled'>('drag_out', { paths }),
  extract: (path: string, dest: string | null, force = false, password: string | null = null) =>
    invoke<number>('extract', { path, dest, force, password }),
  compress: (paths: string[], force = false, format: 'zip' | '7z' | 'tar.zst' = 'zip') => invoke<number>('compress', { paths, force, format }),
  archiveList: (path: string) => invoke<ArchiveListing>('archive_list', { path }),
  /** Copy an item inside an archive to P6's temporary folder; its path there. */
  archiveTemp: (path: string) => invoke<string>('archive_temp', { path }),
  archiveExtractItems: (paths: string[], dest: string, force = false) => invoke<number>('archive_extract_items', { paths, dest, force }),
  archiveChange: (op: 'add' | 'delete' | 'rename', paths: string[], dest: string | null = null, name: string | null = null, force = false) =>
    invoke<number>('archive_change', { op, paths, dest, name, force }),
  jobCancel: (id: number) => invoke<void>('job_cancel', { id }),
  viewOpen: (path: string) => invoke<string>('view_open', { path }),
  viewClose: () => invoke<void>('view_close'),
  viewText: (path: string) => invoke<TextView>('view_text', { path }),
  viewSheets: (path: string) => invoke<Sheet[]>('view_sheets', { path }),
  viewDoc: (path: string) => invoke<{ pages: string[] }>('view_doc', { path }),
  viewCode: (path: string) => invoke<CodeView>('view_code', { path }),
  viewMarkdown: (path: string) => invoke<MdNode>('view_markdown', { path }),
  viewHex: (path: string, offset: number, len: number) => invoke<{ size: number; offset: number; bytes: number[] }>('view_hex', { path, offset, len }),
  viewMail: (path: string) => invoke<MailView>('view_mail', { path }),
  viewDetails: (path: string, kind: 'cert' | 'program' | 'font') => invoke<DetailSection[]>('view_details', { path, kind }),
  viewCompare: (a: string, b: string) => invoke<DiffView>('view_compare', { a, b }),
  /** Open a web or mail link from a preview (Rust allows only http(s) and mailto). */
  openLink: (url: string) => invoke<void>('open_link', { url }),
  indexStatus: () => invoke<IndexStatus>('index_status'),
  indexAddRoot: (path: string) => invoke<void>('index_add_root', { path }),
  indexRemoveRoot: (path: string) => invoke<void>('index_remove_root', { path }),
  indexRescan: (path: string) => invoke<void>('index_rescan', { path }),
  indexPause: (paused: boolean) => invoke<void>('index_pause', { paused }),
  indexCancel: () => invoke<void>('index_cancel'),
  indexSettingsSet: (exclude: string[], sensitive: string[], includeHidden: boolean) =>
    invoke<void>('index_settings_set', { exclude, sensitive, includeHidden }),
  indexPrivateSet: (folders: string[]) => invoke<void>('index_private_set', { folders }),
  aiGetConfig: () => invoke<AiConfigView>('ai_get_config'),
  aiSetConfig: (config: { providers: AiProvider[]; active: string; fallback: boolean }) => invoke<void>('ai_set_config', { config }),
  aiSetKey: (id: string, key: string) => invoke<string>('ai_set_key', { id, key }),
  aiRefreshModels: (id: string) => invoke<string[]>('ai_refresh_models', { id }),
  aiTest: (id: string) => invoke<AiTest>('ai_test', { id }),
  aiChat: (history: { role: string; content: string }[], question: string, folder: string | null) =>
    invoke<AiAnswer>('ai_chat', { history, question, folder }),
  aiStop: () => invoke<void>('ai_stop'),
  aiHistoryGet: () => invoke<unknown>('ai_history_get'),
  aiHistorySet: (history: unknown) => invoke<void>('ai_history_set', { history }),
  orgPlan: (inbox: string, library: string, useAi: boolean) => invoke<OrgPlan>('org_plan', { inbox, library, useAi }),
  orgExecute: (inbox: string, library: string, rows: { from: string; to_folder: string }[]) =>
    invoke<OrgBatch>('org_execute', { inbox, library, rows }),
  orgCancel: () => invoke<void>('org_cancel'),
  orgJournal: () => invoke<OrgBatch[]>('org_journal'),
  orgUndo: (id: string, item: number | null) => invoke<[number, string[]]>('org_undo', { id, item }),
  startupPath: () => invoke<string | null>('startup_path'),
  mcpCommand: () => invoke<string>('mcp_command'),
  windowNew: (path: string) => invoke<void>('window_new', { path }),
  windowStart: () => invoke<string | null>('window_start'),
  tabDrop: (path: string, x: number, y: number, lastTab: boolean) => invoke<'moved' | 'new' | 'none'>('tab_drop', { path, x, y, lastTab }),
  editorsList: () => invoke<EditorInfo[]>('editors_list'),
  editorOpen: (id: string, path: string) => invoke<void>('editor_open', { id, path }),
  searchNames: (query: string, scope: string | null, limit = 200) =>
    invoke<NameHit[]>('search_names', { query, scope, limit }),
  searchContent: (query: string, scope: string | null, limit = 50) =>
    invoke<ContentHit[]>('search_content', { query, scope, limit }),
  /** Plain-English filters → [query in the search language, the filters]. */
  searchInterpret: (text: string) => invoke<[string, string[]] | null>('search_interpret', { text }),
  searchSemantic: (query: string, scope: string | null, limit = 10) => invoke<SemanticHit[]>('search_semantic', { query, scope, limit }),
  indexFeaturesSet: (ocr: boolean, semantic: boolean) => invoke<void>('index_features_set', { ocr, semantic }),
  semanticRemove: () => invoke<void>('semantic_remove'),
  /** Items of a saved search, as folder entries. */
  smartList: (query: string, scope: string | null) => invoke<Entry[]>('smart_list', { query, scope }),
  tagsGet: () => invoke<{ names: string[]; colors: string[]; items: [string, number][] }>('tags_get'),
  tagsSet: (paths: string[], add: number, remove: number) => invoke<void>('tags_set', { paths, add, remove }),
  tagsNamesSet: (names: string[]) => invoke<void>('tags_names_set', { names }),
  tagsClear: (bit: number) => invoke<void>('tags_clear', { bit }),
  tagsExport: (path: string) => invoke<void>('tags_export', { path }),
  tagsHeal: (paths: string[]) => invoke<void>('tags_heal', { paths }),
  listShells: () => invoke<ShellInfo[]>('list_shells'),
  ptyOpen: (cwd: string, cols: number, rows: number, shell?: string) =>
    invoke<{ id: number; shell: ShellInfo }>('pty_open', { cwd, cols, rows, shell: shell || null }),
  ptyWrite: (id: number, data: string) => invoke<void>('pty_write', { id, data }),
  ptyResize: (id: number, cols: number, rows: number) => invoke<void>('pty_resize', { id, cols, rows }),
  ptyClose: (id: number) => invoke<void>('pty_close', { id }),
};

/** Errors from Rust arrive as strings; normalise anything else. */
export const errText = (e: unknown): string =>
  typeof e === 'string' ? e : e instanceof Error ? e.message : JSON.stringify(e);
