// P6 entry point: builds the layout and wires toolbar, menus, shortcuts and events.
import { listen } from '@tauri-apps/api/event';
import './styles.css';
import { api, errText, type Entry } from './api';
import {
  copyNames,
  checkOsClip,
  copyPaths,
  copySel,
  deleteSel,
  goBack,
  goForward,
  goUp,
  moveOrCopy,
  navigate,
  newFolder,
  newTextFile,
  openEntry,
  openInDefaultApp,
  openWith,
  paste,
  properties,
  refresh,
  reveal,
  selectAll,
  selectedEntries,
  terminalHere,
  ui,
  undoLast,
  undoRedo,
  showHistory,
} from './actions';
import { toast } from './dialogs';
import { clear, formatSize, h, on, samePath, sep } from './dom';
import { icon } from './icons';
import { isDraggingOut, listFolderAt, onListContext, viewEntries } from './list';
import { buildPanes, comparePanes, isDual, openSecond, sameFolderInOther, swapPanes, toggleDual, toOtherPane } from './dual';
import { buildJobs, compressPaths, extractArchive, extractTo, isArchive, resumeTransfer } from './jobs';
import { closeMenu, openMenu, type MenuItem } from './menu';
import { buildRightPanel } from './rightpanel';
import { indexMenuItem, indexProgress, indexStatus } from './indexpanel';
import { clipboard, cwd, entries, history, osClip, panes, selection, settings, sortBy, updateSettings, type PaneId, type SortKey, type ViewMode } from './store';
import { onDragDrop, win } from './win';
import { buildTitlebar } from './window';
import { editorItems, loadEditors, openInEditor, preferredEditor } from './editors';
import { buildTabs, closeOtherTabs, closeTab, cycleTab, initTabs, newTab, reopenClosedTab, tabByNumber, togglePinTab } from './tabs';
import { buildTerminal, openTerminal, toggleTerminal } from './terminal';
import { initTheme } from './theme';
import type { Cmd } from './palette';
import { buildTree, onTreeContext, pinItems, refreshTreeNode, togglePin } from './tree';

let isWindows = true;
let viewerHost: HTMLElement;
// The viewer is loaded on first use (and prefetched when idle), keeping startup light.
const openViewer = (e: Entry, list: Entry[]): void =>
  void import('./viewer').then((m) => {
    m.buildViewer(viewerHost, isWindows);
    m.openViewer(e, list);
  });
let rp: ReturnType<typeof buildRightPanel>;
const openSettings = (section?: string): void => void import('./settings').then((m) => m.openSettings(section));
const organiser = () => import('./organise');
const sortingHistory = (): void => void organiser().then((m) => m.moveHistory());
const showShortcuts = (): Promise<void> => import('./shortcuts').then((m) => m.showShortcuts());
const batchRename = (): void => {
  const sel = selection.get();
  const items = viewEntries().filter((e) => sel.has(e.path));
  void import('./rename').then((m) => m.batchRename(items));
};
/** Ctrl+Shift+P (commands) and Ctrl+P (recent files). */
const palette = (commands: boolean): void => void import('./palette').then((m) => m.openPalette(commandList, commands));

// ── Toolbar + breadcrumb ────────────────────────────────────────────────────

const iconBtn = (name: string, title: string, run: () => void): HTMLButtonElement => {
  const b = h('button', { class: 'icon-btn', title, 'aria-label': title }, icon(name));
  on(b, 'click', run);
  return b;
};

const buildCrumbs = (): HTMLElement => {
  const bar = h('div', { class: 'crumbs', title: 'Click empty space or press Ctrl+L to type a path' });
  const input = h('input', { class: 'crumb-input', spellcheck: 'false', 'aria-label': 'Folder path' });
  input.hidden = true;
  const segs = h('div', { class: 'crumb-segs' });
  bar.append(segs, input);

  const paint = (): void => {
    clear(segs);
    const path = cwd.get();
    if (!path) return;
    const s = sep(path);
    const parts = path.split(s).filter(Boolean);
    let acc = '';
    parts.forEach((part, i) => {
      acc = i === 0 ? (s === '\\' ? `${part}\\` : `/${part}`) : acc.endsWith(s) ? acc + part : acc + s + part;
      const target = acc;
      const b = h('button', { class: 'crumb', 'data-path': target, text: part });
      on(b, 'click', (e) => {
        e.stopPropagation();
        void navigate(target);
      });
      if (i > 0) segs.append(h('span', { class: 'crumb-sep', text: '›' }));
      segs.append(b);
    });
    if (s === '/') segs.prepend(h('button', { class: 'crumb', 'data-path': '/', text: '/' }));
    showEnd();
  };
  // A long path keeps its end (the current folder) in view; the start gives way.
  const showEnd = (): void => {
    segs.scrollLeft = segs.scrollWidth;
    segs.classList.toggle('clipped', segs.scrollLeft > 0);
  };
  new ResizeObserver(showEnd).observe(segs);
  on(segs, 'wheel', (e) => {
    segs.scrollLeft += e.deltaY || e.deltaX;
    segs.classList.toggle('clipped', segs.scrollLeft > 0);
  }, { passive: true });
  const edit = (): void => {
    input.value = cwd.get();
    segs.hidden = true;
    input.hidden = false;
    input.focus();
    input.select();
  };
  const stopEdit = (): void => {
    input.hidden = true;
    segs.hidden = false;
  };
  on(bar, 'click', (e) => {
    if (e.target === bar || e.target === segs) edit();
  });
  on(input, 'keydown', (e) => {
    if (e.key === 'Enter') {
      const v = input.value.trim().replace(/^"|"$/g, '');
      stopEdit();
      if (v) void navigate(v);
      ui.focusList();
    } else if (e.key === 'Escape') {
      stopEdit();
      ui.focusList();
    }
    e.stopPropagation();
  });
  on(input, 'blur', stopEdit);
  cwd.sub(paint);
  (bar as HTMLElement & { edit?: () => void }).edit = edit;
  return bar;
};

// ── Panes (F6) ──────────────────────────────────────────────────────────────

const shown = (el: Element | null): el is HTMLElement => !!el && (el as HTMLElement).getClientRects().length > 0;

/** [container, element to focus] for each visible pane, in reading order. */
const focusAreas = (): [HTMLElement, HTMLElement][] => {
  const out: [HTMLElement, HTMLElement][] = [];
  const tree = document.querySelector('.tree');
  if (shown(tree)) out.push([tree, tree]);
  // Both file lists in dual pane.
  for (const list of document.querySelectorAll<HTMLElement>('.list-body')) if (shown(list)) out.push([list, list]);
  const rpBody = document.querySelector('.rp-body');
  if (shown(rpBody)) {
    const first = rpBody.querySelector<HTMLElement>('input.sr-input, textarea.ai-ask, button, input, textarea, [tabindex="0"]');
    if (first) out.push([rpBody, first]);
  }
  const term = document.querySelector('.term-pane:not([hidden])');
  const ta = term?.querySelector<HTMLElement>('.xterm-helper-textarea');
  if (shown(term) && ta) out.push([term, ta]);
  return out;
};

const cyclePane = (dir: number): void => {
  const p = focusAreas();
  if (!p.length) return;
  const at = p.findIndex(([c]) => c.contains(document.activeElement));
  const next = p[(at + dir + p.length) % p.length];
  next[1].focus();
};

const preview = (path: string): void => {
  const list = viewEntries();
  const e = list.find((x) => x.path === path);
  if (e && !e.is_dir) openViewer(e, list);
};

// ── View menu ───────────────────────────────────────────────────────────────

const VIEWS: [ViewMode, string, string, string][] = [
  ['details', 'Details', 'v-details', 'Ctrl+Shift+6'],
  ['tiles', 'Tiles', 'v-tiles', 'Ctrl+Shift+7'],
  ['icons', 'Large icons', 'v-icons', 'Ctrl+Shift+2'],
  ['photos', 'Photos', 'v-photos', 'Ctrl+Shift+3'],
];

const setView = (v: ViewMode): void => updateSettings({ view: v });

const viewMenu = (x: number, y: number): void => {
  const cur = settings.get().view;
  const sort = sortBy.get();
  const mark = (on_: boolean, label: string): string => `${on_ ? '✓' : ' '}  ${label}`;
  const sorts: [SortKey, string][] = [
    ['name', 'Name'],
    ['modified', 'Date modified'],
    ['type', 'Type'],
    ['size', 'Size'],
  ];
  openMenu(x, y, [
    ...VIEWS.map(([v, label, , keys]) => ({ label: mark(cur === v, label), keys, run: () => setView(v) })),
    'sep',
    ...sorts.map(([k, label]) => ({ label: mark(sort.key === k, `Sort by ${label.toLowerCase()}`), run: () => sortBy.set({ key: k, asc: sort.key === k ? sort.asc : true }) })),
    'sep',
    { label: mark(sort.asc, 'Ascending'), run: () => sortBy.set({ ...sort, asc: true }) },
    { label: mark(!sort.asc, 'Descending'), run: () => sortBy.set({ ...sort, asc: false }) },
  ]);
};

// ── Context menus ───────────────────────────────────────────────────────────

const listMenu = (e: MouseEvent, entry: { path: string; is_dir: boolean } | null): void => {
  const clip = clipboard.get() || osClip.get();
  const dir = cwd.get();
  const items: MenuItem[] = entry
    ? [
        { label: 'Open', keys: 'Enter', run: () => void openEntry(entry) },
        ...(entry.is_dir
          ? [{ label: 'Open in new tab', run: () => newTab(entry.path, false) }]
          : [
              { label: 'Open in P6', keys: 'Space', run: () => preview(entry.path) },
              { label: 'Open in default app', run: () => void openInDefaultApp(entry.path) },
            ]),
        ...(!entry.is_dir && isWindows ? [{ label: 'Open with…', run: () => void openWith(entry.path) }] : []),
        { label: 'Open in Terminal', run: () => terminalHere(entry.is_dir ? entry.path : dir) },
        ...editorItems(entry.path),
        ...(entry.is_dir
          ? [
              ...pinItems(entry.path),
              indexMenuItem(entry.path),
              { label: 'Sort into library…', run: () => void organiser().then((m) => m.sortFolder(entry.path)) },
            ]
          : []),
        'sep',
        { label: 'Cut', keys: 'Ctrl+X', run: () => copySel(true) },
        { label: 'Copy', keys: 'Ctrl+C', run: () => copySel(false) },
        ...(isDual()
          ? [
              { label: 'Copy to other pane', keys: 'Alt+F5', run: () => toOtherPane(false) },
              { label: 'Move to other pane', keys: 'Alt+F6', run: () => toOtherPane(true) },
            ]
          : []),
        'sep',
        ...(!entry.is_dir && isArchive(entry.path)
          ? [
              { label: 'Extract here', run: () => void extractArchive(entry.path, null) },
              { label: 'Extract to…', run: () => void extractTo(entry.path) },
            ]
          : []),
        { label: 'Compress to ZIP', run: () => void compressPaths([...selection.get()]) },
        ...(entry.is_dir && clip ? [{ label: 'Paste into folder', run: () => void paste(entry.path) }] : []),
        'sep',
        selection.get().size > 1
          ? { label: 'Rename…', keys: 'F2', run: batchRename }
          : { label: 'Rename', keys: 'F2', run: () => ui.startRename(entry.path) },
        { label: 'Delete', keys: 'Delete', run: () => void deleteSel(false), danger: true },
        'sep',
        { label: 'Copy path', keys: 'Ctrl+Shift+C', run: () => void copyPaths() },
        { label: 'Copy name', run: () => void copyNames() },
        { label: isWindows ? 'Show in Explorer' : 'Show in system file manager', run: () => void reveal(entry.path) },
        'sep',
        { label: 'Properties', keys: 'Alt+Enter', run: () => void properties(entry.path) },
      ]
    : [
        { label: 'New folder', keys: 'Ctrl+Shift+N', run: () => void newFolder() },
        { label: 'New text file', run: () => void newTextFile() },
        'sep',
        { label: 'Paste', keys: 'Ctrl+V', run: () => void paste(), disabled: !clip },
        { label: 'Select all', keys: 'Ctrl+A', run: selectAll },
        'sep',
        { label: 'View…', run: () => viewMenu(e.clientX, e.clientY) },
        { label: isDual() ? 'Single pane' : 'Dual pane', keys: 'Ctrl+\\', run: () => void toggleDual() },
        ...(isDual() ? [{ label: 'Compare panes', keys: 'Ctrl+Shift+\\', run: () => void comparePanes() }] : []),
        { label: 'Open in Terminal', keys: 'Ctrl+`', run: () => terminalHere(dir) },
        ...editorItems(dir),
        { label: 'Copy folder path', run: () => void copyPaths([dir]) },
        ...pinItems(dir),
        indexMenuItem(dir),
        { label: 'Sort this folder into library…', run: () => void organiser().then((m) => m.sortFolder(dir)) },
        { label: 'History (undo / redo)…', run: () => showHistory(sortingHistory) },
        { label: 'Move history (undo sorting)…', run: sortingHistory },
        { label: `Launch AI CLI here (${settings.get().aiCli})`, run: () => void openTerminal(dir, undefined, settings.get().aiCli) },
        { label: 'Refresh', keys: 'F5', run: () => void refresh() },
        'sep',
        { label: 'Properties', run: () => void properties(dir) },
      ];
  openMenu(e.clientX, e.clientY, items);
};

const treeMenu = (e: MouseEvent, path: string, isDir: boolean): void => {
  const clip = clipboard.get() || osClip.get();
  openMenu(e.clientX, e.clientY, [
    { label: 'Open', run: () => void openEntry({ path, is_dir: isDir }) },
    ...(isDir ? [{ label: 'Open in new tab', run: () => newTab(path, false) }] : []),
    ...(isDir ? [{ label: 'Open in Terminal', run: () => terminalHere(path) }, ...editorItems(path), ...pinItems(path), indexMenuItem(path)] : []),
    ...(isDir && clip ? [{ label: 'Paste into folder', run: () => void paste(path) }] : []),
    'sep',
    { label: 'Copy path', run: () => void copyPaths([path]) },
    { label: isWindows ? 'Show in Explorer' : 'Show in system file manager', run: () => void reveal(path) },
    'sep',
    { label: 'Properties', run: () => void properties(path) },
  ]);
};

// ── Splitters ───────────────────────────────────────────────────────────────

const splitter = (kind: 'tree' | 'right' | 'term'): HTMLElement => {
  const label = { tree: 'Resize folder tree', right: 'Resize right panel', term: 'Resize terminal' }[kind];
  const el = h('div', {
    class: `split split-${kind}`,
    role: 'separator',
    tabindex: '0',
    title: `${label} (drag, or focus and use the arrow keys)`,
    'aria-label': label,
    'aria-orientation': kind === 'term' ? 'horizontal' : 'vertical',
  });
  // The panel as shown: a small window can show it narrower than its setting.
  const shown = (): { tree: number; right: number; term: number } => ({
    tree: (el.previousElementSibling as HTMLElement | null)?.getBoundingClientRect().width ?? settings.get().treeWidth,
    right: (el.nextElementSibling as HTMLElement | null)?.getBoundingClientRect().width ?? settings.get().rightWidth,
    term: (el.nextElementSibling as HTMLElement | null)?.getBoundingClientRect().height || settings.get().terminalHeight,
  });
  const apply = (base: ReturnType<typeof shown>, dx: number, dy: number): void => {
    if (kind === 'tree') updateSettings({ treeWidth: Math.round(Math.max(160, Math.min(600, base.tree + dx))) });
    if (kind === 'right') updateSettings({ rightWidth: Math.round(Math.max(260, Math.min(720, base.right - dx))) });
    if (kind === 'term') updateSettings({ terminalHeight: Math.round(Math.max(100, Math.min(innerHeight - 200, base.term - dy))) });
  };
  on(el, 'keydown', (e) => {
    const step = e.shiftKey ? 64 : 16;
    const d = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] }[e.key];
    if (!d) return;
    e.preventDefault();
    apply(shown(), d[0], d[1]);
  });
  on(el, 'pointerdown', (e) => {
    e.preventDefault();
    el.setPointerCapture(e.pointerId);
    const base = shown();
    const x0 = e.clientX;
    const y0 = e.clientY;
    const move = (ev: PointerEvent): void => apply(base, ev.clientX - x0, ev.clientY - y0);
    const up = (): void => {
      el.removeEventListener('pointermove', move);
      el.removeEventListener('pointerup', up);
    };
    el.addEventListener('pointermove', move);
    el.addEventListener('pointerup', up);
  });
  return el;
};

// ── Status bar ──────────────────────────────────────────────────────────────

const buildStatus = (): HTMLElement => {
  const left = h('span');
  const mid = h('span', { class: 'status-mid' });
  const right = h('span');
  const paintIndex = (): void => {
    const s = indexStatus.get();
    if (!s) return;
    const p = indexProgress.get();
    right.textContent = p
      ? `Indexing ${p.phase === 'names' ? 'names' : `contents ${p.done.toLocaleString()}/${p.total.toLocaleString()}`}${p.paused ? ' (paused)' : ''}`
      : s.roots.length
        ? `Index: ${s.total_names.toLocaleString()} files · ${s.total_docs.toLocaleString()} with text`
        : 'Index: not set up';
  };
  indexStatus.sub(paintIndex);
  indexProgress.sub(paintIndex);
  const paint = (): void => {
    const all = entries.get();
    const sel = selectedEntries();
    const size = sel.reduce((a, e) => a + (e.is_dir ? 0 : e.size), 0);
    left.textContent = `${all.length.toLocaleString()} item${all.length === 1 ? '' : 's'}${
      sel.length ? ` · ${sel.length} selected${size ? ` · ${formatSize(size)}` : ''}` : ''
    }`;
    const clip = clipboard.get();
    mid.textContent = clip ? `${clip.cut ? 'Cut' : 'Copied'}: ${clip.paths.length} item${clip.paths.length === 1 ? '' : 's'} (Ctrl+V to paste)` : '';
  };
  entries.sub(paint);
  selection.sub(paint);
  clipboard.sub(paint);
  return h('footer', { class: 'status' }, left, mid, buildJobs(), right);
};

// ── Command palette ─────────────────────────────────────────────────────────

let editCrumbs = (): void => {};
const sortCmd = (key: SortKey, label: string): Cmd => ({ label: `Sort by ${label}`, run: () => sortBy.set({ key, asc: sortBy.get().key === key ? sortBy.get().asc : true }) });

/** Everything the palette can run: built when it opens, so labels reflect the current state. */
const commandList = (): Cmd[] => {
  const dir = cwd.get();
  const sel = selectedEntries();
  const one = sel.length === 1 ? sel[0] : null;
  const s = settings.get();
  const panel = (tab: 'index' | 'search' | 'chat') => (): void => (updateSettings({ rightOpen: true }), rp.focusTab(tab));
  const ed = preferredEditor();
  return [
    { label: 'Recent files', keys: 'Ctrl+P', run: () => palette(false) },
    { label: 'Search', keys: 'Ctrl+F', run: () => (updateSettings({ rightOpen: true }), rp.focusSearch()) },
    { label: 'Go back', keys: 'Alt+←', run: goBack },
    { label: 'Go forward', keys: 'Alt+→', run: goForward },
    { label: 'Go up one folder', keys: 'Alt+↑', run: goUp },
    { label: 'Type a path (address bar)', keys: 'Ctrl+L', run: () => editCrumbs() },
    { label: 'Refresh', keys: 'F5', run: () => void refresh() },
    { label: 'New folder', keys: 'Ctrl+Shift+N', run: () => void newFolder() },
    { label: 'New text file', run: () => void newTextFile() },
    { label: 'Cut', keys: 'Ctrl+X', run: () => copySel(true) },
    { label: 'Copy', keys: 'Ctrl+C', run: () => copySel(false) },
    { label: 'Paste', keys: 'Ctrl+V', run: () => void paste() },
    { label: 'Select all', keys: 'Ctrl+A', run: selectAll },
    { label: 'Filter this folder', keys: '/ or Ctrl+Shift+F', run: () => ui.filter() },
    { label: sel.length > 1 ? `Rename ${sel.length} items…` : 'Rename', keys: 'F2', run: () => (sel.length > 1 ? batchRename() : one && ui.startRename(one.path)) },
    { label: 'Undo last change', keys: 'Ctrl+Z', run: () => void undoLast() },
    { label: 'Redo', keys: 'Ctrl+Y', run: () => void undoRedo(true) },
    { label: 'History (undo / redo changes)…', run: () => showHistory(sortingHistory) },
    { label: 'Delete (Recycle Bin)', keys: 'Delete', run: () => void deleteSel(false) },
    { label: 'Delete permanently', keys: 'Shift+Delete', run: () => void deleteSel(true) },
    { label: 'Copy path', keys: 'Ctrl+Shift+C', run: () => void copyPaths() },
    { label: 'Copy name', run: () => void copyNames() },
    { label: 'Compress selection to ZIP', run: () => void compressPaths(sel.map((e) => e.path)) },
    ...(one && !one.is_dir && isArchive(one.path)
      ? [
          { label: 'Extract here', run: () => void extractArchive(one.path, null) },
          { label: 'Extract to…', run: () => void extractTo(one.path) },
        ]
      : []),
    ...(one?.is_dir ? [{ label: 'Open in new tab', run: () => newTab(one.path, false) }] : []),
    indexMenuItem(one?.is_dir ? one.path : dir),
    { label: 'Properties (folder size)', keys: 'Alt+Enter', run: () => void properties(one?.path ?? dir) },
    { label: isWindows ? 'Show in Explorer' : 'Show in system file manager', run: () => void reveal(one?.path ?? dir) },
    { label: 'Pin or unpin folder', keys: 'Ctrl+D', run: () => togglePin(one?.is_dir ? one.path : dir) },
    { label: 'Show or hide the terminal', keys: 'Ctrl+`', run: () => toggleTerminal(dir) },
    { label: 'Open in Terminal', run: () => terminalHere(dir) },
    { label: `Launch AI CLI here (${s.aiCli})`, run: () => void openTerminal(dir, undefined, s.aiCli) },
    ...(ed ? [{ label: `Open folder in ${ed.name}`, keys: 'Ctrl+Shift+E', run: () => openInEditor(ed.id, dir) }] : []),
    { label: 'New tab', keys: 'Ctrl+T', run: () => newTab(dir) },
    { label: 'Close tab', keys: 'Ctrl+W', run: () => closeTab() },
    { label: 'Reopen closed tab', keys: 'Ctrl+Shift+T', run: reopenClosedTab },
    { label: 'Pin or unpin this tab', run: () => togglePinTab() },
    { label: 'Close other tabs', run: () => closeOtherTabs() },
    { label: 'Save tabs as session…', run: () => void import('./sessions').then((m) => m.saveSession()) },
    { label: 'Open saved session…', run: () => void import('./sessions').then((m) => m.openSession()) },
    { label: s.dual ? 'Single pane' : 'Dual pane (two lists side by side)', keys: 'Ctrl+\\', run: () => void toggleDual() },
    { label: 'Compare panes (mark missing and newer files)', keys: 'Ctrl+Shift+\\', run: () => void comparePanes() },
    { label: 'Copy selection to the other pane', keys: 'Alt+F5', run: () => toOtherPane(false) },
    { label: 'Move selection to the other pane', keys: 'Alt+F6', run: () => toOtherPane(true) },
    { label: 'Show this folder in the other pane', run: sameFolderInOther },
    ...(s.dual ? [{ label: 'Swap panes', run: () => void swapPanes() }] : []),
    { label: s.dualStacked ? 'Dual pane: side by side' : 'Dual pane: one above the other', run: () => updateSettings({ dual: true, dualStacked: !s.dualStacked }) },
    { label: 'New window', keys: 'Ctrl+N', run: () => void api.windowNew(dir).catch((er) => toast(errText(er), 'error')) },
    ...VIEWS.map(([v, label, , keys]) => ({ label: `View: ${label.toLowerCase()}`, keys, run: () => setView(v) })),
    sortCmd('name', 'name'),
    sortCmd('modified', 'date modified'),
    sortCmd('type', 'type'),
    sortCmd('size', 'size'),
    { label: s.showHidden ? 'Hide hidden files' : 'Show hidden files', run: () => (updateSettings({ showHidden: !s.showHidden }), void refresh()) },
    { label: s.rightOpen ? 'Hide right panel' : 'Show right panel', run: () => updateSettings({ rightOpen: !s.rightOpen }) },
    { label: 'Index panel', keys: 'Alt+1', run: panel('index') },
    { label: 'Search panel', keys: 'Alt+2', run: panel('search') },
    { label: 'Chat', keys: 'Alt+3', run: panel('chat') },
    { label: 'Sort this folder into library…', run: () => void organiser().then((m) => m.sortFolder(dir)) },
    { label: 'Move history (undo sorting)…', run: () => void organiser().then((m) => m.moveHistory()) },
    { label: 'Settings', keys: 'Ctrl+,', run: () => openSettings() },
    { label: 'Keyboard shortcuts', keys: 'F1', run: () => void showShortcuts() },
  ];
};

// ── Keyboard shortcuts ──────────────────────────────────────────────────────

const isTyping = (): boolean => {
  const el = document.activeElement as HTMLElement | null;
  return !!el && (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.isContentEditable || !!el.closest('.terminal'));
};

const shortcuts = (crumbs: HTMLElement & { edit?: () => void }): void => {
  editCrumbs = () => crumbs.edit?.();
  on(window, 'keydown', (e) => {
    const ctrl = e.ctrlKey || e.metaKey;
    const k = e.key;
    // Work everywhere, including the terminal:
    if (ctrl && (k === '`' || e.code === 'Backquote')) return void (e.preventDefault(), toggleTerminal(cwd.get()));
    if (ctrl && k === ',') return void (e.preventDefault(), openSettings());
    if (k === 'F1' || (ctrl && k === '/')) return void (e.preventDefault(), void showShortcuts());
    if (document.querySelector('.overlay')) return;
    if (e.altKey && (k === 'F5' || k === 'F6') && !ctrl) return void (e.preventDefault(), toOtherPane(k === 'F6'));
    if (k === 'F6') return void (e.preventDefault(), cyclePane(e.shiftKey ? -1 : 1));
    if (ctrl && !e.altKey && e.code === 'Backslash') return void (e.preventDefault(), e.shiftKey ? void comparePanes() : void toggleDual());
    if (e.altKey && !ctrl && !e.shiftKey && /^Digit[123]$/.test(e.code)) {
      e.preventDefault();
      updateSettings({ rightOpen: true });
      return rp.focusTab((['index', 'search', 'chat'] as const)[Number(e.code.slice(5)) - 1]);
    }
    if (ctrl && !e.shiftKey && (k.toLowerCase() === 'f' || k.toLowerCase() === 'k') && !document.querySelector('.overlay')) {
      e.preventDefault();
      updateSettings({ rightOpen: true });
      return rp.focusSearch();
    }
    if (ctrl && k === 'Tab') return void (e.preventDefault(), cycleTab(e.shiftKey ? -1 : 1));
    // Not in the terminal: shells use Ctrl+P for history.
    if (ctrl && !e.altKey && e.code === 'KeyP' && !(e.target as HTMLElement | null)?.closest?.('.terminal')) return void (e.preventDefault(), palette(e.shiftKey));
    if (isTyping() || document.querySelector('.overlay')) return;
    // A pane that handled the key (e.g. opened a menu with Shift+F10) has the last word.
    if (e.defaultPrevented) return;
    closeMenu();
    let handled = true;
    if (e.altKey && k === 'ArrowLeft') goBack();
    else if (e.altKey && k === 'ArrowRight') goForward();
    else if (e.altKey && k === 'ArrowUp') goUp();
    else if (e.altKey && k === 'Enter') {
      const sel = selectedEntries();
      void properties(sel[0]?.path ?? cwd.get());
    } else if (k === 'F5') void refresh();
    else if (ctrl && !e.shiftKey && k.toLowerCase() === 't') newTab(cwd.get());
    else if (ctrl && e.shiftKey && k.toLowerCase() === 't') reopenClosedTab();
    else if (ctrl && !e.shiftKey && k.toLowerCase() === 'w') closeTab();
    else if (ctrl && e.shiftKey && k.toLowerCase() === 'w') void win.close();
    else if (ctrl && !e.shiftKey && k.toLowerCase() === 'n') void api.windowNew(cwd.get()).catch((er) => toast(errText(er), 'error'));
    else if (ctrl && !e.shiftKey && !e.altKey && /^[1-9]$/.test(k)) tabByNumber(Number(k));
    else if (ctrl && e.shiftKey && ['Digit6', 'Digit7', 'Digit2', 'Digit3'].includes(e.code))
      setView(({ Digit6: 'details', Digit7: 'tiles', Digit2: 'icons', Digit3: 'photos' } as const)[e.code as 'Digit6']);
    else if ((ctrl && k.toLowerCase() === 'l') || (e.altKey && k.toLowerCase() === 'd')) crumbs.edit?.();
    else if (ctrl && e.shiftKey && k.toLowerCase() === 'n') void newFolder();
    else if (ctrl && e.shiftKey && k.toLowerCase() === 'f') ui.filter();
    else if (ctrl && e.shiftKey && k.toLowerCase() === 'c') void copyPaths();
    else if (ctrl && e.shiftKey && k.toLowerCase() === 'e') {
      const ed = preferredEditor();
      if (ed) openInEditor(ed.id, cwd.get());
      else toast('No code editor found (VS Code, Cursor, VSCodium, Windsurf, Zed).', 'error');
    }
    else if (ctrl && !e.shiftKey && k.toLowerCase() === 'd') {
      // Pin the selected folder, or the current one.
      const sel = selectedEntries();
      togglePin(sel.length === 1 && sel[0].is_dir ? sel[0].path : cwd.get());
    } else if (ctrl && k.toLowerCase() === 'c') copySel(false);
    // Held keys repeat: never repeat an action that changes files.
    else if (e.repeat && ((ctrl && 'xvzy'.includes(k.toLowerCase())) || k === 'Delete')) handled = true;
    else if (ctrl && k.toLowerCase() === 'x') copySel(true);
    else if (ctrl && k.toLowerCase() === 'v') void paste();
    else if (ctrl && k.toLowerCase() === 'a') selectAll();
    else if (ctrl && !e.shiftKey && k.toLowerCase() === 'z') void undoLast();
    else if (ctrl && ((!e.shiftKey && k.toLowerCase() === 'y') || (e.shiftKey && k.toLowerCase() === 'z'))) void undoRedo(true);
    else if (k === 'Delete') void deleteSel(e.shiftKey);
    else handled = false;
    if (handled) e.preventDefault();
  });
};

// ── Files dropped from the OS ───────────────────────────────────────────────

const osDrop = async (): Promise<void> => {
  let hover: HTMLElement | null = null;
  const at = (x: number, y: number): { target: string; el: HTMLElement | null } => {
    const r = window.devicePixelRatio || 1;
    const el = document.elementFromPoint(x / r, y / r);
    const row = el?.closest<HTMLElement>('.row[data-dir="1"], .tree-row[data-dir="1"], .crumb[data-path], .tab[data-path], .list-body[data-path]') ?? null;
    return { target: row?.dataset.path ?? listFolderAt(x / r, y / r) ?? cwd.get(), el: row };
  };
  await onDragDrop((p) => {
    // Files we are dragging out to another app must not be copied back in here.
    if (isDraggingOut()) {
      if (p.type !== 'over') document.body.classList.remove('os-drag');
      return;
    }
    if (p.type === 'over') {
      const { el } = at(p.position.x, p.position.y);
      if (el !== hover) {
        hover?.classList.remove('drop');
        el?.classList.add('drop');
        hover = el;
      }
      document.body.classList.add('os-drag');
    } else if (p.type === 'drop') {
      hover?.classList.remove('drop');
      hover = null;
      document.body.classList.remove('os-drag');
      const { target } = at(p.position.x, p.position.y);
      if (p.paths.length && target) void moveOrCopy(p.paths, target, false);
    } else if (p.type === 'leave') {
      hover?.classList.remove('drop');
      hover = null;
      document.body.classList.remove('os-drag');
    }
  });
};

// ── Layout ──────────────────────────────────────────────────────────────────

const start = async (): Promise<void> => {
  initTheme();
  isWindows = (await api.platform()) === 'windows';
  const app = document.getElementById('app') as HTMLElement;

  const crumbs = buildCrumbs() as HTMLElement & { edit?: () => void };
  const backBtn = iconBtn('back', 'Back (Alt+←)', goBack);
  const fwdBtn = iconBtn('forward', 'Forward (Alt+→)', goForward);
  const viewBtn = iconBtn('v-details', 'View and sort (Ctrl+wheel)', () => {
    const r = viewBtn.getBoundingClientRect();
    viewMenu(r.left, r.bottom + 2);
  });
  const paintViewBtn = (): void => {
    const v = VIEWS.find(([m]) => m === settings.get().view) ?? VIEWS[0];
    if (viewBtn.dataset.v !== v[0]) {
      viewBtn.replaceChildren(icon(v[2]));
      viewBtn.dataset.v = v[0];
    }
  };
  paintViewBtn();
  settings.sub(paintViewBtn);
  ui.setView = setView;
  ui.batchRename = batchRename;
  const toolbar = h(
    'header',
    { class: 'toolbar' },
    backBtn,
    fwdBtn,
    iconBtn('up', 'Up (Alt+↑)', goUp),
    iconBtn('refresh', 'Refresh (F5)', () => void refresh()),
    crumbs,
    iconBtn('newfolder', 'New folder (Ctrl+Shift+N)', () => void newFolder()),
    iconBtn('copy-path', 'Copy path (Ctrl+Shift+C)', () => void copyPaths()),
    viewBtn,
    iconBtn('dual', 'Dual pane (Ctrl+\\)', () => void toggleDual()),
    iconBtn('terminal', 'Terminal (Ctrl+`)', () => toggleTerminal(cwd.get())),
    iconBtn('panel', 'Toggle right panel', () => updateSettings({ rightOpen: !settings.get().rightOpen })),
    iconBtn('settings', 'Settings (Ctrl+,)', openSettings),
  );
  const paintNav = (): void => {
    backBtn.disabled = history.back.length === 0;
    fwdBtn.disabled = history.forward.length === 0;
  };
  cwd.sub(paintNav);

  const left = h('aside', { class: 'left' });
  const center = h('section', { class: 'center' });
  const right = h('aside', { class: 'right' });
  const bottom = h('section', { class: 'bottom' });
  const main = h('div', { class: 'main' }, left, splitter('tree'), center, splitter('right'), right);
  app.append(buildTitlebar(buildTabs()), toolbar, main, splitter('term'), bottom, buildStatus());

  const applyPanels = (): void => {
    const s = settings.get();
    app.classList.toggle('no-right', !s.rightOpen);
    app.classList.toggle('no-term', !s.terminalOpen);
  };
  applyPanels();
  settings.sub(applyPanels);

  buildPanes(center);
  viewerHost = center;
  ui.preview = preview;
  ui.view = async (path: string): Promise<void> => {
    const list = viewEntries();
    const hit = list.find((x) => x.path === path);
    if (hit) return openViewer(hit, list);
    try {
      const st = await api.stat(path);
      openViewer(st, [st]);
    } catch (err) {
      toast(errText(err), 'error');
    }
  };
  rp = buildRightPanel(right);
  buildTerminal(bottom, () => cwd.get());
  onListContext(listMenu);
  onTreeContext(treeMenu);
  shortcuts(crumbs);
  void osDrop();
  await buildTree(left);

  void listen<string>('dir-changed', (ev) => {
    // Either pane may show the changed folder.
    let hit = false;
    for (const i of [0, 1] as PaneId[])
      if (samePath(ev.payload, panes[i].cwd.get())) {
        hit = true;
        void refresh(i);
      }
    if (hit) void refreshTreeNode(ev.payload);
  });
  on(window, 'contextmenu', (e) => e.preventDefault()); // no browser menu anywhere

  void loadEditors();
  // Warm the lazy chunks once the window is idle, so first use is instant.
  const warm = (): void => (void Promise.all([import('./viewer'), import('./chat')]), checkOsClip());
  on(window, 'focus', checkOsClip);
  if ('requestIdleCallback' in window) requestIdleCallback(warm, { timeout: 4000 });
  else setTimeout(warm, 2000);
  // New version? Asked at most once a day, a little after start-up (docs/07-UPDATES.md).
  if (win.label === 'main') setTimeout(() => void import('./updates').then((m) => m.backgroundCheck()), 10_000);
  const places = await api.places();
  const home = places.find((p) => p.kind === 'home') ?? places[0];
  if (home) await initTabs(home.path);
  void openSecond();
  // `p6 <folder>` at startup, or from a second launch (single instance).
  const start = await api.startupPath().catch(() => null);
  if (start) newTab(start);
  void win.listen<string>('open-path', (e) => newTab(e.payload));
  paintNav();
  ui.focusList();
  // Copies or moves a crash stopped: offer to finish them (first window only).
  if (win.label === 'main')
    void api.xferInterrupted().then((l) => {
      if (l.length) void import('./transfer').then((m) => m.offerResume((id) => void resumeTransfer(id)));
    }, () => {});
};

void start();
