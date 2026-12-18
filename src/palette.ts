// Command palette (Ctrl+Shift+P) and recent files (Ctrl+P). Loaded on first use.
// One box: typing ">" first switches to commands, deleting it back to recent files.
import { navigate, openEntry, ui } from './actions';
import { api } from './api';
import { toast } from './dialogs';
import { baseName, h, on, parentOf } from './dom';
import { dropRecent, recentFiles } from './recent';

export interface Cmd {
  /** Stable id for your own keys (A14.6); the label when it never changes. */
  id?: string;
  label: string;
  keys?: string;
  run: () => void;
}

interface Item {
  label: string;
  hint: string;
  path?: string;
  run?: () => void;
}

const SHOW = 60;

const START = /[\s\\/._-]/;

/** Letters of `w` in order in `t`: -1 if not, else how many landed on a word start. */
const inOrder = (t: string, w: string): number => {
  let from = 0;
  let starts = 0;
  for (const c of w) {
    let j = -1;
    for (let k = t.indexOf(c, from); k >= 0; k = t.indexOf(c, k + 1))
      if (k === 0 || START.test(t[k - 1])) {
        j = k;
        break;
      }
    if (j >= 0) starts++;
    else j = t.indexOf(c, from);
    if (j < 0) {
      // A word-start jump went too far: plain in-order match, no bonus.
      let i = 0;
      for (const ch of t) if (ch === w[i]) i++;
      return i < w.length ? -1 : 0;
    }
    from = j + 1;
  }
  return starts;
};

/** Higher is better; -1 = no match. Every word must match (substring, else in order). */
const score = (text: string, words: string[]): number => {
  const t = text.toLowerCase();
  let s = 0;
  for (const w of words) {
    const at = t.indexOf(w);
    if (at === 0) s += 30;
    else if (at > 0) s += START.test(t[at - 1]) ? 20 : 10;
    else {
      // Letters in order ("nf" → New Folder), preferring the starts of words.
      const sub = inOrder(t, w);
      if (sub < 0) return -1;
      s += 2 + 4 * sub;
    }
  }
  return s;
};

let open = false;

export const openPalette = (commands: () => Cmd[], startWithCommands: boolean): void => {
  if (open) return;
  open = true;
  const prevFocus = document.activeElement as HTMLElement | null;
  const input = h('input', { class: 'pal-input', spellcheck: 'false', 'aria-label': 'Search', 'aria-controls': 'pal-list', 'aria-autocomplete': 'list' });
  const list = h('div', { class: 'pal-list', id: 'pal-list', role: 'listbox' });
  const foot = h('div', { class: 'pal-foot' });
  const box = h('div', { class: 'palette', role: 'dialog', 'aria-modal': 'true', 'aria-label': 'Command palette' }, input, list, foot);
  const overlay = h('div', { class: 'overlay pal-overlay' }, box);
  let items: Item[] = [];
  let cur = 0;
  let cmdCache: Item[] | null = null;
  const cmdItems = (): Item[] => (cmdCache ??= commands().map((c) => ({ label: c.label, hint: c.keys ?? '', run: c.run })));
  const fileItems = (): Item[] => recentFiles().map((p) => ({ label: baseName(p), hint: parentOf(p) ?? p, path: p }));
  let files: Item[] | null = null;

  const close = (): void => {
    overlay.remove();
    open = false;
  };
  const paintCur = (): void => {
    list.querySelectorAll('.pal-item.on').forEach((el) => el.classList.remove('on'));
    const el = list.children[cur] as HTMLElement | undefined;
    if (el) {
      el.classList.add('on');
      el.scrollIntoView({ block: 'nearest' });
      input.setAttribute('aria-activedescendant', el.id);
    }
  };
  const paint = (): void => {
    const raw = input.value;
    const isCmd = raw.startsWith('>');
    const words = (isCmd ? raw.slice(1) : raw).toLowerCase().split(/\s+/).filter(Boolean);
    const all = isCmd ? cmdItems() : (files ??= fileItems());
    items = words.length
      ? all
          .map((it, i) => ({ it, i, s: score(isCmd ? it.label : `${it.label} ${it.hint}`, words) }))
          .filter((x) => x.s >= 0)
          .sort((a, b) => b.s - a.s || a.i - b.i)
          .slice(0, SHOW)
          .map((x) => x.it)
      : all.slice(0, SHOW);
    cur = 0;
    list.replaceChildren(
      ...items.map((it, i) => {
        const row = h('div', { class: 'pal-item', role: 'option', id: `pal-${i}` }, h('span', { class: 'pal-label', text: it.label }), h('span', { class: 'pal-hint', text: it.hint }));
        on(row, 'mousedown', (e) => e.preventDefault());
        on(row, 'click', (e) => run(i, e.ctrlKey));
        return row;
      }),
    );
    if (!items.length)
      list.append(h('div', { class: 'pal-empty', text: isCmd ? 'No matching command' : all.length ? 'No matching recent file' : 'No recent files yet. Files you open in P6 appear here. Type > for commands.' }));
    foot.textContent = isCmd ? 'Enter: run · Esc: close · delete ">" for recent files' : 'Enter: open · Ctrl+Enter: show in folder · type > for commands';
    paintCur();
  };
  const run = (i: number, inFolder: boolean): void => {
    const it = items[i];
    if (!it) return;
    close();
    prevFocus?.focus();
    if (it.run) return it.run();
    const path = it.path as string;
    if (inFolder) {
      const dir = parentOf(path);
      if (dir) void navigate(dir).then((ok) => ok && ui.selectInList(path));
      return;
    }
    // A file that is gone (moved, deleted) leaves the list.
    void api.stat(path).then(
      (st) => openEntry(st),
      () => (dropRecent(path), toast(`"${it.label}" is no longer there`, 'error')),
    );
  };
  on(input, 'input', paint);
  on(input, 'keydown', (e) => {
    e.stopPropagation();
    const n = items.length;
    if (e.key === 'ArrowDown') cur = n ? (cur + 1) % n : 0;
    else if (e.key === 'ArrowUp') cur = n ? (cur - 1 + n) % n : 0;
    else if (e.key === 'PageDown') cur = Math.min(n - 1, cur + 10);
    else if (e.key === 'PageUp') cur = Math.max(0, cur - 10);
    else if (e.key === 'Enter') return void (e.preventDefault(), run(cur, e.ctrlKey || e.metaKey));
    else if (e.key === 'Escape') return void (close(), prevFocus?.focus());
    else return;
    e.preventDefault();
    paintCur();
  });
  on(overlay, 'mousedown', (e) => {
    if (e.target === overlay) (close(), prevFocus?.focus());
  });
  document.body.append(overlay);
  input.value = startWithCommands ? '>' : '';
  paint();
  input.focus();
};
