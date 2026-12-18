// Rules organiser (docs/02-FEATURES.md A14.9): rules are "items matching this
// search → move / rename / recycle", kept in Settings. Preview shows every
// change for the open folder; Apply makes the ticked ones as one undoable change.
import { errText } from './api';
import { refresh } from './actions';
import { toast } from './dialogs';
import { baseName, h, on } from './dom';
import { cwd, settings, updateSettings } from './store';
import { btn, note, openTool } from './toolpane';
import { tools, type Rule, type RulesPlan } from './toolsapi';

const ACTIONS: [Rule['action'], string, string][] = [
  ['move', 'Move to folder', 'Folder, e.g. Documents\\PDFs or Photos\\{year}'],
  ['rename', 'Rename to', 'Pattern, e.g. {date} {name}.{ext}'],
  ['recycle', 'Recycle', ''],
];

export const openRules = (): void => {
  const dir = cwd.get();
  const t = openTool(`Rules: ${baseName(dir) || dir}`, 'rules');
  if (!t) return;
  const rules: Rule[] = settings.get().rules.map((r) => ({ ...r }));
  if (!rules.length) rules.push({ query: 'ext:tmp age:>30d', action: 'recycle', target: '' });
  const save = (): void => updateSettings({ rules: rules.map((r) => ({ ...r })) });

  const box = h('div', { class: 'rules-list' });
  const drawRules = (focusAt = -1): void => {
    box.replaceChildren();
    rules.forEach((r, i) => {
      const q = h('input', { class: 'ai-input rules-q', value: r.query, spellcheck: 'false', 'aria-label': `Rule ${i + 1}: which items (search language)`, placeholder: 'ext:pdf age:>30d' }) as HTMLInputElement;
      const sel = h('select', { class: 'ai-input rules-a', 'aria-label': `Rule ${i + 1}: action` }, ...ACTIONS.map(([v, label]) => h('option', { value: v, text: label }))) as HTMLSelectElement;
      sel.value = r.action;
      const tgt = h('input', { class: 'ai-input rules-t', value: r.target, spellcheck: 'false', 'aria-label': `Rule ${i + 1}: folder or name pattern` }) as HTMLInputElement;
      const paintT = (): void => {
        const a = ACTIONS.find(([v]) => v === sel.value)!;
        tgt.hidden = a[0] === 'recycle';
        tgt.placeholder = a[2];
      };
      paintT();
      on(q, 'input', () => ((r.query = q.value), save()));
      on(sel, 'change', () => ((r.action = sel.value as Rule['action']), paintT(), save()));
      on(tgt, 'input', () => ((r.target = tgt.value), save()));
      const upB = btn('↑', () => (i > 0 && ([rules[i - 1], rules[i]] = [rules[i], rules[i - 1]]), save(), drawRules(i - 1)), false, 'Move up (earlier rules win)');
      const delB = btn('✕', () => (rules.splice(i, 1), save(), drawRules(Math.min(i, rules.length - 1))), false, 'Remove this rule');
      upB.disabled = i === 0;
      box.append(h('div', { class: 'rules-row' }, h('span', { class: 'rules-n', text: `${i + 1}.` }), q, sel, tgt, upB, delB));
      if (i === focusAt) setTimeout(() => q.focus());
    });
  };
  drawRules();
  const deep = h('input', { type: 'checkbox' }) as HTMLInputElement;
  const help = h('p', {
    class: 'muted',
    text: 'Each rule is a search: words, ext:pdf, type:image, size:>100MB, modified:lastyear, age:>30d, tag:work. The first rule an item matches is used. Patterns: {name} {ext} {date} {year} {month} {n} {parent}.',
  });
  const result = h('div', { class: 'rules-result v-scroll' }, note('Press Preview to see what the rules would change here. Nothing changes until you press Apply.'));
  const add = btn('Add rule', () => (rules.push({ query: '', action: 'move', target: '' }), save(), drawRules(rules.length - 1)));
  const preview = btn('Preview', () => void doPreview(), true);
  t.body.replaceChildren(
    h(
      'div',
      { class: 'v-col' },
      h('div', { class: 'rules-form' }, help, box, h('div', { class: 'rules-go' }, add, h('label', { class: 'sync-opt' }, deep, h('span', { text: 'Include files in subfolders' })), h('span', { class: 'grow' }), preview)),
      result,
    ),
  );
  const apply = btn('Apply', () => void doApply(), true);
  apply.hidden = true;
  t.actions.append(apply);
  box.querySelector('input')?.focus();

  let plan: RulesPlan | null = null;
  const skip = new Set<number>();
  const doPreview = async (): Promise<void> => {
    apply.hidden = true;
    try {
      plan = await tools.rulesPlan(dir, deep.checked, rules);
    } catch (err) {
      plan = null;
      return void result.replaceChildren(note(errText(err)));
    }
    skip.clear();
    if (!plan.lines.length) return void result.replaceChildren(note(`No item here matches a rule (${plan.looked_at.toLocaleString()} looked at).`));
    const rel = (p: string): string => (p.startsWith(dir) ? p.slice(dir.length).replace(/^[\\/]/, '') : p);
    const rows = plan.lines.map((l, i) => {
      const cb = h('input', { type: 'checkbox', 'aria-label': `${l.action} ${rel(l.from)}` }) as HTMLInputElement;
      cb.checked = true;
      on(cb, 'change', () => (cb.checked ? skip.delete(i) : skip.add(i), paint()));
      const what = l.action === 'recycle' ? 'Recycle' : l.action === 'rename' ? 'Rename' : 'Move';
      return h(
        'label',
        { class: `sync-line rules-${l.action}`, title: l.to || l.from },
        cb,
        h('span', { class: 'sync-op', text: what }),
        h('span', { class: 'sync-rel', text: rel(l.from) }),
        h('span', { class: 'sync-arrow', text: l.to ? '→' : '' }),
        h('span', { class: 'sync-rel', text: l.to ? rel(l.to) : '' }),
        h('span', { class: 'sync-why', text: `rule ${l.rule + 1}` }),
      );
    });
    result.replaceChildren(h('div', { class: 'v-bar' }, h('span', { text: `${plan.lines.length} changes · ${plan.looked_at.toLocaleString()} items looked at` })), ...rows);
    apply.hidden = false;
    paint();
  };
  const paint = (): void => {
    const n = plan ? plan.lines.length - skip.size : 0;
    apply.textContent = `Apply ${n} change${n === 1 ? '' : 's'}`;
    apply.disabled = n === 0;
  };
  const doApply = async (): Promise<void> => {
    if (!plan) return;
    const p = plan;
    plan = null;
    apply.hidden = true;
    try {
      const o = await tools.rulesApply(p.id, [...skip]);
      toast(o.failed.length ? `Done ${o.done}; ${o.failed.length} could not be done: ${o.failed[0]}` : `Done: ${o.done} change${o.done === 1 ? '' : 's'} (Ctrl+Z undoes them all)`, o.failed.length ? 'error' : 'ok');
      await refresh();
      t.close();
    } catch (err) {
      result.replaceChildren(note(errText(err)));
    }
  };
};
