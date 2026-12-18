// Compare two files (docs/02-FEATURES.md A13.12). Text: side by side, with
// changed words marked and F7 / Shift+F7 to step through changes; the rows are
// virtualized. Pictures: side by side, or one over the other with a slider.
// Loaded on first use; the diff itself is computed in Rust.
import { api, errText, type DiffRow, type Entry } from './api';
import { formatSize, h, on } from './dom';
import { icon } from './icons';
import { IMAGE, extOf } from './filetypes';
import { selectedEntries, withTemp } from './actions';
import { insideArchive } from './archives';
import { toast } from './dialogs';
import { activePane, panes, settings } from './store';

const LINE_H = 20;
let panel: HTMLElement | null = null;
let returnFocus: HTMLElement | null = null;

const note = (text: string): HTMLElement => h('div', { class: 'v-note', text });

export const closeCompare = (): void => {
  if (!panel) return;
  panel.remove();
  panel = null;
  void api.viewClose().catch(() => {});
  returnFocus?.focus();
};

/** `text` with the (start, length) ranges in `marks` wrapped as changed words. */
const marked = (text: string, marks: number[] | undefined, cls: string): Node[] => {
  if (!marks?.length) return [document.createTextNode(text)];
  const out: Node[] = [];
  let at = 0;
  for (let i = 0; i + 1 < marks.length; i += 2) {
    const [s, n] = [marks[i], marks[i + 1]];
    if (s < at) continue;
    if (s > at) out.push(document.createTextNode(text.slice(at, s)));
    out.push(h('mark', { class: cls, text: text.slice(s, s + n) }));
    at = s + n;
  }
  if (at < text.length) out.push(document.createTextNode(text.slice(at)));
  return out;
};

const KIND = ['same', 'del', 'ins', 'chg'];

const textDiff = async (body: HTMLElement, counts: HTMLElement, nav: { next: () => void; prev: () => void }, a: string, b: string): Promise<void> => {
  const d = await api.viewCompare(a, b);
  if (d.binary) {
    counts.textContent = '';
    return void body.replaceChildren(note(d.same ? 'The files are identical (byte for byte).' : 'These files are not text, and they are different.'));
  }
  if (d.same) {
    counts.textContent = '';
    return void body.replaceChildren(note('The files are identical (byte for byte).'));
  }
  counts.textContent = `+${d.added.toLocaleString()}  −${d.removed.toLocaleString()}`;
  if (!d.added && !d.removed) return void body.replaceChildren(note('The text is the same; only line endings or the encoding differ.'));
  const rows = d.rows;
  // Where each run of changes starts, for F7 / Shift+F7.
  const starts: number[] = [];
  rows.forEach((r, i) => {
    if (r.k !== 0 && (i === 0 || rows[i - 1].k === 0)) starts.push(i);
  });
  const scroll = h('div', { class: 'v-scroll fd-scroll', tabindex: '0', role: 'region', 'aria-label': 'Differences' });
  const spacer = h('div', { class: 'fd-spacer' });
  const layer = h('div', { class: 'fd-rows' });
  spacer.style.height = `${rows.length * LINE_H}px`;
  spacer.append(layer);
  scroll.append(spacer);
  const side = (r: DiffRow, left: boolean): HTMLElement[] => {
    const n = left ? r.ln : r.rn;
    const text = left || r.k === 0 ? r.l : r.r;
    const has = left ? r.k !== 2 : r.k !== 1;
    const cls = !has ? 'fd-empty' : r.k === 0 ? '' : left ? 'fd-del' : 'fd-ins';
    return [
      h('span', { class: `fd-ln ${cls}`, text: n ? String(n) : '' }),
      h('span', { class: `fd-tx ${cls}` }, ...(has ? marked(text ?? '', left ? r.lw : r.rw, left ? 'fd-wdel' : 'fd-wins') : [])),
    ];
  };
  const paint = (): void => {
    const top = Math.max(0, Math.floor(scroll.scrollTop / LINE_H) - 10);
    const end = Math.min(rows.length, top + Math.ceil(scroll.clientHeight / LINE_H) + 20);
    const frag = document.createDocumentFragment();
    for (let i = top; i < end; i++) {
      const r = rows[i];
      const row = h('div', { class: `fd-row fd-${KIND[r.k]}` }, ...side(r, true), ...side(r, false));
      row.style.top = `${i * LINE_H}px`;
      frag.append(row);
    }
    layer.replaceChildren(frag);
  };
  let raf = 0;
  on(scroll, 'scroll', () => {
    cancelAnimationFrame(raf);
    raf = requestAnimationFrame(paint);
  });
  const go = (dir: 1 | -1): void => {
    if (!starts.length) return;
    const cur = Math.floor((scroll.scrollTop + LINE_H * 3) / LINE_H);
    const target = dir > 0 ? (starts.find((s) => s > cur) ?? starts[0]) : ([...starts].reverse().find((s) => s < cur - 1) ?? starts[starts.length - 1]);
    scroll.scrollTop = Math.max(0, (target - 3) * LINE_H);
    paint();
  };
  nav.next = () => go(1);
  nav.prev = () => go(-1);
  body.replaceChildren(scroll);
  // Start at the first change.
  requestAnimationFrame(() => {
    if (starts[0] > 3) scroll.scrollTop = (starts[0] - 3) * LINE_H;
    paint();
    scroll.focus();
  });
};

const imageDiff = async (body: HTMLElement, a: string, b: string): Promise<void> => {
  const [ua, ub] = await Promise.all([api.viewOpen(a), api.viewOpen(b)]);
  const imgA = h('img', { class: 'fd-img', src: ua, alt: 'First picture', draggable: 'false' });
  const imgB = h('img', { class: 'fd-img', src: ub, alt: 'Second picture', draggable: 'false' });
  const side = h('div', { class: 'fd-side' }, h('div', { class: 'fd-pic' }, imgA), h('div', { class: 'fd-pic' }, imgB));
  // Overlay: the second picture over the first, clipped by the slider.
  const topImg = imgB.cloneNode() as HTMLImageElement;
  const clip = h('div', { class: 'fd-clip' }, topImg);
  const slider = h('input', { type: 'range', min: '0', max: '100', value: '50', 'aria-label': 'Show more of the first or second picture' }) as HTMLInputElement;
  const over = h('div', { class: 'fd-over' }, h('div', { class: 'fd-stack' }, imgA.cloneNode(), clip), slider);
  const setClip = (): void => void (clip.style.clipPath = `inset(0 0 0 ${slider.value}%)`);
  on(slider, 'input', setClip);
  setClip();
  const mode = h('button', { class: 'btn', text: 'One over the other', 'aria-pressed': 'false' });
  on(mode, 'click', () => {
    const overlay = mode.getAttribute('aria-pressed') !== 'true';
    mode.setAttribute('aria-pressed', String(overlay));
    view.replaceChildren(overlay ? over : side);
    if (overlay) slider.focus();
  });
  const view = h('div', { class: 'v-col' }, side);
  body.replaceChildren(h('div', { class: 'v-col' }, h('div', { class: 'v-bar' }, h('span', { class: 'muted', text: 'Pictures' }), mode), view));
};

/** Open the compare view for `ea` and `eb`; `pa`/`pb` are readable paths (temporary copies for archive items). */
export const openCompare = (ea: Entry, eb: Entry, pa: string, pb: string): void => {
  closeCompare();
  const host = document.querySelector<HTMLElement>('.center');
  if (!host) return;
  returnFocus = document.activeElement as HTMLElement | null;
  const counts = h('span', { class: 'v-count' });
  const body = h('div', { class: 'v-body' }, note('Comparing…'));
  const nav = { next: (): void => {}, prev: (): void => {} };
  const btn = (name: string, title: string, run: () => void): HTMLElement => {
    const b = h('button', { class: 'icon-btn', title, 'aria-label': title }, icon(name));
    on(b, 'click', run);
    return b;
  };
  const pics = IMAGE.includes(extOf(ea.name)) && IMAGE.includes(extOf(eb.name));
  const title = h(
    'div',
    { class: 'fd-names' },
    h('span', { class: 'fd-name fd-a', title: ea.path, text: `${ea.name} (${formatSize(ea.size)})` }),
    h('span', { class: 'fd-name fd-b', title: eb.path, text: `${eb.name} (${formatSize(eb.size)})` }),
  );
  const actions = h('div', { class: 'v-actions' });
  if (!pics) actions.append(btn('back', 'Previous change (Shift+F7)', () => nav.prev()), btn('forward', 'Next change (F7)', () => nav.next()));
  actions.append(btn('close', 'Close (Esc)', closeCompare));
  panel = h(
    'div',
    { class: 'viewer filediff', tabindex: '-1', role: 'dialog', 'aria-label': `Compare ${ea.name} and ${eb.name}` },
    h('div', { class: 'v-head' }, h('span', { class: 'v-title', text: 'Compare' }), counts, actions),
    title,
    body,
  );
  on(panel, 'keydown', (ev) => {
    if (ev.key === 'Escape') closeCompare();
    else if (ev.key === 'F7') (ev.shiftKey ? nav.prev : nav.next)();
    else return;
    ev.preventDefault();
    ev.stopPropagation();
  });
  host.append(panel);
  panel.focus();
  const run = pics ? imageDiff(body, pa, pb) : textDiff(body, counts, nav, pa, pb);
  run.catch((err) => body.replaceChildren(note(errText(err))));
};

/** Compare two files (A13.12): the two selected files, or in dual pane the
 * file selected in each pane. Items inside archives are copied out first. */
export const compareSelected = async (): Promise<void> => {
  let pick = selectedEntries().filter((e) => !e.is_dir);
  if (pick.length !== 2) {
    const other = panes[activePane.get() === 0 ? 1 : 0];
    const there = other.entries.get().filter((e) => !e.is_dir && other.selection.get().has(e.path));
    if (settings.get().dual && pick.length === 1 && there.length === 1) pick = [...pick, ...there];
  }
  if (pick.length !== 2) return toast('Select two files to compare (or one in each pane).');
  const real = await Promise.all(pick.map((e) => (insideArchive(e.path) ? withTemp(e.path) : Promise.resolve(e.path))));
  if (real.some((p) => !p)) return;
  openCompare(pick[0], pick[1], real[0] as string, real[1] as string);
};

