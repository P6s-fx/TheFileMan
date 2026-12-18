// Copy / move dialogs: name clashes, what failed, History (undo / redo), and
// transfers interrupted by a crash. Loaded only when one of them is needed.
import { api, errText, type Choice, type Clash, type HistoryRow, type Side, type UndoReport } from './api';
import { modal, toast } from './dialogs';
import { notify } from './progress';
import { baseName, formatDate, formatSize, h, on, parentOf } from './dom';

const side = (label: string, s: Side, other: Side): HTMLElement => {
  const notes: string[] = [];
  if (!s.is_dir && !other.is_dir) {
    if (s.modified > other.modified + 2000) notes.push('newer');
    if (s.size > other.size) notes.push('larger');
  }
  return h(
    'div',
    { class: 'xf-side' },
    h('div', { class: 'xf-label', text: label }),
    h('div', { text: s.is_dir ? 'Folder' : formatSize(s.size) }),
    h('div', { class: 'ix-dim', text: formatDate(s.modified) }),
    notes.length ? h('div', { class: 'xf-note', text: notes.join(', ') }) : null,
  );
};

/**
 * Ask what to do with each name that is already taken. Resolves with a choice
 * per source path, or null if the user cancelled the whole copy or move.
 */
export const askClashes = async (clashes: Clash[], isMove: boolean): Promise<Record<string, Choice> | null> => {
  const out: Record<string, Choice> = {};
  for (let i = 0; i < clashes.length; i++) {
    const c = clashes[i];
    const left = clashes.length - i - 1;
    const both = c.from.is_dir && c.to.is_dir;
    const all = h('input', { type: 'checkbox', id: 'xf-all' }) as HTMLInputElement;
    const body = h(
      'div',
      { class: 'xf-clash' },
      h('p', {}, h('span', { text: `"${c.name}" is already in ` }), h('bdi', { dir: 'ltr', text: baseName(parentOf(c.dest) ?? c.dest) || c.dest }), h('span', { text: '.' })),
      h('div', { class: 'xf-sides' }, side(isMove ? 'Moving' : 'Copying', c.from, c.to), side('Already there', c.to, c.from)),
      both ? h('p', { class: 'ix-dim', text: 'Merge puts the contents together; files with the same name are replaced (old ones go to the Recycle Bin).' }) : null,
      left ? h('label', { class: 'xf-all' }, all, h('span', { text: ` Do this for the other ${left} clash${left === 1 ? '' : 'es'}` })) : null,
    );
    const v = await modal({
      title: `${clashes.length > 1 ? `Name clash ${i + 1} of ${clashes.length}` : 'Name clash'}`,
      body,
      buttons: [
        { label: 'Cancel', value: '' },
        { label: 'Skip', value: 'skip' },
        { label: 'Keep both', value: 'both', focus: true },
        { label: both ? 'Merge' : 'Replace', value: 'replace', primary: true },
      ],
    });
    if (!v) return null;
    if (all.checked) {
      // A file meeting a folder (or the reverse) always keeps both; Rust handles that.
      for (const r of clashes.slice(i)) out[r.src] = v as Choice;
      break;
    }
    out[c.src] = v as Choice;
  }
  return out;
};

/** Show what was skipped or failed after a transfer. */
export const showProblems = async (failed: [string, string][], lostOld: number): Promise<void> => {
  const list = h(
    'ul',
    { class: 'org-moved' },
    ...failed.map(([p, why]) => h('li', { title: p }, h('span', { text: baseName(p) }), h('span', { class: 'org-failed', text: ` ${why}` }))),
  );
  const body = h(
    'div',
    {},
    failed.length ? h('p', { text: `${failed.length} item${failed.length === 1 ? '' : 's'} could not be copied or moved:` }) : null,
    failed.length ? list : null,
    lostOld ? h('p', { text: `${lostOld} replaced file${lostOld === 1 ? '' : 's'} could not go to the Recycle Bin and ${lostOld === 1 ? 'was' : 'were'} deleted.` }) : null,
  );
  await modal({ title: 'Some items had problems', body, buttons: [{ label: 'Close', value: '', primary: true }] });
};

/** The toast after Ctrl+Z / Ctrl+Y or a History button. */
export const reportUndo = (verb: 'Undid' | 'Redid', r: UndoReport): void => {
  const skipped = r.skipped.length ? ` (${r.skipped.length} skipped: ${r.skipped.slice(0, 2).join('; ')}${r.skipped.length > 2 ? '…' : ''})` : '';
  toast(`${verb}: ${r.label}${skipped}`, r.done || !r.skipped.length ? 'ok' : 'error', skipped ? 7000 : 3500);
};

const KIND: Record<HistoryRow['kind'], string> = { rename: 'Rename', move: 'Move', copy: 'Copy', recycle: 'Delete', create: 'New' };

/** History: the last 200 changes, each with Undo or Redo. `after` refreshes the list. */
export const showHistory = async (after: (paths: string[]) => Promise<void>, sorting: () => void): Promise<void> => {
  const list = h('div', { class: 'org-history xf-history' });
  const act = async (row: HistoryRow, redo: boolean): Promise<void> => {
    try {
      const r = redo ? await api.redo(row.id) : await api.undo(row.id);
      reportUndo(redo ? 'Redid' : 'Undid', r);
      await after(r.paths);
    } catch (e) {
      toast(errText(e), 'error');
    }
    await paint();
  };
  const paint = async (): Promise<void> => {
    const rows = await api.history(200).catch(() => [] as HistoryRow[]);
    if (!rows.length) return void list.replaceChildren(h('p', { class: 'ix-dim', text: 'No changes yet. Renames, moves, copies, deletes and new items show here.' }));
    list.replaceChildren(
      ...rows.map((r) => {
        const b = h('button', { class: 'btn', text: r.undone ? 'Redo' : 'Undo', 'aria-label': `${r.undone ? 'Redo' : 'Undo'}: ${r.label}` });
        on(b, 'click', () => void act(r, r.undone));
        return h(
          'div',
          { class: `xf-row${r.undone ? ' undone' : ''}` },
          h('span', { class: 'xf-kind', text: KIND[r.kind] }),
          h('span', { class: 'xf-what', text: r.label, title: r.items.map(([a, z]) => (z ? `${a} → ${z}` : a)).join('\n') }),
          h('span', { class: 'ix-dim xf-when', text: formatDate(r.at) }),
          b,
        );
      }),
    );
  };
  await paint();
  const v = await modal({
    title: 'History',
    body: h('div', {}, h('p', { class: 'ix-dim', text: 'Ctrl+Z undoes the newest change, Ctrl+Y redoes. Undo never overwrites: items whose place is taken are skipped.' }), list),
    buttons: [
      { label: 'Sorting history…', value: 'sort' },
      { label: 'Close', value: '', primary: true },
    ],
  });
  if (v === 'sort') sorting();
};

/** At startup: offer to finish copies or moves that a crash or power cut stopped. */
export const offerResume = async (resume: (id: string) => void): Promise<void> => {
  const list = await api.xferInterrupted().catch(() => []);
  for (const p of list) {
    const what = `${p.is_move ? 'Moving' : 'Copying'} ${p.items} item${p.items === 1 ? '' : 's'} to "${baseName(p.dest) || p.dest}" was interrupted (${p.left} left). Dismiss to discard the unfinished part.`;
    const go = await notify(what, 'Resume');
    if (go) resume(p.id);
    else await api.xferDiscard(p.id).catch((e) => toast(errText(e), 'error'));
  }
};
