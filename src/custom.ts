// Custom actions (docs/02-FEATURES.md A14.8): programs you set up in Settings,
// run on the selection from the right-click menu, the palette, a toolbar
// button or your own key. They are stored and started by Rust (no shell);
// this keeps a copy of the list for menus. Loaded when first needed.
import { errText } from './api';
import { selectedEntries } from './actions';
import { toast } from './dialogs';
import { h, isVirtual, on } from './dom';
import { icon } from './icons';
import { isSmart } from './smart';
import { cwd, updateSettings } from './store';
import { tools, type Action } from './toolsapi';

let list: Action[] = [];
let loaded: Promise<void> | null = null;

export const loadActions = (): Promise<void> =>
  (loaded ??= tools
    .actionsGet()
    .then((l) => {
      list = l;
      paintToolbar();
    })
    .catch(() => {}));

export const actions = (): Action[] => list;

export const setActions = async (next: Action[]): Promise<void> => {
  list = await tools.actionsSet(next);
  updateSettings({ actionButtons: list.some((a) => a.toolbar) });
  paintToolbar();
};

export const runAction = async (a: Action): Promise<void> => {
  const dir = cwd.get();
  const sel = selectedEntries().map((e) => e.path);
  if (isVirtual(dir)) return toast('Custom actions work on files on this computer. Copy them here first.', 'error');
  try {
    toast(await tools.actionRun(a.id, sel, isSmart(dir) ? '' : dir), 'ok');
  } catch (err) {
    toast(errText(err), 'error');
  }
};

/** Palette entries (ids are stable, so they can have keys). */
export const actionCmds = (): { id: string; label: string; run: () => void }[] => list.map((a) => ({ id: `action:${a.id}`, label: `Run: ${a.name}`, run: () => void runAction(a) }));

let bar: HTMLElement | null = null;
const paintToolbar = (): void => {
  const want = list.filter((a) => a.toolbar);
  if (!bar) {
    if (!want.length) return;
    bar = h('span', { class: 'custom-bar' });
    document.querySelector('.toolbar .crumbs')?.after(bar);
  }
  bar.replaceChildren(
    ...want.map((a) => {
      const b = h('button', { class: 'icon-btn custom-btn', title: `${a.name} (on the selection)`, 'aria-label': a.name }, icon('code'), h('span', { text: a.name }));
      on(b, 'click', () => void runAction(a));
      return b;
    }),
  );
  bar.hidden = !want.length;
};
