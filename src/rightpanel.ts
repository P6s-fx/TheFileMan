// Right panel with three tabs: Index, Search, Chat. Each tab's code loads the
// first time it is shown, so none of it weighs on start-up.
import { h, on } from './dom';
import { ui } from './actions';
import { icon } from './icons';
import { settings } from './store';

type TabId = 'index' | 'search' | 'chat';

export type { TabId };

interface Pane {
  el: HTMLElement;
  focus?: () => void;
}

const load: Record<TabId, () => Promise<Pane>> = {
  index: () => import('./indexpanel').then((m) => ({ el: m.buildIndexPanel() })),
  search: () => import('./searchpanel').then((m) => m.buildSearchPanel()),
  chat: () => import('./chat').then((m) => m.buildChatPanel()),
};

export const buildRightPanel = (host: HTMLElement): { show: (t: TabId) => void; focusSearch: () => void; focusTab: (t: TabId) => void } => {
  let current: TabId = 'index';
  const built = new Map<TabId, Promise<Pane>>();
  const pane = (t: TabId): Promise<Pane> => {
    let p = built.get(t);
    if (!p) built.set(t, (p = load[t]()));
    return p;
  };
  const tabs: [TabId, string, string][] = [
    ['index', 'Index', 'index'],
    ['search', 'Search', 'search'],
    ['chat', 'Chat', 'chat'],
  ];
  const bar = h('div', { class: 'rp-tabs', role: 'tablist' });
  const body = h('div', { class: 'rp-body' });
  const buttons = new Map<TabId, HTMLElement>();

  /** Show tab `t`; resolves once its content is in place. */
  const show = async (t: TabId, focus = t !== 'index'): Promise<Pane | null> => {
    for (const [id, b] of buttons) {
      b.classList.toggle('on', id === t);
      b.setAttribute('aria-selected', String(id === t));
    }
    current = t;
    if (!built.has(t)) body.replaceChildren(h('div', { class: 'rp-wait' }));
    const p = await pane(t);
    if (current !== t) return null;
    if (body.firstChild !== p.el) body.replaceChildren(p.el);
    if (focus) p.focus?.();
    return p;
  };
  for (const [id, label, ic] of tabs) {
    const b = h('button', { role: 'tab', class: 'rp-tab', title: `${label} (Alt+${tabs.findIndex((x) => x[0] === id) + 1})` }, icon(ic), h('span', { text: label }));
    on(b, 'click', () => void show(id));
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
  // The first tab loads when the panel is first shown, not at start-up.
  if (settings.get().rightOpen) void show('index', false);
  else {
    const off = settings.sub(() => {
      if (!settings.get().rightOpen || built.size) return;
      off();
      void show(current, false);
    });
  }
  return {
    show: (t) => void show(t),
    focusSearch: () => void show('search', true),
    focusTab: (t) =>
      void show(t, true).then((p) => {
        if (p && t === 'index') body.querySelector<HTMLElement>('button, input, textarea')?.focus();
      }),
  };
};
