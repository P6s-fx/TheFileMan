// "Open in VS Code / Cursor / …" (docs/02-FEATURES.md B7). Rust finds the
// installed editors; the menu shows only those.
import { api, errText, type EditorInfo } from './api';
import { toast } from './dialogs';
import type { MenuItem } from './menu';
import { settings } from './store';

let found: EditorInfo[] = [];
export const loadEditors = (): Promise<void> =>
  api
    .editorsList()
    .then((l) => void (found = l))
    .catch(() => {});
export const installedEditors = (): EditorInfo[] => found;

export const openInEditor = (id: string, path: string): void => {
  api.editorOpen(id, path).catch((e) => toast(errText(e), 'error'));
};

/** The editor for Ctrl+Shift+E: the one chosen in Settings, else the first installed. */
export const preferredEditor = (): EditorInfo | undefined => found.find((e) => e.id === settings.get().editor) ?? found[0];

export const editorItems = (path: string): MenuItem[] => {
  const pref = preferredEditor();
  return found.map((e) => ({ label: `Open in ${e.name}`, keys: e === pref ? 'Ctrl+Shift+E' : '', run: () => openInEditor(e.id, path) }));
};
