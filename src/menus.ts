// Right-click menus for the file list and the tree. Loaded on the first
// right-click (keeps start-up code small); main.ts passes what lives there.
import {
  copyNames,
  copyPaths,
  copySel,
  deleteSel,
  goBack,
  navigate,
  newFolder,
  newTextFile,
  openEntry,
  openInDefaultApp,
  openWith,
  paste,
  properties,
  refresh,
  reveal,
  revealInList,
  selectAll,
  showHistory,
  terminalHere,
  ui,
  compareSelected,
  selectedEntries,
} from './actions';
import { isVirtual, samePath } from './dom';
import { comparePanes, isDual, toggleDual, toOtherPane } from './dual';
import { editorItems } from './editors';
import { indexMenuItem } from './indexstate';
import { compressAs, compressPaths, extractArchive, extractTo, extractItemsTo } from './arcjobs';
import { isArchive } from './jobs';
import { archiveOf, canChange } from './archives';
import { openMenu, type MenuItem } from './menu';
import { isSmart } from './smart';
import { activePane, clipboard, cwd, osClip, selection, settings, viewState } from './store';
import { gitOf } from './gitmark';
import { actions, loadActions, runAction } from './custom';
import { GROUPS } from './columns';
import type { Ctx } from './commands';
import { hasOwnView, makeDefaultView, resetFolderView } from './views';
import { newTab } from './tabs';
import { pinItems } from './tree';

export interface MenuCtx {
  preview: (path: string) => void;
  batchRename: () => void;
  organiser: () => Promise<typeof import('./organise')>;
  shelfAdd: () => void;
  tagSel: () => void;
  viewMenu: (x: number, y: number) => void;
  sortingHistory: () => void;
  openTerminal: (dir: string, shell?: string, run?: string) => Promise<void>;
  isWindows: boolean;
}

const tagUi = () => import('./tagdialog');

const smartId = (path: string): string => path.slice('p6://smart/'.length);
const editSmart = (path: string): void =>
  void tagUi().then(async (m) => {
    const p = await m.smartDialog('', null, smartId(path));
    if (p && samePath(p, cwd.get())) void refresh();
  });
const deleteSmartAt = (path: string): void =>
  void tagUi().then(async (m) => {
    if ((await m.deleteSmart(smartId(path))) && samePath(path, cwd.get())) goBack();
  });
const smartMenu = (path: string): MenuItem[] =>
  path.includes('/tag-')
    ? []
    : [
        { label: 'Edit smart folder…', run: () => editSmart(path) },
        { label: 'Delete smart folder', run: () => deleteSmartAt(path), danger: true },
      ];



/** Inside an archive (A13.2, A13.3): copy out, and for ZIPs add, rename, remove. */
const archiveMenu = (c: MenuCtx, e: MouseEvent, entry: { path: string; is_dir: boolean } | null, arc: string): MenuItem[] => {
  const zip = canChange(arc);
  const clip = clipboard.get() || osClip.get();
  const dir = cwd.get();
  const many = selection.get().size > 1;
  if (entry)
    return [
      { label: 'Open', keys: 'Enter', run: () => void openEntry(entry) },
      ...(entry.is_dir
        ? [{ label: 'Open in new tab', run: () => newTab(entry.path, false) }]
        : [
            { label: 'Open in P6', keys: 'Space', run: () => c.preview(entry.path) },
            { label: 'Open in default app', run: () => void openEntry(entry, 'system') },
          ]),
      'sep',
      { label: 'Copy', keys: 'Ctrl+C', run: () => copySel(false) },
      ...(isDual() ? [{ label: 'Copy to other pane', keys: 'Alt+F5', run: () => toOtherPane(false) }] : []),
      { label: 'Extract to…', run: () => void extractItemsTo([...selection.get()]) },
      ...(selectedEntries().filter((x) => !x.is_dir).length === 2 ? [{ label: 'Compare', run: compareSelected }] : []),
      ...(zip
        ? [
            'sep' as const,
            { label: 'Rename', keys: 'F2', run: () => ui.startRename(entry.path), disabled: many },
            { label: 'Remove from archive', keys: 'Delete', run: () => void deleteSel(false), danger: true },
          ]
        : []),
      'sep',
      { label: 'Copy path', keys: 'Ctrl+Shift+C', run: () => void copyPaths() },
      { label: 'Copy name', run: () => void copyNames() },
      { label: 'Show the archive in its folder', run: () => void revealInList(arc) },
    ];
  return [
    ...(zip ? [{ label: 'Paste into archive', keys: 'Ctrl+V', run: () => void paste(), disabled: !clip }] : []),
    { label: 'Select all', keys: 'Ctrl+A', run: selectAll },
    'sep',
    { label: 'View…', run: () => c.viewMenu(e.clientX, e.clientY) },
    { label: isDual() ? 'Single pane' : 'Dual pane', keys: 'Ctrl+\\', run: () => void toggleDual() },
    'sep',
    { label: 'Extract everything here', run: () => void extractArchive(arc, null) },
    { label: 'Extract everything to…', run: () => void extractTo(arc) },
    { label: 'Copy folder path', run: () => void copyPaths([dir]) },
    { label: 'Show the archive in its folder', run: () => void revealInList(arc) },
    { label: 'Refresh', keys: 'F5', run: () => void refresh() },
  ];
};

/** Disk usage, duplicates, sync and rules for `dir` (A14.3–A14.5, A14.9). */
const toolsMenu = (x: number, y: number, dir: string): void =>
  openMenu(x, y, [
    { label: 'Disk usage…', run: () => void import('./diskuse').then((m) => m.openDiskUsage(dir)) },
    { label: 'Find duplicates…', run: () => void import('./dupesui').then((m) => m.openDupes(dir)) },
    { label: 'Sync folders…', run: () => void import('./syncui').then((m) => m.openSync()) },
    { label: 'Rules organiser…', run: () => void import('./rulesui').then((m) => m.openRules()) },
  ]);

/** Your custom actions (A14.8) for the selection. */
const actionItems = (): MenuItem[] => actions().map((a) => ({ label: a.name, run: () => void runAction(a) }));

export const listMenu = async (c: MenuCtx, e: MouseEvent, entry: { path: string; is_dir: boolean } | null): Promise<void> => {
  const { preview, batchRename, organiser, shelfAdd, tagSel, viewMenu, sortingHistory, openTerminal, isWindows } = c;
  await loadActions();
  const git = gitOf[activePane.get()];
  const clip = clipboard.get() || osClip.get();
  const dir = cwd.get();
  const arc = archiveOf(dir);
  if (arc) return openMenu(e.clientX, e.clientY, archiveMenu(c, e, entry, arc));
  if (isVirtual(dir)) return openMenu(e.clientX, e.clientY, (await import('./remoteui')).listItems(entry, e.clientX, e.clientY, viewMenu));
  const files = selectedEntries().filter((x) => !x.is_dir);
  const items: MenuItem[] = entry
    ? [
        { label: 'Open', keys: 'Enter', run: () => void openEntry(entry) },
        ...(entry.is_dir
          ? [{ label: 'Open in new tab', run: () => newTab(entry.path, false) }]
          : [
              { label: 'Open in P6', keys: 'Space', run: () => preview(entry.path) },
              { label: 'Open in default app', run: () => void openInDefaultApp(entry.path) },
            ]),
        ...(!entry.is_dir && isWindows ? [{ label: 'Open with…', run: () => void openWith(entry.path) }] : []),
        { label: 'Open in Terminal', run: () => terminalHere(entry.is_dir ? entry.path : dir) },
        ...editorItems(entry.path),
        ...actionItems(),
        ...(entry.is_dir
          ? [
              ...pinItems(entry.path),
              indexMenuItem(entry.path),
              { label: 'Sort into library…', run: () => void organiser().then((m) => m.sortFolder(entry.path)) },
              { label: 'Tools…', run: () => toolsMenu(e.clientX, e.clientY, entry.path) },
            ]
          : []),
        ...(git && !entry.is_dir ? [{ label: 'Compare with the last commit (Git)', run: () => void import('./gitstate').then((m) => m.compareHead(selectedEntries()[0])) }] : []),
        'sep',
        { label: 'Cut', keys: 'Ctrl+X', run: () => copySel(true) },
        { label: 'Copy', keys: 'Ctrl+C', run: () => copySel(false) },
        ...(isDual()
          ? [
              { label: 'Copy to other pane', keys: 'Alt+F5', run: () => toOtherPane(false) },
              { label: 'Move to other pane', keys: 'Alt+F6', run: () => toOtherPane(true) },
            ]
          : []),
        'sep',
        ...(!entry.is_dir && isArchive(entry.path)
          ? [
              { label: 'Open as folder', run: () => void navigate(entry.path) },
              { label: 'Extract here', run: () => void extractArchive(entry.path, null) },
              { label: 'Extract to…', run: () => void extractTo(entry.path) },
            ]
          : []),
        { label: 'Compress to ZIP', run: () => void compressPaths([...selection.get()]) },
        { label: 'Compress to…', run: () => void compressAs([...selection.get()]) },
        ...(files.length === 2 ? [{ label: 'Compare', run: compareSelected }] : []),
        ...(entry.is_dir && clip ? [{ label: 'Paste into folder', run: () => void paste(entry.path) }] : []),
        'sep',
        selection.get().size > 1
          ? { label: 'Rename…', keys: 'F2', run: batchRename }
          : { label: 'Rename', keys: 'F2', run: () => ui.startRename(entry.path) },
        { label: 'Delete', keys: 'Delete', run: () => void deleteSel(false), danger: true },
        'sep',
        { label: 'Tags…', keys: 'Ctrl+G', run: () => tagSel() },
        { label: 'Add to Shelf', keys: 'Ctrl+Shift+S', run: shelfAdd },
        ...(isSmart(dir) ? [{ label: 'Show in folder', run: () => void revealInList(entry.path) }] : []),
        { label: 'Copy path', keys: 'Ctrl+Shift+C', run: () => void copyPaths() },
        { label: 'Copy name', run: () => void copyNames() },
        { label: isWindows ? 'Show in Explorer' : 'Show in system file manager', run: () => void reveal(entry.path) },
        'sep',
        { label: 'Properties', keys: 'Alt+Enter', run: () => void properties(entry.path) },
      ]
    : isSmart(dir)
      ? [
          { label: 'Select all', keys: 'Ctrl+A', run: selectAll },
          { label: 'View…', run: () => viewMenu(e.clientX, e.clientY) },
          { label: 'Refresh', keys: 'F5', run: () => void refresh() },
          ...(smartMenu(dir).length ? ['sep' as const, ...smartMenu(dir)] : []),
        ]
      : [
        { label: 'New folder', keys: 'Ctrl+Shift+N', run: () => void newFolder() },
        { label: 'New text file', run: () => void newTextFile() },
        'sep',
        { label: 'Paste', keys: 'Ctrl+V', run: () => void paste(), disabled: !clip },
        { label: 'Select all', keys: 'Ctrl+A', run: selectAll },
        'sep',
        { label: 'View…', run: () => viewMenu(e.clientX, e.clientY) },
        { label: isDual() ? 'Single pane' : 'Dual pane', keys: 'Ctrl+\\', run: () => void toggleDual() },
        ...(isDual() ? [{ label: 'Compare panes', keys: 'Ctrl+Shift+\\', run: () => void comparePanes() }] : []),
        { label: 'Open in Terminal', keys: 'Ctrl+`', run: () => terminalHere(dir) },
        ...editorItems(dir),
        ...actionItems(),
        { label: 'Tools… (disk usage, duplicates, sync, rules)', run: () => toolsMenu(e.clientX, e.clientY, dir) },
        ...(git ? [{ label: 'Git…', run: () => void import('./gitstate').then((m) => m.gitMenu(e.clientX, e.clientY)) }] : []),
        { label: 'Copy folder path', run: () => void copyPaths([dir]) },
        ...pinItems(dir),
        indexMenuItem(dir),
        { label: 'Sort this folder into library…', run: () => void organiser().then((m) => m.sortFolder(dir)) },
        { label: 'History (undo / redo)…', run: () => showHistory(sortingHistory) },
        { label: 'Move history (undo sorting)…', run: sortingHistory },
        { label: `Launch AI CLI here (${settings.get().aiCli})`, run: () => void openTerminal(dir, undefined, settings.get().aiCli) },
        { label: 'Refresh', keys: 'F5', run: () => void refresh() },
        'sep',
        { label: 'Properties', run: () => void properties(dir) },
      ];
  openMenu(e.clientX, e.clientY, items);
};

export const treeMenu = async (c: MenuCtx, e: MouseEvent, path: string, isDir: boolean): Promise<void> => {
  const { isWindows } = c;
  // Servers, devices, mapped drives, and the NETWORK actions (A15).
  const net = (await import('./remoteui')).treeItems(path);
  if (net) return openMenu(e.clientX, e.clientY, net);
  if (isSmart(path))
    return openMenu(e.clientX, e.clientY, [
      { label: 'Open', run: () => void navigate(path) },
      { label: 'Open in new tab', run: () => newTab(path, false) },
      ...smartMenu(path),
    ]);
  const clip = clipboard.get() || osClip.get();
  openMenu(e.clientX, e.clientY, [
    { label: 'Open', run: () => void openEntry({ path, is_dir: isDir }) },
    ...(isDir ? [{ label: 'Open in new tab', run: () => newTab(path, false) }] : []),
    ...(isDir ? [{ label: 'Open in Terminal', run: () => terminalHere(path) }, ...editorItems(path), ...pinItems(path), indexMenuItem(path), { label: 'Disk usage…', run: () => void import('./diskuse').then((m) => m.openDiskUsage(path)) }] : []),
    ...(isDir && clip ? [{ label: 'Paste into folder', run: () => void paste(path) }] : []),
    'sep',
    { label: 'Copy path', run: () => void copyPaths([path]) },
    { label: isWindows ? 'Show in Explorer' : 'Show in system file manager', run: () => void reveal(path) },
    'sep',
    { label: 'Properties', run: () => void properties(path) },
  ]);
};

/** The View menu (toolbar button and "View…" in right-click menus). */
export const viewMenu = (c: Ctx, x: number, y: number): void => {
  const { VIEWS, SORTS, setView, sortBy, reverseSort, groupBy, activeList, folderSizes } = c;
  const v = viewState.get();
  const lead = v.sort[0];
  const mark = (on_: boolean, label: string): string => `${on_ ? '✓' : ' '}  ${label}`;
  openMenu(x, y, [
    ...VIEWS.map(([m, label, , keys]) => ({ label: mark(v.view === m, label), keys, run: () => setView(m) })),
    'sep',
    ...SORTS.slice(0, 4).map(([k, label]) => ({ label: mark(lead?.key === k, `Sort by ${label}`), run: () => sortBy(k) })),
    { label: mark(!!lead && !lead.asc, 'Descending'), run: reverseSort },
    'sep',
    ...GROUPS.map(([g, label]) => ({ label: mark(v.group === g, g === 'none' ? 'No groups' : `Group by ${label.toLowerCase()}`), run: () => groupBy(g) })),
    'sep',
    ...(v.view === 'details' ? [{ label: 'Columns…', run: () => activeList()?.chooseColumns() }] : []),
    { label: 'Calculate folder sizes', keys: 'Ctrl+Shift+B', run: folderSizes },
    { label: 'Make this the default view', run: makeDefaultView },
    ...(hasOwnView(cwd.get()) ? [{ label: "Reset this folder's view", run: resetFolderView }] : []),
  ]);
};
