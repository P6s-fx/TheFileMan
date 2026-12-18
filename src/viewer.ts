// Built-in viewer (docs/02-FEATURES.md A8). Opens over the centre pane.
// Binary formats load from one-time p6view: URLs issued by Rust; text,
// sheets and documents arrive as data and are rendered with textContent only.
import { api, errText, type Entry } from './api';
import { openWith, reveal } from './actions';
import { toast } from './dialogs';
import { extractArchive } from './jobs';
import { baseName, formatSize, h, on } from './dom';
import { fileKind, icon } from './icons';
import { viewKind } from './filetypes';

const MAX_TABLE_ROWS = 2000;

let host: HTMLElement;
let panel: HTMLElement | null = null;
let files: Entry[] = [];
let index = 0;
let isWindows = true;
let seq = 0;
let returnFocus: HTMLElement | null = null;

export const viewerOpen = (): boolean => !!panel;

const kindOf = (e: Entry): string => viewKind(e.name, isWindows) ?? 'text';

const note = (text: string): HTMLElement => h('div', { class: 'v-note', text });

/** Minimal CSV/TSV parser (quotes, escaped quotes, newlines in quotes). */
const parseDelimited = (text: string, sep: string): string[][] => {
  const rows: string[][] = [];
  let row: string[] = [];
  let cell = '';
  let quoted = false;
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (quoted) {
      if (c === '"' && text[i + 1] === '"') {
        cell += '"';
        i++;
      } else if (c === '"') quoted = false;
      else cell += c;
    } else if (c === '"' && cell === '') quoted = true;
    else if (c === sep) {
      row.push(cell);
      cell = '';
    } else if (c === '\n' || c === '\r') {
      if (c === '\r' && text[i + 1] === '\n') i++;
      row.push(cell);
      rows.push(row);
      row = [];
      cell = '';
      if (rows.length > MAX_TABLE_ROWS) break;
    } else cell += c;
  }
  if (cell || row.length) {
    row.push(cell);
    rows.push(row);
  }
  return rows;
};

const table = (rows: string[][], header = true): HTMLElement => {
  const t = h('table', { class: 'v-table' });
  const width = rows.reduce((m, r) => Math.max(m, r.length), 0);
  rows.slice(0, MAX_TABLE_ROWS).forEach((r, i) => {
    const tr = h('tr', {}, h(i === 0 && header ? 'th' : 'td', { class: 'v-rownum', text: String(i + 1) }));
    for (let c = 0; c < width; c++) tr.append(h(i === 0 && header ? 'th' : 'td', { text: r[c] ?? '' }));
    t.append(tr);
  });
  const wrap = h('div', { class: 'v-scroll' }, t);
  if (rows.length > MAX_TABLE_ROWS) wrap.append(note(`Showing the first ${MAX_TABLE_ROWS} rows.`));
  return wrap;
};

const renderers: Record<string, (e: Entry) => Promise<Node>> = {
  async image(e) {
    const url = await api.viewOpen(e.path);
    const img = h('img', { class: 'v-img fit', src: url, alt: e.name, draggable: 'false' });
    on(img, 'click', () => img.classList.toggle('fit'));
    on(img, 'error', () => img.replaceWith(note('This image could not be displayed.')));
    return h('div', { class: 'v-center' }, img);
  },
  async pdf(e) {
    const url = await api.viewOpen(e.path);
    return h('iframe', { class: 'v-frame', src: url, title: e.name });
  },
  async audio(e) {
    const url = await api.viewOpen(e.path);
    return h('div', { class: 'v-center' }, h('audio', { src: url, controls: '', preload: 'metadata' }));
  },
  async video(e) {
    const url = await api.viewOpen(e.path);
    const v = h('video', { class: 'v-video', src: url, controls: '', preload: 'metadata' });
    on(v, 'error', () => v.replaceWith(note('This video format is not supported by the system player. Use "Open" instead.')));
    return h('div', { class: 'v-center' }, v);
  },
  async sheet(e) {
    const sheets = await api.viewSheets(e.path);
    if (!sheets.length) return note('This workbook has no sheets.');
    const tabs = h('div', { class: 'v-tabs' });
    const body = h('div', { class: 'v-sheet' });
    const show = (i: number): void => {
      [...tabs.children].forEach((b, j) => b.classList.toggle('on', i === j));
      const s = sheets[i];
      body.replaceChildren(s.rows.length ? table(s.rows, false) : note('Empty sheet'));
      if (s.truncated) body.append(note('Large sheet: only the first rows and columns are shown.'));
    };
    sheets.forEach((s, i) => {
      const b = h('button', { text: s.name });
      on(b, 'click', () => show(i));
      tabs.append(b);
    });
    show(0);
    return h('div', { class: 'v-col' }, sheets.length > 1 ? tabs : '', body);
  },
  async csv(e) {
    const t = await api.viewText(e.path);
    if (t.binary) return note('This file is not text.');
    const wrap = table(parseDelimited(t.text, e.ext.toLowerCase() === 'tsv' ? '\t' : ','));
    if (t.truncated) wrap.append(note('Large file: only the first 5 MB is shown.'));
    return wrap;
  },
  async doc(e) {
    const d = await api.viewDoc(e.path);
    const slides = ['pptx', 'odp'].includes(e.ext.toLowerCase());
    const wrap = h('div', { class: 'v-doc' });
    d.pages.forEach((page, i) => {
      const sec = h('section', { class: 'v-page' });
      if (slides) sec.append(h('div', { class: 'v-page-no', text: `Slide ${i + 1}` }));
      for (const para of page.split('\n')) if (para.trim()) sec.append(h('p', { text: para }));
      wrap.append(sec);
    });
    wrap.append(note('Text view. Open the file for the full layout.'));
    return h('div', { class: 'v-scroll' }, wrap);
  },
  async archive(e) {
    const l = await api.archiveList(e.path);
    const btn = h('button', { class: 'btn primary', text: 'Extract here' });
    on(btn, 'click', () => void extractArchive(e.path, null));
    const rows = l.entries.map((x) => [x.name, x.is_dir ? '' : formatSize(x.size)]);
    const t = table([['Name', 'Size'], ...rows]);
    const files_ = l.entries.filter((x) => !x.is_dir).length;
    return h(
      'div',
      { class: 'v-col' },
      h('div', { class: 'v-bar' }, h('span', { text: `${files_} files${l.truncated ? ' (list truncated)' : ''}` }), btn),
      t,
    );
  },
  async text(e) {
    const t = await api.viewText(e.path);
    if (t.binary) return note(`No preview for ${e.ext ? e.ext.toUpperCase() + ' files' : 'this file'}. Use "Open" to view it in its app.`);
    const pre = h('pre', { class: 'v-text', text: t.text });
    const wrap = h('div', { class: 'v-scroll' }, pre);
    if (t.truncated) wrap.append(note('Large file: only the first 5 MB is shown.'));
    return wrap;
  },
};

const show = async (): Promise<void> => {
  if (!panel) return;
  const e = files[index];
  const my = ++seq;
  const body = panel.querySelector('.v-body') as HTMLElement;
  const title = panel.querySelector('.v-title') as HTMLElement;
  const count = panel.querySelector('.v-count') as HTMLElement;
  const ico = panel.querySelector('.v-ico') as HTMLElement;
  title.textContent = e.name;
  title.title = e.path;
  count.textContent = files.length > 1 ? `${index + 1} / ${files.length}` : '';
  ico.replaceChildren(icon('file', fileKind(e.ext.toLowerCase())));
  body.replaceChildren(note('Loading…'));
  await api.viewClose().catch(() => {}); // revoke the previous file's token
  try {
    const node = await renderers[kindOf(e)](e);
    if (my === seq) body.replaceChildren(node);
  } catch (err) {
    if (my === seq) body.replaceChildren(note(errText(err)));
  }
};

const step = (d: number): void => {
  if (files.length < 2) return;
  index = (index + d + files.length) % files.length;
  void show();
};

export const closeViewer = (): void => {
  if (!panel) return;
  seq++;
  panel.remove();
  panel = null;
  void api.viewClose().catch(() => {});
  returnFocus?.focus();
};

/** Preview `entry`; ←/→ move through `siblings` (files only). */
export const openViewer = (entry: Entry, siblings: Entry[]): void => {
  files = siblings.filter((x) => !x.is_dir);
  index = Math.max(0, files.findIndex((x) => x.path === entry.path));
  if (!files.length) files = [entry];
  if (!panel) {
    returnFocus = document.activeElement as HTMLElement | null;
    const btn = (name: string, title: string, run: () => void): HTMLElement => {
      const b = h('button', { class: 'icon-btn', title, 'aria-label': title }, icon(name));
      on(b, 'click', run);
      return b;
    };
    const openBtn = h('button', { class: 'btn', text: 'Open' });
    on(openBtn, 'click', () => void api.openPath(files[index].path).catch((e) => toast(errText(e), 'error')));
    const actions = h('div', { class: 'v-actions' }, openBtn);
    if (isWindows) {
      const ow = h('button', { class: 'btn', text: 'Open with…' });
      on(ow, 'click', () => void openWith(files[index].path));
      actions.append(ow);
    }
    actions.append(
      btn('back', 'Previous (←)', () => step(-1)),
      btn('forward', 'Next (→)', () => step(1)),
      btn('folder', 'Show in Explorer', () => void reveal(files[index].path)),
      btn('close', 'Close (Esc)', closeViewer),
    );
    panel = h(
      'div',
      { class: 'viewer', tabindex: '-1', role: 'dialog', 'aria-label': 'Preview' },
      h('div', { class: 'v-head' }, h('span', { class: 'v-ico' }), h('span', { class: 'v-title' }), h('span', { class: 'v-count' }), actions),
      h('div', { class: 'v-body' }),
    );
    on(panel, 'keydown', (ev) => {
      const tag = (ev.target as HTMLElement).tagName;
      if (ev.key === 'Escape' || (ev.key === ' ' && tag !== 'VIDEO' && tag !== 'AUDIO')) {
        ev.preventDefault();
        closeViewer();
      } else if (ev.key === 'ArrowLeft' && tag !== 'VIDEO' && tag !== 'AUDIO') step(-1);
      else if (ev.key === 'ArrowRight' && tag !== 'VIDEO' && tag !== 'AUDIO') step(1);
      else return;
      ev.stopPropagation();
    });
    host.append(panel);
  }
  panel.focus();
  void show();
};

export const buildViewer = (center: HTMLElement, windows: boolean): void => {
  host = center;
  isWindows = windows;
};

export const viewerTitle = (): string => (panel ? baseName(files[index]?.path ?? '') : '');
