// Per-folder view memory (docs/02-FEATURES.md A11.1): each folder keeps its own
// layout, sort, grouping and columns; folders never changed use the default
// from Settings. Each pane's `view` signal follows the folder it shows.
import { activePane, panes, settings, updateSettings, type PaneId, type ViewState } from './store';

const KEY = 'p6.views.v1';
const MAX = 1000;
const isWin = navigator.userAgent.includes('Windows');

/** Folder key: Windows paths are case-insensitive. */
const norm = (p: string): string => {
  const t = p.replace(/[\\/]+$/, '') || p;
  return isWin ? t.toLowerCase() : t;
};

let saved: Map<string, ViewState> | null = null;
const store = (): Map<string, ViewState> => {
  if (saved) return saved;
  saved = new Map();
  try {
    for (const [k, v] of JSON.parse(localStorage.getItem(KEY) ?? '[]') as [string, ViewState][]) saved.set(k, v);
  } catch {
    /* corrupt: start empty */
  }
  return saved;
};
const persist = (): void => localStorage.setItem(KEY, JSON.stringify([...store()]));

export const defaultView = (): ViewState => {
  const s = settings.get();
  return { view: s.view, sort: s.viewSort, group: s.viewGroup, cols: s.viewCols };
};

const same = (a: ViewState, b: ViewState): boolean => JSON.stringify(a) === JSON.stringify(b);

/** The view a folder is shown with. */
export const viewFor = (path: string): ViewState => (settings.get().rememberViews && store().get(norm(path))) || (path.startsWith('p6://') ? smartDefault() : defaultView());

/** Smart folders list items from many folders: show where each one is. */
const smartDefault = (): ViewState => {
  const d = defaultView();
  return d.cols.includes('folder') ? d : { ...d, cols: ['folder', ...d.cols] };
};

/** True when the folder has a view of its own. */
export const hasOwnView = (path: string): boolean => settings.get().rememberViews && store().has(norm(path));

const apply = (i: PaneId): void => {
  const p = panes[i];
  const next = viewFor(p.cwd.get());
  if (!same(next, p.view.get())) p.view.set(next);
};
const applyAll = (): void => (apply(0), apply(1));

/** Change how the active pane (or pane `which`) shows its folder; remembered for that folder. */
export const setViewState = (patch: Partial<ViewState>, which: PaneId = activePane.get()): void => {
  const p = panes[which];
  const next = { ...p.view.get(), ...patch };
  if (!settings.get().rememberViews) {
    updateSettings({ view: next.view, viewSort: next.sort, viewGroup: next.group, viewCols: next.cols });
    return;
  }
  const k = norm(p.cwd.get());
  const m = store();
  m.delete(k);
  // A folder whose view matches the default needs no entry.
  if (!same(next, defaultView())) m.set(k, next);
  while (m.size > MAX) m.delete(m.keys().next().value as string);
  persist();
  applyAll();
};

/** View menu: make the current folder's view the default for every folder without its own. */
export const makeDefaultView = (): void => {
  const v = panes[activePane.get()].view.get();
  store().delete(norm(panes[activePane.get()].cwd.get()));
  persist();
  updateSettings({ view: v.view, viewSort: v.sort, viewGroup: v.group, viewCols: v.cols });
};

/** View menu: forget the current folder's own view. */
export const resetFolderView = (): void => {
  store().delete(norm(panes[activePane.get()].cwd.get()));
  persist();
  applyAll();
};

/** Keep each pane's view in step with its folder and with the defaults. */
export const initViews = (): void => {
  panes.forEach((p, i) => p.cwd.sub(() => apply(i as PaneId)));
  settings.sub(applyAll);
  // Another window changed a folder's view.
  window.addEventListener('storage', (e) => {
    if (e.key !== KEY) return;
    saved = null;
    applyAll();
  });
  applyAll();
};
