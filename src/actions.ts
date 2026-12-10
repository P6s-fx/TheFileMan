// File and navigation actions shared by the toolbar, context menus and keyboard.
import { api, errText, type DirSize, type Entry, type Transfer } from './api';
import { confirmDialog, infoTable, modal, sticky, toast } from './dialogs';
import { extOf, viewKind, type OpenHow } from './filetypes';
import { baseName, formatDate, formatSize, h, parentOf, samePath } from './dom';
import { typeLabel } from './icons';
import { addRecent } from './recent';
import { clipboard, cwd, entries, history, osClip, selection, settings, updateSettings, type ViewMode } from './store';

/** Hooks filled in by UI modules (avoids import cycles). */
export const ui = {
  startRename: (_path: string): void => {},
  openTerminal: (_dir: string): void => {},
  revealInTree: (_dir: string): void => {},
  focusList: (): void => {},
  getScroll: (): number => 0,
  setScroll: (_y: number): void => {},
  openInNewTab: (_dir: string): void => {},
  setView: (_v: ViewMode): void => {},
  preview: (_path: string): void => {},
  selectInList: (_path: string): void => {},
  /** Batch rename the selection (main.ts, loads rename.ts on demand). */
  batchRename: (): void => {},
  /** Show a file in the built-in viewer (main.ts). */
  view: async (_path: string): Promise<void> => {},
};

let loadSeq = 0;

/** Show `path` in the list. Returns false if it could not be opened. */
export const navigate = async (path: string, push = true): Promise<boolean> => {
  const seq = ++loadSeq;
  try {
    const list = await api.listDir(path, settings.get().showHidden);
    if (seq !== loadSeq) return false; // a newer navigation won
    const prev = cwd.get();
    if (push && prev && !samePath(prev, path)) {
      history.back.push(prev);
      history.forward.length = 0;
    }
    selection.set(new Set());
    cwd.set(path);
    entries.set(list);
    ui.revealInTree(path);
    api.watchDir(path).catch(() => {});
    return true;
  } catch (e) {
    toast(errText(e), 'error');
    return false;
  }
};

export const refresh = async (): Promise<void> => {
  const dir = cwd.get();
  if (!dir) return;
  try {
    const list = await api.listDir(dir, settings.get().showHidden);
    const keep = new Set(list.map((e) => e.path));
    selection.set(new Set([...selection.get()].filter((p) => keep.has(p))));
    entries.set(list);
  } catch (e) {
    toast(errText(e), 'error');
  }
};

export const goBack = (): void => {
  const p = history.back.pop();
  if (!p) return;
  history.forward.push(cwd.get());
  void navigate(p, false);
};

export const goForward = (): void => {
  const p = history.forward.pop();
  if (!p) return;
  history.back.push(cwd.get());
  void navigate(p, false);
};

export const goUp = (): void => {
  const p = parentOf(cwd.get());
  if (p) void navigate(p);
};

const isWindowsUA = navigator.userAgent.includes('Windows');

/** The configured way to open a file: per-extension rule, else by whether P6 can show it. */
export const howToOpen = (name: string): OpenHow => {
  const s = settings.get();
  const rule = s.openRules[extOf(name)];
  if (rule) return rule;
  return viewKind(name, true) ? s.openSupported : s.openOther;
};

/** "How do you want to open this?" with an optional "always" for the extension. */
const askOpen = async (path: string): Promise<OpenHow | 'choose' | ''> => {
  const name = baseName(path);
  const ext = extOf(name);
  const viewable = !!viewKind(name, true);
  const always = h('input', { type: 'checkbox' });
  const body = h(
    'div',
    { class: 'ask-open' },
    h('p', { text: viewable ? `How do you want to open "${name}"?` : `P6 can't show "${name}" itself. Open it in another app?` }),
    ext ? h('label', { class: 'ix-check' }, always, h('span', { text: `Always do this for .${ext} files (change it in Settings → Opening files)` })) : null,
  );
  const v = await modal({
    title: 'Open file',
    body,
    buttons: [
      { label: 'Cancel', value: '' },
      ...(isWindowsUA ? [{ label: 'Choose app…', value: 'choose' }] : []),
      ...(viewable ? [{ label: 'Open in P6', value: 'viewer' }] : []),
      { label: 'Open in default app', value: 'system', primary: true },
    ],
  });
  if (ext && always.checked && (v === 'viewer' || v === 'system')) {
    updateSettings({ openRules: { ...settings.get().openRules, [ext]: v } });
  }
  return v as OpenHow | 'choose' | '';
};

export const openInDefaultApp = async (path: string): Promise<void> => {
  try {
    await api.openPath(path);
  } catch (err) {
    toast(errText(err), 'error');
  }
};

/** Folders navigate; files open the configured way (docs/02-FEATURES.md A3.1). */
export const openEntry = async (e: Pick<Entry, 'path' | 'is_dir'>, how?: OpenHow): Promise<void> => {
  if (e.is_dir) return void (await navigate(e.path));
  let mode: OpenHow | 'choose' | '' = how ?? howToOpen(baseName(e.path));
  if (mode === 'ask') mode = await askOpen(e.path);
  if (mode) addRecent(e.path);
  if (mode === 'viewer') return ui.view(e.path);
  if (mode === 'system') return openInDefaultApp(e.path);
  if (mode === 'choose') return openWith(e.path);
};

export const selectedPaths = (): string[] => [...selection.get()];

export const selectedEntries = (): Entry[] => {
  const sel = selection.get();
  return entries.get().filter((e) => sel.has(e.path));
};

/** Runs a mutating call; if Rust reports a protected location, asks once and retries with force. */
export const withGuard = async <T>(run: (force: boolean) => Promise<T>): Promise<T | undefined> => {
  try {
    return await run(false);
  } catch (e) {
    const msg = errText(e);
    if (msg.startsWith('PROTECTED:')) {
      const ok = await confirmDialog(
        'System location',
        `${msg.slice(10).trim()}\n\nChanging system locations can break Windows or Linux. Continue anyway?`,
        'Continue',
        true,
      );
      if (ok) {
        try {
          return await run(true);
        } catch (e2) {
          toast(errText(e2), 'error');
        }
      }
    } else {
      toast(msg, 'error');
    }
    return undefined;
  }
};

export const copySel = (cut: boolean): void => {
  const paths = selectedPaths();
  if (!paths.length) return;
  clipboard.set({ paths, cut });
  osSynced = false;
  // Also on the system clipboard, so Explorer / other apps can paste (A2.6).
  void api.clipSet(paths, cut).then(() => ((osSynced = true), osClip.set(true)), () => {});
  toast(`${cut ? 'Cut' : 'Copied'} ${paths.length} item${paths.length > 1 ? 's' : ''}`);
};

/** P6's last copy reached the system clipboard. */
let osSynced = false;

/** On window focus: is there anything to paste? (One cheap check, no data read.) */
export const checkOsClip = (): void =>
  void api.clipHas().then((has) => {
    osClip.set(has);
    // Another app replaced the clipboard since P6's copy: drop P6's stale copy too.
    if (!has && osSynced) clipboard.set(null);
  }, () => {});

export const paste = async (dest = cwd.get()): Promise<void> => {
  if (!dest) return;
  // The system clipboard is the source of truth, as in Explorer: files copied in
  // another app paste here; P6's own copy is the fallback if it can't be read.
  let clip = clipboard.get();
  try {
    const os = await api.clipGet();
    if (os) clip = os;
    else if (osSynced) clip = null;
  } catch {
    /* keep P6's own copy */
  }
  if (!clip) return toast('Nothing to paste');
  await moveOrCopy(clip.paths, dest, clip.cut);
  if (clip.cut) {
    clipboard.set(null);
    osClip.set(false);
    void api.clipClear().catch(() => {});
  }
};

/** True while a copy/move/delete runs: a held key or a second click must not start it again. */
let working = false;

export const moveOrCopy = async (paths: string[], dest: string, isMove: boolean): Promise<void> => {
  if (working) return toast('Still working on the last copy, move or delete…');
  working = true;
  const note = sticky(`${isMove ? 'Moving' : 'Copying'} ${paths.length} item${paths.length === 1 ? '' : 's'} to ${baseName(dest) || dest}…`);
  try {
    const done = await withGuard((force) => api.transfer(paths, dest, isMove, force));
    if (done) {
      if (isMove) lastUndo = { kind: 'move', items: done };
      toast(`${isMove ? 'Moved' : 'Copied'} ${done.length} item${done.length === 1 ? '' : 's'}${isMove ? ' (Ctrl+Z to undo)' : ''}`, 'ok');
      await refresh();
      if (samePath(dest, cwd.get())) selection.set(new Set(done.map((t) => t.to)));
    }
  } finally {
    note.remove();
    working = false;
  }
};

export const deleteSel = async (permanent: boolean): Promise<void> => {
  const paths = selectedPaths();
  if (!paths.length) return;
  const what = paths.length === 1 ? `"${baseName(paths[0])}"` : `${paths.length} items`;
  if (permanent) {
    const ok = await confirmDialog(
      'Delete permanently',
      `Permanently delete ${what}? This cannot be undone.`,
      'Delete',
      true,
    );
    if (!ok) return;
  } else if (paths.length > 100) {
    const ok = await confirmDialog('Move to Recycle Bin', `Move ${what} to the Recycle Bin?`, 'Move');
    if (!ok) return;
  }
  if (working) return toast('Still working on the last copy, move or delete…');
  working = true;
  try {
    const res = await withGuard((force) => api.delete(paths, permanent, force));
    if (res !== undefined) {
      toast(permanent ? `Deleted ${what}` : `Moved ${what} to Recycle Bin`, 'ok');
      await refresh();
    }
  } finally {
    working = false;
  }
};

export const newFolder = async (): Promise<void> => {
  const dir = cwd.get();
  if (!dir) return;
  try {
    const e = await api.createFolder(dir, 'New folder');
    await refresh();
    selection.set(new Set([e.path]));
    ui.startRename(e.path);
  } catch (err) {
    toast(errText(err), 'error');
  }
};

export const newTextFile = async (): Promise<void> => {
  const dir = cwd.get();
  if (!dir) return;
  try {
    const e = await api.createFile(dir, 'New text file.txt');
    await refresh();
    selection.set(new Set([e.path]));
    ui.startRename(e.path);
  } catch (err) {
    toast(errText(err), 'error');
  }
};

/** The last rename or move in this window, for Ctrl+Z. */
let lastUndo: { kind: 'rename' | 'move'; items: Transfer[] } | null = null;

export const renameTo = async (path: string, newName: string): Promise<void> => {
  if (!newName || newName === baseName(path)) return;
  try {
    const e = await api.rename(path, newName);
    lastUndo = { kind: 'rename', items: [{ from: path, to: e.path }] };
    await refresh();
    selection.set(new Set([e.path]));
  } catch (err) {
    toast(errText(err), 'error');
  }
};

/** Rename many items in one folder (all checked in Rust first). */
export const renameMany = async (items: [string, string][]): Promise<boolean> => {
  const done = await withGuard((force) => api.renameBatch(items, force));
  if (!done) return false;
  lastUndo = { kind: 'rename', items: done };
  await refresh();
  selection.set(new Set(done.map((t) => t.to)));
  toast(`Renamed ${done.length} item${done.length === 1 ? '' : 's'} (Ctrl+Z to undo)`, 'ok');
  return true;
};

/** Ctrl+Z: undoes the last rename or move (deleted items are in the Recycle Bin instead). */
export const undoLast = async (): Promise<void> => {
  const last = lastUndo;
  if (!last) return toast('Nothing to undo. Ctrl+Z undoes the last rename or move; deleted items are in the Recycle Bin.');
  if (working) return toast('Still working on the last copy, move or delete…');
  if (last.kind === 'rename') {
    const done = await withGuard((force) => api.renameBatch(last.items.map((t) => [t.to, baseName(t.from)]), force));
    if (!done) return;
    lastUndo = null;
    await refresh();
    selection.set(new Set(done.map((t) => t.to)));
    return toast(`Undid rename of ${done.length} item${done.length === 1 ? '' : 's'}`, 'ok');
  }
  // A move: send each item back where it came from, then restore its name if the move changed it.
  const byDir = new Map<string, Transfer[]>();
  for (const t of last.items) {
    const d = parentOf(t.from) ?? '';
    byDir.set(d, [...(byDir.get(d) ?? []), t]);
  }
  working = true;
  let n = 0;
  try {
    for (const [dir, ts] of byDir) {
      if (!dir) continue;
      const back = await withGuard((force) => api.transfer(ts.map((t) => t.to), dir, true, force));
      if (!back) break;
      n += back.length;
      const fix = back.flatMap((b, i): [string, string][] => (ts[i] && baseName(b.to) !== baseName(ts[i].from) ? [[b.to, baseName(ts[i].from)]] : []));
      if (fix.length) await api.renameBatch(fix, false).catch(() => {});
    }
  } finally {
    working = false;
  }
  lastUndo = null;
  await refresh();
  toast(`Moved ${n} item${n === 1 ? '' : 's'} back`, 'ok');
};

const writeClipboard = async (text: string, label: string): Promise<void> => {
  try {
    await navigator.clipboard.writeText(text);
    toast(`${label} copied`);
  } catch {
    toast('Could not access the clipboard', 'error');
  }
};

export const copyPaths = (paths = selectedPaths()): Promise<void> =>
  writeClipboard((paths.length ? paths : [cwd.get()]).join('\n'), paths.length > 1 ? 'Paths' : 'Path');

export const copyNames = (paths = selectedPaths()): Promise<void> =>
  writeClipboard(paths.map(baseName).join('\n'), paths.length > 1 ? 'Names' : 'Name');

export const reveal = async (path: string): Promise<void> => {
  try {
    await api.revealPath(path);
  } catch (e) {
    toast(errText(e), 'error');
  }
};

export const openWith = async (path: string): Promise<void> => {
  try {
    await api.openWith(path);
  } catch (e) {
    toast(errText(e), 'error');
  }
};

const sizeText = (bytes: number): string => `${formatSize(bytes)} (${bytes.toLocaleString()} bytes)`;

export const properties = async (path: string): Promise<void> => {
  try {
    const e = await api.stat(path);
    const table = infoTable([
      ['Name', e.name],
      ['Type', typeLabel(e.is_dir, e.ext)],
      ['Location', parentOf(e.path) ?? e.path],
      ['Size', e.is_dir ? 'Counting…' : sizeText(e.size)],
      ...(e.is_dir ? ([['Contains', '']] as [string, string][]) : []),
      ['Modified', formatDate(e.modified)],
      ['Hidden', e.hidden ? 'Yes' : 'No'],
    ]);
    // Folder size on demand: counted in Rust while the dialog is open, stopped on close.
    let id = 0;
    if (e.is_dir) {
      id = crypto.getRandomValues(new Uint32Array(1))[0] || 1;
      const [sizeCell, inCell] = [3, 4].map((i) => (table as HTMLTableElement).rows[i].cells[1]);
      const show = (s: DirSize, done: boolean): void => {
        sizeCell.textContent = `${sizeText(s.bytes)}${done ? '' : ' …'}`;
        inCell.textContent = `${s.files.toLocaleString()} files, ${s.dirs.toLocaleString()} folders${s.skipped ? ` (${s.skipped.toLocaleString()} could not be read)` : ''}`;
      };
      api.dirSize(id, e.path, (s) => show(s, false)).then(
        (s) => show(s, true),
        (er) => {
          if (errText(er) !== 'Cancelled') sizeCell.textContent = errText(er);
        },
      );
    }
    await modal({ title: `${e.name} · Properties`, body: table, buttons: [{ label: 'Close', value: 'close', primary: true }] });
    if (id) void api.dirSizeCancel(id).catch(() => {});
  } catch (err) {
    toast(errText(err), 'error');
  }
};

export const selectAll = (): void => selection.set(new Set(entries.get().map((e) => e.path)));

export const terminalHere = (dir = cwd.get()): void => {
  if (dir) ui.openTerminal(dir);
};

