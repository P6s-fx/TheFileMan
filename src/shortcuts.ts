// Keyboard shortcut sheet (F1 or Ctrl+/). Everything in P6 works without a mouse.
import { modal } from './dialogs';
import { h } from './dom';

const GROUPS: [string, [string, string][]][] = [
  [
    'Move around',
    [
      ['F6 / Shift+F6', 'Next / previous pane: folder tree, file list (both in dual pane), right panel, terminal'],
      ['Alt+D or Ctrl+L', 'Type a path in the address bar'],
      ['Alt+← / Alt+→ / Alt+↑', 'Back / forward / up one folder'],
      ['Backspace', 'Up one folder'],
      ['Arrows, Page Up/Down, Home/End', 'Move in the file list or folder tree'],
      ['Type letters', 'Jump to a file by name'],
      ['→ / ← in the tree', 'Expand / collapse a folder'],
      ['Ctrl+D', 'Pin or unpin the selected (or current) folder at the top of the tree'],
    ],
  ],
  [
    'Open',
    [
      ['Enter', 'Open (folders open here; files open the way Settings → Opening files says)'],
      ['Space', 'Show the file in P6 (← / → for the next file, Esc to close)'],
      ['H (in the viewer)', 'Show the file as hex bytes, and back'],
      ['F7 / Shift+F7 (comparing files)', 'Next / previous change'],
      ['Shift+F10 or Menu key', 'Context menu for the focused item (letters jump, Esc closes)'],
      ['Alt+Enter', 'Properties (for a folder, its size is counted)'],
      ['Ctrl+P', 'Recent files: type to filter, Enter opens, Ctrl+Enter shows in folder'],
    ],
  ],
  [
    'Select and edit',
    [
      ['Shift+arrows', 'Extend the selection'],
      ['Ctrl+Space', 'Peek at the focused file (Settings → Files can make it add/remove the item instead)'],
      ['Ctrl+A', 'Select all'],
      ['/ or Ctrl+Shift+F', 'Filter this folder: keep only names containing what you type (Esc clears)'],
      ['Ctrl+C / Ctrl+X / Ctrl+V', 'Copy / cut / paste'],
      ['Ctrl+Shift+C', 'Copy path'],
      ['F2', 'Rename (several selected: batch rename with a preview)'],
      ['Ctrl+Z / Ctrl+Y', 'Undo / redo the last rename, move, copy, delete or new item (History in the palette)'],
      ['Ctrl+Shift+N', 'New folder'],
      ['Delete / Shift+Delete', 'Recycle Bin / delete permanently'],
      ['F5', 'Refresh'],
    ],
  ],
  [
    'Tabs and views',
    [
      ['Ctrl+T / Ctrl+W', 'New tab / close tab'],
      ['Ctrl+Shift+T', 'Reopen the last closed tab (right-click a tab to pin it; sessions are in the palette)'],
      ['Ctrl+Tab / Ctrl+Shift+Tab', 'Next / previous tab'],
      ['Ctrl+N / Ctrl+Shift+W', 'New window / close this window'],
      ['Ctrl+Shift+E', 'Open the current folder in your code editor (VS Code, Cursor, …)'],
      ['Ctrl+1 … Ctrl+9', 'Go to tab'],
      ['Ctrl+Shift+6 / 7 / 2 / 3', 'Details / tiles / large icons / photos (Ctrl+wheel steps through them)'],
      ['Click / Shift+click a column', 'Sort by it / then by it (up to 3 keys); right-click the header to choose columns'],
      ['Ctrl+Shift+B', 'Calculate folder sizes in this folder'],
      ['Ctrl+Shift+D', 'Compare two files (two selected, or one in each pane)'],
      ['Ctrl+Shift+S', 'Add the selection to the Shelf'],
      ['Ctrl+G', 'Tags: tag or untag the selection (keys 1–8 in the dialog)'],
      ['Ctrl+Alt+S', 'Open the Shelf (copy or move what is on it here)'],
    ],
  ],
  [
    'Dual pane',
    [
      ['Ctrl+\\', 'Two file lists side by side, or back to one (one above the other: in the palette)'],
      ['Alt+F5 / Alt+F6', 'Copy / move the selection to the other pane'],
      ['Ctrl+Shift+\\', 'Compare panes: mark what is missing, newer or different, and select it'],
    ],
  ],
  [
    'Tools and Git',
    [
      ['Ctrl+Shift+P, then type', 'Disk usage, Find duplicates, Sync folders, Rules organiser (also "Tools…" in the right-click menu)'],
      ['Enter / Backspace / Delete', 'In Disk usage: go into a folder / up / Recycle Bin (Ctrl+Enter shows the item in P6)'],
      ['Git: … in the palette', 'Commit, Pull, Push, Fetch, Compare with the last commit (the branch in the status bar opens the same menu)'],
      ['@name, %VAR%, ~, >command', 'In the address bar: a folder alias, environment variables, your home folder, run a command here'],
      ['Settings → Shortcuts', 'Give any command your own keys; they come before the built-in ones'],
    ],
  ],
  [
    'Panels',
    [
      ['Alt+1 / Alt+2 / Alt+3', 'Index / Search / Chat'],
      ['Ctrl+F or Ctrl+K', 'Search'],
      ['↑ / ↓, Enter, Ctrl+Enter', 'In search results: move, open, show in folder'],
      ['Esc', 'Back to the file list'],
      ['Ctrl+Enter', 'In a sort plan: move the ticked files'],
      ['Ctrl+`', 'Show or hide the terminal'],
      ['Ctrl+Shift+P', 'Command palette: find and run any action'],
      ['Ctrl+,', 'Settings'],
      ['F1 or Ctrl+/', 'This list'],
    ],
  ],
];

let showing = false;

export const showShortcuts = async (): Promise<void> => {
  if (showing) return;
  showing = true;
  const body = h(
    'div',
    { class: 'keys-sheet', tabindex: '0' },
    ...GROUPS.map(([title, rows]) =>
      h('section', {}, h('h3', { text: title }), h('table', {}, ...rows.map(([k, what]) => h('tr', {}, h('td', {}, h('kbd', { text: k })), h('td', { text: what }))))),
    ),
  );
  await modal({ title: 'Keyboard shortcuts', body, buttons: [{ label: 'Close', value: 'ok', primary: true }] });
  showing = false;
};
