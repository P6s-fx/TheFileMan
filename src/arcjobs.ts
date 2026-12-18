// Archive jobs that start from a click (docs/02-FEATURES.md A13.2–A13.4):
// "Compress to…", copy out of an archive, and changing a ZIP. Loaded on first use.
import { open } from '@tauri-apps/plugin-dialog';
import { api } from './api';
import { refresh, withGuard } from './actions';
import { archiveOf } from './archives';
import { modal } from './dialogs';
import { baseName, h, parentOf, samePath } from './dom';
import { compressPaths, track } from './jobs';
import { panes, type PaneId } from './store';

/** "Compress to…": pick ZIP, 7z or tar.zst (A13.4). */
export const compressAs = async (paths: string[]): Promise<void> => {
  if (!paths.length) return;
  const body = h(
    'div',
    { class: 'ask-open' },
    h('p', { text: `Compress ${paths.length === 1 ? `"${baseName(paths[0])}"` : `${paths.length} items`} to:` }),
    h('p', { class: 'muted', text: 'ZIP opens everywhere. 7z is smaller. tar.zst is fast and common on Linux.' }),
  );
  const v = await modal({
    title: 'Compress',
    body,
    buttons: [
      { label: 'Cancel', value: '' },
      { label: 'tar.zst', value: 'tar.zst' },
      { label: '7z', value: '7z' },
      { label: 'ZIP', value: 'zip', primary: true },
    ],
  });
  if (v === 'zip' || v === '7z' || v === 'tar.zst') await compressPaths(paths, v);
};

/** Copy items out of an archive into a folder the user picks. */
export const extractItemsTo = async (paths: string[]): Promise<void> => {
  if (!paths.length) return;
  const arc = archiveOf(paths[0]);
  const dir = await open({ directory: true, multiple: false, defaultPath: (arc && parentOf(arc)) ?? undefined, title: 'Extract to' });
  if (typeof dir === 'string') await copyOutOfArchive(paths, dir);
};

/** Refresh every pane whose folder is `dir` or inside the archive `arc`. */
const refreshShowing = async (dir: string | null, arc: string | null, select?: string): Promise<void> => {
  for (const i of [0, 1] as PaneId[]) {
    const here = panes[i].cwd.get();
    if (!here) continue;
    const inArc = arc && (samePath(here, arc) || archiveOf(here) !== null && samePath(archiveOf(here) ?? '', arc));
    if ((dir && samePath(dir, here)) || inArc) {
      await refresh(i);
      if (select && panes[i].entries.get().some((e) => e.path === select)) panes[i].selection.set(new Set([select]));
    }
  }
};

/** Copy items out of an archive into a real folder (A13.2). */
export const copyOutOfArchive = async (paths: string[], dest: string): Promise<void> => {
  const id = await withGuard((force) => api.archiveExtractItems(paths, dest, force));
  const what = paths.length === 1 ? baseName(paths[0]) : `${paths.length} items`;
  if (id !== undefined) track(id, `Copying ${what} out of ${baseName(archiveOf(paths[0]) ?? '')}`, undefined, undefined, () => void refreshShowing(dest, null));
};

/** Add, remove or rename inside a ZIP (A13.3). The old archive is kept for Ctrl+Z. */
export const changeArchive = async (op: 'add' | 'delete' | 'rename', paths: string[], dest: string | null, name: string | null = null): Promise<void> => {
  const arc = archiveOf(dest ?? paths[0]);
  const id = await withGuard((force) => api.archiveChange(op, paths, dest, name, force));
  const label = op === 'add' ? 'Adding to' : op === 'delete' ? 'Removing from' : 'Renaming in';
  if (id === undefined) return;
  const renamed = op === 'rename' && name ? `${parentOf(paths[0]) ?? ''}${navigator.userAgent.includes('Windows') ? '\\' : '/'}${name}` : undefined;
  track(id, `${label} ${baseName(arc ?? '')}`, undefined, undefined, () => void refreshShowing(null, arc, renamed));
};

