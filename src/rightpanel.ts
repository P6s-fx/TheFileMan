// Right panel with three tabs: Index, Search, Chat.
import { h, on } from './dom';
import { ui } from './actions';
import { icon } from './icons';
import { buildIndexPanel } from './indexpanel';
import { buildSearchPanel } from './searchpanel';
import { buildChatPanel } from './chat';

type TabId = 'index' | 'search' | 'chat';

export type { TabId };

export const buildRightPanel = (host: HTMLElement): { show: (t: TabId) => void; focusSearch: () => void; focusTab: (t: TabId) => void } => {
  const search = buildSearchPanel();
  const chat = buildChatPanel();
  const panes: Record<TabId, HTMLElement> = {
    index: buildIndexPanel(),
    search: search.el,
    chat: chat.el,
  };
  const tabs: [TabId, string, string][] = [
    ['index', 'Index', 'index'],
    ['search', 'Search', 'search'],
    ['chat', 'Chat', 'chat'],
  ];
  const bar = h('div', { class: 'rp-tabs', role: 'tablist' });
  const body = h('div', { class: 'rp-body' });
  const buttons = new Map<TabId, HTMLElement>();
  const show = (t: TabId): void => {
    for (const [id, b] of buttons) {
      b.classList.toggle('on', id === t);
      b.setAttribute('aria-selected', String(id === t));
    }
    body.replaceChildren(panes[t]);
    if (t === 'search') search.focus();
    if (t === 'chat') chat.focus();
  };
  for (const [id, label, ic] of tabs) {
    const b = h('button', { role: 'tab', class: 'rp-tab', title: `${label} (Alt+${tabs.findIndex((x) => x[0] === id) + 1})` }, icon(ic), h('span', { text: label }));
    on(b, 'click', () => show(id));
    buttons.set(id, b);
    bar.append(b);
  }
  // Esc anywhere in the panel goes back to the file list (inputs handle their own Esc first).
  on(body, 'keydown', (e) => {
    if (e.key === 'Escape' && !e.defaultPrevented) {
      e.preventDefault();
      ui.focusList();
    }
  });
  host.append(bar, body);
  show('index');
  return {
    show,
    focusSearch: () => {
      show('search');
      search.focus();
    },
    focusTab: (t: TabId) => {
      show(t);
      if (t === 'index') body.querySelector<HTMLElement>('button, input, textarea')?.focus();
    },
  };
};
