// Dual pane (docs/04-ROADMAP.md Phase 12): a second file list beside or below
// the first, each with its own folder, selection and history. Copy or move to
// the other pane, and compare the two folders.
import { moveOrCopy, navigate } from './actions';
import { toast } from './dialogs';
import { baseName, h, on, samePath } from './dom';
import { buildList, listOf } from './list';
import { activePane, panes, settings, updateSettings, type PaneId } from './store';
import { win } from './win';

const PANE2_KEY = 'p6.pane2';
const paneEls: HTMLElement[] = [];

export const isDual = (): boolean => settings.get().dual;
/** The pane that is not active. */
export const otherPane = (): PaneId => (activePane.get() === 0 ? 1 : 0);

/** The strip above each list in dual pane: which folder it shows; the active one is marked. */
const paneHead = (idx: PaneId): HTMLElement => {
  const name = h('span', { class: 'pane-name' });
  const path = h('span', { class: 'pane-path' });
  const el = h('div', { class: 'pane-head' }, name, path);
  panes[idx].cwd.sub(() => {
    const d = panes[idx].cwd.get();
    name.textContent = baseName(d) || d;
    path.textContent = `\u200e${d}\u200e`; // left-to-right marks: the path reads normally in its right-aligned box
    el.title = d;
  });
  on(el, 'click', () => listOf(idx)?.focus());
  return el;
};

/** The second pane opens where it was last time, else beside the first. */
export const openSecond = async (): Promise<void> => {
  if (panes[1].cwd.get()) return;
  const saved = localStorage.getItem(PANE2_KEY);
  if (saved && (await navigate(saved, false, 1))) return;
  if (panes[0].cwd.get()) await navigate(panes[0].cwd.get(), false, 1);
};

/** Build both panes in `host` (the second is hidden until dual pane is on). */
export const buildPanes = (host: HTMLElement): void => {
  for (const idx of [0, 1] as PaneId[]) {
    const el = h('div', { class: 'pane', 'data-pane': String(idx) }, paneHead(idx));
    host.append(el);
    paneEls[idx] = el;
    buildList(el, idx);
  }
  const paint = (): void => {
    const s = settings.get();
    host.classList.toggle('dual', s.dual);
    host.classList.toggle('stacked', s.dualStacked);
    paneEls[1].hidden = !s.dual;
    paneEls.forEach((p, i) => p.classList.toggle('active', s.dual && i === activePane.get()));
    if (!s.dual && activePane.get() === 1) activePane.set(0);
    if (s.dual) void openSecond(); // also when another window turned it on
  };
  settings.sub(paint);
  activePane.sub(paint);
  paint();
  panes[1].cwd.sub(() => {
    const d = panes[1].cwd.get();
    if (d && win.label === 'main') localStorage.setItem(PANE2_KEY, d);
  });
};

/** Ctrl+\: turn dual pane on or off. */
export const toggleDual = async (): Promise<void> => {
  const turnOn = !isDual();
  updateSettings({ dual: turnOn });
  if (turnOn) {
    await openSecond();
    listOf(1)?.focus();
  } else listOf(0)?.focus();
};

/** Show the active pane's folder in the other pane too. */
export const sameFolderInOther = (): void => {
  if (!isDual()) void toggleDual();
  const dir = panes[activePane.get()].cwd.get();
  if (dir) void navigate(dir, true, otherPane());
};

/** Swap the two panes' folders. */
export const swapPanes = async (): Promise<void> => {
  if (!isDual()) return;
  const [a, b] = [panes[0].cwd.get(), panes[1].cwd.get()];
  await Promise.all([navigate(b, true, 0), navigate(a, true, 1)]);
};

/** Alt+F5 / Alt+F6: copy or move the selection into the other pane's folder. */
export const toOtherPane = (isMove: boolean): void => {
  if (!isDual()) return toast('Turn on dual pane first (Ctrl+\\)');
  const from = panes[activePane.get()];
  const paths = [...from.selection.get()];
  if (!paths.length) return toast(`Select what to ${isMove ? 'move' : 'copy'} first`);
  const dest = panes[otherPane()].cwd.get();
  if (!dest || samePath(dest, from.cwd.get())) return toast('Both panes show the same folder');
  void moveOrCopy(paths, dest, isMove);
};

/** Ctrl+Shift+\: compare the two folders (its own chunk, loaded on first use). */
export const comparePanes = (): Promise<void> => import('./compare').then((m) => m.comparePanes());
