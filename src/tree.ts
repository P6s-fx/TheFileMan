// Left tree: pinned folders, places and drives, lazily loaded. Folders open in the
// centre view on click; files open the configured way (Settings → Opening files).
// Follows the current folder.
import { isEchoOfKeyboardMenu, markKeyboardMenu, type MenuItem } from './menu';
import { api, errText, type Entry, type Place } from './api';
import { navigate, openEntry, ui } from './actions';
import { toast } from './dialogs';
import { baseName, clear, h, isInside, on, samePath } from './dom';
import { fileKind, icon } from './icons';
import { cwd, settings, updateSettings } from './store';
import { isSmart, smartList, smartPath } from './smart';
import { TAG_COLORS, tagNames, tagTick, usedTags } from './tagstate';

const MAX_CHILDREN = 3000;

interface TNode {
  path: string;
  isDir: boolean;
  depth: number;
  row: HTMLElement;
  twisty: HTMLElement;
  kids: HTMLElement | null;
  loaded: boolean;
  expanded: boolean;
}

// A folder can show twice (pinned and under its drive), so rows map to nodes
// one-to-one, and a path maps to every row that shows it.
const byRow = new WeakMap<HTMLElement, TNode>();
const byPath = new Map<string, Set<TNode>>();
const roots: TNode[] = [];
const key = (p: string): string => (p.includes('\\') ? p.toLowerCase() : p);
const nodeOf = (el: Element | null | undefined): TNode | undefined => (el ? byRow.get(el as HTMLElement) : undefined);
const forget = (row: HTMLElement): void => {
  const n = byRow.get(row);
  if (n) byPath.get(key(n.path))?.delete(n);
};
let container: HTMLElement;
let pinBox: HTMLElement;
let smartBox: HTMLElement;
let netBox: HTMLElement;
let active: TNode | null = null;
let ctxHandler: (e: MouseEvent, path: string, isDir: boolean) => void = () => {};

export const onTreeContext = (fn: typeof ctxHandler): void => {
  ctxHandler = fn;
};

const makeRow = (
  label: string,
  path: string,
  isDir: boolean,
  depth: number,
  iconName: string,
  ext = '',
): TNode => {
  const twisty = h('span', { class: 'twisty' });
  if (isDir) twisty.append(icon('chevron'));
  const row = h(
    'div',
    {
      class: 'tree-row',
      role: 'treeitem',
      tabindex: '-1',
      'data-path': path,
      'data-dir': isDir ? '1' : '0',
      title: path,
      'aria-expanded': isDir ? 'false' : undefined,
    },
    twisty,
    icon(iconName, isDir ? 'k-folder' : fileKind(ext)),
    h('span', { class: 'tree-label', text: label }),
  );
  row.style.paddingLeft = `${6 + depth * 12}px`;
  const node: TNode = { path, isDir, depth, row, twisty, kids: null, loaded: false, expanded: false };
  byRow.set(row, node);
  const k = key(path);
  if (!byPath.has(k)) byPath.set(k, new Set());
  byPath.get(k)!.add(node);
  return node;
};

const loadKids = async (n: TNode, retry = true): Promise<void> => {
  let list: Entry[];
  try {
    list = await api.listDir(n.path, settings.get().showHidden);
  } catch (e) {
    const msg = errText(e);
    // A server that needs a password or a host-key decision first (A15.3).
    if (msg.startsWith('P6R:') && retry) {
      if (await (await import('./remoteui')).unlock(n.path, msg)) return loadKids(n, false);
      return;
    }
    toast(msg, 'error');
    return;
  }
  if (!n.kids) {
    n.kids = h('div', { class: 'tree-kids', role: 'group' });
    n.row.after(n.kids);
  }
  for (const child of n.kids.querySelectorAll<HTMLElement>('.tree-row')) forget(child);
  clear(n.kids);
  for (const e of list.slice(0, MAX_CHILDREN)) {
    const c = makeRow(e.name, e.path, e.is_dir, n.depth + 1, e.is_dir ? 'folder' : 'file', e.ext);
    n.kids.append(c.row);
  }
  if (list.length > MAX_CHILDREN) {
    n.kids.append(
      h('div', {
        class: 'tree-more',
        text: `… ${list.length - MAX_CHILDREN} more (open the folder to see all)`,
      }),
    );
  }
  n.loaded = true;
};

const setExpanded = async (n: TNode, expand: boolean): Promise<void> => {
  if (!n.isDir) return;
  if (expand && !n.loaded) await loadKids(n);
  n.expanded = expand;
  n.row.classList.toggle('open', expand);
  n.row.setAttribute('aria-expanded', String(expand));
  if (n.kids) n.kids.hidden = !expand;
};

const setActive = (n: TNode | null): void => {
  active?.row.classList.remove('active');
  active = n;
  if (n) {
    n.row.classList.add('active');
    n.row.scrollIntoView({ block: 'nearest' });
  }
};

/** Expand ancestors so `dir` is visible and highlight it. */
export const revealInTree = async (dir: string): Promise<void> => {
  if (isSmart(dir)) return markActiveSmart();
  const hits = roots.filter((n) => samePath(n.path, dir) || isInside(dir, n.path));
  // Prefer the deepest (most specific) root, e.g. "Documents" over "C:".
  const root = hits.sort((a, b) => b.path.length - a.path.length)[0];
  if (!root) return setActive(null);
  let n: TNode = root;
  while (!samePath(n.path, dir)) {
    await setExpanded(n, true);
    const next = [...(n.kids?.children ?? [])]
      .map((el) => nodeOf(el))
      .find((c) => c && c.isDir && (samePath(c.path, dir) || isInside(dir, c.path)));
    if (!next) break;
    n = next;
  }
  setActive(samePath(n.path, dir) ? n : null);
};

/** Re-read children of an expanded folder (after changes). */
export const refreshTreeNode = async (dir: string): Promise<void> => {
  for (const n of byPath.get(key(dir)) ?? []) if (n.loaded && n.expanded) await loadKids(n);
  if (cwd.get()) await revealInTree(cwd.get());
};

const visibleRows = (): HTMLElement[] =>
  [...container.querySelectorAll<HTMLElement>('.tree-row')].filter((r) => r.offsetParent !== null);

export const buildTree = async (host: HTMLElement): Promise<void> => {
  container = h('div', { class: 'tree', role: 'tree', tabindex: '0', 'aria-label': 'Folders' });
  pinBox = h('div');
  smartBox = h('div');
  container.append(pinBox, smartBox);
  host.append(container);
  renderPins();
  renderSmart();
  smartList.sub(renderSmart);
  tagTick.sub(renderSmart);
  let pinned = JSON.stringify(settings.get().pins);
  settings.sub(() => {
    const now = JSON.stringify(settings.get().pins);
    if (now !== pinned) {
      pinned = now;
      renderPins();
    }
  });
  const places: Place[] = await api.places();
  const sections: [string, Place[]][] = [
    ['Places', places.filter((p) => p.kind !== 'drive')],
    ['Drives', places.filter((p) => p.kind === 'drive')],
  ];
  for (const [title, list] of sections) {
    if (!list.length) continue;
    container.append(h('div', { class: 'tree-section', text: title }));
    for (const p of list) {
      const n = makeRow(p.name, p.path, true, 0, p.kind === 'drive' ? 'drive' : p.kind === 'home' ? 'home' : 'folder');
      roots.push(n);
      container.append(n.row);
    }
  }
  // NETWORK and DEVICES (A15): drawn by the lazy remoteui.ts once the window is up.
  netBox = h('div');
  container.append(netBox);
  ui.refreshNet = renderNet;
  setTimeout(renderNet, 400);

  on(container, 'click', (e) => {
    const row = (e.target as HTMLElement).closest<HTMLElement>('.tree-row');
    if (!row) return;
    const n = nodeOf(row);
    if (!n) return;
    row.focus({ preventScroll: true });
    if ((e.target as HTMLElement).closest('.twisty') && n.isDir) {
      void setExpanded(n, !n.expanded);
      return;
    }
    if (isSmart(n.path)) return void navigate(n.path);
    if (special(n.path)) return;
    if (n.isDir) {
      // First click opens the folder and expands it; clicking the folder that is
      // already open toggles it (collapse / expand) without navigating again.
      if (samePath(n.path, cwd.get())) return void setExpanded(n, !n.expanded);
      void setExpanded(n, true);
      void navigate(n.path);
    } else {
      void openEntry({ path: n.path, is_dir: false });
    }
  });

  on(container, 'contextmenu', (e) => {
    if (isEchoOfKeyboardMenu()) return void e.preventDefault();
    const row = (e.target as HTMLElement).closest<HTMLElement>('.tree-row');
    if (!row) return;
    e.preventDefault();
    ctxHandler(e, row.dataset.path ?? '', row.dataset.dir === '1');
  });

  // Roving focus: tabbing into the tree lands on the current folder's row.
  on(container, 'focus', (e) => {
    if (e.target !== container) return;
    (container.querySelector<HTMLElement>('.tree-row.active') ?? visibleRows()[0])?.focus({ preventScroll: false });
  });

  on(container, 'keydown', (e) => {
    const rows = visibleRows();
    const cur = document.activeElement as HTMLElement;
    const i = rows.indexOf(cur);
    const n = nodeOf(cur);
    const focusAt = (j: number): void => rows[Math.max(0, Math.min(rows.length - 1, j))]?.focus();
    switch (e.key) {
      case 'ArrowDown':
        focusAt(i + 1);
        break;
      case 'ArrowUp':
        focusAt(i - 1);
        break;
      case 'ArrowRight':
        if (n?.isDir && !n.expanded) void setExpanded(n, true);
        else focusAt(i + 1);
        break;
      case 'ArrowLeft':
        if (n?.isDir && n.expanded) void setExpanded(n, false);
        else {
          const parentRow = cur.parentElement?.previousElementSibling as HTMLElement | null;
          if (parentRow?.classList.contains('tree-row')) parentRow.focus();
        }
        break;
      case 'Enter':
        if (n && special(n.path)) break;
        if (n && isSmart(n.path)) void navigate(n.path);
        else if (n) void (n.isDir ? navigate(n.path) : openEntry({ path: n.path, is_dir: false }));
        break;
      case 'Home':
        focusAt(0);
        break;
      case 'End':
        focusAt(rows.length - 1);
        break;
      case 'ContextMenu':
      case 'F10': {
        if (e.key === 'F10' && !e.shiftKey) return;
        if (!cur?.classList.contains('tree-row')) return;
        const r = cur.getBoundingClientRect();
        markKeyboardMenu();
        ctxHandler(new MouseEvent('contextmenu', { clientX: r.left + 24, clientY: r.bottom }), cur.dataset.path ?? '', cur.dataset.dir === '1');
        break;
      }
      default:
        return;
    }
    e.preventDefault();
  });

  ui.revealInTree = (dir) => void revealInTree(dir);
};

// ── NETWORK and DEVICES (A15) ───────────────────────────────────────────────

const clearBox = (box: HTMLElement): void => {
  for (const row of box.querySelectorAll<HTMLElement>('.tree-row')) forget(row);
  for (let i = roots.length - 1; i >= 0; i--) if (box.contains(roots[i].row)) roots.splice(i, 1);
  box.replaceChildren();
};

const netRow = (name: string, path: string, isDir: boolean, iconName: string, title?: string): HTMLElement => {
  const n = makeRow(name, path, isDir, 0, iconName);
  if (title) n.row.title = title;
  if (isDir) roots.push(n);
  return n.row;
};

const renderNet = (): void => void import('./remoteui').then((m) => m.renderNet(netBox, netRow, clearBox)).then(() => {
    if (cwd.get()) void revealInTree(cwd.get());
  });

/** Rows that act instead of opening a folder: "Connect to server…", a server (opens at its start folder). */
const special = (path: string): boolean => {
  if (path.startsWith('p6://action/')) return (void import('./remoteui').then((m) => m.treeAction(path)), true);
  const server = /^remote:\/\/([a-z0-9]+)\/$/.exec(path);
  if (server && !samePath(path, cwd.get())) return (void import('./remoteui').then((m) => m.openConn(server[1])), true);
  return false;
};

// ── Pinned folders (B4) ─────────────────────────────────────────────────────
// Rendered from settings only: no disk access at startup. A pin whose folder is
// gone simply reports the error when clicked.

const renderPins = (): void => {
  for (const row of pinBox.querySelectorAll<HTMLElement>('.tree-row')) forget(row);
  for (let i = roots.length - 1; i >= 0; i--) if (pinBox.contains(roots[i].row)) roots.splice(i, 1);
  const pins = settings.get().pins;
  pinBox.replaceChildren();
  if (!pins.length) return;
  pinBox.append(h('div', { class: 'tree-section', text: 'Pinned' }));
  for (const p of pins) {
    const n = makeRow(baseName(p) || p, p, true, 0, 'pin');
    roots.push(n);
    pinBox.append(n.row);
  }
  if (cwd.get()) void revealInTree(cwd.get());
};

// ── Smart folders and tags (A12.3, A12.4) ───────────────────────────────────

const renderSmart = (): void => {
  for (const row of smartBox.querySelectorAll<HTMLElement>('.tree-row')) forget(row);
  smartBox.replaceChildren();
  const list = smartList.get();
  if (list.length) {
    smartBox.append(h('div', { class: 'tree-section', text: 'Smart folders' }));
    for (const s of list) {
      const n = makeRow(s.name, smartPath(s.id), false, 0, 'smart');
      n.row.title = s.query;
      smartBox.append(n.row);
    }
  }
  const used = usedTags();
  if (used) {
    smartBox.append(h('div', { class: 'tree-section', text: 'Tags' }));
    TAG_COLORS.forEach((c, i) => {
      if (!(used & (1 << i))) return;
      const n = makeRow(tagNames[i], smartPath(`tag-${i}`), false, 0, 'file');
      const dot = h('span', { class: 'tag-dot big' });
      dot.style.background = `var(--tag-${c})`;
      n.row.querySelector('.ic')?.replaceWith(dot);
      n.row.title = `Everything tagged ${tagNames[i]}`;
      smartBox.append(n.row);
    });
  }
  if (isSmart(cwd.get())) markActiveSmart();
};

const markActiveSmart = (): void => {
  const hit = byPath.get(key(cwd.get()));
  setActive(hit ? [...hit][0] : null);
};

const pinIndex = (path: string): number => settings.get().pins.findIndex((p) => samePath(p, path));

export const togglePin = (path: string): void => {
  const pins = settings.get().pins;
  const i = pinIndex(path);
  updateSettings({ pins: i < 0 ? [...pins, path] : pins.filter((_, j) => j !== i) });
  toast(i < 0 ? `Pinned ${baseName(path) || path}` : `Unpinned ${baseName(path) || path}`);
};

const movePin = (i: number, by: number): void => {
  const pins = [...settings.get().pins];
  const j = i + by;
  if (j < 0 || j >= pins.length) return;
  [pins[i], pins[j]] = [pins[j], pins[i]];
  updateSettings({ pins });
};

/** Menu items for a folder: pin or unpin, and reorder a pinned one. */
export const pinItems = (path: string): MenuItem[] => {
  const i = pinIndex(path);
  if (i < 0) return [{ label: 'Pin to tree', keys: 'Ctrl+D', run: () => togglePin(path) }];
  const last = settings.get().pins.length - 1;
  return [
    { label: 'Unpin from tree', keys: 'Ctrl+D', run: () => togglePin(path) },
    { label: 'Move pin up', run: () => movePin(i, -1), disabled: i === 0 },
    { label: 'Move pin down', run: () => movePin(i, 1), disabled: i === last },
  ];
};

/** Tree row under a point (for drag-and-drop targets). */
export const treeFolderAt = (el: Element | null): string | null => {
  const row = el?.closest<HTMLElement>('.tree-row');
  return row && row.dataset.dir === '1' ? (row.dataset.path ?? null) : null;
};
