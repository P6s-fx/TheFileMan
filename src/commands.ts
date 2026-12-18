// The command palette's list (Ctrl+Shift+P): every menu and keyboard action.
// Built when the palette opens, so labels reflect the current state; loaded with
// the palette, never at start-up. What lives in main.ts comes in through `Ctx`.
import { api, errText } from './api';
import {
  copyNames,
  copyPaths,
  copySel,
  deleteSel,
  goBack,
  goForward,
  goUp,
  newFolder,
  newTextFile,
  paste,
  properties,
  refresh,
  reveal,
  selectAll,
  selectedEntries,
  showHistory,
  terminalHere,
  ui,
  undoLast,
  undoRedo,
} from './actions';
import { GROUPS } from './columns';
import { toast } from './dialogs';
import { comparePanes, sameFolderInOther, swapPanes, toggleDual, toOtherPane } from './dual';
import { openInEditor, preferredEditor } from './editors';
import { compressPaths, extractArchive, extractTo } from './arcjobs';
import { isArchive } from './jobs';
import { indexMenuItem } from './indexstate';
import type { ListApi } from './list';
import type { Cmd } from './palette';
import { shelf } from './shelfstate';
import { gitOf } from './gitmark';
import { actionCmds } from './custom';
import { activePane, cwd, settings, updateSettings, viewState, type ColKey, type GroupKey, type ViewMode } from './store';
import { closeOtherTabs, closeTab, newTab, reopenClosedTab, togglePinTab } from './tabs';
import { togglePin } from './tree';
import { makeDefaultView, resetFolderView } from './views';

export interface Ctx {
  batchRename: () => void;
  palette: (commands: boolean) => void;
  editCrumbs: () => void;
  rp: () => { focusTab: (t: 'index' | 'search' | 'chat') => void; focusSearch: () => void };
  isWindows: () => boolean;
  openTerminal: (dir: string, shell?: string, run?: string) => Promise<void>;
  toggleTerminal: (dir: string) => void;
  openSettings: (section?: string) => void;
  organiser: () => Promise<typeof import('./organise')>;
  showShortcuts: () => Promise<void>;
  sortingHistory: () => void;
  VIEWS: [ViewMode, string, string, string][];
  setView: (v: ViewMode) => void;
  SORTS: [ColKey, string][];
  sortBy: (key: ColKey, then?: boolean) => void;
  reverseSort: () => void;
  groupBy: (g: GroupKey) => void;
  activeList: () => ListApi | undefined;
  folderSizes: () => void;
  shelfAdd: () => void;
  shelfToggle: () => void;
  tagSel: () => void;
}

/** A command's id for Settings → Shortcuts. */
export const cmdId = (c: Cmd): string => c.id ?? c.label;

/** Run the command `id` (your own key, A14.6). */
export const runCommand = async (id: string, c: Ctx): Promise<void> => {
  if (id.startsWith('action:')) await import('./custom').then((m) => m.loadActions());
  const cmd = commandList(c).find((x) => cmdId(x) === id);
  if (cmd) cmd.run();
  else toast('That shortcut’s command is not available here.');
};

/** Everything the palette can run: built when it opens, so labels reflect the current state. */
export const commandList = (c: Ctx): Cmd[] => {
  const mine = settings.get().keys;
  return baseList(c).map((x) => (mine[cmdId(x)] ? { ...x, keys: mine[cmdId(x)] } : x));
};

const baseList = (c: Ctx): Cmd[] => {
  const { batchRename, palette, editCrumbs, rp, isWindows, openTerminal, toggleTerminal, openSettings, organiser, showShortcuts, sortingHistory, VIEWS, setView, SORTS, sortBy, reverseSort, groupBy, activeList, folderSizes, shelfAdd, shelfToggle, tagSel } = c;
  const dir = cwd.get();
  const sel = selectedEntries();
  const one = sel.length === 1 ? sel[0] : null;
  const s = settings.get();
  const panel = (tab: 'index' | 'search' | 'chat') => (): void => (updateSettings({ rightOpen: true }), rp().focusTab(tab));
  const ed = preferredEditor();
  return [
    { label: 'Recent files', keys: 'Ctrl+P', run: () => palette(false) },
    { label: 'Search', keys: 'Ctrl+F', run: () => (updateSettings({ rightOpen: true }), rp().focusSearch()) },
    { label: 'Go back', keys: 'Alt+←', run: goBack },
    { label: 'Go forward', keys: 'Alt+→', run: goForward },
    { label: 'Go up one folder', keys: 'Alt+↑', run: goUp },
    { label: 'Type a path (address bar)', keys: 'Ctrl+L', run: () => editCrumbs() },
    { label: 'Refresh', keys: 'F5', run: () => void refresh() },
    { label: 'New folder', keys: 'Ctrl+Shift+N', run: () => void newFolder() },
    { label: 'New text file', run: () => void newTextFile() },
    { label: 'Cut', keys: 'Ctrl+X', run: () => copySel(true) },
    { label: 'Copy', keys: 'Ctrl+C', run: () => copySel(false) },
    { label: 'Paste', keys: 'Ctrl+V', run: () => void paste() },
    { label: 'Select all', keys: 'Ctrl+A', run: selectAll },
    { label: 'Filter this folder', keys: '/ or Ctrl+Shift+F', run: () => ui.filter() },
    { id: 'rename', label: sel.length > 1 ? `Rename ${sel.length} items…` : 'Rename', keys: 'F2', run: () => (sel.length > 1 ? batchRename() : one && ui.startRename(one.path)) },
    { label: 'Undo last change', keys: 'Ctrl+Z', run: () => void undoLast() },
    { label: 'Redo', keys: 'Ctrl+Y', run: () => void undoRedo(true) },
    { label: 'History (undo / redo changes)…', run: () => showHistory(sortingHistory) },
    { label: 'Delete (Recycle Bin)', keys: 'Delete', run: () => void deleteSel(false) },
    { label: 'Delete permanently', keys: 'Shift+Delete', run: () => void deleteSel(true) },
    { label: 'Copy path', keys: 'Ctrl+Shift+C', run: () => void copyPaths() },
    { label: 'Copy name', run: () => void copyNames() },
    { label: 'Add selection to Shelf', keys: 'Ctrl+Shift+S', run: shelfAdd },
    { id: 'shelf', label: `Shelf (${shelf.get().length})`, keys: 'Ctrl+Alt+S', run: shelfToggle },
    { label: 'Compress selection to ZIP', run: () => void compressPaths(sel.map((e) => e.path)) },
    { label: 'Compress selection to… (ZIP, 7z, tar.zst)', run: () => void import('./arcjobs').then((m) => m.compressAs(sel.map((e) => e.path))) },
    { label: 'Compare two files (the selection, or one in each pane)', keys: 'Ctrl+Shift+D', run: () => void import('./actions').then((m) => m.compareSelected()) },
    ...(one && !one.is_dir && isArchive(one.path)
      ? [
          { label: 'Extract here', run: () => void extractArchive(one.path, null) },
          { label: 'Extract to…', run: () => void extractTo(one.path) },
        ]
      : []),
    ...(one?.is_dir ? [{ label: 'Open in new tab', run: () => newTab(one.path, false) }] : []),
    { id: 'index-folder', ...indexMenuItem(one?.is_dir ? one.path : dir) },
    { label: 'Properties (folder size)', keys: 'Alt+Enter', run: () => void properties(one?.path ?? dir) },
    { id: 'connect-server', label: 'Connect to server… (SFTP, FTP, WebDAV)', run: () => void import('./remoteui').then((m) => m.connectDialog()) },
    ...(isWindows() ? [{ id: 'map-drive', label: 'Map network drive…', run: () => void import('./remoteui').then((m) => m.mapDriveDialog()) }] : []),
    { id: 'reveal', label: isWindows() ? 'Show in Explorer' : 'Show in system file manager', run: () => void reveal(one?.path ?? dir) },
    { label: 'Tags… (tag the selection)', keys: 'Ctrl+G', run: tagSel },
    {
      label: 'New smart folder (saved search)…',
      run: () => void import('./tagdialog').then(async (m) => {
        const p = await m.smartDialog('', null);
        if (p) void import('./actions').then((a) => a.navigate(p));
      }),
    },
    { label: 'Pin or unpin folder', keys: 'Ctrl+D', run: () => togglePin(one?.is_dir ? one.path : dir) },
    { label: 'Show or hide the terminal', keys: 'Ctrl+`', run: () => toggleTerminal(dir) },
    { label: 'Open in Terminal', run: () => terminalHere(dir) },
    { id: 'ai-cli', label: `Launch AI CLI here (${s.aiCli})`, run: () => void openTerminal(dir, undefined, s.aiCli) },
    ...(ed ? [{ id: 'editor', label: `Open folder in ${ed.name}`, keys: 'Ctrl+Shift+E', run: () => openInEditor(ed.id, dir) }] : []),
    { label: 'New tab', keys: 'Ctrl+T', run: () => newTab(dir) },
    { label: 'Close tab', keys: 'Ctrl+W', run: () => closeTab() },
    { label: 'Reopen closed tab', keys: 'Ctrl+Shift+T', run: reopenClosedTab },
    { label: 'Pin or unpin this tab', run: () => togglePinTab() },
    { label: 'Close other tabs', run: () => closeOtherTabs() },
    { label: 'Save tabs as session…', run: () => void import('./sessions').then((m) => m.saveSession()) },
    { label: 'Open saved session…', run: () => void import('./sessions').then((m) => m.openSession()) },
    { id: 'dual', label: s.dual ? 'Single pane' : 'Dual pane (two lists side by side)', keys: 'Ctrl+\\', run: () => void toggleDual() },
    { label: 'Compare panes (mark missing and newer files)', keys: 'Ctrl+Shift+\\', run: () => void comparePanes() },
    { label: 'Copy selection to the other pane', keys: 'Alt+F5', run: () => toOtherPane(false) },
    { label: 'Move selection to the other pane', keys: 'Alt+F6', run: () => toOtherPane(true) },
    { label: 'Show this folder in the other pane', run: sameFolderInOther },
    ...(s.dual ? [{ label: 'Swap panes', run: () => void swapPanes() }] : []),
    { id: 'dual-layout', label: s.dualStacked ? 'Dual pane: side by side' : 'Dual pane: one above the other', run: () => updateSettings({ dual: true, dualStacked: !s.dualStacked }) },
    { label: 'New window', keys: 'Ctrl+N', run: () => void api.windowNew(dir).catch((er) => toast(errText(er), 'error')) },
    ...VIEWS.map(([v, label, , keys]) => ({ label: `View: ${label.toLowerCase()}`, keys, run: () => setView(v) })),
    ...SORTS.map(([k, label]) => ({ label: `Sort by ${label}`, run: () => sortBy(k) })),
    ...SORTS.map(([k, label]) => ({ label: `Then sort by ${label}`, run: () => sortBy(k, true) })),
    { label: 'Reverse sort', run: reverseSort },
    ...GROUPS.map(([g, label]) => ({ label: g === 'none' ? 'Group by: none' : `Group by ${label.toLowerCase()}`, run: () => groupBy(g) })),
    ...(viewState.get().group !== 'none' ? [{ label: 'Select this group', run: () => activeList()?.selectGroup() }] : []),
    { label: 'Columns… (Details)', run: () => (viewState.get().view !== 'details' && setView('details'), activeList()?.chooseColumns()) },
    { label: 'Calculate folder sizes', keys: 'Ctrl+Shift+B', run: folderSizes },
    { label: 'Make this the default view', run: makeDefaultView },
    { label: "Reset this folder's view", run: resetFolderView },
    { id: 'hidden', label: s.showHidden ? 'Hide hidden files' : 'Show hidden files', run: () => (updateSettings({ showHidden: !s.showHidden }), void refresh()) },
    { id: 'right-panel', label: s.rightOpen ? 'Hide right panel' : 'Show right panel', run: () => updateSettings({ rightOpen: !s.rightOpen }) },
    { label: 'Index panel', keys: 'Alt+1', run: panel('index') },
    { label: 'Search panel', keys: 'Alt+2', run: panel('search') },
    { label: 'Chat', keys: 'Alt+3', run: panel('chat') },
    { label: 'Sort this folder into library…', run: () => void organiser().then((m) => m.sortFolder(dir)) },
    { label: 'Move history (undo sorting)…', run: () => void organiser().then((m) => m.moveHistory()) },
    { label: 'Disk usage…', run: () => void import('./diskuse').then((m) => m.openDiskUsage(one?.is_dir ? one.path : dir)) },
    { label: 'Find duplicates…', run: () => void import('./dupesui').then((m) => m.openDupes(one?.is_dir ? one.path : dir)) },
    { label: 'Sync folders… (compare two folders)', run: () => void import('./syncui').then((m) => m.openSync()) },
    { label: 'Rules organiser…', run: () => void import('./rulesui').then((m) => m.openRules()) },
    ...(gitOf[activePane.get()]
      ? [
          { label: 'Git: Commit…', run: () => void import('./gitstate').then((m) => m.commitDialog()) },
          { label: 'Git: Pull', run: () => void import('./gitstate').then((m) => m.remote('pull')) },
          { label: 'Git: Push', run: () => void import('./gitstate').then((m) => m.remote('push')) },
          { label: 'Git: Fetch', run: () => void import('./gitstate').then((m) => m.remote('fetch')) },
          { label: 'Git: Compare with the last commit', run: () => void import('./gitstate').then((m) => m.compareHead(one ?? undefined)) },
        ]
      : []),
    ...actionCmds(),
    { label: 'Settings', keys: 'Ctrl+,', run: () => openSettings() },
    { label: 'Keyboard shortcuts', keys: 'F1', run: () => void showShortcuts() },
  ];
};
