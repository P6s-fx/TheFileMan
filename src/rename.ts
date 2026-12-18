// Batch rename (F2 with several items selected). Loaded on first use.
// The preview is computed here; Rust re-checks everything and renames (fsops).
import { renameMany } from './actions';
import type { Entry } from './api';
import { titleBar } from './dialogs';
import { h, on } from './dom';
import { entries } from './store';

type CaseMode = 'keep' | 'lower' | 'upper' | 'title';
type NumMode = 'off' | 'before' | 'after';

const WIN = navigator.userAgent.includes('Windows');
const fold = (s: string): string => (WIN ? s.toLowerCase() : s);
const BAD = /[\\/:*?"<>|\u0000-\u001f]/;
const SHOW = 200;

const badName = (n: string): string =>
  !n.trim() ? 'empty name' : n === '.' || n === '..' ? 'invalid name' : BAD.test(n) ? 'has \\ / : * ? " < > |' : WIN && /[ .]$/.test(n) ? 'ends with a space or dot' : '';

const applyCase = (s: string, mode: CaseMode): string =>
  mode === 'lower' ? s.toLowerCase() : mode === 'upper' ? s.toUpperCase() : mode === 'title' ? s.toLowerCase().replace(/(^|[\s_\-.(])(\p{L})/gu, (_, a: string, b: string) => a + b.toUpperCase()) : s;

const escapeRe = (s: string): string => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

let open = false;

export const batchRename = (items: Entry[]): void => {
  if (open || !items.length) return;
  open = true;
  const prevFocus = document.activeElement as HTMLElement | null;
  const text = (label: string, value = ''): HTMLInputElement => h('input', { class: 'ren-in', spellcheck: 'false', value, 'aria-label': label });
  const check = (label: string, checked = false): [HTMLElement, HTMLInputElement] => {
    const c = h('input', { type: 'checkbox' });
    c.checked = checked;
    return [h('label', { class: 'ix-check' }, c, h('span', { text: label })), c];
  };
  const select = <T extends string>(label: string, opts: [T, string][]): HTMLSelectElement =>
    h('select', { class: 'ren-in', 'aria-label': label }, ...opts.map(([v, t]) => h('option', { value: v, text: t })));

  const find = text('Find');
  const repl = text('Replace with');
  const [reL, re] = check('Regular expression');
  const [mcL, mc] = check('Match case');
  const [extL, keepExt] = check('Keep extensions', true);
  const caseSel = select<CaseMode>('Case', [['keep', 'Keep case'], ['lower', 'lowercase'], ['upper', 'UPPERCASE'], ['title', 'Title Case']]);
  const numSel = select<NumMode>('Numbers', [['off', 'No numbers'], ['before', 'Number before'], ['after', 'Number after']]);
  const start = h('input', { class: 'ren-in ren-num', type: 'number', value: '1', min: '0', 'aria-label': 'Start at' });
  const digits = h('input', { class: 'ren-in ren-num', type: 'number', value: '2', min: '1', max: '9', 'aria-label': 'Digits' });
  const sepIn = text('Separator', ' ');
  sepIn.classList.add('ren-num');
  const summary = h('div', { class: 'ren-sum', role: 'status' });
  const table = h('div', { class: 'ren-preview' });
  const cancel = h('button', { class: 'btn', text: 'Cancel' });
  const ok = h('button', { class: 'btn primary', text: 'Rename' });

  const form = h(
    'div',
    { class: 'ren-form' },
    h('label', { class: 'ren-field' }, h('span', { text: 'Find' }), find),
    h('label', { class: 'ren-field' }, h('span', { text: 'Replace with' }), repl),
    h('div', { class: 'ren-opts' }, reL, mcL, extL),
    h('div', { class: 'ren-opts' }, caseSel, numSel, h('span', { class: 'ren-numopts' }, h('span', { text: 'from' }), start, h('span', { text: 'digits' }), digits, h('span', { text: 'separator' }), sepIn)),
  );
  const box = h(
    'div',
    { class: 'modal ren', role: 'dialog', 'aria-modal': 'true', 'aria-label': 'Rename items' },
    titleBar(`Rename ${items.length} items`, () => close()),
    h('div', { class: 'modal-body' }, form, summary, table),
    h('div', { class: 'modal-actions' }, cancel, ok),
  );
  const overlay = h('div', { class: 'overlay' }, box);

  let plan: [string, string][] = [];
  let problems = 0;
  const compute = (): void => {
    let rx: RegExp | null = null;
    if (find.value) {
      try {
        rx = new RegExp(re.checked ? find.value : escapeRe(find.value), mc.checked ? 'gu' : 'giu');
      } catch {
        summary.textContent = 'The regular expression is not valid.';
        summary.className = 'ren-sum bad';
        table.replaceChildren();
        plan = [];
        ok.disabled = true;
        return;
      }
    }
    const mode = numSel.value as NumMode;
    const n0 = Math.max(0, Math.floor(Number(start.value) || 0));
    const pad = Math.min(9, Math.max(1, Math.floor(Number(digits.value) || 1)));
    const sep = sepIn.value;
    const news = items.map((e, i) => {
      const dot = keepExt.checked && !e.is_dir ? e.name.lastIndexOf('.') : -1;
      let stem = dot > 0 ? e.name.slice(0, dot) : e.name;
      const ext = dot > 0 ? e.name.slice(dot) : '';
      if (rx) stem = stem.replace(rx, repl.value);
      stem = applyCase(stem, caseSel.value as CaseMode);
      const num = String(n0 + i).padStart(pad, '0');
      if (mode === 'before') stem = num + sep + stem;
      else if (mode === 'after') stem = stem + sep + num;
      return stem + ext;
    });
    // Clashes: two new names alike, or a name taken by an item not being renamed.
    const mine = new Set(items.map((e) => e.path));
    const others = new Set(entries.get().filter((e) => !mine.has(e.path)).map((e) => fold(e.name)));
    const count = new Map<string, number>();
    for (const n of news) count.set(fold(n), (count.get(fold(n)) ?? 0) + 1);
    plan = [];
    problems = 0;
    const rows: HTMLElement[] = [];
    items.forEach((e, i) => {
      const n = news[i];
      const why = badName(n) || ((count.get(fold(n)) ?? 0) > 1 ? 'same name twice' : others.has(fold(n)) ? 'name already taken' : '');
      if (why) problems++;
      else if (n !== e.name) plan.push([e.path, n]);
      if (rows.length < SHOW && (why || n !== e.name))
        rows.push(h('div', { class: `ren-row${why ? ' bad' : ''}` }, h('span', { class: 'ren-old', text: e.name }), h('span', { class: 'ren-arrow', text: '→' }), h('span', { class: 'ren-new', text: why ? `${n}  (${why})` : n })));
    });
    table.replaceChildren(...rows);
    if (!rows.length) table.append(h('div', { class: 'ren-empty', text: 'No names change yet.' }));
    summary.textContent = problems
      ? `${problems} problem${problems === 1 ? '' : 's'} to fix before renaming.`
      : `${plan.length} of ${items.length} will be renamed.${plan.length > SHOW ? ` Showing the first ${SHOW}.` : ''}`;
    summary.className = `ren-sum${problems ? ' bad' : ''}`;
    ok.disabled = problems > 0 || plan.length === 0;
  };
  let queued = 0;
  const schedule = (): void => {
    if (!queued) queued = requestAnimationFrame(() => ((queued = 0), compute()));
  };

  const close = (): void => {
    overlay.remove();
    open = false;
    prevFocus?.focus();
  };
  const apply = async (): Promise<void> => {
    if (ok.disabled) return;
    ok.disabled = true;
    const p = plan;
    close();
    await renameMany(p);
  };
  for (const el of [find, repl, start, digits, sepIn]) on(el, 'input', schedule);
  for (const el of [re, mc, keepExt, caseSel, numSel]) on(el, 'change', schedule);
  on(cancel, 'click', close);
  on(ok, 'click', () => void apply());
  on(overlay, 'keydown', (e) => {
    e.stopPropagation();
    if (e.key === 'Escape') close();
    else if (e.key === 'Enter' && (e.target as HTMLElement).tagName !== 'BUTTON') {
      e.preventDefault();
      void apply();
    }
  });
  on(overlay, 'mousedown', (e) => {
    if (e.target === overlay) close();
  });
  document.body.append(overlay);
  compute();
  find.focus();
};
