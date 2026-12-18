// Tag dialog (Ctrl+G, docs/02-FEATURES.md A12.3) and smart-folder dialogs (A12.4).
// Loaded on first use.
import { api, errText } from './api';
import { modal, toast } from './dialogs';
import { h, on } from './dom';
import { addSmart, removeSmart, smartOf, smartPath, updateSmart } from './smart';
import { TAG_COLORS, tagNames, tagsOf } from './tagstate';

/** Pressing Enter in a field picks the dialog's main button. */
const enterSubmits = (...inputs: HTMLElement[]): void =>
  inputs.forEach((i) =>
    on(i, 'keydown', (e) => {
      if (e.key !== 'Enter') return;
      e.preventDefault();
      i.closest('.modal')?.querySelector<HTMLButtonElement>('.btn.primary')?.click();
    }),
  );

/** Tick tags on or off for `paths`. A tag some of them have starts half-ticked. */
export const tagDialog = async (paths: string[]): Promise<void> => {
  if (!paths.length) return;
  const all = paths.map(tagsOf);
  const boxes = TAG_COLORS.map((c, i) => {
    const on_ = all.filter((b) => b & (1 << i)).length;
    const box = h('input', { type: 'checkbox', 'aria-label': tagNames[i] });
    box.checked = on_ === paths.length;
    box.indeterminate = on_ > 0 && on_ < paths.length;
    return h(
      'label',
      { class: 'ix-check tag-choice' },
      box,
      h('span', { class: 'tag-dot big', style: `background: var(--tag-${c})` }),
      h('span', { text: `${tagNames[i]}` }),
      h('kbd', { text: String(i + 1) }),
    );
  });
  const inputs = boxes.map((b) => b.querySelector('input')!);
  const body = h(
    'div',
    { class: 'tag-dialog' },
    h('p', { class: 'ix-dim', text: paths.length === 1 ? 'Tags for this item. Keys 1–8 tick a tag.' : `Tags for ${paths.length} items. Keys 1–8 tick a tag.` }),
    ...boxes,
  );
  // Keys 1–8 work wherever focus is in the dialog (a box or a button).
  const onKey = (e: KeyboardEvent): void => {
    const n = Number(e.key);
    if (n >= 1 && n <= 8 && !e.ctrlKey && !e.altKey) {
      e.preventDefault();
      const b = inputs[n - 1];
      b.indeterminate = false;
      b.checked = !b.checked;
      b.focus();
    } else if (e.key === 'Enter' && (e.target as HTMLElement).tagName === 'INPUT') {
      e.preventDefault();
      body.closest('.modal')?.querySelector<HTMLButtonElement>('.btn.primary')?.click();
    }
  };
  queueMicrotask(() => {
    const m = body.closest<HTMLElement>('.modal');
    if (m) on(m, 'keydown', onKey);
    inputs[0].focus();
  });
  const ok = await modal({ title: 'Tags', body, buttons: [{ label: 'Cancel', value: '' }, { label: 'Apply', value: 'ok', primary: true }] });
  if (ok !== 'ok') return;
  let add = 0;
  let remove = 0;
  inputs.forEach((b, i) => {
    if (b.indeterminate) return;
    if (b.checked) add |= 1 << i;
    else remove |= 1 << i;
  });
  try {
    await api.tagsSet(paths, add, remove);
  } catch (e) {
    toast(errText(e), 'error');
  }
};

/** Save a search as a smart folder (or edit one). Resolves with its path. */
export const smartDialog = async (query: string, scope: string | null, id?: string): Promise<string | null> => {
  const old = id ? smartOf(smartPath(id)) : null;
  const name = h('input', { class: 'ai-input', value: old?.name ?? query, spellcheck: 'false', 'aria-label': 'Name' });
  const q = h('input', { class: 'ai-input', value: old?.query ?? query, spellcheck: 'false', 'aria-label': 'Search' });
  const scoped = h('input', { type: 'checkbox' });
  const where = old ? old.scope : scope;
  scoped.checked = !!where;
  enterSubmits(name, q);
  const body = h(
    'div',
    { class: 'smart-dialog' },
    h('label', { class: 'ai-field' }, h('span', { class: 'ai-flabel', text: 'Name' }), name),
    h('label', { class: 'ai-field' }, h('span', { class: 'ai-flabel', text: 'Search' }), q),
    where ? h('label', { class: 'ix-check' }, scoped, h('span', { text: `Only in ${where}` })) : null,
    h('p', { class: 'ix-dim ix-small', text: 'Filters work here: ext:pdf, type:image, size:>5MB, modified:lastmonth, tag:red, OR, -word.' }),
  );
  queueMicrotask(() => (name.focus(), name.select()));
  const ok = await modal({ title: old ? 'Edit smart folder' : 'Save as smart folder', body, buttons: [{ label: 'Cancel', value: '' }, { label: 'Save', value: 'ok', primary: true }] });
  if (ok !== 'ok' || !q.value.trim()) return null;
  const patch = { name: name.value.trim() || q.value.trim(), query: q.value.trim(), scope: scoped.checked ? where : null };
  if (old && id) {
    updateSmart(id, patch);
    return smartPath(id);
  }
  return smartPath(addSmart(patch.name, patch.query, patch.scope).id);
};

export const deleteSmart = async (id: string): Promise<boolean> => {
  const s = smartOf(smartPath(id));
  if (!s) return false;
  const ok = await modal({
    title: 'Delete smart folder',
    body: `Delete the smart folder "${s.name}"? Only the saved search is removed; no files are touched.`,
    buttons: [{ label: 'Cancel', value: '', focus: true }, { label: 'Delete', value: 'ok', danger: true }],
  });
  if (ok !== 'ok') return false;
  removeSmart(id);
  return true;
};
