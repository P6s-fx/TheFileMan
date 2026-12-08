// Search tab (docs/02-FEATURES.md A6): instant name search plus search inside
// documents, from one box. Snippet highlights arrive as byte ranges and are
// rendered with textContent (never HTML).
import { api, errText, type ContentHit, type NameHit } from './api';
import { navigate, openEntry, ui } from './actions';
import { openMenu } from './menu';
import { toast } from './dialogs';
import { baseName, formatDate, h, on, parentOf } from './dom';
import { fileKind, icon } from './icons';
import { cwd } from './store';
import { indexStatus } from './indexpanel';

const DEBOUNCE_MS = 60;

interface Row {
  path: string;
  is_dir: boolean;
  el: HTMLElement;
}

/** Turn byte offsets (from Rust, UTF-8) into a highlighted snippet node. */
const snippetNode = (text: string, ranges: [number, number][]): HTMLElement => {
  const bytes = new TextEncoder().encode(text);
  const dec = new TextDecoder();
  const out = h('div', { class: 'sr-snip' });
  let at = 0;
  for (const [s, e] of [...ranges].sort((a, b) => a[0] - b[0])) {
    if (s < at || e > bytes.length) continue;
    out.append(dec.decode(bytes.slice(at, s)), h('mark', { text: dec.decode(bytes.slice(s, e)) }));
    at = e;
  }
  out.append(dec.decode(bytes.slice(at)));
  return out;
};

/** Show `path` in the file list: open its folder and select it. */
export const revealInList = async (path: string): Promise<void> => {
  const parent = parentOf(path);
  if (!parent) return;
  if (await navigate(parent)) ui.selectInList(path);
};

const copyText = async (text: string): Promise<void> => {
  try {
    await navigator.clipboard.writeText(text);
    toast('Path copied', 'ok');
  } catch (e) {
    toast(errText(e), 'error');
  }
};

export const buildSearchPanel = (): { el: HTMLElement; focus: () => void } => {
  const input = h('input', { class: 'sr-input', type: 'search', placeholder: 'Search names and contents…', spellcheck: 'false', 'aria-label': 'Search' });
  const scope = h('input', { type: 'checkbox' });
  const meta = h('span', { class: 'ix-dim sr-meta' });
  const results = h('div', { class: 'sr-results', role: 'listbox' });
  const el = h(
    'div',
    { class: 'sr' },
    h('div', { class: 'sr-box' }, icon('search'), input),
    h('div', { class: 'sr-opts' }, h('label', { class: 'ix-check' }, scope, h('span', { text: 'This folder only' })), meta),
    results,
  );

  let rows: Row[] = [];
  let active = -1;
  let seq = 0;
  let timer = 0;

  const setActive = (i: number): void => {
    if (!rows.length) return;
    active = Math.max(0, Math.min(rows.length - 1, i));
    rows.forEach((r, j) => r.el.classList.toggle('on', j === active));
    rows[active].el.scrollIntoView({ block: 'nearest' });
  };

  const rowMenu = (e: MouseEvent, r: Row): void => {
    e.preventDefault();
    openMenu(e.clientX, e.clientY, [
      { label: 'Open', keys: 'Enter', run: () => void openEntry({ path: r.path, is_dir: r.is_dir }) },
      ...(r.is_dir ? [] : [{ label: 'Preview', run: () => void revealInList(r.path).then(() => ui.preview(r.path)) }]),
      { label: 'Show in folder', keys: 'Ctrl+Enter', run: () => void revealInList(r.path) },
      { label: 'Copy path', keys: 'Ctrl+Shift+C', run: () => void copyText(r.path) },
    ]);
  };

  const addRow = (path: string, is_dir: boolean, body: HTMLElement): void => {
    const i = rows.length;
    const r: Row = { path, is_dir, el: body };
    on(body, 'click', () => setActive(i));
    on(body, 'dblclick', () => void openEntry({ path, is_dir }));
    on(body, 'contextmenu', (e) => {
      setActive(i);
      rowMenu(e, r);
    });
    rows.push(r);
    results.append(body);
  };

  const nameRow = (x: NameHit): HTMLElement => {
    const ext = x.is_dir ? '' : (x.name.split('.').pop() ?? '').toLowerCase();
    return h(
      'div',
      { class: 'sr-row', role: 'option', title: x.path },
      icon(x.is_dir ? 'folder' : 'file', x.is_dir ? 'k-folder' : fileKind(ext)),
      h('div', { class: 'sr-main' }, h('div', { class: 'sr-name', text: x.name }), h('div', { class: 'sr-path', text: parentOf(x.path) ?? '' })),
      h('span', { class: 'sr-date', text: formatDate(x.modified) }),
    );
  };

  const contentRow = (x: ContentHit): HTMLElement => {
    const ext = (x.name.split('.').pop() ?? '').toLowerCase();
    return h(
      'div',
      { class: 'sr-row sr-content', role: 'option', title: x.path },
      icon('file', fileKind(ext)),
      h('div', { class: 'sr-main' }, h('div', { class: 'sr-name', text: x.name || baseName(x.path) }), h('div', { class: 'sr-path', text: parentOf(x.path) ?? '' }), snippetNode(x.snippet, x.highlights)),
    );
  };

  const run = async (): Promise<void> => {
    const q = input.value.trim();
    const my = ++seq;
    if (!q) {
      rows = [];
      results.replaceChildren();
      meta.textContent = '';
      return;
    }
    const where = scope.checked ? cwd.get() : null;
    const t0 = performance.now();
    try {
      // Words only for content search: filters like ext: apply to names.
      const contentQ = q
        .split(/\s+/)
        .filter((w) => !/^(ext:|type:|\*\.)/i.test(w))
        .join(' ');
      const [names, found] = await Promise.all([api.searchNames(q, where, 100), contentQ ? api.searchContent(contentQ, where, 30) : Promise.resolve([])]);
      if (my !== seq) return;
      // A document that matched only by its name is already listed under Files.
      const named = new Set(names.map((x) => x.path));
      const docs = found.filter((x) => x.highlights.length || !named.has(x.path));
      const ms = performance.now() - t0;
      rows = [];
      results.replaceChildren();
      if (names.length) {
        results.append(h('div', { class: 'sr-group', text: `Files (${names.length}${names.length === 100 ? '+' : ''})` }));
        names.forEach((x) => addRow(x.path, x.is_dir, nameRow(x)));
      }
      if (docs.length) {
        results.append(h('div', { class: 'sr-group', text: `Inside documents (${docs.length})` }));
        docs.forEach((x) => addRow(x.path, false, contentRow(x)));
      }
      if (!names.length && !docs.length) {
        const st = indexStatus.get();
        results.append(
          h('div', { class: 'rp-placeholder', text: st && st.roots.length ? 'No matches.' : 'Nothing is indexed yet. Open the Index tab and add a folder.' }),
        );
      }
      meta.textContent = `${ms.toFixed(0)} ms`;
      active = -1;
      if (rows.length) setActive(0);
    } catch (e) {
      if (my === seq) results.replaceChildren(h('div', { class: 'rp-placeholder', text: errText(e) }));
    }
  };

  on(input, 'input', () => {
    clearTimeout(timer);
    timer = window.setTimeout(() => void run(), DEBOUNCE_MS);
  });
  on(scope, 'change', () => void run());
  on(input, 'keydown', (e) => {
    const r = rows[active];
    if (e.key === 'ArrowDown') setActive(active + 1);
    else if (e.key === 'ArrowUp') setActive(active - 1);
    else if (e.key === 'Enter' && r && (e.ctrlKey || e.metaKey)) void revealInList(r.path);
    else if (e.key === 'Enter' && r) void openEntry({ path: r.path, is_dir: r.is_dir });
    else if (e.key.toLowerCase() === 'c' && e.ctrlKey && e.shiftKey && r) void copyText(r.path);
    else if (e.key === 'Escape') {
      input.value = '';
      void run();
      ui.focusList();
    } else return;
    e.preventDefault();
    e.stopPropagation();
  });

  return {
    el,
    focus: () => {
      input.focus();
      input.select();
    },
  };
};
