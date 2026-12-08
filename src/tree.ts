// Left tree: places + drives, lazily loaded. Folders open in the centre view on
// click; files open the configured way (Settings → Opening files). Follows the current folder.
import { isEchoOfKeyboardMenu, markKeyboardMenu } from './menu';
import { api, errText, type Entry, type Place } from './api';
import { navigate, openEntry, ui } from './actions';
import { toast } from './dialogs';
import { clear, h, isInside, on, samePath } from './dom';
import { fileKind, icon } from './icons';
import { cwd, settings } from './store';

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

const nodes = new Map<string, TNode>();
const key = (p: string): string => (p.includes('\\') ? p.toLowerCase() : p);
let container: HTMLElement;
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
  nodes.set(key(path), node);
  return node;
};

const loadKids = async (n: TNode): Promise<void> => {
  let list: Entry[];
  try {
    list = await api.listDir(n.path, settings.get().showHidden);
  } catch (e) {
    toast(errText(e), 'error');
    return;
  }
  if (!n.kids) {
    n.kids = h('div', { class: 'tree-kids', role: 'group' });
    n.row.after(n.kids);
  }
  for (const child of n.kids.querySelectorAll<HTMLElement>('.tree-row')) {
    nodes.delete(key(child.dataset.path ?? ''));
  }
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
  const roots = [...nodes.values()].filter((n) => n.depth === 0 && (samePath(n.path, dir) || isInside(dir, n.path)));
  // Prefer the deepest (most specific) root, e.g. "Documents" over "C:".
  const root = roots.sort((a, b) => b.path.length - a.path.length)[0];
  if (!root) return setActive(null);
  let n: TNode = root;
  while (!samePath(n.path, dir)) {
    await setExpanded(n, true);
    const next = [...(n.kids?.children ?? [])]
      .map((el) => nodes.get(key((el as HTMLElement).dataset.path ?? '')))
      .find((c) => c && c.isDir && (samePath(c.path, dir) || isInside(dir, c.path)));
    if (!next) break;
    n = next;
  }
  setActive(samePath(n.path, dir) ? n : null);
};

/** Re-read children of an expanded folder (after changes). */
export const refreshTreeNode = async (dir: string): Promise<void> => {
  const n = nodes.get(key(dir));
  if (n?.loaded && n.expanded) await loadKids(n);
  if (cwd.get()) await revealInTree(cwd.get());
};

const visibleRows = (): HTMLElement[] =>
  [...container.querySelectorAll<HTMLElement>('.tree-row')].filter((r) => r.offsetParent !== null);

export const buildTree = async (host: HTMLElement): Promise<void> => {
  container = h('div', { class: 'tree', role: 'tree', tabindex: '0', 'aria-label': 'Folders' });
  host.append(container);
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
      container.append(n.row);
    }
  }

  on(container, 'click', (e) => {
    const row = (e.target as HTMLElement).closest<HTMLElement>('.tree-row');
    if (!row) return;
    const n = nodes.get(key(row.dataset.path ?? ''));
    if (!n) return;
    row.focus({ preventScroll: true });
    if ((e.target as HTMLElement).closest('.twisty') && n.isDir) {
      void setExpanded(n, !n.expanded);
      return;
    }
    if (n.isDir) {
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
    const n = nodes.get(key(cur?.dataset?.path ?? ''));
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
        if (n) void (n.isDir ? navigate(n.path) : openEntry({ path: n.path, is_dir: false }));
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

/** Tree row under a point (for drag-and-drop targets). */
export const treeFolderAt = (el: Element | null): string | null => {
  const row = el?.closest<HTMLElement>('.tree-row');
  return row && row.dataset.dir === '1' ? (row.dataset.path ?? null) : null;
};
