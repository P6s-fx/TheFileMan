// The Shelf's contents (A11.6): items collected from many folders. Kept in
// localStorage, shared by every window. The panel itself (shelf.ts) loads on first use.
import { toast } from './dialogs';
import { Signal } from './store';

export interface ShelfItem {
  path: string;
  is_dir: boolean;
}

const KEY = 'p6.shelf.v1';
const MAX = 2000;
const isWin = navigator.userAgent.includes('Windows');
const same = (a: string, b: string): boolean => (isWin ? a.toLowerCase() === b.toLowerCase() : a === b);

const load = (): ShelfItem[] => {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? '[]') as ShelfItem[];
    return Array.isArray(v) ? v.filter((x) => typeof x?.path === 'string') : [];
  } catch {
    return [];
  }
};

export const shelf = new Signal<ShelfItem[]>(load());
const save = (items: ShelfItem[]): void => {
  shelf.set(items);
  localStorage.setItem(KEY, JSON.stringify(items));
};
window.addEventListener('storage', (e) => e.key === KEY && shelf.set(load()));

/** Add items (already there: skipped). */
export const addToShelf = (items: ShelfItem[]): void => {
  const cur = shelf.get();
  const fresh = items.filter((x) => !cur.some((c) => same(c.path, x.path)));
  if (!items.length) return;
  if (cur.length + fresh.length > MAX) return toast(`The Shelf holds up to ${MAX} items.`, 'error');
  save([...cur, ...fresh]);
  toast(fresh.length ? `Added ${fresh.length === 1 ? 'one item' : `${fresh.length} items`} to the Shelf (${cur.length + fresh.length} in all)` : 'Already on the Shelf', 'ok');
};

export const removeFromShelf = (paths: string[]): void => save(shelf.get().filter((x) => !paths.some((p) => same(p, x.path))));
export const clearShelf = (): void => save([]);
