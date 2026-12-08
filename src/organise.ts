// Organiser UI (docs/02-FEATURES.md B2): pick inbox + library → plan table →
// Move → result with Undo; Move history with per-batch and per-file undo.
// Loaded lazily. Nothing moves until the user presses Move (Ctrl+Enter).
import { listen } from '@tauri-apps/api/event';
import { api, errText, type OrgBatch, type OrgPlan, type PlanRow } from './api';
import { modal, toast } from './dialogs';
import { baseName, formatDate, h, on } from './dom';
import { aiConfig, loadAiConfig } from './aistate';
import { refresh } from './actions';
import { indexStatus } from './indexpanel';

const sepOf = (p: string): string => (p.includes('\\') ? '\\' : '/');
const relTo = (p: string, lib: string): string => {
  const base = lib.replace(/[\\/]+$/, '');
  return p.toLowerCase().startsWith(base.toLowerCase()) ? p.slice(base.length).replace(/^[\\/]+/, '') : p;
};
const absIn = (rel: string, lib: string): string => {
  const r = rel.trim().replace(/^[\\/]+|[\\/]+$/g, '');
  return r ? `${lib.replace(/[\\/]+$/, '')}${sepOf(lib)}${r.replace(/[\\/]/g, sepOf(lib))}` : '';
};
const isUnder = (p: string, dir: string): boolean => {
  const a = p.toLowerCase().replace(/\\/g, '/');
  const d = dir.toLowerCase().replace(/\\/g, '/').replace(/\/+$/, '');
  return a === d || a.startsWith(`${d}/`);
};

/** Step 1: choose what to sort and where to. */
export const sortFolder = async (inbox: string): Promise<void> => {
  const roots = (indexStatus.get()?.roots ?? []).map((r) => r.path);
  if (!roots.length) return void toast('Index your library folder first (Index tab): the organiser learns from the files already filed there.', 'error');
  await loadAiConfig();
  const hasAi = !!aiConfig.get()?.providers.length;
  const lib = h('select', { class: 'ai-input', 'aria-label': 'Library folder' }, ...roots.map((r) => h('option', { value: r, text: r })));
  lib.value = roots.find((r) => isUnder(inbox, r)) ?? roots[0];
  const useAi = h('input', { type: 'checkbox' });
  useAi.checked = hasAi;
  useAi.disabled = !hasAi;
  const body = h(
    'div',
    { class: 'org-start' },
    h('p', {}, 'Sort the files directly inside ', h('strong', { text: inbox }), ' into the library below. You see the plan first; nothing moves until you press Move.'),
    h('label', { class: 'ai-field' }, h('span', { class: 'ai-flabel', text: 'Library' }), lib),
    h('label', { class: 'ix-check' }, useAi, h('span', { text: hasAi ? 'Ask the AI as well (reads short excerpts; private folders and sensitive files excluded)' : 'Use AI (set up a provider in Settings → AI)' })),
    h('p', { class: 'ix-dim ix-small', text: 'Without AI, each file goes where similar files already are. Files starting with "_" and hidden files stay put.' }),
  );
  const v = await modal({ title: 'Sort folder', body, buttons: [{ label: 'Cancel', value: '' }, { label: 'Make plan', value: 'go', primary: true }] });
  if (v !== 'go') return;
  const busy = toastProgress('Planning…');
  try {
    const plan = await api.orgPlan(inbox, lib.value, useAi.checked);
    busy.done();
    if (!plan.rows.length) return void toast('Nothing to sort: the folder has no files (files starting with "_" are skipped).', 'info');
    await showPlan(plan);
  } catch (e) {
    busy.done();
    toast(errText(e), 'error');
  }
};

/** A sticky toast that follows org-progress events. */
const toastProgress = (label: string): { done: () => void } => {
  const el = h('div', { class: 'toast info', text: label });
  document.querySelector('.toasts')?.append(el) ?? document.body.append(el);
  let un: (() => void) | null = null;
  void listen<{ done: number; total: number }>('org-progress', (e) => {
    el.textContent = `${label} ${e.payload.done}/${e.payload.total}`;
  }).then((u) => (un = u));
  return {
    done: () => {
      el.remove();
      un?.();
    },
  };
};

/** Step 2: the plan table. */
const showPlan = async (plan: OrgPlan): Promise<void> => {
  const lib = plan.library;
  const listId = 'org-folders';
  const datalist = h('datalist', { id: listId }, ...plan.folders.map((f) => h('option', { value: relTo(f, lib) })));
  type R = { row: PlanRow; check: HTMLInputElement; dest: HTMLInputElement };
  const rs: R[] = [];
  const count = h('span', { class: 'ix-dim' });
  const paintCount = (): void => {
    const n = rs.filter((r) => r.check.checked && r.dest.value.trim()).length;
    const review = rs.filter((r) => !r.check.checked).length;
    count.textContent = `${n} to move · ${review} stay in the folder for review`;
    const btn = document.querySelector<HTMLButtonElement>('.org .modal-actions .btn.primary');
    if (btn) btn.textContent = `Move ${n} file${n === 1 ? '' : 's'}`;
  };
  const table = h('table', { class: 'org-table' }, h('thead', {}, h('tr', {}, h('th', { text: '' }), h('th', { text: 'File' }), h('th', { text: 'Move to (inside the library)' }), h('th', { text: 'Why' }))));
  const tbody = h('tbody');
  for (const row of plan.rows) {
    const check = h('input', { type: 'checkbox', 'aria-label': `Move ${row.name}` });
    check.checked = !row.review && !!row.to_folder;
    const dest = h('input', { class: 'ai-input', list: listId, value: row.to_folder ? relTo(row.to_folder, lib) : '', spellcheck: 'false', placeholder: 'Choose a folder…', 'aria-label': `Destination for ${row.name}` });
    on(check, 'change', paintCount);
    on(dest, 'input', () => {
      check.checked = !!dest.value.trim();
      paintCount();
    });
    const pct = Math.round(row.confidence * 100);
    const why = h(
      'td',
      { class: 'org-why' },
      h('span', { class: `org-conf ${row.review ? 'low' : 'ok'}`, text: row.source === 'none' ? '—' : `${pct}%` }),
      h('span', { text: ` ${row.reason}${row.new_folder ? ' (new folder)' : ''}` }),
      row.review ? h('span', { class: 'org-review', text: ' · needs review' }) : null,
    );
    tbody.append(h('tr', { class: row.review ? 'review' : '' }, h('td', {}, check), h('td', { class: 'org-name', title: row.from, text: row.name }), h('td', {}, dest), why));
    rs.push({ row, check, dest });
  }
  table.append(tbody);
  const sent = plan.sent
    ? h(
        'details',
        { class: 'ai-sent' },
        h('summary', { text: plan.sent.local ? `AI ran on this computer (${plan.sent.provider})` : `Sent to ${plan.sent.provider} (${plan.sent.model}) at ${plan.sent.host}` }),
        h('div', { class: 'ix-dim', text: `File names, the library folder list and up to 700 characters of each file's text · ${plan.sent.items.reduce((a, i) => a + i.paths.length, 0)} files` }),
      )
    : null;
  const body = h(
    'div',
    { class: 'org-plan' },
    h('div', { class: 'org-head' }, h('span', {}, h('strong', { text: baseName(plan.inbox) || plan.inbox }), ` → ${lib}`), count),
    plan.note ? h('div', { class: 'ai-warn', text: plan.note }) : null,
    h('div', { class: 'org-scroll' }, table),
    datalist,
    sent,
    h('div', { class: 'ix-dim ix-small', text: 'Untick a row to leave that file where it is. Type or pick a folder to change a destination. Ctrl+Enter moves. Every move can be undone.' }),
  );
  on(body, 'keydown', (e) => {
    if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
      e.preventDefault();
      body.closest('.modal')?.querySelector<HTMLButtonElement>('.modal-actions .btn.primary')?.click();
    }
  });
  const p = modal({ title: 'Sort plan', body, buttons: [{ label: 'Cancel', value: '' }, { label: 'Move', value: 'move', primary: true }] });
  body.closest('.modal')?.classList.add('org');
  paintCount();
  (rs.find((r) => r.check.checked)?.check ?? rs[0]?.check)?.focus();
  if ((await p) !== 'move') return;
  const rows = rs.filter((r) => r.check.checked && r.dest.value.trim()).map((r) => ({ from: r.row.from, to_folder: absIn(r.dest.value, lib) }));
  if (!rows.length) return void toast('Nothing selected to move', 'info');
  try {
    const b = await api.orgExecute(plan.inbox, lib, rows);
    void refresh();
    await showResult(b);
  } catch (e) {
    toast(errText(e), 'error');
  }
};

const showResult = async (b: OrgBatch): Promise<void> => {
  const body = h(
    'div',
    {},
    h('p', { text: `Moved ${b.items.length} file${b.items.length === 1 ? '' : 's'}.${b.failed.length ? ` ${b.failed.length} could not be moved:` : ''}` }),
    b.failed.length ? h('ul', { class: 'org-failed' }, ...b.failed.map(([f, why]) => h('li', { text: `${baseName(f)}: ${why}` }))) : null,
    h('p', { class: 'ix-dim ix-small', text: 'Undo any time later from the folder menu: Move history.' }),
  );
  const v = await modal({ title: 'Sorted', body, buttons: [...(b.items.length ? [{ label: 'Undo all', value: 'undo' }] : []), { label: 'Close', value: '', primary: true }] });
  if (v === 'undo') await undo(b.id, null);
};

const undo = async (id: string, item: number | null): Promise<void> => {
  try {
    const [n, errs] = await api.orgUndo(id, item);
    void refresh();
    toast(errs.length ? `Moved back ${n}; ${errs.length} could not be: ${errs[0]}` : `Moved back ${n} file${n === 1 ? '' : 's'}`, errs.length ? 'error' : 'ok');
  } catch (e) {
    toast(errText(e), 'error');
  }
};

/** Move history: every executed plan, undoable as a batch or per file. */
export const moveHistory = async (): Promise<void> => {
  const list = h('div', { class: 'org-history' });
  const paint = async (): Promise<void> => {
    const batches = await api.orgJournal();
    if (!batches.length) return void list.replaceChildren(h('p', { class: 'ix-dim', text: 'No sorted batches yet.' }));
    list.replaceChildren(
      ...batches.map((b) => {
        const live = b.items.filter((i) => !i.undone).length;
        const all = h('button', { class: 'btn', text: 'Undo batch', disabled: !live });
        on(all, 'click', async () => {
          await undo(b.id, null);
          await paint();
        });
        const items = h(
          'ul',
          {},
          ...b.items.map((it, i) => {
            const one = h('button', { class: 'btn', text: 'Undo', disabled: it.undone, 'aria-label': `Undo ${baseName(it.from)}` });
            on(one, 'click', async () => {
              await undo(b.id, i);
              await paint();
            });
            return h('li', { class: it.undone ? 'undone' : '' }, h('span', { text: `${baseName(it.from)} → ${relTo(it.to, b.library)}`, title: `${it.from}\n→ ${it.to}` }), it.undone ? h('span', { class: 'ix-dim', text: ' (undone)' }) : one);
          }),
        );
        return h(
          'details',
          { class: 'org-batch' },
          h('summary', {}, h('span', { text: `${formatDate(b.at)} · ${baseName(b.inbox)} → ${baseName(b.library)} · ${b.items.length} moved${live < b.items.length ? `, ${b.items.length - live} undone` : ''}` })),
          h('div', { class: 'ix-actions' }, all),
          items,
        );
      }),
    );
  };
  await paint();
  await modal({ title: 'Move history', body: list, buttons: [{ label: 'Close', value: '', primary: true }] });
};
