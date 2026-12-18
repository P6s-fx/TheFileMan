// App state: a minimal observable store (no framework).
import type { Entry } from './api';

export type ThemeMode = 'dark' | 'light' | 'system';
export type DarkShade = 'matte' | 'graphite' | 'charcoal' | 'black';
export type Corners = 'square' | 'soft' | 'round';
export type IconStyle = 'line' | 'filled';
export type Density = 'compact' | 'comfortable';
export type ViewMode = 'details' | 'tiles' | 'icons' | 'photos';
/** A Details column, and what the list can sort by (A11.4). */
export type ColKey = 'name' | 'modified' | 'type' | 'size' | 'created' | 'folder' | 'tags' | 'dims' | 'duration' | 'taken' | 'author' | 'title' | 'album' | 'camera' | 'git';
export type SortKey = ColKey;
export type GroupKey = 'none' | 'type' | 'kind' | 'modified' | 'size' | 'name';
export interface SortRule {
  key: ColKey;
  asc: boolean;
}
/** How one folder is shown (A11.1): layout, up to 3 sort keys, grouping, Details columns. */
export interface ViewState {
  view: ViewMode;
  sort: SortRule[];
  group: GroupKey;
  cols: ColKey[];
}

export interface Settings {
  theme: ThemeMode;
  /** Tone of the dark theme (B6). */
  darkShade: DarkShade;
  corners: Corners;
  iconStyle: IconStyle;
  accent: string;
  selection: string;
  density: Density;
  fontSize: number;
  showHidden: boolean;
  showExtensions: boolean;
  treeWidth: number;
  rightWidth: number;
  terminalHeight: number;
  rightOpen: boolean;
  terminalOpen: boolean;
  /** Default terminal shell id ('' = first detected). */
  shell: string;
  /** Default view for folders without their own (A11.1). */
  view: ViewMode;
  viewSort: SortRule[];
  viewGroup: GroupKey;
  viewCols: ColKey[];
  /** Each folder keeps its own view. */
  rememberViews: boolean;
  /** Folder sizes in the list: only when asked, or always on local drives (A11.5). */
  folderSizes: 'ask' | 'auto';
  /** How files the built-in viewer can show are opened. */
  openSupported: 'viewer' | 'system';
  /** How every other file is opened. */
  openOther: 'ask' | 'system';
  /** Per-extension overrides, e.g. { pdf: 'system', dwg: 'system' }. */
  openRules: Record<string, 'viewer' | 'system' | 'ask'>;
  /** Command for "Launch AI CLI here" (B3). */
  aiCli: string;
  /** Editor id for Ctrl+Shift+E ('' = first installed), B7. */
  editor: string;
  /** Folders pinned to the top of the tree, in order (B4). */
  pins: string[];
  /** Remember files opened from P6 for Ctrl+P. */
  recentFiles: boolean;
  /** Ctrl+Space: quick-look Peek (as in PowerToys) or add/remove the focused item. */
  ctrlSpace: 'peek' | 'select';
  /** When a copied or moved name already exists. */
  clashDefault: 'ask' | 'both' | 'skip';
  /** Check copies afterwards: off, size + date, or byte-for-byte. */
  verify: 'off' | 'quick' | 'full';
  /** Run copies one after another instead of side by side. */
  queueCopies: boolean;
  /** Double-clicking a ZIP, 7z, ISO… opens it like a folder (A13.1). */
  archivesAsFolders: boolean;
  /** Pictures, videos and documents show a preview in the large views. */
  thumbnails: boolean;
  /** Typing a letter in the list: jump to the first matching name, or filter. */
  typing: 'jump' | 'filter';
  /** Two file lists side by side (Ctrl+Backslash). */
  dual: boolean;
  /** Dual pane: one above the other instead of side by side. */
  dualStacked: boolean;
  /** Look for a new version once a day (docs/07-UPDATES.md). */
  updateCheck: boolean;
  updateChannel: 'stable' | 'beta';
  /** "Skip this version": no notice for it (or older ones). */
  updateSkip: string;
  /** The version the notice was last shown for, so it shows once. */
  updateNotified: string;
  /** Your own shortcuts: palette command id → keys, e.g. "Ctrl+Alt+G" (A14.6). */
  keys: Record<string, string>;
  /** Address-bar folder aliases: name → folder (A14.10). */
  aliases: Record<string, string>;
  /** Some custom action wants a toolbar button (A14.8). */
  actionButtons: boolean;
  /** Rules organiser (A14.9). */
  rules: { query: string; action: 'move' | 'rename' | 'recycle'; target: string }[];
}

export const DEFAULT_SETTINGS: Settings = {
  theme: 'dark',
  darkShade: 'matte',
  corners: 'soft',
  iconStyle: 'line',
  accent: '#4c8dff',
  selection: '#264f78',
  density: 'compact',
  fontSize: 13,
  showHidden: false,
  showExtensions: true,
  treeWidth: 250,
  rightWidth: 340,
  terminalHeight: 220,
  rightOpen: true,
  terminalOpen: false,
  shell: '',
  view: 'details',
  viewSort: [{ key: 'name', asc: true }],
  viewGroup: 'none',
  viewCols: ['modified', 'type', 'size'],
  rememberViews: true,
  folderSizes: 'ask',
  openSupported: 'viewer',
  openOther: 'ask',
  openRules: {},
  aiCli: 'claude',
  editor: '',
  pins: [],
  recentFiles: true,
  ctrlSpace: 'peek',
  clashDefault: 'ask',
  verify: 'off',
  queueCopies: true,
  archivesAsFolders: true,
  thumbnails: true,
  typing: 'jump',
  dual: false,
  dualStacked: false,
  updateCheck: true,
  updateChannel: 'stable',
  updateSkip: '',
  updateNotified: '',
  keys: {},
  aliases: {},
  actionButtons: false,
  rules: [],
};

const SETTINGS_KEY = 'p6.settings.v1';

const loadSettings = (): Settings => {
  try {
    const raw = localStorage.getItem(SETTINGS_KEY);
    if (raw) return { ...DEFAULT_SETTINGS, ...(JSON.parse(raw) as Partial<Settings>) };
  } catch {
    /* corrupt settings: fall back to defaults */
  }
  return { ...DEFAULT_SETTINGS };
};

type Listener = () => void;

class Signal<T> {
  private listeners = new Set<Listener>();
  constructor(private value: T) {}
  get(): T {
    return this.value;
  }
  set(v: T): void {
    this.value = v;
    this.listeners.forEach((l) => l());
  }
  sub(l: Listener): () => void {
    this.listeners.add(l);
    return () => this.listeners.delete(l);
  }
}

export const settings = new Signal<Settings>(loadSettings());
settings.sub(() => localStorage.setItem(SETTINGS_KEY, JSON.stringify(settings.get())));
// Several windows share localStorage: a change made in one window applies in all (B8).
window.addEventListener('storage', (e) => {
  if (e.key === SETTINGS_KEY) settings.set(loadSettings());
});

export const updateSettings = (patch: Partial<Settings>): void =>
  settings.set({ ...settings.get(), ...patch });

// ── Panes ───────────────────────────────────────────────────────────────────
// Each file list (pane) has its own folder, listing, selection and history.
// `cwd`, `entries`, `selection` and `history` below always mean the active
// pane, so code that is not about panes never has to know there are two.

export interface Pane {
  cwd: Signal<string>;
  entries: Signal<Entry[]>;
  selection: Signal<Set<string>>;
  history: { back: string[]; forward: string[] };
  /** How this pane shows its folder (views.ts keeps it in step with the folder). */
  view: Signal<ViewState>;
}

const newPane = (): Pane => ({
  view: new Signal<ViewState>({ view: 'details', sort: [{ key: 'name', asc: true }], group: 'none', cols: ['modified', 'type', 'size'] }),
  cwd: new Signal<string>(''),
  entries: new Signal<Entry[]>([]),
  selection: new Signal<Set<string>>(new Set()),
  history: { back: [], forward: [] },
});

/** Pane 0 is the left (or top) list, which the tabs belong to. */
export const panes: [Pane, Pane] = [newPane(), newPane()];
export type PaneId = 0 | 1;
export const activePane = new Signal<PaneId>(0);
export const pane = (): Pane => panes[activePane.get()];

/** A signal that follows the active pane: it fires when that pane's value changes or the active pane switches. */
class Routed<T> {
  constructor(private pick: (p: Pane) => Signal<T>) {}
  get(): T {
    return this.pick(pane()).get();
  }
  set(v: T): void {
    this.pick(pane()).set(v);
  }
  sub(l: Listener): () => void {
    const offs = panes.map((p, i) => this.pick(p).sub(() => i === activePane.get() && l()));
    offs.push(activePane.sub(l));
    return () => offs.forEach((off) => off());
  }
}

/** Current folder, its listing and the selection: those of the active pane. */
export const cwd = new Routed<string>((p) => p.cwd);
export const entries = new Routed<Entry[]>((p) => p.entries);
export const selection = new Routed<Set<string>>((p) => p.selection);
/** The active pane's view (layout, sort, grouping, columns). */
export const viewState = new Routed<ViewState>((p) => p.view);

/** Internal clipboard for cut/copy/paste inside P6. */
export const clipboard = new Signal<{ paths: string[]; cut: boolean } | null>(null);
/** The system clipboard holds files (checked on window focus, A2.6). */
export const osClip = new Signal<boolean>(false);

export const history = {
  get back(): string[] {
    return pane().history.back;
  },
  get forward(): string[] {
    return pane().history.forward;
  },
};

export { Signal, Routed };
