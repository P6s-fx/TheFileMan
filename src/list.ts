// Centre file list: virtualized Details / Tiles / Large icons views with sorting,
// selection (click / ctrl / shift / rubber-band), drag and drop (inside P6 and out
// to other apps), inline rename and keyboard.
//
// Every view is a grid of equal cells: Details is 1 column of rows, Tiles,
// Large icons and Photos are N columns. With grouping (A11.3) each group starts
// a new row under a header row. Only visible cells and headers are in the DOM.
//
// Pointer rules:
//  - Details: press on a row's icon/name → select and drag; elsewhere → rubber-band
//  - Tiles / Icons: press on an item → select and drag; empty space → rubber-band
//  - dragging past the window edge hands the files to the OS (drop into other apps)
import { insideArchive } from './archives';
import { isEchoOfKeyboardMenu, markKeyboardMenu } from './menu';
import { api, errText, type Entry } from './api';
import { goUp, moveOrCopy, openEntry, refresh, renameTo, ui } from './actions';
import { confirmDialog, toast } from './dialogs';
import { clear, formatDate, formatSize, h, isVirtual, on, samePath } from './dom';
import { fileKind, icon, typeLabel } from './icons';
import { activePane, clipboard, panes, settings, type ColKey, type PaneId, type ViewMode } from './store';
import { COLS, COL_ORDER, NAME_MIN, columnsWidth, comparator, fitColumns, grouper, needsMeta } from './columns';
import { metaTick, sizeTick, wantMeta } from './meta';
import { tagDots, tagLabel, tagTick, tagsOf } from './tagstate';
import { gitTick } from './gitmark';
import { setViewState } from './views';
import { openMenu } from './menu';
import { addToShelf } from './shelfstate';
import { rowHeight } from './theme';
import { treeFolderAt } from './tree';

const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });
const DRAG_THRESHOLD = 5;
const PAD = 6; // inner padding of grid views

interface Item extends HTMLElement {
  ico: HTMLElement;
  nm: HTMLElement;
  /** Tag dots (A12.3). */
  dots: HTMLElement;
  a?: HTMLElement;
  b?: HTMLElement;
  /** Details: one cell per shown column after Name. */
  cells?: HTMLElement[];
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
  /** Select the group of the item at the cursor (grouped views). */
  selectGroup: () => void;
  /** Open the column chooser under the header (Details). */
  chooseColumns: () => void;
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
  // This list's own folder, listing, selection and view (not the active pane's).
  const { cwd, entries, selection, view: pv } = panes[idx];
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
  const heads: HTMLElement[] = [];

  let L: Layout = { mode: 'details', cols: 1, w: 0, h: 22, pad: 0 };
  /** Details columns shown after Name (the chosen ones that fit). */
  let shownCols: ColKey[] = [];

  // Groups: [label, first index, end index) over `view`; null = not grouped.
  let groups: { label: string; start: number; end: number }[] | null = null;
  // Rows: item rows hold items [start, end); header rows (group >= 0) hold a group's header.
  let rowY = new Float64Array(0);
  let rowH = new Float64Array(0);
  let rowStart = new Int32Array(0);
  let rowEnd = new Int32Array(0);
  let rowGroup = new Int32Array(0);
  let itemRow = new Int32Array(0);
  let rowCount = 0;
  let contentH = 0;

  const computeLayout = (): Layout => {
    const s = settings.get();
    const mode = pv.get().view;
    if (mode === 'details') return { mode, cols: 1, w: 0, h: rowHeight(), pad: 0 };
    const avail = Math.max(1, scroller.clientWidth - PAD * 2);
    const minW = mode === 'tiles' ? 250 : mode === 'photos' ? 150 + s.fontSize * 3 : 96 + s.fontSize;
    const cols = Math.max(1, Math.floor(avail / minW));
    const w = Math.floor(avail / cols);
    const h =
      mode === 'tiles' ? Math.max(52, Math.round(s.fontSize * 3.6 + 10)) : mode === 'photos' ? Math.round(w * 0.75 + s.fontSize * 1.4 + 16) : Math.round(66 + s.fontSize * 2.7);
    return { mode, cols, w, h, pad: PAD };
  };

  /** Lay out rows: items in rows of L.cols, each group under its header. */
  const buildRows = (): void => {
    const n = view.length;
    const headH = L.mode === 'details' ? Math.max(26, L.h + 6) : 34;
    scroller.style.setProperty('--grp-h', `${headH - 2}px`);
    const max = (groups?.length ?? 0) + Math.ceil(n / L.cols) + (groups?.length ?? 0);
    rowY = new Float64Array(max);
    rowH = new Float64Array(max);
    rowStart = new Int32Array(max);
    rowEnd = new Int32Array(max);
    rowGroup = new Int32Array(max);
    itemRow = new Int32Array(n);
    let r = 0;
    let y = L.pad;
    const push = (start: number, end: number, g: number, hh: number): void => {
      rowY[r] = y;
      rowH[r] = hh;
      rowStart[r] = start;
      rowEnd[r] = end;
      rowGroup[r] = g;
      if (g < 0) for (let i = start; i < end; i++) itemRow[i] = r;
      r++;
      y += hh;
    };
    const items = (start: number, end: number): void => {
      for (let i = start; i < end; i += L.cols) push(i, Math.min(i + L.cols, end), -1, L.h);
    };
    if (!groups) items(0, n);
    else
      groups.forEach((g, gi) => {
        push(g.start, g.end, gi, headH);
        items(g.start, g.end);
      });
    rowCount = r;
    contentH = y + L.pad;
  };

  /** The first row whose bottom is below `y`. */
  const rowAt = (y: number): number => {
    let lo = 0;
    let hi = rowCount - 1;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (rowY[mid] + rowH[mid] <= y) lo = mid + 1;
      else hi = mid;
    }
    return Math.max(0, lo);
  };

  const cellPos = (i: number): { x: number; y: number } => {
    const r = itemRow[i] ?? 0;
    return { x: L.pad + (i - rowStart[r]) * L.w, y: rowY[r] ?? L.pad };
  };

  /** Details: the grid template for Name plus the shown columns. */
  const applyColumns = (): void => {
    const width = scroller.clientWidth || host.clientWidth;
    const next = L.mode === 'details' ? fitColumns(pv.get().cols, width - 24) : [];
    const changed = next.join() !== shownCols.join();
    shownCols = next;
    host.style.setProperty('--grid', [`minmax(${NAME_MIN - 24}px, 1fr)`, ...shownCols.map((k) => `${COLS[k].w}px`)].join(' '));
    // Wider than the pane: the rows and the header scroll sideways together.
    host.style.setProperty('--minw', `${columnsWidth(shownCols) + 8}px`);
    if (changed) {
      for (const it of pool) it.remove();
      pool = [];
    }
    if (L.mode === 'details') paintHeader();
  };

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
    applyColumns();
    scroller.style.setProperty('--iw', `${L.w}px`);
    scroller.style.setProperty('--ih', `${L.h}px`);
    buildRows();
    spacer.style.height = `${contentH}px`;
    render();
  };

  // ── Sorting and grouping ────────────────────────────────────────────────────

  const sortEntries = (list: Entry[]): Entry[] => {
    const { sort, group } = pv.get();
    const cmp = comparator(sort);
    const g = grouper(group, sort);
    if (!g) {
      groups = null;
      return [...list].sort((a, b) => (a.is_dir !== b.is_dir ? (a.is_dir ? -1 : 1) : cmp(a, b)));
    }
    const of = new Map<Entry, { rank: number; label: string }>();
    for (const e of list) of.set(e, g.of(e));
    const out = [...list].sort((a, b) => {
      const ga = of.get(a)!;
      const gb = of.get(b)!;
      if (ga.rank !== gb.rank) return ga.rank - gb.rank;
      if (ga.label !== gb.label) return collator.compare(ga.label, gb.label) * g.labelDir || (ga.label < gb.label ? -1 : 1);
      return a.is_dir !== b.is_dir ? (a.is_dir ? -1 : 1) : cmp(a, b);
    });
    groups = [];
    out.forEach((e, i) => {
      const label = of.get(e)!.label;
      const last = groups![groups!.length - 1];
      if (last && last.label === label && last.end === i) last.end = i + 1;
      else groups!.push({ label, start: i, end: i + 1 });
    });
    return out;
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
    if (needsMeta(pv.get().sort)) wantMeta(all);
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
    const dots = h('span', { class: 'tags' });
    dots.hidden = true;
    let el: Item;
    if (L.mode === 'details') {
      const cells = shownCols.map((k) => h('div', { class: `c c-${k}${COLS[k].right ? ' c-right' : ''}`, role: 'gridcell' }));
      el = Object.assign(h('div', { class: 'row', role: 'row' }, h('div', { class: 'c c-name', role: 'gridcell' }, ico, nm, dots), ...cells), { ico, nm, dots, cells });
    } else if (L.mode === 'tiles') {
      const a = h('span', { class: 'sub' });
      const b = h('span', { class: 'sub' });
      el = Object.assign(h('div', { class: 'row', role: 'row' }, ico, h('div', { class: 'meta' }, nm, a, b), dots), { ico, nm, dots, a, b });
    } else {
      el = Object.assign(h('div', { class: 'row', role: 'row' }, ico, nm, dots), { ico, nm, dots });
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
    const thumb = L.mode !== 'details' && !e.is_dir && settings.get().thumbnails && THUMB_RE.test(e.ext) && !insideArchive(e.path) && !isVirtual(e.path);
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
    const tb = tagsOf(e.path);
    if (String(tb) !== (el.dots.dataset.b ?? '0')) {
      tagDots(tb, el.dots);
      el.dots.dataset.b = String(tb);
    }
    if (L.mode === 'details') {
      shownCols.forEach((k, j) => {
        const t = COLS[k].text(e);
        if (el.cells![j].textContent !== t) el.cells![j].textContent = t;
      });
    } else if (L.mode === 'tiles') {
      el.a!.textContent = typeLabel(e.is_dir, e.ext);
      el.b!.textContent = e.is_dir ? formatDate(e.modified) : formatSize(e.size);
    }
    const tl = tb ? `\nTags: ${tagLabel(tb)}` : '';
    el.title = (mk ? `${e.name}\n${MARK_TEXT[mk]}` : e.name) + tl;
    el.hidden = false;
  };

  /** A group header row (pooled like items). */
  const fillHead = (k: number, gi: number, y: number): void => {
    let el = heads[k];
    if (!el) {
      el = h('div', { class: 'grp-head', role: 'row' }, h('span', { class: 'grp-name' }), h('span', { class: 'grp-count' }));
      rowsHost.append(el);
      heads[k] = el;
    }
    const g = groups![gi];
    el.style.transform = `translate(0, ${y}px)`;
    el.dataset.g = String(gi);
    (el.firstChild as HTMLElement).textContent = g.label;
    (el.lastChild as HTMLElement).textContent = String(g.end - g.start);
    el.title = `${g.label}: ${g.end - g.start} — click to select this group`;
    el.hidden = false;
  };

  const render = (): void => {
    if (!scroller) return;
    const buffer = L.mode === 'details' ? 8 : 2;
    const top = scroller.scrollTop;
    const bottom = top + scroller.clientHeight;
    let r0 = Math.max(0, rowAt(top) - buffer);
    let r1 = r0;
    while (r1 < rowCount && rowY[r1] < bottom) r1++;
    r1 = Math.min(rowCount, r1 + buffer);
    if (!rowCount) r0 = r1 = 0;
    const sel = selection.get();
    const clip = clipboard.get();
    const cutSet = new Set(clip?.cut ? clip.paths : []);
    let k = 0;
    let hk = 0;
    const shown: Entry[] = [];
    for (let r = r0; r < r1; r++) {
      if (rowGroup[r] >= 0) {
        fillHead(hk++, rowGroup[r], rowY[r]);
        continue;
      }
      for (let i = rowStart[r]; i < rowEnd[r]; i++) {
        if (k >= pool.length) pool.push(makeItem());
        fillItem(pool[k++], view[i], i, sel, cutSet);
        shown.push(view[i]);
      }
    }
    for (; k < pool.length; k++) pool[k].hidden = true;
    for (; hk < heads.length; hk++) heads[hk].hidden = true;
    // Metadata for the extra columns on screen (read in Rust, then drawn).
    if (L.mode === 'details' && shownCols.some((c) => COLS[c].meta)) wantMeta(shown);
    positionRenameBox();
  };

  const scrollToIndex = (i: number): void => {
    const top = cellPos(i).y;
    // Keep the group header in view when moving to a group's first row.
    const r = itemRow[i];
    const lead = r > 0 && rowGroup[r - 1] >= 0 ? rowH[r - 1] : 0;
    if (top - lead < scroller.scrollTop + L.pad) scroller.scrollTop = top - lead - L.pad;
    else if (top + L.h > scroller.scrollTop + scroller.clientHeight) scroller.scrollTop = top + L.h + L.pad - scroller.clientHeight;
  };

  /** Item row `r`'s neighbour `step` item rows away (header rows skipped), clamped. */
  const itemRowFrom = (r: number, step: number): number => {
    let left = Math.abs(step);
    const dir = Math.sign(step);
    let at = r;
    while (left > 0) {
      let n = at + dir;
      while (n >= 0 && n < rowCount && rowGroup[n] >= 0) n += dir;
      if (n < 0 || n >= rowCount) break;
      at = n;
      left--;
    }
    return at;
  };

  /** The item `rows` item rows above/below `i`, in the same column where possible. */
  const vertical = (i: number, rows: number): number => {
    const r = itemRow[i];
    const col = i - rowStart[r];
    const t = itemRowFrom(r, rows);
    if (t === r) return rows > 0 ? rowEnd[r] - 1 : rowStart[r];
    return Math.min(rowStart[t] + col, rowEnd[t] - 1);
  };

  const selectRange = (start: number, end: number, add: boolean): void => {
    const s2 = add ? new Set(selection.get()) : new Set<string>();
    for (let i = start; i < end; i++) s2.add(view[i].path);
    anchor = start;
    cursor = start;
    selection.set(s2);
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
    let c0 = 0;
    let c1 = 0;
    if (L.cols > 1) {
      c0 = Math.max(0, Math.floor((x - L.pad) / L.w));
      c1 = Math.min(L.cols - 1, Math.floor((x + w - L.pad) / L.w));
    }
    const s = new Set(gesture.base);
    for (let r = rowAt(y); r < rowCount && rowY[r] < y + hgt; r++) {
      if (rowGroup[r] >= 0) continue;
      for (let c = c0; c <= c1; c++) {
        const i = rowStart[r] + c;
        if (i < rowEnd[r]) s.add(view[i].path);
      }
    }
    selection.set(s);
  };

  const dropTargetAt = (x: number, y: number): HTMLElement | null => {
    const el = document.elementFromPoint(x, y);
    // A folder, or the other pane's empty space (its own folder).
    const row = el?.closest<HTMLElement>('.row[data-dir="1"], .tree-row[data-dir="1"], .crumb[data-path], .tab[data-path], .list-body[data-path], .shelf-btn');
    if (!row || row === scroller) return null;
    if (row.classList.contains('shelf-btn')) return row;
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
      if (g.dragging && g.target?.classList.contains('shelf-btn') && !cancelled) {
        const sel = selection.get();
        addToShelf(view.filter((x) => sel.has(x.path)).map((x) => ({ path: x.path, is_dir: x.is_dir })));
      } else if (g.dragging && g.target && !cancelled) {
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
    // Items inside an archive are dragged as copies from P6's temporary folder (A13.2).
    const ready = insideArchive(paths[0]) ? Promise.all(paths.map((p) => api.archiveTemp(p))) : Promise.resolve(paths);
    ready
      .then((real) => api.dragOut(real))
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
    const pageRows = Math.max(1, Math.floor(scroller.clientHeight / L.h) - 1);
    const from = cursor < 0 ? 0 : cursor;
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
    if (k === 'ArrowDown') setCursor(cursor < 0 ? 0 : vertical(from, 1), e.shiftKey);
    else if (k === 'ArrowUp') setCursor(cursor < 0 ? 0 : vertical(from, -1), e.shiftKey);
    else if (grid && k === 'ArrowRight') setCursor(cursor + 1, e.shiftKey);
    else if (grid && k === 'ArrowLeft') setCursor(Math.max(0, cursor - 1), e.shiftKey);
    else if (k === 'PageDown' && view.length) setCursor(vertical(from, pageRows), e.shiftKey);
    else if (k === 'PageUp' && view.length) setCursor(vertical(from, -pageRows), e.shiftKey);
    else if (k === 'Home') setCursor(0, e.shiftKey);
    else if (k === 'End') setCursor(view.length - 1, e.shiftKey);
    else if (k === ' ' && ctrl && cursor >= 0 && settings.get().ctrlSpace === 'select') setCursor(cursor, false, true);
    else if (k === ' ' && ctrl && cursor >= 0 && !view[cursor].is_dir) ui.preview(view[cursor].path);
    else if (k === ' ' && cursor >= 0 && !view[cursor].is_dir) ui.preview(view[cursor].path);
    else if (k === 'Enter' && !e.altKey && cursor >= 0) {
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

  const headEl = h('div', { class: 'list-head', role: 'row' });

  /** Click: sort by this column (again: reverse). Shift+click: add it as the next key (again: reverse, then remove). */
  const sortClick = (k: ColKey, add: boolean): void => {
    const sort = pv.get().sort;
    const first = !['modified', 'created', 'taken', 'size', 'dims', 'duration'].includes(k);
    const at = sort.findIndex((r) => r.key === k);
    let next = sort.map((r) => ({ ...r }));
    if (!add) next = at === 0 ? [{ key: k, asc: !sort[0].asc }] : [{ key: k, asc: first }];
    else if (at < 0) next = [...next.slice(0, 2), { key: k, asc: first }];
    else if (at === 0 || next[at].asc === first) next[at].asc = !next[at].asc;
    else next.splice(at, 1);
    setViewState({ sort: next }, idx);
  };

  const chooseColumns = (x?: number, y?: number): void => {
    const cols = pv.get().cols;
    const r = headEl.getBoundingClientRect();
    const toggle = (k: ColKey): void => setViewState({ cols: cols.includes(k) ? cols.filter((c) => c !== k) : COL_ORDER.filter((c) => c === k || cols.includes(c)) }, idx);
    openMenu(x ?? r.left + 40, y ?? r.bottom, [
      ...COL_ORDER.map((k) => ({ label: `${cols.includes(k) ? '✓' : ' '}  ${COLS[k].label}`, run: () => toggle(k) })),
      'sep',
      { label: 'Default columns', run: () => setViewState({ cols: [...settings.get().viewCols] }, idx) },
    ]);
  };

  const paintHeader = (): void => {
    clear(headEl);
    const sort = pv.get().sort;
    for (const k of ['name' as ColKey, ...shownCols]) {
      const at = sort.findIndex((r) => r.key === k);
      const mark = at < 0 ? '' : `${sort[at].asc ? ' ▲' : ' ▼'}${sort.length > 1 ? at + 1 : ''}`;
      const b = h('button', { class: `c c-${k}${COLS[k].right ? ' c-right' : ''}${at >= 0 ? ' sorted' : ''}`, role: 'columnheader', title: `Sort by ${COLS[k].label.toLowerCase()} (Shift+click: then by)`, 'aria-sort': at === 0 ? (sort[0].asc ? 'ascending' : 'descending') : 'none' }, COLS[k].label + mark);
      on(b, 'click', (e) => sortClick(k, e.shiftKey));
      headEl.append(b);
    }
  };
  on(headEl, 'contextmenu', (e) => {
    e.preventDefault();
    chooseColumns(e.clientX, e.clientY);
  });

  // ── Build ───────────────────────────────────────────────────────────────────

  spacer = h('div', { class: 'spacer' });
  rowsHost = h('div', { class: 'rows' });
  band = h('div', { class: 'band' });
  band.hidden = true;
  emptyMsg = h('div', { class: 'empty', text: 'This folder is empty' });
  emptyMsg.hidden = true;
  rowsHost.append(band);
  scroller = h('div', { class: 'list-body', tabindex: '0', role: 'grid', 'aria-label': 'Files', 'aria-multiselectable': 'true' }, spacer, rowsHost, emptyMsg);
  head = h('div', { class: 'list-head-wrap' }, headEl);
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

  on(
    scroller,
    'scroll',
    () => {
      headEl.style.transform = scroller.scrollLeft ? `translateX(${-scroller.scrollLeft}px)` : '';
      requestAnimationFrame(render);
    },
    { passive: true },
  );
  let lastWidth = 0;
  new ResizeObserver(() => {
    // Column count depends on width; Details may show more or fewer columns.
    if (scroller.clientWidth === lastWidth) render();
    else if (L.mode !== 'details') relayout();
    else (applyColumns(), render());
    lastWidth = scroller.clientWidth;
  }).observe(scroller);

  on(scroller, 'pointerdown', (e) => {
    if (e.button !== 0 || (e.target as HTMLElement).closest('.rename-box')) return;
    scroller.focus({ preventScroll: true });
    const gh = (e.target as HTMLElement).closest<HTMLElement>('.grp-head');
    if (gh && groups) {
      // A group header selects its group (Ctrl adds it).
      const g = groups[Number(gh.dataset.g)];
      if (g) selectRange(g.start, g.end, e.ctrlKey || e.metaKey);
      return render();
    }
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
      const i = order.indexOf(pv.get().view) + (e.deltaY < 0 ? 1 : -1);
      if (i >= 0 && i < order.length) setViewState({ view: order[i] }, idx);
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
  pv.sub(rebuildView);
  // New metadata or folder sizes: re-sort only when the order depends on them.
  metaTick.sub(() => (needsMeta(pv.get().sort) ? rebuildView() : render()));
  sizeTick.sub(() => (pv.get().sort.some((r) => r.key === 'size') ? rebuildView() : render()));
  tagTick.sub(() => (pv.get().sort.some((r) => r.key === 'tags') || pv.get().group !== 'none' ? rebuildView() : render()));
  gitTick.sub(() => (pv.get().sort.some((r) => r.key === 'git') ? rebuildView() : render()));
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
    selectGroup: () => {
      const g = groups?.find((x) => cursor >= x.start && cursor < x.end);
      if (g) selectRange(g.start, g.end, false);
    },
    chooseColumns: () => chooseColumns(),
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
