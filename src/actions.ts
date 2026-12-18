// File and navigation actions shared by the toolbar, context menus and keyboard.
import { api, errText, type Entry } from './api';
import { confirmDialog, sticky, toast } from './dialogs';
import { extOf, viewKind, type OpenHow } from './filetypes';
import { baseName, isRemote, isVirtual, parentOf, samePath } from './dom';
import { addRecent } from './recent';
import { isSmart, smartEntries } from './smart';
import { archiveOf, canChange, insideArchive, isArchiveName, noteArchive } from './archives';
import { activePane, clipboard, cwd, entries, history, osClip, panes, selection, settings, type PaneId, type ViewMode } from './store';

/** Hooks filled in by UI modules (avoids import cycles). */
export const ui = {
  startRename: (_path: string): void => {},
  openTerminal: (_dir: string, _run?: string): void => {},
  revealInTree: (_dir: string): void => {},
  focusList: (): void => {},
  getScroll: (): number => 0,
  setScroll: (_y: number): void => {},
  openInNewTab: (_dir: string): void => {},
  setView: (_v: ViewMode): void => {},
  preview: (_path: string): void => {},
  /** Open the list's filter box. */
  filter: (): void => {},
  selectInList: (_path: string): void => {},
  /** Batch rename the selection (main.ts, loads rename.ts on demand). */
  batchRename: (): void => {},
  /** Show a file in the built-in viewer (main.ts). */
  view: async (_path: string): Promise<void> => {},
  /** What the palette's commands need (main.ts); Settings → Shortcuts lists them. */
  commandCtx: (): unknown => null,
  /** Redraw the tree's NETWORK and DEVICES (tree.ts). */
  refreshNet: (): void => {},
  /** Send a pane to the home folder (main.ts). */
  goHome: (_pane: PaneId): void => {},
};

/** Per pane: the newest folder load, so an older, slower one is dropped. */
const loadSeq = [0, 0];

/** A folder's items; inside an archive, the archive's (A13.1). */
const listFolder = async (path: string): Promise<Entry[]> => {
  const r = await api.listAny(path, settings.get().showHidden);
  if (r.archive) noteArchive(r.archive);
  return r.entries;
};

/** The folder to watch for a pane: an archive's own folder, so changes to it show. */
const watchTarget = (path: string): string => {
  const arc = archiveOf(path);
  return arc ? (parentOf(arc) ?? path) : path;
};

/** Show `path` in a pane's list (the active one unless given). Returns false if it could not be opened. */
export const navigate = async (path: string, push = true, which: PaneId = activePane.get()): Promise<boolean> => {
  const P = panes[which];
  const seq = ++loadSeq[which];
  // A slow folder (network, huge) never freezes anything: say so after 400 ms; a newer click wins.
  let note: HTMLElement | null = null;
  const slow = setTimeout(() => {
    if (seq === loadSeq[which]) note = sticky(`Opening ${baseName(path) || path}…`);
  }, 400);
  try {
    const smart = isSmart(path);
    const list = smart ? await smartEntries(path) : await listFolder(path);
    if (seq !== loadSeq[which]) return false; // a newer navigation won
    const prev = P.cwd.get();
    if (push && prev && !samePath(prev, path)) {
      P.history.back.push(prev);
      P.history.forward.length = 0;
    }
    P.selection.set(new Set());
    P.cwd.set(path);
    P.entries.set(list);
    if (which === activePane.get()) ui.revealInTree(path);
    if (!smart) api.watchDir(watchTarget(path), which).catch(() => {});
    return true;
  } catch (e) {
    if (seq !== loadSeq[which]) return false;
    const msg = errText(e);
    // A server that needs a password or a host-key decision first (A15.3).
    if (msg.startsWith('P6R:')) {
      clearTimeout(slow);
      (note as HTMLElement | null)?.remove();
      const m = await import('./remoteui');
      return (await m.unlock(path, msg)) ? navigate(path, push, which) : false;
    }
    toast(msg, 'error');
    return false;
  } finally {
    clearTimeout(slow);
    (note as HTMLElement | null)?.remove();
  }
};

/** Read a pane's folder again (the active pane unless given), keeping what is still there selected. */
export const refresh = async (which: PaneId = activePane.get()): Promise<void> => {
  const P = panes[which];
  const dir = P.cwd.get();
  if (!dir) return;
  try {
    const seq = loadSeq[which];
    const list = isSmart(dir) ? await smartEntries(dir) : await listFolder(dir);
    if (seq !== loadSeq[which] || !samePath(dir, P.cwd.get())) return; // the user moved on
    const keep = new Set(list.map((e) => e.path));
    P.selection.set(new Set([...P.selection.get()].filter((p) => keep.has(p))));
    P.entries.set(list);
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
  if (isSmart(cwd.get())) return;
  // At the top of an archive, Up goes to the folder the archive is in.
  const arc = archiveOf(cwd.get());
  if (arc && samePath(arc, cwd.get())) {
    const p = parentOf(arc);
    if (p) void navigate(p).then((ok) => ok && ui.selectInList(arc));
    return;
  }
  const p = parentOf(cwd.get());
  if (p) void navigate(p);
};

/** The configured way to open a file: per-extension rule, else by whether P6 can show it. */
export const howToOpen = (name: string): OpenHow => {
  const s = settings.get();
  const rule = s.openRules[extOf(name)];
  if (rule) return rule;
  return viewKind(name, true, true) ? s.openSupported : s.openOther;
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
  const name = baseName(e.path);
  // On a server or a device: downloaded first, then opened (A15.2).
  if (isVirtual(e.path)) return import('./remoteui').then((m) => m.openRemote(e, (how ?? howToOpen(name)) === 'viewer' ? 'viewer' : 'system'));
  // Archives open like folders, unless a rule for the extension says otherwise (A13.1).
  const asFolder = !how && isArchiveName(name) && settings.get().archivesAsFolders && !settings.get().openRules[extOf(name)];
  // An item inside an archive is copied out to P6's temporary folder first (A13.2).
  if (insideArchive(e.path)) {
    const tmp = await withTemp(e.path);
    if (!tmp) return;
    if (asFolder) return void (await navigate(tmp));
    return openEntry({ path: tmp, is_dir: false }, how);
  }
  if (asFolder) return void (await navigate(e.path));
  let mode: OpenHow | 'choose' | '' = how ?? howToOpen(name);
  if (mode === 'ask') mode = await import('./askopen').then((m) => m.askOpen(e.path));
  if (mode) addRecent(e.path);
  if (mode === 'viewer') return ui.view(e.path);
  if (mode === 'system') return openInDefaultApp(e.path);
  if (mode === 'choose') return openWith(e.path);
};

/** Copy an archive item to P6's temporary folder, saying so if it takes a moment. */
export const withTemp = async (path: string): Promise<string | null> => {
  let note: HTMLElement | null = null;
  const slow = setTimeout(() => (note = sticky(`Opening ${baseName(path)} from the archive…`)), 400);
  try {
    return await api.archiveTemp(path);
  } catch (err) {
    toast(errText(err), 'error');
    return null;
  } finally {
    clearTimeout(slow);
    (note as HTMLElement | null)?.remove();
  }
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
  // Remote and device items exist only in P6: clear the system clipboard so an older copy can't paste instead.
  if (paths.some(isVirtual)) void api.clipClear().catch(() => {});
  // Also on the system clipboard, so Explorer / other apps can paste (A2.6).
  else void api.clipSet(paths, cut).then(() => ((osSynced = true), osClip.set(true)), () => {});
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

/** A smart folder is a search, not a place: nothing can be put "here". Inside
 * an archive only copying in (ZIP), removing and renaming are offered. */
export const realFolder = (dir: string): boolean => {
  if (archiveOf(dir)) {
    toast('This is inside an archive. Extract it to do this.');
    return false;
  }
  if (!isSmart(dir)) return true;
  toast('A smart folder shows search results. Open a real folder to do this.');
  return false;
};

/** Say an archive can't be changed (only ZIPs can); true when it can. */
const changeable = (path: string): boolean => {
  const arc = archiveOf(path);
  if (arc && canChange(arc)) return true;
  toast(`${arc ? baseName(arc) : 'This archive'} is read-only in P6. Only ZIP archives can be changed; extract it to change it.`);
  return false;
};

export const paste = async (dest = cwd.get()): Promise<void> => {
  if (!dest || (isSmart(dest) && !realFolder(dest))) return;
  // The system clipboard is the source of truth, as in Explorer: files copied in
  // another app paste here; P6's own copy is the fallback if it can't be read.
  let clip = clipboard.get();
  try {
    if (clip?.paths.some(isVirtual)) throw 0; // only P6 holds these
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
  // Guards only the asking part (a held key or a second drop); the copy itself is a job.
  if (working || !paths.length) return;
  if (isVirtual(dest) || paths.some(isVirtual)) return import('./remoteui').then((m) => m.copyTo(paths, dest, isMove));
  const intoArchive = !!archiveOf(dest);
  const fromArchive = insideArchive(paths[0]);
  if (isSmart(dest) && !realFolder(dest)) return;
  if (intoArchive && fromArchive) return toast('Extract one of these archives first to copy between them.');
  if (intoArchive && !changeable(dest)) return;
  if ((intoArchive || fromArchive) && isMove) toast('Items are copied, not moved, into or out of an archive.');
  working = true;
  try {
    if (intoArchive) await import('./arcjobs').then((m) => m.changeArchive('add', paths, dest));
    else if (fromArchive) await import('./arcjobs').then((m) => m.copyOutOfArchive(paths, dest));
    else await import('./arcjobs').then((m) => m.startTransfer(paths, dest, isMove));
  } finally {
    working = false;
  }
};

export const deleteSel = async (permanent: boolean): Promise<void> => {
  const paths = selectedPaths();
  if (!paths.length) return;
  const what = paths.length === 1 ? `"${baseName(paths[0])}"` : `${paths.length} items`;
  if (isVirtual(paths[0])) return import('./remoteui').then((m) => m.deleteRemote(paths));
  if (insideArchive(paths[0])) {
    if (!changeable(paths[0])) return;
    const arc = baseName(archiveOf(paths[0]) ?? '');
    if (!(await confirmDialog('Remove from archive', `Remove ${what} from ${arc}? Ctrl+Z puts ${paths.length === 1 ? 'it' : 'them'} back.`, 'Remove', true))) return;
    return void (await import('./arcjobs').then((m) => m.changeArchive('delete', paths, null)));
  }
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
  if (!dir || !realFolder(dir)) return;
  if (isVirtual(dir)) return import('./remoteui').then((m) => m.mkdirRemote(dir));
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
  if (!dir || !realFolder(dir)) return;
  if (isVirtual(dir)) return toast('Make the file on this computer, then copy it here.');
  try {
    const e = await api.createFile(dir, 'New text file.txt');
    await refresh();
    selection.set(new Set([e.path]));
    ui.startRename(e.path);
  } catch (err) {
    toast(errText(err), 'error');
  }
};

export const renameTo = async (path: string, newName: string): Promise<void> => {
  if (!newName || newName === baseName(path)) return;
  if (isVirtual(path)) return import('./remoteui').then((m) => m.renameRemote(path, newName));
  if (insideArchive(path)) {
    if (changeable(path)) await import('./arcjobs').then((m) => m.changeArchive('rename', [path], null, newName));
    return;
  }
  try {
    const e = await api.rename(path, newName);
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
  await refresh();
  selection.set(new Set(done.map((t) => t.to)));
  toast(`Renamed ${done.length} item${done.length === 1 ? '' : 's'} (Ctrl+Z to undo)`, 'ok');
  return true;
};

/** Select undone or redone items that are in the current folder. */
const reselect = async (paths: string[]): Promise<void> => {
  await refresh();
  const here = paths.filter((p) => samePath(parentOf(p) ?? '', cwd.get()));
  if (here.length) selection.set(new Set(here));
};

/** Ctrl+Z / Ctrl+Y: undo or redo the newest change in History (kept across restarts). */
export const undoRedo = async (redo: boolean): Promise<void> => {
  if (working) return toast('Still working on the last change…');
  working = true;
  try {
    const r = redo ? await api.redo() : await api.undo();
    void import('./transfer').then((m) => m.reportUndo(redo ? 'Redid' : 'Undid', r));
    await reselect(r.paths);
  } catch (e) {
    toast(errText(e), 'info');
  } finally {
    working = false;
  }
};
export const undoLast = (): Promise<void> => undoRedo(false);

export const showHistory = (sorting: () => void): void =>
  void import('./transfer').then((m) => m.showHistory(reselect, sorting));

const writeClipboard = async (text: string, label: string): Promise<void> => {
  try {
    await navigator.clipboard.writeText(text);
    toast(`${label} copied`);
  } catch {
    toast('Could not access the clipboard', 'error');
  }
};

export const copyPaths = async (paths = selectedPaths()): Promise<void> => {
  let list = paths.length ? paths : [cwd.get()];
  // Server paths as URLs (sftp://user@host/dir) that the address bar opens again.
  if (list.some(isRemote)) {
    const m = await import('./remoteui');
    list = await Promise.all(list.map((p) => (isRemote(p) ? m.urlOf(p) : p)));
  }
  return writeClipboard(list.join('\n'), list.length > 1 ? 'Paths' : 'Path');
};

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

/** Compare two files (A13.12); the logic loads with the compare view. */
export const compareSelected = (): Promise<void> => import('./filediff').then((m) => m.compareSelected());

/** Properties dialog (its own chunk: folder size, checksums). */
export const properties = (path: string): Promise<void> =>
  isVirtual(path) ? import('./remoteui').then((m) => m.propsRemote(path)) : import('./props').then((m) => m.properties(path));

export const selectAll = (): void => selection.set(new Set(entries.get().map((e) => e.path)));

export const terminalHere = (dir = cwd.get()): void => {
  if (dir && realFolder(dir)) ui.openTerminal(dir);
};

/** Show `path` in the file list: open its folder and select it. */
export const revealInList = async (path: string): Promise<void> => {
  const parent = parentOf(path);
  if (!parent) return;
  if (await navigate(parent)) ui.selectInList(path);
};
