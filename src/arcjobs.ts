// Jobs that start from a click: extract, compress ("Compress to…"), copy and
// move with the transfer engine, copy out of an archive, and changing a ZIP
// (docs/02-FEATURES.md A9, A11, A13.2–A13.4). Loaded on first use; progress
// stays in jobs.ts.
import { open } from '@tauri-apps/plugin-dialog';
import { api, errText } from './api';
import { refresh, withGuard } from './actions';
import { archiveOf } from './archives';
import { modal, toast } from './dialogs';
import { baseName, h, on, parentOf, samePath } from './dom';
import { track } from './jobs';
import { panes, settings, type PaneId } from './store';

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

/** Extract `path` into a new folder next to it (dest = null) or into `dest`. */
export const extractArchive = async (path: string, dest: string | null, password: string | null = null): Promise<void> => {
  const id = await withGuard((force) => api.extract(path, dest, force, password));
  if (id !== undefined) track(id, `Extracting ${baseName(path)}`, (pw) => void extractArchive(path, dest, pw));
};

/** Ask for an archive's password. Kept only in memory for the one extraction. */
export const askPassword = async (name: string, wrong: boolean): Promise<string> => {
  const input = h('input', { type: 'password', class: 'ai-input', 'aria-label': 'Password', autocomplete: 'off' }) as HTMLInputElement;
  const body = h('div', {}, h('p', { text: `${wrong ? 'Wrong password. ' : ''}"${name}" is password-protected.` }), input);
  on(input, 'keydown', (e) => {
    if (e.key === 'Enter') (input.closest('.modal')?.querySelector('.btn.primary') as HTMLElement | null)?.click();
  });
  setTimeout(() => input.focus());
  const ok = await modal({ title: 'Password', body, buttons: [{ label: 'Cancel', value: '' }, { label: 'Extract', value: 'ok', primary: true }] });
  return ok ? input.value : '';
};

export const extractTo = async (path: string): Promise<void> => {
  const dir = await open({ directory: true, multiple: false, defaultPath: parentOf(path) ?? undefined, title: 'Extract to' });
  if (typeof dir === 'string') await extractArchive(path, dir);
};

export const compressPaths = async (paths: string[], format: 'zip' | '7z' | 'tar.zst' = 'zip'): Promise<void> => {
  if (!paths.length) return;
  const id = await withGuard((force) => api.compress(paths, force, format));
  if (id !== undefined) track(id, `Compressing ${paths.length === 1 ? baseName(paths[0]) : `${paths.length} items`}`);
};

/** Copy or move with the transfer engine: ask about clashes, then run it as a job. */
export const startTransfer = async (paths: string[], dest: string, isMove: boolean): Promise<boolean> => {
  const s = settings.get();
  let choices: Record<string, 'replace' | 'skip' | 'both'> = {};
  const clashes = await api.xferClashes(paths, dest, isMove).catch((e) => (toast(errText(e), 'error'), null));
  if (!clashes) return false;
  if (clashes.length) {
    if (s.clashDefault === 'ask') {
      const got = await import('./transfer').then((m) => m.askClashes(clashes, isMove));
      if (!got) return false;
      choices = got;
    } else for (const c of clashes) choices[c.src] = s.clashDefault;
  }
  const id = await withGuard((force) => api.xferStart(paths, dest, isMove, choices, s.verify, s.queueCopies, force));
  if (id === undefined) return false;
  const what = paths.length === 1 ? baseName(paths[0]) : `${paths.length} items`;
  const from = [...new Set(paths.map((p) => parentOf(p) ?? ''))];
  track(id, `${isMove ? 'Moving' : 'Copying'} ${what}`, undefined, isMove ? from : []);
  return true;
};

/** Resume a transfer a crash interrupted. */
export const resumeTransfer = async (xid: string): Promise<void> => {
  const id = await withGuard((force) => api.xferResume(xid, force));
  if (id !== undefined) track(id, 'Finishing an interrupted transfer', undefined, []);
};
