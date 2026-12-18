// The Shelf panel (A11.6): what was collected, and Copy here / Move here into
// the active pane's folder. Copies and moves go through the transfer engine
// (conflict dialog, undo). Opened from the status bar or Ctrl+Alt+S.
import { api, type Entry } from './api';
import { moveOrCopy, openEntry, revealInList, ui } from './actions';
import { baseName, h, on, parentOf } from './dom';
import { fileKind, icon } from './icons';
import { clearShelf, removeFromShelf, shelf } from './shelfstate';
import { cwd } from './store';

let pop: HTMLElement | null = null;
let returnFocus: HTMLElement | null = null;

export const closeShelf = (): void => {
  if (!pop) return;
  pop.remove();
  pop = null;
  (returnFocus?.isConnected ? returnFocus : null)?.focus();
};

export const toggleShelf = (anchor: HTMLElement | null): void => (pop ? closeShelf() : openShelf(anchor));

export const openShelf = (anchor: HTMLElement | null): void => {
  returnFocus = document.activeElement as HTMLElement | null;
  const list = h('div', { class: 'shelf-list', role: 'listbox', 'aria-label': 'Items on the Shelf', 'aria-multiselectable': 'false' });
  const count = h('span', { class: 'shelf-count' });
  const copy = h('button', { class: 'btn primary', text: 'Copy here' });
  const move = h('button', { class: 'btn', text: 'Move here' });
  const clear = h('button', { class: 'btn', text: 'Clear' });
  const close = h('button', { class: 'job-x', title: 'Close (Esc)', 'aria-label': 'Close the Shelf', text: '✕' });
  const dest = h('div', { class: 'shelf-dest' });
  pop = h(
    'div',
    { class: 'shelf-pop', role: 'dialog', 'aria-label': 'Shelf' },
    h('div', { class: 'shelf-head' }, h('b', { text: 'Shelf' }), count, close),
    list,
    dest,
    h('div', { class: 'shelf-foot' }, copy, move, clear),
  );
  document.body.append(pop);
  if (anchor) {
    const r = anchor.getBoundingClientRect();
    pop.style.right = `${Math.max(8, innerWidth - r.right)}px`;
    pop.style.bottom = `${innerHeight - r.top + 6}px`;
  }

  /** Paths that no longer exist (checked when the Shelf opens). */
  const missing = new Set<string>();
  let rows: HTMLElement[] = [];
  let at = 0;

  const focusRow = (i: number): void => {
    if (!rows.length) return copy.focus();
    at = Math.max(0, Math.min(rows.length - 1, i));
    rows.forEach((r, j) => r.setAttribute('tabindex', j === at ? '0' : '-1'));
    rows[at].focus();
  };

  const paint = (): void => {
    const items = shelf.get();
    const here = cwd.get();
    count.textContent = items.length ? `${items.length} item${items.length === 1 ? '' : 's'}` : '';
    dest.textContent = here ? `Into: ${here}` : '';
    dest.title = here;
    const live = items.filter((x) => !missing.has(x.path));
    for (const b of [copy, move]) (b as HTMLButtonElement).disabled = !live.length || !here;
    (clear as HTMLButtonElement).disabled = !items.length;
    rows = items.map((x, i) => {
      const gone = missing.has(x.path);
      const rm = h('button', { class: 'job-x', title: 'Remove from the Shelf (Delete)', 'aria-label': `Remove ${baseName(x.path)}`, text: '✕', tabindex: '-1' });
      const row = h(
        'div',
        { class: `shelf-row${gone ? ' gone' : ''}`, role: 'option', tabindex: '-1', title: gone ? `${x.path}\nNo longer there: it will be skipped.` : x.path },
        h('span', { class: 'ico' }, icon(x.is_dir ? 'folder' : 'file', x.is_dir ? 'k-folder' : fileKind(x.path.split('.').pop()?.toLowerCase() ?? ''))),
        h('span', { class: 'shelf-name', text: baseName(x.path) || x.path }),
        // Right-to-left box so a long folder is cut at its start; <bdi> keeps the path in order.
        h('span', { class: 'shelf-dir' }, h('bdi', { dir: 'ltr', text: gone ? 'missing' : (parentOf(x.path) ?? '') })),
        rm,
      );
      on(rm, 'click', (e) => (e.stopPropagation(), removeFromShelf([x.path])));
      on(row, 'click', () => focusRow(i));
      on(row, 'dblclick', () => void openEntry({ path: x.path, is_dir: x.is_dir }));
      return row;
    });
    list.replaceChildren(...(rows.length ? rows : [h('div', { class: 'shelf-empty', text: 'Empty. Add items with Ctrl+Shift+S, "Add to Shelf" in the right-click menu, or by dragging them onto the Shelf button.' })]));
    if (pop?.contains(document.activeElement) || document.activeElement === document.body) focusRow(Math.min(at, rows.length - 1));
  };

  const run = async (isMove: boolean): Promise<void> => {
    const here = cwd.get();
    const paths = shelf.get().filter((x) => !missing.has(x.path)).map((x) => x.path);
    if (!paths.length || !here) return;
    closeShelf();
    await moveOrCopy(paths, here, isMove);
    // Moved items have left their old place: they leave the Shelf too.
    if (isMove) {
      const still = await Promise.all(paths.map((p) => api.stat(p).then(() => true, () => false)));
      removeFromShelf(paths.filter((_, i) => !still[i]));
    }
  };

  on(copy, 'click', () => void run(false));
  on(move, 'click', () => void run(true));
  on(clear, 'click', () => clearShelf());
  on(close, 'click', closeShelf);
  on(pop, 'keydown', (e) => {
    const k = e.key;
    const item = shelf.get()[at];
    if (k === 'Escape') return void (e.preventDefault(), e.stopPropagation(), closeShelf());
    if (!(e.target as HTMLElement).classList.contains('shelf-row')) return;
    if (k === 'ArrowDown') focusRow(at + 1);
    else if (k === 'ArrowUp') focusRow(at - 1);
    else if (k === 'Home') focusRow(0);
    else if (k === 'End') focusRow(rows.length - 1);
    else if (k === 'Delete' && item) removeFromShelf([item.path]);
    else if (k === 'Enter' && item) {
      closeShelf();
      void revealInList(item.path).then(() => ui.focusList());
    } else return;
    e.preventDefault();
    e.stopPropagation();
  });
  // Click outside closes it.
  const outside = (e: PointerEvent): void => {
    if (pop && !pop.contains(e.target as Node) && !(e.target as HTMLElement).closest('.shelf-btn')) closeShelf();
  };
  document.addEventListener('pointerdown', outside, true);
  const offShelf = shelf.sub(paint);
  const offCwd = cwd.sub(paint);
  const el = pop;
  new MutationObserver((_, obs) => {
    if (el.isConnected) return;
    obs.disconnect();
    offShelf();
    offCwd();
    document.removeEventListener('pointerdown', outside, true);
  }).observe(document.body, { childList: true });

  paint();
  focusRow(0);
  // Which items are gone? (Checked once per opening, at most 500.)
  const items = shelf.get().slice(0, 500);
  void Promise.all(items.map((x) => api.stat(x.path).then((e: Entry) => e, () => null))).then((res) => {
    res.forEach((r, i) => !r && missing.add(items[i].path));
    if (missing.size && pop === el) paint();
  });
};
