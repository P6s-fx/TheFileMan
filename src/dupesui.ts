// Duplicate finder (docs/02-FEATURES.md A14.4): find identical files in Rust,
// show the groups (biggest waste first), tick what to remove, and send it to
// the Recycle Bin as one undoable change. One file per group always stays.
import { revealInList } from './actions';
import { confirmDialog, toast } from './dialogs';
import { baseName, formatDate, formatSize, h, on, parentOf } from './dom';
import { btn, note, openTool, recycle, runJob } from './toolpane';
import { tools, type Dupes } from './toolsapi';

const SHOWN_MAX = 2000;

export const openDupes = async (root: string): Promise<void> => {
  const t = openTool(`Duplicates in ${baseName(root) || root}`, 'dupes');
  if (!t) return;
  t.body.append(note(`Looking for identical files under ${root}…`));
  const found = await runJob<Dupes>(() => tools.dupesFind(root, 1), `Finding duplicates in ${baseName(root) || root}`);
  if (t.closed()) return;
  if (!found) return void t.body.replaceChildren(note('The search did not finish.'));
  if (!found.groups.length) return void t.body.replaceChildren(note(`No duplicates among ${found.scanned.toLocaleString()} files.`));

  const groups = found.groups.slice(0, SHOWN_MAX);
  /** Per group, per file: ticked for removal. */
  const ticks = groups.map((g) => g.files.map(() => false));
  const boxes: HTMLInputElement[][] = [];
  const sum = h('span', { class: 'muted' });
  const paintSum = (): void => {
    let n = 0;
    let bytes = 0;
    ticks.forEach((g, i) =>
      g.forEach((v) => {
        if (v) (n++, (bytes += groups[i].size));
      }),
    );
    sum.textContent = n ? `${n} ticked · ${formatSize(bytes)}` : 'Nothing ticked';
    go.disabled = n === 0;
  };
  const setTick = (i: number, j: number, v: boolean): void => {
    ticks[i][j] = v;
    // Never all of a group: the last one keeps it.
    if (ticks[i].every(Boolean)) {
      ticks[i][j] = false;
      toast('One copy in each group always stays.');
    }
    boxes[i][j].checked = ticks[i][j];
  };
  const keep = (pick: (fs: Dupes['groups'][number]['files']) => number): void => {
    groups.forEach((g, i) => {
      const k = pick(g.files);
      g.files.forEach((_, j) => {
        ticks[i][j] = j !== k;
        boxes[i][j].checked = ticks[i][j];
      });
    });
    paintSum();
  };
  const by = (f: (a: { path: string; mtime: number }) => number) => (fs: { path: string; mtime: number }[]) => fs.reduce((best, x, j) => (f(x) > f(fs[best]) ? j : best), 0);
  const go = btn('Move ticked to Recycle Bin', () => void remove(), true);
  const clear = (): void => keep(() => -1);
  const tools_ = h(
    'div',
    { class: 'v-bar dupes-bar' },
    h('span', { text: `${found.groups.length.toLocaleString()} groups · ${formatSize(found.waste)} in extra copies${found.more ? ' (largest shown)' : ''}` }),
    h('span', { class: 'grow' }),
    h('span', { class: 'muted', text: 'Keep in each group:' }),
    btn('Newest', () => keep(by((x) => x.mtime))),
    btn('Oldest', () => keep(by((x) => -x.mtime))),
    btn('Shortest path', () => keep(by((x) => -x.path.length))),
    btn('Clear', clear),
  );
  const list = h('div', { class: 'dupes-list v-scroll', role: 'group', 'aria-label': 'Duplicate groups' });
  groups.forEach((g, i) => {
    boxes[i] = [];
    const head = h('div', { class: 'dupes-head', text: `${g.files.length} × ${formatSize(g.size)} · ${baseName(g.files[0].path)}` });
    const rows = g.files.map((f, j) => {
      const cb = h('input', { type: 'checkbox', 'aria-label': `Remove ${f.path}` }) as HTMLInputElement;
      boxes[i][j] = cb;
      on(cb, 'change', () => (setTick(i, j, cb.checked), paintSum()));
      const show = h('button', { class: 'link-btn', text: 'Show', title: 'Show in P6' });
      on(show, 'click', () => (t.close(), void revealInList(f.path)));
      return h('label', { class: 'dupes-row', title: f.path }, cb, h('span', { class: 'dupes-path', text: parentOf(f.path) ?? '' }), h('span', { class: 'dupes-name', text: baseName(f.path) }), h('span', { class: 'dupes-date', text: formatDate(f.mtime) }), show);
    });
    list.append(h('div', { class: 'dupes-group' }, head, ...rows));
  });
  const remove = async (): Promise<void> => {
    const paths = groups.flatMap((g, i) => g.files.filter((_, j) => ticks[i][j]).map((f) => f.path));
    if (!paths.length) return;
    if (!(await confirmDialog('Remove duplicates', `Move ${paths.length} duplicate file${paths.length === 1 ? '' : 's'} to the Recycle Bin? One copy of each stays. Ctrl+Z puts them back.`, 'Move'))) return;
    if (await recycle(paths)) t.close();
  };
  t.actions.append(sum, go);
  t.body.replaceChildren(h('div', { class: 'v-col' }, tools_, list));
  paintSum();
  list.querySelector('input')?.focus();
};
