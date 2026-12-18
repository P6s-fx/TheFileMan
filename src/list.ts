// Centre file list: virtualized Details / Tiles / Large icons views with sorting,
// selection (click / ctrl / shift / rubber-band), drag and drop (inside P6 and out
// to other apps), inline rename and keyboard.
//
// Every view is a grid of equal cells: Details is 1 column of rows, Tiles and
// Large icons are N columns. Only visible cells are in the DOM.
//
// Pointer rules:
//  - Details: press on a row's icon/name → select and drag; elsewhere → rubber-band
//  - Tiles / Icons: press on an item → select and drag; empty space → rubber-band
//  - dragging past the window edge hands the files to the OS (drop into other apps)
import { isEchoOfKeyboardMenu, markKeyboardMenu } from './menu';
import { api, errText, type Entry } from './api';
import { goUp, moveOrCopy, openEntry, refresh, renameTo, ui } from './actions';
import { confirmDialog, toast } from './dialogs';
import { clear, formatDate, formatSize, h, on, samePath } from './dom';
import { fileKind, icon, typeLabel } from './icons';
import { activePane, clipboard, panes, settings, sortBy, type PaneId, type SortKey, type ViewMode } from './store';
import { rowHeight } from './theme';
import { treeFolderAt } from './tree';

const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });
const DRAG_THRESHOLD = 5;
const PAD = 6; // inner padding of grid views

interface Item extends HTMLElement {
  ico: HTMLElement;
  nm: HTMLElement;
  a?: HTMLElement;
  b?: HTMLElement;
  c?: HTMLElement;
}

let ctxHandler: (e: MouseEvent, entry: Entry | null) => void = () => {};
export const onListContext = (fn: typeof ctxHandler): void => {
  ctxHandler = fn;
};

interface Layout {
  mode: ViewMode;
  cols: number;
  w: number; // cell width (0 = full width, Details)
  h: number; // cell height
  pad: number;
}

// ── Thumbnails (made in Rust, thumbs.rs) ─────────────────────────────────────

const THUMB_BASE = navigator.userAgent.includes('Windows') ? 'http://p6thumb.localhost/t?' : 'p6thumb://localhost/t?';
/** Types worth asking for: pictures everywhere; on Windows also what the shell can preview. */
const THUMB_RE = navigator.userAgent.includes('Windows')
  ? /^(jpe?g|png|gif|bmp|webp|heic|heif|avif|tiff?|ico|jfif|cr2|cr3|nef|arw|dng|orf|rw2|raf|psd|mp4|mov|mkv|avi|wmv|webm|m4v|mts|m2ts|3gp|mpe?g|pdf|docx|xlsx|pptx)$/i
  : /^(jpe?g|png|gif|bmp|webp|jfif)$/i;
/** Thumbnail box in CSS pixels per view. */
const THUMB_CSS: Record<ViewMode, number> = { details: 0, tiles: 40, icons: 64, photos: 0 };
const BUCKETS = [64, 96, 128, 192, 256, 384, 512];

type Gesture =
  | { kind: 'band'; x0: number; y0: number; base: Set<string>; moved: boolean }
  | { kind: 'item'; x0: number; y0: number; i: number; dragging: boolean; ghost: HTMLElement | null; target: HTMLElement | null };

let draggingOut = false;

/** True while files are being dragged from P6 into another app. */
export const isDraggingOut = (): boolean => draggingOut;

/** What main.ts and the other modules can ask of one file list. */
export interface ListApi {
  startRename: (path: string) => void;
  selectInList: (path: string) => void;
  focus: () => void;
  getScroll: () => number;
  setScroll: (y: number) => void;
  openFilter: () => void;
  /** The folder's entries in the order shown. */
  view: () => Entry[];
  /** Compare marks per path (compare panes), or null to clear them. */
  setMarks: (marks: Map<string, Mark> | null) => void;
}

/** How an item compares with the other pane. */
export type Mark = 'only' | 'newer' | 'older' | 'diff';
const MARK_TEXT: Record<Mark, string> = {
  only: 'Only in this pane',
  newer: 'Newer than in the other pane',
  older: 'Older than in the other pane',
  diff: 'Different from the other pane (size or kind)',
};

const createList = (host: HTMLElement, idx: PaneId): ListApi => {
  // This list's own folder, listing and selection (not the active pane's).
  const { cwd, entries, selection } = panes[idx];
  let marks: Map<string, Mark> | null = null;

  let view: Entry[] = [];
  let indexOf = new Map<string, number>();
  let anchor = -1;
  let cursor = -1;

  let scroller: HTMLElement;
  let head: HTMLElement;
  let spacer: HTMLElement;
  let rowsHost: HTMLElement;
  let emptyMsg: HTMLElement;
  let band: HTMLElement;
  let pool: Item[] = [];

  let L: Layout = { mode: 'details', cols: 1, w: 0, h: 22, pad: 0 };

  const computeLayout = (): Layout => {
    const s = settings.get();
    const mode = s.view;
    if (mode === 'details') return { mode, cols: 1, w: 0, h: rowHeight(), pad: 0 };
    const avail = Math.max(1, scroller.clientWidth - PAD * 2);
    const minW = mode === 'tiles' ? 250 : mode === 'photos' ? 150 + s.fontSize * 3 : 96 + s.fontSize;
    const cols = Math.max(1, Math.floor(avail / minW));
    const w = Math.floor(avail / cols);
    const h =
      mode === 'tiles' ? Math.max(52, Math.round(s.fontSize * 3.6 + 10)) : mode === 'photos' ? Math.round(w * 0.75 + s.fontSize * 1.4 + 16) : Math.round(66 + s.fontSize * 2.7);
    return { mode, cols, w, h, pad: PAD };
  };

  const cellPos = (i: number): { x: number; y: number } => ({
    x: L.pad + (i % L.cols) * L.w,
    y: L.pad + Math.floor(i / L.cols) * L.h,
  });

  /** Re-measure; rebuild the DOM pool when the view mode changes. */
  const relayout = (): void => {
    const next = computeLayout();
    const modeChanged = next.mode !== L.mode || pool.length === 0;
    L = next;
    if (modeChanged) {
      for (const it of pool) it.remove();
      pool = [];
      scroller.className = `list-body v-${L.mode}`;
      head.hidden = L.mode !== 'details';
      endRename(false);
    }
    scroller.style.setProperty('--iw', `${L.w}px`);
    scroller.style.setProperty('--ih', `${L.h}px`);
    spacer.style.height = `${Math.ceil(view.length / L.cols) * L.h + L.pad * 2}px`;
    render();
  };

  // ── Sorting ─────────────────────────────────────────────────────────────────

  const sortEntries = (list: Entry[]): Entry[] => {
    const { key, asc } = sortBy.get();
    const dir = asc ? 1 : -1;
    const cmp: Record<SortKey, (a: Entry, b: Entry) => number> = {
      name: (a, b) => collator.compare(a.name, b.name),
      modified: (a, b) => a.modified - b.modified,
      size: (a, b) => a.size - b.size,
      type: (a, b) => collator.compare(a.ext, b.ext) || collator.compare(a.name, b.name),
    };
    return [...list].sort((a, b) => {
      if (a.is_dir !== b.is_dir) return a.is_dir ? -1 : 1;
      return cmp[key](a, b) * dir || collator.compare(a.name, b.name);
    });
  };

  // ── Filter (type to keep only matching names) ───────────────────────────────

  let filterText = '';
  let filterBar: HTMLElement;
  let filterInput: HTMLInputElement;
  let filterCount: HTMLElement;

  const setFilter = (text: string): void => {
    filterText = text.toLowerCase();
    filterBar.hidden = !text && document.activeElement !== filterInput;
    rebuildView();
  };

  /** Open the filter box (optionally with a first character). */
  const openFilter = (first = ''): void => {
    filterBar.hidden = false;
    if (first) filterInput.value += first;
    filterInput.focus();
    setFilter(filterInput.value);
  };

  const closeFilter = (): void => {
    filterInput.value = '';
    filterBar.hidden = true;
    setFilter('');
    scroller.focus({ preventScroll: true });
  };

  const buildFilter = (): HTMLElement => {
    filterInput = h('input', { class: 'filter-input', type: 'text', placeholder: 'Filter this folder', 'aria-label': 'Filter this folder', spellcheck: 'false' }) as HTMLInputElement;
    filterCount = h('span', { class: 'filter-count', 'aria-live': 'polite' });
    const x = h('button', { class: 'job-x', title: 'Clear filter (Esc)', 'aria-label': 'Clear filter', text: '✕' });
    on(x, 'click', closeFilter);
    on(filterInput, 'input', () => setFilter(filterInput.value));
    on(filterInput, 'keydown', (e) => {
      if (e.key === 'Escape') (e.preventDefault(), e.stopPropagation(), closeFilter());
      else if (e.key === 'Enter' || e.key === 'ArrowDown') {
        // To the list, on the first match.
        e.preventDefault();
        scroller.focus({ preventScroll: true });
        if (view.length) setCursor(0, false);
      }
    });
    on(filterInput, 'blur', () => {
      if (!filterInput.value) filterBar.hidden = true;
    });
    filterBar = h('div', { class: 'filter-bar' }, icon('search'), filterInput, filterCount, x);
    filterBar.hidden = true;
    return filterBar;
  };

  const rebuildView = (): void => {
    const all = entries.get();
    view = sortEntries(filterText ? all.filter((e) => e.name.toLowerCase().includes(filterText)) : all);
    if (filterCount) filterCount.textContent = filterText ? `${view.length} of ${all.length}` : '';
    indexOf = new Map(view.map((e, i) => [e.path, i]));
    emptyMsg.hidden = view.length > 0;
    emptyMsg.textContent = filterText ? 'Nothing here matches the filter' : 'This folder is empty';
    relayout();
  };

  // ── Rendering (virtualized) ─────────────────────────────────────────────────

  const makeItem = (): Item => {
    const ico = h('span', { class: 'ico' });
    const nm = h('span', { class: 'name' });
    let el: Item;
    if (L.mode === 'details') {
      const a = h('div', { class: 'c c-date' });
      const b = h('div', { class: 'c c-type' });
      const c = h('div', { class: 'c c-size' });
      el = Object.assign(h('div', { class: 'row', role: 'row' }, h('div', { class: 'c c-name' }, ico, nm), a, b, c), { ico, nm, a, b, c });
    } else if (L.mode === 'tiles') {
      const a = h('span', { class: 'sub' });
      const b = h('span', { class: 'sub' });
      el = Object.assign(h('div', { class: 'row', role: 'row' }, ico, h('div', { class: 'meta' }, nm, a, b)), { ico, nm, a, b });
    } else {
      el = Object.assign(h('div', { class: 'row', role: 'row' }, ico, nm), { ico, nm });
    }
    rowsHost.append(el);
    return el;
  };


  const thumbImg = (ico: HTMLElement, e: Entry): HTMLImageElement => {
    const css = L.mode === 'photos' ? Math.max(L.w, L.h) : THUMB_CSS[L.mode];
    const want = css * (window.devicePixelRatio || 1);
    const px = BUCKETS.find((b) => b >= want) ?? 512;
    const img = h('img', { class: 'thumb', alt: '', draggable: 'false', decoding: 'async' }) as HTMLImageElement;
    img.onload = () => ico.classList.add('thumbed');
    img.onerror = () => img.remove();
    img.src = `${THUMB_BASE}s=${px}&m=${e.modified}&p=${encodeURIComponent(e.path)}`;
    return img;
  };

  const displayName = (e: Entry): string =>
    settings.get().showExtensions || e.is_dir || !e.ext ? e.name : e.name.slice(0, -(e.ext.length + 1));

  const fillItem = (el: Item, e: Entry, i: number, sel: Set<string>, cutSet: Set<string>): void => {
    const { x, y } = cellPos(i);
    el.style.transform = `translate(${x}px, ${y}px)`;
    el.dataset.i = String(i);
    el.dataset.path = e.path;
    el.dataset.dir = e.is_dir ? '1' : '0';
    const isSel = sel.has(e.path);
    el.classList.toggle('sel', isSel);
    el.classList.toggle('cursor', i === cursor);
    el.classList.toggle('cut', cutSet.has(e.path));
    el.classList.toggle('hidden-file', e.hidden);
    const mk = marks?.get(e.path);
    if (el.dataset.mark !== (mk ?? '')) {
      if (mk) el.dataset.mark = mk;
      else delete el.dataset.mark;
    }
    el.setAttribute('aria-selected', String(isSel));
    const kind = e.is_dir ? 'k-folder' : fileKind(e.ext);
    const thumb = L.mode !== 'details' && !e.is_dir && settings.get().thumbnails && THUMB_RE.test(e.ext);
    const key = thumb ? `t:${e.path}:${e.modified}` : `${kind}:${L.mode === 'details' || e.is_dir ? '' : e.ext}`;
    if (el.ico.dataset.key !== key) {
      clear(el.ico);
      el.ico.classList.remove('thumbed');
      el.ico.append(icon(e.is_dir ? 'folder' : 'file', kind));
      // Large views show the extension on the file icon, like a label.
      if (L.mode !== 'details' && !e.is_dir && e.ext) el.ico.append(h('span', { class: `badge ${kind}`, text: e.ext.slice(0, 4).toUpperCase() }));
      if (thumb) el.ico.append(thumbImg(el.ico, e));
      el.ico.dataset.key = key;
    }
    el.nm.textContent = displayName(e);
    if (L.mode === 'details') {
      el.a!.textContent = formatDate(e.modified);
      el.b!.textContent = typeLabel(e.is_dir, e.ext);
      el.c!.textContent = e.is_dir ? '' : formatSize(e.size);
    } else if (L.mode === 'tiles') {
      el.a!.textContent = typeLabel(e.is_dir, e.ext);
      el.b!.textContent = e.is_dir ? formatDate(e.modified) : formatSize(e.size);
    }
    el.title = mk ? `${e.name}\n${MARK_TEXT[mk]}` : e.name;
    el.hidden = false;
  };

  const render = (): void => {
    if (!scroller) return;
    const buffer = L.mode === 'details' ? 8 : 2;
    const rowsTotal = Math.ceil(view.length / L.cols);
    const firstRow = Math.max(0, Math.floor((scroller.scrollTop - L.pad) / L.h) - buffer);
    const lastRow = Math.min(rowsTotal, Math.ceil((scroller.scrollTop + scroller.clientHeight) / L.h) + buffer);
    const first = firstRow * L.cols;
    const last = Math.min(view.length, lastRow * L.cols);
    const need = Math.max(0, last - first);
    while (pool.length < need) pool.push(makeItem());
    const sel = selection.get();
    const clip = clipboard.get();
    const cutSet = new Set(clip?.cut ? clip.paths : []);
    for (let k = 0; k < pool.length; k++) {
      const i = first + k;
      if (k < need && i < view.length) fillItem(pool[k], view[i], i, sel, cutSet);
      else pool[k].hidden = true;
    }
    positionRenameBox();
  };

  const scrollToIndex = (i: number): void => {
    const top = cellPos(i).y;
    if (top < scroller.scrollTop + L.pad) scroller.scrollTop = top - L.pad;
    else if (top + L.h > scroller.scrollTop + scroller.clientHeight) scroller.scrollTop = top + L.h + L.pad - scroller.clientHeight;
  };

  // ── Selection ───────────────────────────────────────────────────────────────

  const setCursor = (i: number, extend: boolean, toggle = false): void => {
    if (!view.length) return;
    i = Math.max(0, Math.min(view.length - 1, i));
    cursor = i;
    if (extend && anchor >= 0) {
      const [a, b] = anchor < i ? [anchor, i] : [i, anchor];
      selection.set(new Set(view.slice(a, b + 1).map((e) => e.path)));
    } else if (toggle) {
      const s = new Set(selection.get());
      const p = view[i].path;
      if (s.has(p)) s.delete(p);
      else s.add(p);
      anchor = i;
      selection.set(s);
    } else {
      anchor = i;
      selection.set(new Set([view[i].path]));
    }
    scrollToIndex(i);
  };

  // Pointer capture retargets click/dblclick to the list itself, so find the item by position.
  const rowFromEvent = (e: MouseEvent): HTMLElement | null =>
    (document.elementFromPoint(e.clientX, e.clientY) ?? (e.target as Element))?.closest<HTMLElement>('.row') ?? null;

  // ── Rubber band + drag and drop ─────────────────────────────────────────────

  let gesture: Gesture | null = null;
  let autoScroll = 0;

  const contentPoint = (e: PointerEvent): { x: number; y: number } => {
    const r = scroller.getBoundingClientRect();
    return { x: e.clientX - r.left + scroller.scrollLeft, y: e.clientY - r.top + scroller.scrollTop };
  };

  const updateBand = (e: PointerEvent): void => {
    if (gesture?.kind !== 'band') return;
    const p = contentPoint(e);
    const x = Math.min(p.x, gesture.x0);
    const y = Math.min(p.y, gesture.y0);
    const w = Math.abs(p.x - gesture.x0);
    const hgt = Math.abs(p.y - gesture.y0);
    if (!gesture.moved && w + hgt < DRAG_THRESHOLD) return;
    gesture.moved = true;
    Object.assign(band.style, { left: `${x}px`, top: `${y}px`, width: `${w}px`, height: `${hgt}px` });
    band.hidden = false;
    const r0 = Math.max(0, Math.floor((y - L.pad) / L.h));
    const r1 = Math.floor((y + hgt - L.pad) / L.h);
    let c0 = 0;
    let c1 = 0;
    if (L.cols > 1) {
      c0 = Math.max(0, Math.floor((x - L.pad) / L.w));
      c1 = Math.min(L.cols - 1, Math.floor((x + w - L.pad) / L.w));
    }
    const s = new Set(gesture.base);
    for (let r = r0; r <= r1; r++) {
      for (let c = c0; c <= c1; c++) {
        const i = r * L.cols + c;
        if (i >= 0 && i < view.length) s.add(view[i].path);
      }
    }
    selection.set(s);
  };

  const dropTargetAt = (x: number, y: number): HTMLElement | null => {
    const el = document.elementFromPoint(x, y);
    // A folder, or the other pane's empty space (its own folder).
    const row = el?.closest<HTMLElement>('.row[data-dir="1"], .tree-row[data-dir="1"], .crumb[data-path], .tab[data-path], .list-body[data-path]');
    if (!row || row === scroller) return null;
    if (row.classList.contains('list-body') && samePath(row.dataset.path ?? '', cwd.get())) return null; // same folder
    const path = row.dataset.path ?? '';
    if (selection.get().has(path)) return null; // can't drop onto itself
    return row;
  };

  const startDrag = (g: Extract<Gesture, { kind: 'item' }>): void => {
    g.dragging = true;
    const n = selection.get().size;
    g.ghost = h('div', { class: 'drag-ghost', text: n === 1 ? view[g.i].name : `${n} items` });
    document.body.append(g.ghost);
    document.body.classList.add('dragging');
  };

  const endGesture = (e: PointerEvent, cancelled = false): void => {
    const g = gesture;
    gesture = null;
    cancelAnimationFrame(autoScroll);
    band.hidden = true;
    document.body.classList.remove('dragging');
    if (g?.kind === 'item') {
      g.ghost?.remove();
      g.target?.classList.remove('drop');
      if (g.dragging && g.target && !cancelled) {
        const dest = g.target.dataset.path ?? treeFolderAt(g.target);
        if (dest) void moveOrCopy([...selection.get()], dest, !(e.ctrlKey || e.metaKey));
      }
    }
  };

  /** The pointer left the window mid-drag: hand the files to the OS drag loop. */
  const dragOut = (e: PointerEvent): void => {
    const paths = [...selection.get()];
    if (scroller.hasPointerCapture(e.pointerId)) scroller.releasePointerCapture(e.pointerId);
    endGesture(e, true);
    if (!paths.length) return;
    draggingOut = true;
    api
      .dragOut(paths)
      .then((r) => {
        if (r === 'move') void refresh();
      })
      .catch((err) => toast(errText(err), 'error'))
      // OS drop events for our own window can arrive just after the loop ends.
      .finally(() => setTimeout(() => (draggingOut = false), 400));
  };

  const outsideWindow = (e: PointerEvent): boolean =>
    e.clientX <= 0 || e.clientY <= 0 || e.clientX >= window.innerWidth - 1 || e.clientY >= window.innerHeight - 1;

  const autoScrollLoop = (clientY: number): void => {
    cancelAnimationFrame(autoScroll);
    const r = scroller.getBoundingClientRect();
    const edge = 28;
    const dy = clientY < r.top + edge ? -14 : clientY > r.bottom - edge ? 14 : 0;
    if (!dy) return;
    const step = (): void => {
      scroller.scrollTop += dy;
      autoScroll = requestAnimationFrame(step);
    };
    autoScroll = requestAnimationFrame(step);
  };

  // ── Inline rename ───────────────────────────────────────────────────────────

  let renameBox: HTMLInputElement | null = null;
  let renamePath = '';

  const positionRenameBox = (): void => {
    if (!renameBox) return;
    const i = indexOf.get(renamePath);
    if (i === undefined) return endRename(false);
    const { x, y } = cellPos(i);
    const s = renameBox.style;
    if (L.mode === 'details') Object.assign(s, { left: '32px', top: `${y}px`, width: 'min(420px, 60%)' });
    else if (L.mode === 'tiles') Object.assign(s, { left: `${x + 58}px`, top: `${y + 6}px`, width: `${L.w - 66}px` });
    else Object.assign(s, { left: `${x + 4}px`, top: `${y + (L.mode === 'photos' ? L.h - 30 : 60)}px`, width: `${L.w - 8}px` });
  };

  const endRename = (commit: boolean): void => {
    if (!renameBox) return;
    const box = renameBox;
    renameBox = null;
    const value = box.value.trim();
    box.remove();
    if (commit) void renameTo(renamePath, value);
    scroller.focus({ preventScroll: true });
  };

  const startRename = (path: string): void => {
    const i = indexOf.get(path);
    if (i === undefined) return;
    endRename(false);
    scrollToIndex(i);
    const e = view[i];
    renamePath = path;
    renameBox = h('input', { class: 'rename-box', value: e.name, spellcheck: 'false', 'aria-label': 'New name' });
    rowsHost.append(renameBox);
    positionRenameBox();
    renameBox.focus();
    const dot = e.is_dir ? -1 : e.name.lastIndexOf('.');
    renameBox.setSelectionRange(0, dot > 0 ? dot : e.name.length);
    const box = renameBox;
    on(box, 'keydown', (ev) => {
      ev.stopPropagation();
      if (ev.key === 'Enter') endRename(true);
      else if (ev.key === 'Escape') endRename(false);
    });
    on(box, 'blur', () => {
      if (renameBox === box) endRename(true);
    });
  };

  // ── Keyboard ────────────────────────────────────────────────────────────────

  let typeAhead = '';
  let typeAheadTimer = 0;

  const onKey = (e: KeyboardEvent): void => {
    const ctrl = e.ctrlKey || e.metaKey;
    const cols = L.cols;
    const pageRows = Math.max(1, Math.floor(scroller.clientHeight / L.h) - 1);
    const k = e.key;
    const grid = L.mode !== 'details';
    if (k === 'ContextMenu' || (k === 'F10' && e.shiftKey)) {
      // Keyboard context menu: for the selection at the cursor, else the folder background.
      const entry = cursor >= 0 && selection.get().has(view[cursor].path) ? view[cursor] : null;
      if (entry) scrollToIndex(cursor);
      const row = entry ? rowsHost.querySelector<HTMLElement>(`[data-i="${cursor}"]`) : null;
      const r = (row ?? scroller).getBoundingClientRect();
      e.preventDefault();
      markKeyboardMenu();
      return ctxHandler(new MouseEvent('contextmenu', { clientX: r.left + 24, clientY: row ? r.bottom : r.top + 8 }), entry);
    }
    if (k === 'ArrowDown') setCursor(cursor < 0 ? 0 : cursor + cols, e.shiftKey);
    else if (k === 'ArrowUp') setCursor(cursor < 0 ? 0 : cursor - cols, e.shiftKey);
    else if (grid && k === 'ArrowRight') setCursor(cursor + 1, e.shiftKey);
    else if (grid && k === 'ArrowLeft') setCursor(Math.max(0, cursor - 1), e.shiftKey);
    else if (k === 'PageDown') setCursor(cursor + pageRows * cols, e.shiftKey);
    else if (k === 'PageUp') setCursor(cursor - pageRows * cols, e.shiftKey);
    else if (k === 'Home') setCursor(0, e.shiftKey);
    else if (k === 'End') setCursor(view.length - 1, e.shiftKey);
    else if (k === ' ' && ctrl && cursor >= 0 && settings.get().ctrlSpace === 'select') setCursor(cursor, false, true);
    else if (k === ' ' && ctrl && cursor >= 0 && !view[cursor].is_dir) ui.preview(view[cursor].path);
    else if (k === ' ' && cursor >= 0 && !view[cursor].is_dir) ui.preview(view[cursor].path);
    else if (k === 'Enter' && cursor >= 0) {
      const sel = view.filter((x) => selection.get().has(x.path));
      const files = sel.filter((x) => !x.is_dir);
      if (sel.length === 1) void openEntry(sel[0]);
      else if (files.length > 10) void confirmDialog('Open files', `Open ${files.length} files, each in its own app window?`, 'Open all').then((ok) => ok && files.forEach((x) => void openEntry(x)));
      else files.forEach((x) => void openEntry(x));
    } else if (k === 'Backspace') goUp();
    else if (k === 'F2' && selection.get().size > 1) ui.batchRename();
    else if (k === 'F2' && cursor >= 0) startRename(view[cursor].path);
    else if (k === '/' && !ctrl && !e.altKey) openFilter();
    else if (k === 'Escape' && filterText) closeFilter();
    else if (k.length === 1 && !ctrl && !e.altKey && k !== ' ' && settings.get().typing === 'filter') openFilter(k);
    else if (k.length === 1 && !ctrl && !e.altKey && k !== ' ') {
      clearTimeout(typeAheadTimer);
      typeAhead += k.toLowerCase();
      typeAheadTimer = window.setTimeout(() => (typeAhead = ''), 700);
      const start = typeAhead.length === 1 ? cursor + 1 : Math.max(cursor, 0);
      const n = view.length;
      for (let j = 0; j < n; j++) {
        const idx = (start + j) % n;
        if (view[idx].name.toLowerCase().startsWith(typeAhead)) {
          setCursor(idx, false);
          break;
        }
      }
    } else return;
    e.preventDefault();
  };

  // ── Column header ───────────────────────────────────────────────────────────

  const header = (): HTMLElement => {
    const cols: [SortKey, string, string][] = [
      ['name', 'Name', 'c-name'],
      ['modified', 'Modified', 'c-date'],
      ['type', 'Type', 'c-type'],
      ['size', 'Size', 'c-size'],
    ];
    const el = h('div', { class: 'list-head', role: 'row' });
    const paint = (): void => {
      clear(el);
      const { key, asc } = sortBy.get();
      for (const [k, label, cls] of cols) {
        const b = h('button', { class: `c ${cls}${k === key ? ' sorted' : ''}`, role: 'columnheader' }, label + (k === key ? (asc ? ' ▲' : ' ▼') : ''));
        on(b, 'click', () => {
          const cur = sortBy.get();
          sortBy.set({ key: k, asc: cur.key === k ? !cur.asc : true });
        });
        el.append(b);
      }
    };
    paint();
    sortBy.sub(paint);
    return el;
  };

  // ── Build ───────────────────────────────────────────────────────────────────

  spacer = h('div', { class: 'spacer' });
  rowsHost = h('div', { class: 'rows' });
  band = h('div', { class: 'band' });
  band.hidden = true;
  emptyMsg = h('div', { class: 'empty', text: 'This folder is empty' });
  emptyMsg.hidden = true;
  rowsHost.append(band);
  scroller = h('div', { class: 'list-body', tabindex: '0', role: 'grid', 'aria-label': 'Files', 'aria-multiselectable': 'true' }, spacer, rowsHost, emptyMsg);
  head = header();
  host.append(buildFilter(), head, scroller);
  // A new folder starts unfiltered.
  let lastDir = cwd.get();
  cwd.sub(() => {
    if (samePath(lastDir, cwd.get())) return;
    lastDir = cwd.get();
    if (filterText || !filterBar.hidden) {
      filterInput.value = '';
      filterText = '';
      filterBar.hidden = true;
    }
  });

  on(scroller, 'scroll', () => requestAnimationFrame(render), { passive: true });
  let lastWidth = 0;
  new ResizeObserver(() => {
    // Column count depends on width; Details only needs a re-render.
    if (L.mode !== 'details' && scroller.clientWidth !== lastWidth) relayout();
    else render();
    lastWidth = scroller.clientWidth;
  }).observe(scroller);

  on(scroller, 'pointerdown', (e) => {
    if (e.button !== 0 || (e.target as HTMLElement).closest('.rename-box')) return;
    scroller.focus({ preventScroll: true });
    const row = rowFromEvent(e);
    const grabbable = L.mode === 'details' ? (e.target as HTMLElement).closest('.c-name .ico, .c-name .name') : row;
    const ctrl = e.ctrlKey || e.metaKey;
    if (row && grabbable) {
      const i = Number(row.dataset.i);
      if (e.shiftKey) setCursor(i, true);
      else if (ctrl) setCursor(i, false, true);
      else if (!selection.get().has(view[i].path)) setCursor(i, false);
      else cursor = i;
      gesture = { kind: 'item', x0: e.clientX, y0: e.clientY, i, dragging: false, ghost: null, target: null };
    } else {
      const p = contentPoint(e);
      if (row && !ctrl && !e.shiftKey) setCursor(Number(row.dataset.i), false);
      else if (row && e.shiftKey) setCursor(Number(row.dataset.i), true);
      else if (!row && !ctrl) selection.set(new Set());
      gesture = { kind: 'band', x0: p.x, y0: p.y, base: ctrl ? new Set(selection.get()) : new Set(), moved: false };
    }
    scroller.setPointerCapture(e.pointerId);
  });

  on(scroller, 'pointermove', (e) => {
    if (!gesture) return;
    if (gesture.kind === 'band') {
      updateBand(e);
      autoScrollLoop(e.clientY);
      return;
    }
    const g = gesture;
    if (!g.dragging && Math.hypot(e.clientX - g.x0, e.clientY - g.y0) > DRAG_THRESHOLD) startDrag(g);
    if (!g.dragging || !g.ghost) return;
    if (outsideWindow(e)) return dragOut(e);
    g.ghost.style.transform = `translate(${e.clientX + 14}px, ${e.clientY + 10}px)`;
    g.ghost.classList.toggle('copy', e.ctrlKey || e.metaKey);
    const t = dropTargetAt(e.clientX, e.clientY);
    if (t !== g.target) {
      g.target?.classList.remove('drop');
      t?.classList.add('drop');
      g.target = t;
    }
    autoScrollLoop(e.clientY);
  });

  on(scroller, 'pointerup', (e) => {
    const g = gesture;
    if (g?.kind === 'item' && !g.dragging && !e.ctrlKey && !e.shiftKey && !e.metaKey) setCursor(g.i, false);
    endGesture(e);
  });
  on(scroller, 'pointercancel', (e) => endGesture(e, true));
  on(window, 'keydown', (e) => {
    if (e.key === 'Escape' && gesture) endGesture(e as unknown as PointerEvent, true);
  });

  on(scroller, 'dblclick', (e) => {
    const row = rowFromEvent(e);
    if (row) void openEntry(view[Number(row.dataset.i)]);
  });

  // Middle-click a folder: open it in a new tab.
  on(scroller, 'auxclick', (e) => {
    if (e.button !== 1) return;
    const row = rowFromEvent(e);
    if (row?.dataset.dir === '1' && row.dataset.path) ui.openInNewTab(row.dataset.path);
  });

  // Ctrl + wheel switches view, like other file managers.
  on(
    scroller,
    'wheel',
    (e) => {
      if (!e.ctrlKey) return;
      e.preventDefault();
      const order: ViewMode[] = ['details', 'tiles', 'icons', 'photos'];
      const i = order.indexOf(settings.get().view) + (e.deltaY < 0 ? 1 : -1);
      if (i >= 0 && i < order.length) ui.setView(order[i]);
    },
    { passive: false },
  );

  on(scroller, 'contextmenu', (e) => {
    e.preventDefault();
    if (isEchoOfKeyboardMenu()) return void e.preventDefault();
    const row = rowFromEvent(e);
    let entry: Entry | null = null;
    if (row) {
      const i = Number(row.dataset.i);
      entry = view[i];
      if (!selection.get().has(entry.path)) setCursor(i, false);
    } else {
      selection.set(new Set());
    }
    ctxHandler(e, entry);
  });

  on(scroller, 'keydown', onKey);

  let shownDir = '';
  entries.sub(() => {
    if (!samePath(shownDir, cwd.get())) {
      // New folder: reset scroll and cursor. A refresh of the same folder keeps them.
      shownDir = cwd.get();
      cursor = -1;
      anchor = -1;
      scroller.scrollTop = 0;
    }
    rebuildView();
  });
  sortBy.sub(rebuildView);
  selection.sub(render);
  clipboard.sub(render);
  settings.sub(rebuildView);

  // Clicking or tabbing into this list makes its pane the active one.
  on(host, 'focusin', () => activePane.get() !== idx && activePane.set(idx));
  on(host, 'pointerdown', () => activePane.get() !== idx && activePane.set(idx), { capture: true });
  // Other panes and drop targets find this list's folder here.
  scroller.dataset.pane = String(idx);
  cwd.sub(() => (scroller.dataset.path = cwd.get()));
  rebuildView();

  return {
    startRename,
    selectInList: (path) => {
      const i = indexOf.get(path) ?? [...indexOf.entries()].find(([k]) => samePath(k, path))?.[1];
      if (i !== undefined) {
        setCursor(i, false);
        scroller.focus({ preventScroll: true });
      }
    },
    focus: () => scroller.focus(),
    getScroll: () => scroller.scrollTop,
    setScroll: (y) => {
      scroller.scrollTop = y;
      render();
    },
    openFilter: () => openFilter(),
    view: () => view,
    setMarks: (m) => {
      marks = m;
      render();
    },
  };
};

const lists: ListApi[] = [];
const current = (): ListApi => lists[activePane.get()] ?? lists[0];
/** One pane's list (tabs use pane 0's scroll position). */
export const listOf = (i: PaneId): ListApi | undefined => lists[i];

/** Build pane `idx`'s file list in `host`. The `ui` hooks act on the active pane's list. */
export const buildList = (host: HTMLElement, idx: PaneId = 0): void => {
  lists[idx] = createList(host, idx);
  if (idx !== 0) return;
  ui.startRename = (p) => current().startRename(p);
  ui.selectInList = (p) => current().selectInList(p);
  ui.focusList = () => current().focus();
  ui.getScroll = () => lists[0].getScroll();
  ui.setScroll = (y) => lists[0].setScroll(y);
  ui.filter = () => current().openFilter();
};

/** Folder under a client point inside the list (for OS file drops). */
export const listFolderAt = (x: number, y: number): string | null => {
  const row = document.elementFromPoint(x, y)?.closest<HTMLElement>('.row[data-dir="1"]');
  return row?.dataset.path ?? null;
};

export const listViewCount = (): number => current()?.view().length ?? 0;

/** The active pane's entries in the order shown. */
export const viewEntries = (): Entry[] => current()?.view() ?? [];
