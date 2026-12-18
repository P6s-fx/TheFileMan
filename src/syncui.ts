// Folder compare and sync (docs/02-FEATURES.md A14.5): pick two folders (the
// two panes by default), how to sync, Compare to see every action, untick any,
// then Sync. Nothing changes before Sync; the sync is one undoable change.
import { open } from '@tauri-apps/plugin-dialog';
import { refresh } from './actions';
import { formatSize, h, on, samePath } from './dom';
import { panes, settings, cwd, type PaneId } from './store';
import { btn, note, openTool, runJob } from './toolpane';
import { tools, type SyncOptions, type SyncPlan } from './toolsapi';

const OPS: Record<string, string> = { copy: 'Copy', replace: 'Replace', recycle: 'Recycle', skip: 'Skip' };

export const openSync = (): void => {
  const t = openTool('Sync folders', 'sync');
  if (!t) return;
  const dual = settings.get().dual;
  const field = (label: string, value: string): { el: HTMLElement; input: HTMLInputElement } => {
    const input = h('input', { class: 'ai-input', value, 'aria-label': label, spellcheck: 'false' }) as HTMLInputElement;
    const browse = btn('Browse…', async () => {
      const d = await open({ directory: true, multiple: false, defaultPath: input.value || undefined, title: label });
      if (typeof d === 'string') input.value = d;
    });
    return { el: h('label', { class: 'sync-field' }, h('span', { text: label }), input, browse), input };
  };
  const left = field('Left folder', dual ? panes[0].cwd.get() : cwd.get());
  const right = field('Right folder', dual ? panes[1].cwd.get() : '');
  const radio = (v: SyncOptions['direction'], label: string, checked: boolean): HTMLElement => {
    const r = h('input', { type: 'radio', name: 'sync-dir', value: v }) as HTMLInputElement;
    r.checked = checked;
    on(r, 'change', paintOpts);
    return h('label', { class: 'sync-opt' }, r, h('span', { text: label }));
  };
  const mirror = h('input', { type: 'checkbox' }) as HTMLInputElement;
  const content = h('input', { type: 'checkbox' }) as HTMLInputElement;
  const dirs = h('div', { class: 'sync-dirs', role: 'radiogroup', 'aria-label': 'Direction' }, radio('right', 'Left → Right', true), radio('left', 'Right → Left', false), radio('both', 'Both ways (newer wins)', false));
  const mirrorLabel = h('label', { class: 'sync-opt', title: 'Items only on the target go to the Recycle Bin, and a newer file on the target is replaced.' }, mirror, h('span', { text: 'Mirror: make the target exactly like the source' }));
  const contentLabel = h('label', { class: 'sync-opt', title: 'Slower: reads files of the same size to see whether they differ.' }, content, h('span', { text: 'Compare same-size files by content (not by date)' }));
  const direction = (): SyncOptions['direction'] => ((t.panel.querySelector('input[name="sync-dir"]:checked') as HTMLInputElement | null)?.value as SyncOptions['direction']) ?? 'right';
  function paintOpts(): void {
    const both = direction() === 'both';
    mirror.disabled = both;
    if (both) mirror.checked = false;
  }
  const result = h('div', { class: 'sync-result v-scroll' }, note('Pick two folders and press Compare. Nothing changes until you press Sync.'));
  const go = btn('Compare', () => void compare(), true);
  const form = h('div', { class: 'sync-form' }, left.el, right.el, dirs, h('div', { class: 'sync-dirs' }, mirrorLabel, contentLabel), h('div', { class: 'sync-go' }, go));
  t.body.replaceChildren(h('div', { class: 'v-col' }, form, result));
  paintOpts();
  (right.input.value ? go : right.input).focus();

  let plan: SyncPlan | null = null;
  const syncBtn = btn('Sync', () => void run(), true);
  syncBtn.hidden = true;
  t.actions.append(syncBtn);

  const compare = async (): Promise<void> => {
    const [l, r] = [left.input.value.trim(), right.input.value.trim()];
    if (!l || !r) return void result.replaceChildren(note('Pick both folders first.'));
    if (samePath(l, r)) return void result.replaceChildren(note('Pick two different folders.'));
    result.replaceChildren(note('Comparing…'));
    syncBtn.hidden = true;
    const opts: SyncOptions = { direction: direction(), mirror: mirror.checked, content: content.checked };
    plan = await runJob<SyncPlan>(() => tools.syncPlan(l, r, opts), 'Comparing folders');
    if (t.closed()) return;
    if (!plan) return void result.replaceChildren(note('The comparison did not finish.'));
    show(plan);
  };

  const skip = new Set<number>();
  const show = (p: SyncPlan): void => {
    skip.clear();
    if (!p.lines.length) {
      result.replaceChildren(note(`The folders are already in sync (${p.same.toLocaleString()} items the same).`));
      return;
    }
    const counts: Record<string, number> = {};
    for (const l of p.lines) counts[l.op] = (counts[l.op] ?? 0) + 1;
    const summary = Object.entries(counts)
      .map(([k, n]) => `${OPS[k]} ${n}`)
      .join(' · ');
    const rows = p.lines.map((l, i) => {
      const cb = h('input', { type: 'checkbox', 'aria-label': `${OPS[l.op]} ${l.rel}` }) as HTMLInputElement;
      cb.checked = l.op !== 'skip';
      cb.disabled = l.op === 'skip';
      on(cb, 'change', () => (cb.checked ? skip.delete(i) : skip.add(i), paintBtn()));
      const arrow = l.op === 'recycle' ? (l.to_right ? 'on right' : 'on left') : l.to_right ? '→' : '←';
      return h(
        'label',
        { class: `sync-line sync-${l.op}`, title: l.why || l.rel },
        cb,
        h('span', { class: 'sync-op', text: OPS[l.op] }),
        h('span', { class: 'sync-arrow', text: arrow }),
        h('span', { class: 'sync-rel', text: l.rel + (l.is_dir ? '\\…' : '') }),
        h('span', { class: 'sync-why', text: l.why }),
        h('span', { class: 'sync-size', text: l.is_dir ? '' : formatSize(l.size) }),
      );
    });
    result.replaceChildren(h('div', { class: 'v-bar' }, h('span', { text: `${summary} · ${p.same.toLocaleString()} the same` })), ...rows);
    syncBtn.hidden = false;
    paintBtn();
  };
  const paintBtn = (): void => {
    const n = plan ? plan.lines.filter((l, i) => l.op !== 'skip' && !skip.has(i)).length : 0;
    syncBtn.textContent = `Sync ${n} item${n === 1 ? '' : 's'}`;
    syncBtn.disabled = n === 0;
  };

  const run = async (): Promise<void> => {
    if (!plan) return;
    const p = plan;
    plan = null;
    syncBtn.hidden = true;
    result.replaceChildren(note('Syncing…'));
    const done = await runJob<{ left: string; right: string }>(() => tools.syncRun(p.id, [...skip]), 'Syncing folders');
    for (const i of [0, 1] as PaneId[]) {
      const here = panes[i].cwd.get();
      if (here && (here.startsWith(p.left) || here.startsWith(p.right))) await refresh(i);
    }
    if (t.closed()) return;
    if (done) t.close();
    else result.replaceChildren(note('The sync stopped. What was done is in History (Ctrl+Z undoes it).'));
  };
};
