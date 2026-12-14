// Sessions: save the open tabs under a name and open them again later.
// Kept in this window's local storage. Loaded only when used.
import { modal, toast } from './dialogs';
import { baseName, h, on } from './dom';
import { currentTabs, openTabSet } from './tabs';

interface Session { name: string; tabs: string[]; active: number; at: number }
const KEY = 'p6.sessions.v1';
const MAX = 30;

const load = (): Session[] => {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? '[]');
    return Array.isArray(v) ? v.filter((s) => s && typeof s.name === 'string' && Array.isArray(s.tabs)) : [];
  } catch {
    return [];
  }
};
const store = (list: Session[]): void => localStorage.setItem(KEY, JSON.stringify(list.slice(0, MAX)));

export const saveSession = async (): Promise<void> => {
  const cur = currentTabs();
  const input = h('input', { type: 'text', class: 'ai-input', 'aria-label': 'Session name', value: cur.tabs.map((t) => baseName(t) || t).slice(0, 3).join(', ') }) as HTMLInputElement;
  on(input, 'keydown', (e) => {
    if (e.key === 'Enter') (input.closest('.modal')?.querySelector('.btn.primary') as HTMLElement | null)?.click();
  });
  setTimeout(() => input.select());
  const body = h('div', {}, h('p', { text: `Save the ${cur.tabs.length} open tab${cur.tabs.length === 1 ? '' : 's'} as:` }), input);
  if (!(await modal({ title: 'Save session', body, buttons: [{ label: 'Cancel', value: '' }, { label: 'Save', value: 'ok', primary: true }] }))) return;
  const name = input.value.trim().slice(0, 80);
  if (!name) return toast('A session needs a name.', 'error');
  const list = load().filter((s) => s.name !== name);
  list.unshift({ name, tabs: cur.tabs, active: cur.active, at: Date.now() });
  store(list);
  toast(`Saved session "${name}"`, 'ok');
};

export const openSession = async (): Promise<void> => {
  const list = load();
  if (!list.length) return toast('No saved sessions yet. Use "Save tabs as session…" first.');
  let pick: Session | null = null;
  const rows = h('div', { class: 'org-history' });
  const paint = (): void => {
    const all = load();
    if (!all.length) return void rows.replaceChildren(h('p', { class: 'ix-dim', text: 'No saved sessions.' }));
    rows.replaceChildren(
      ...all.map((s) => {
        const open = h('button', { class: 'btn', text: 'Open', 'aria-label': `Open session ${s.name}` });
        const del = h('button', { class: 'btn', text: 'Delete', 'aria-label': `Delete session ${s.name}` });
        on(open, 'click', () => {
          pick = s;
          (rows.closest('.modal')?.querySelector('.modal-actions .btn') as HTMLElement | null)?.click();
        });
        on(del, 'click', () => {
          store(load().filter((x) => x.name !== s.name));
          paint();
        });
        return h(
          'div',
          { class: 'xf-row ses-row' },
          h('span', { class: 'xf-what', text: s.name, title: s.tabs.join('\n') }),
          h('span', { class: 'ix-dim', text: `${s.tabs.length} tab${s.tabs.length === 1 ? '' : 's'}` }),
          open,
          del,
        );
      }),
    );
  };
  paint();
  await modal({ title: 'Sessions', body: h('div', {}, h('p', { class: 'ix-dim', text: 'Opening a session replaces the tabs that are not pinned.' }), rows), buttons: [{ label: 'Close', value: '', primary: true }] });
  if (pick) await openTabSet((pick as Session).tabs, (pick as Session).active);
};
