// Index state shared by the status bar, menus and the (lazy) Index tab:
// what is indexed, live progress, and "Index this folder". Work happens in Rust.
import { listen } from '@tauri-apps/api/event';
import { api, errText, type IndexProgress, type IndexStatus } from './api';
import { toast } from './dialogs';
import { baseName } from './dom';
import { Signal } from './store';

export const indexStatus = new Signal<IndexStatus | null>(null);
export const indexProgress = new Signal<IndexProgress | null>(null);

/** The indexed root that already covers `path` (the root itself or a parent), if any. */
export const coveringRoot = (path: string): string | null => {
  const norm = (p: string): string => p.replace(/[\\/]+$/, '').toLowerCase().replace(/\\/g, '/');
  const k = norm(path);
  return indexStatus.get()?.roots.map((r) => r.path).find((r) => k === norm(r) || k.startsWith(norm(r) + '/')) ?? null;
};

/** Menu item: "Index this folder", or "Re-index this folder" when an indexed root already covers it. */
export const indexMenuItem = (path: string): { label: string; run: () => void } =>
  coveringRoot(path) ? { label: 'Re-index this folder', run: () => void indexFolder(path) } : { label: 'Index this folder', run: () => void indexFolder(path) };

export const indexFolder = async (path: string): Promise<void> => {
  const root = coveringRoot(path);
  try {
    if (root) {
      // Already covered (e.g. P:\ is indexed): refresh just this folder, nothing new is added.
      await api.indexRescan(path);
      toast(root.toLowerCase() === path.toLowerCase() ? `Re-indexing ${root}: only new and changed files are read` : `Already indexed as part of ${root}. Refreshing this folder only.`, 'ok');
      return;
    }
    await api.indexAddRoot(path);
    toast(`Indexing ${baseName(path) || path}`, 'ok');
  } catch (e) {
    toast(errText(e), 'error');
  }
};

/** Follow the indexer from start-up, whether or not the Index tab is open. */
export const watchIndex = (): void => {
  void listen<IndexStatus>('index-status', (ev) => {
    indexStatus.set(ev.payload);
    indexProgress.set(ev.payload.progress);
  });
  void listen<IndexProgress | null>('index-progress', (ev) => indexProgress.set(ev.payload));
  void api.indexStatus().then((s) => {
    indexStatus.set(s);
    indexProgress.set(s.progress);
  });
};
