// Git in the UI (docs/02-FEATURES.md A14.1–A14.2): after each listing, ask
// Rust for the folder's Git state (marks for the Git column, branch for the
// status bar); the branch button opens the Git menu; Commit… is a dialog.
// Loaded after the first listing; outside a repository it costs one quick call.
import { errText, type Entry } from './api';
import { refresh as reload, selectedEntries } from './actions';
import { modal, toast } from './dialogs';
import { h, isVirtual, on } from './dom';
import { GIT_WORDS, gitOf, setGit } from './gitmark';
import { openMenu } from './menu';
import { insideArchive } from './archives';
import { isSmart } from './smart';
import { activePane, panes, type PaneId } from './store';
import { tools, type GitChange } from './toolsapi';

const last: [string, string] = ['', ''];
const timers: [number, number] = [0, 0];
let btn: HTMLButtonElement | null = null;

const ask = async (pane: PaneId): Promise<void> => {
  const dir = panes[pane].cwd.get();
  if (!dir || isSmart(dir) || insideArchive(dir) || isVirtual(dir)) {
    last[pane] = '';
    return void (gitOf[pane] && setGit(pane, dir, null), paint());
  }
  // The same folder again is a refresh: skip Rust's short reuse window.
  const fresh = last[pane] === dir;
  last[pane] = dir;
  const g = await tools.gitHere(dir, fresh).catch(() => null);
  if (panes[pane].cwd.get() !== dir) return;
  setGit(pane, dir, g);
  paint();
};

/** A pane listed a folder: update its Git state shortly (folders change in bursts). */
export const refresh = (pane: PaneId): void => {
  clearTimeout(timers[pane]);
  timers[pane] = window.setTimeout(() => void ask(pane), 120);
  ensureButton();
};

const ensureButton = (): void => {
  if (btn) return;
  btn = h('button', { class: 'git-btn', 'aria-haspopup': 'menu' }) as HTMLButtonElement;
  btn.hidden = true;
  on(btn, 'click', () => {
    const r = btn!.getBoundingClientRect();
    gitMenu(r.left, r.top - 4);
  });
  document.querySelector('.status .shelf-btn')?.before(btn);
  activePane.sub(paint);
};

const paint = (): void => {
  if (!btn) return;
  const g = gitOf[activePane.get()];
  btn.hidden = !g;
  if (!g) return;
  const ab = `${g.ahead ? ` ↑${g.ahead}` : ''}${g.behind ? ` ↓${g.behind}` : ''}`;
  btn.textContent = `⎇ ${g.branch}${ab}${g.changed ? ` · ${g.changed} changed` : ''}`;
  btn.title = `Git: ${g.branch}${g.upstream ? ` (tracking ${g.upstream})` : ''}. ${g.changed} changed file${g.changed === 1 ? '' : 's'}${g.ahead ? `, ${g.ahead} to push` : ''}${g.behind ? `, ${g.behind} to pull` : ''}. Click for Git actions.`;
};

const here = (): string | null => (gitOf[activePane.get()] ? panes[activePane.get()].cwd.get() : null);

/** The Git menu (status-bar branch button; the palette has the same commands). */
export const gitMenu = (x: number, y: number): void => {
  const dir = here();
  if (!dir) return toast('This folder is not in a Git repository.');
  const one = selectedEntries().filter((e) => !e.is_dir);
  openMenu(x, y, [
    { label: 'Commit…', run: () => void commitDialog() },
    { label: 'Pull', run: () => void remote('pull') },
    { label: 'Push', run: () => void remote('push') },
    { label: 'Fetch', run: () => void remote('fetch') },
    'sep',
    { label: 'Compare with the last commit', disabled: one.length !== 1, run: () => void compareHead(one[0]) },
    { label: 'Refresh Git status', run: () => void ask(activePane.get()) },
  ]);
};

export const remote = async (op: 'pull' | 'push' | 'fetch'): Promise<void> => {
  const dir = here();
  if (!dir) return toast('This folder is not in a Git repository.');
  const { runJob } = await import('./toolpane');
  const label = { pull: 'Pulling', push: 'Pushing', fetch: 'Fetching' }[op];
  await runJob(() => tools.gitRemote(dir, op), `Git: ${label}`);
  await refresh_(activePane.get());
};

const refresh_ = async (pane: PaneId): Promise<void> => {
  await reload(pane);
  await ask(pane);
};

export const compareHead = async (e: Entry | undefined): Promise<void> => {
  if (!e || e.is_dir) return toast('Select one file to compare with the last commit.');
  try {
    const old = await tools.gitHeadCopy(e.path);
    const m = await import('./filediff');
    m.openCompare({ ...e, name: `${e.name} (last commit)`, path: old }, e, old, e.path);
  } catch (err) {
    toast(errText(err), 'error');
  }
};

export const commitDialog = async (): Promise<void> => {
  const dir = here();
  if (!dir) return toast('This folder is not in a Git repository.');
  let changes: GitChange[];
  try {
    changes = await tools.gitChanges(dir);
  } catch (err) {
    return toast(errText(err), 'error');
  }
  if (!changes.length) return toast('Nothing to commit: the working tree is clean.');
  const msg = h('textarea', { class: 'ai-input git-msg', rows: '3', 'aria-label': 'Commit message', placeholder: 'What changed, in one line' }) as HTMLTextAreaElement;
  const boxes = changes.map((c) => {
    const cb = h('input', { type: 'checkbox' }) as HTMLInputElement;
    cb.checked = true;
    return { c, cb };
  });
  const list = h(
    'div',
    { class: 'git-files', role: 'group', 'aria-label': 'Files to commit' },
    ...boxes.map(({ c, cb }) => h('label', { class: 'git-file', title: c.path }, cb, h('span', { class: `git-code git-${c.code === '?' ? 'u' : c.code.toLowerCase()}`, text: c.code, title: GIT_WORDS[c.code] ?? '' }), h('span', { class: 'git-path', text: c.path }))),
  );
  const all = h('button', { class: 'btn', text: 'None' });
  on(all, 'click', () => {
    const on_ = !boxes.every((b) => b.cb.checked);
    boxes.forEach((b) => (b.cb.checked = on_));
    all.textContent = on_ ? 'None' : 'All';
  });
  on(msg, 'keydown', (e) => {
    if (e.key === 'Enter' && e.ctrlKey) (msg.closest('.modal')?.querySelector('.btn.primary') as HTMLElement | null)?.click();
  });
  const g = gitOf[activePane.get()];
  const body = h('div', { class: 'git-commit' }, h('p', { class: 'muted', text: `On ${g?.branch ?? 'this branch'}. Ctrl+Enter commits.` }), msg, h('div', { class: 'git-row' }, h('span', { text: `${changes.length} changed file${changes.length === 1 ? '' : 's'}` }), all), list);
  setTimeout(() => msg.focus());
  for (;;) {
    const ok = await modal({ title: 'Commit', body, buttons: [{ label: 'Cancel', value: '' }, { label: 'Commit', value: 'ok', primary: true }] });
    if (!ok) return;
    const files = boxes.filter((b) => b.cb.checked).map((b) => b.c.path);
    try {
      toast(await tools.gitCommit(dir, msg.value, files), 'ok');
      return void refresh_(activePane.get());
    } catch (err) {
      toast(errText(err), 'error');
      // Show the dialog again with what was typed.
    }
  }
};
