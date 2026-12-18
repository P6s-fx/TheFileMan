// Disk usage (docs/02-FEATURES.md A14.3): count a folder in Rust, then show
// one level at a time as a treemap with the same items in a list beside it.
// The list is the keyboard way in: ↑↓ move, Enter goes in (folders) or opens,
// Backspace goes up, Delete recycles, Ctrl+Enter shows the item in P6.
import { openEntry, revealInList } from './actions';
import { confirmDialog, toast } from './dialogs';
import { baseName, formatSize, h, on } from './dom';
import { openMenu } from './menu';
import { btn, note, openTool, recycle, runJob } from './toolpane';
import { tools, type DuLevel, type DuRow } from './toolsapi';

interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** Squarified treemap: lay `sizes` (largest first) into `r`. */
const squarify = (sizes: number[], r: Rect): Rect[] => {
  const out: Rect[] = new Array(sizes.length);
  const total = sizes.reduce((a, b) => a + b, 0);
  if (total <= 0) return sizes.map(() => ({ x: r.x, y: r.y, w: 0, h: 0 }));
  const scale = (r.w * r.h) / total;
  let { x, y, w, h: ht } = r;
  let i = 0;
  while (i < sizes.length) {
    const side = Math.min(w, ht);
    let row: number[] = [];
    let worst = Infinity;
    let j = i;
    for (; j < sizes.length; j++) {
      const next = [...row, sizes[j] * scale];
      const s = next.reduce((a, b) => a + b, 0);
      const mx = Math.max(...next);
      const mn = Math.min(...next);
      const wst = Math.max((side * side * mx) / (s * s), (s * s) / (side * side * mn || 1));
      if (row.length && wst > worst) break;
      row = next;
      worst = wst;
    }
    const sum = row.reduce((a, b) => a + b, 0);
    const thick = sum / side || 0;
    let off = 0;
    row.forEach((a, k) => {
      const len = a / thick || 0;
      out[i + k] = w >= ht ? { x, y: y + off, w: thick, h: len } : { x: x + off, y, w: len, h: thick };
      off += len;
    });
    if (w >= ht) {
      x += thick;
      w -= thick;
    } else {
      y += thick;
      ht -= thick;
    }
    i = j;
  }
  return out;
};

const KIND_EXT: [string, RegExp][] = [
  ['img', /\.(jpe?g|png|gif|webp|heic|avif|bmp|tiff?|raw|cr2|nef|arw|dng|psd)$/i],
  ['vid', /\.(mp4|mkv|mov|avi|webm|m4v|wmv)$/i],
  ['aud', /\.(mp3|flac|wav|m4a|ogg|opus|aac)$/i],
  ['arc', /\.(zip|7z|rar|tar|gz|xz|zst|iso|bz2)$/i],
  ['doc', /\.(pdf|docx?|xlsx?|pptx?|odt|txt|md|csv)$/i],
  ['app', /\.(exe|msi|dll|so|bin|app|dmg|deb|rpm|appimage)$/i],
];
const kindOf = (r: DuRow): string => (r.is_dir ? 'dir' : !r.path ? 'rest' : (KIND_EXT.find(([, re]) => re.test(r.name))?.[0] ?? 'file'));

export const openDiskUsage = async (root: string): Promise<void> => {
  const t = openTool(`Disk usage: ${baseName(root) || root}`, 'du');
  if (!t) return;
  t.body.append(note(`Counting ${root}…`));
  const res = await runJob<{ scan: number; denied: number }>(() => tools.duScan(root), `Counting ${baseName(root) || root}`);
  if (t.closed()) return;
  if (!res) return void t.body.replaceChildren(note('The count did not finish.'));
  const scan = res.scan;
  const stack: string[] = [root];
  let level: DuLevel | null = null;
  let cur = 0;

  const crumbs = h('div', { class: 'du-crumbs' });
  const map = h('div', { class: 'du-map', 'aria-hidden': 'true' });
  const list = h('div', { class: 'du-list', role: 'listbox', tabindex: '0', 'aria-label': 'Largest items' });
  const up = btn('Up', () => void goUp(), false, 'Up one level (Backspace)');
  t.actions.append(up, btn('Count again', () => void openDiskUsage(root)));
  t.body.replaceChildren(h('div', { class: 'du-wrap' }, h('div', { class: 'du-top' }, crumbs), h('div', { class: 'du-main' }, map, list)));
  if (res.denied) t.info.title = `${res.denied} folders could not be read`;

  const rowsEls: HTMLElement[] = [];
  const rectEls: HTMLElement[] = [];

  const select = (i: number, scroll = true): void => {
    if (!level?.rows.length) return;
    cur = Math.max(0, Math.min(level.rows.length - 1, i));
    rowsEls.forEach((el, k) => el.setAttribute('aria-selected', String(k === cur)));
    rectEls.forEach((el, k) => el.classList.toggle('sel', k === cur));
    list.setAttribute('aria-activedescendant', `du-row-${cur}`);
    if (scroll) rowsEls[cur]?.scrollIntoView({ block: 'nearest' });
  };

  const drawMap = (): void => {
    map.replaceChildren();
    rectEls.length = 0;
    if (!level) return;
    const W = map.clientWidth;
    const H = map.clientHeight;
    if (W < 10 || H < 10) return;
    const rows = level.rows.slice(0, 400);
    const rects = squarify(
      rows.map((r) => Math.max(r.size, 1)),
      { x: 0, y: 0, w: W, h: H },
    );
    rows.forEach((r, i) => {
      const q = rects[i];
      const el = h('div', { class: `du-cell du-${kindOf(r)}`, title: `${r.name}\n${formatSize(r.size)}${r.is_dir ? ` · ${r.files.toLocaleString()} files` : ''}` });
      el.style.cssText = `left:${q.x}px;top:${q.y}px;width:${Math.max(0, q.w - 1)}px;height:${Math.max(0, q.h - 1)}px`;
      if (q.w > 60 && q.h > 30) el.append(h('span', { class: 'du-name', text: r.name }), h('span', { class: 'du-size', text: formatSize(r.size) }));
      on(el, 'click', () => {
        select(i);
        list.focus();
      });
      on(el, 'dblclick', () => void enter(i));
      on(el, 'contextmenu', (e) => {
        e.preventDefault();
        select(i);
        menu(i, e.clientX, e.clientY);
      });
      map.append(el);
      rectEls[i] = el;
    });
    select(cur, false);
  };

  const drawList = (): void => {
    list.replaceChildren();
    rowsEls.length = 0;
    if (!level) return;
    const max = level.rows[0]?.size || 1;
    level.rows.forEach((r, i) => {
      const bar = h('span', { class: 'du-bar' });
      bar.style.width = `${Math.max(1, (r.size / max) * 100)}%`;
      const share = level!.size ? (r.size / level!.size) * 100 : 0;
      const pct = share >= 10 ? share.toFixed(0) : share >= 0.1 ? share.toFixed(1) : share > 0 ? '<0.1' : '0';
      const el = h(
        'div',
        { class: `du-row du-${kindOf(r)}`, role: 'option', id: `du-row-${i}`, 'aria-selected': 'false' },
        h('span', { class: 'du-rn', text: (r.is_dir ? '▸ ' : '') + r.name, title: r.name }),
        h('span', { class: 'du-rb' }, bar),
        h('span', { class: 'du-rs', text: formatSize(r.size) }),
        h('span', { class: 'du-rp', text: `${pct}%` }),
      );
      on(el, 'click', () => select(i, false));
      on(el, 'dblclick', () => void enter(i));
      on(el, 'contextmenu', (e) => {
        e.preventDefault();
        select(i, false);
        menu(i, e.clientX, e.clientY);
      });
      list.append(el);
      rowsEls[i] = el;
    });
  };

  const drawCrumbs = (): void => {
    crumbs.replaceChildren();
    stack.forEach((p, i) => {
      const b = h('button', { class: 'crumb', text: i === 0 ? p : baseName(p) });
      on(b, 'click', () => {
        stack.length = i + 1;
        void load(0);
      });
      if (i) crumbs.append(h('span', { class: 'crumb-sep', text: '›' }));
      crumbs.append(b);
    });
    up.disabled = stack.length < 2;
  };

  const load = async (keep: number): Promise<void> => {
    try {
      level = await tools.duLevel(scan, stack[stack.length - 1]);
    } catch (err) {
      return toast(String(err), 'error');
    }
    cur = keep;
    t.info.textContent = `${formatSize(level.size)} · ${level.files.toLocaleString()} files`;
    drawCrumbs();
    drawList();
    drawMap();
  };

  const enter = async (i: number): Promise<void> => {
    const r = level?.rows[i];
    if (!r || !r.path) return;
    if (r.is_dir) {
      stack.push(r.path);
      await load(0);
    } else void openEntry({ path: r.path, is_dir: false });
  };

  const goUp = async (): Promise<void> => {
    if (stack.length < 2) return;
    const from = stack.pop()!;
    await load(0);
    const i = level?.rows.findIndex((r) => r.path === from) ?? -1;
    if (i >= 0) select(i);
  };

  const remove = async (i: number): Promise<void> => {
    const r = level?.rows[i];
    if (!r?.path) return;
    if (!(await confirmDialog('Move to Recycle Bin', `Move "${r.name}" (${formatSize(r.size)}) to the Recycle Bin?`, 'Move'))) return;
    if (!(await recycle([r.path]))) return;
    await tools.duForget(scan, r.path).catch(() => {});
    await load(Math.max(0, i - 1));
    list.focus();
  };

  const menu = (i: number, x: number, y: number): void => {
    const r = level?.rows[i];
    if (!r?.path) return;
    openMenu(x, y, [
      { label: r.is_dir ? 'Go into' : 'Open', keys: 'Enter', run: () => void enter(i) },
      { label: 'Show in P6', keys: 'Ctrl+Enter', run: () => (t.close(), void revealInList(r.path)) },
      ...(r.is_dir ? [{ label: 'Count this folder on its own', run: () => void openDiskUsage(r.path) }] : []),
      'sep',
      { label: 'Move to Recycle Bin', keys: 'Delete', danger: true, run: () => void remove(i) },
    ]);
  };

  on(list, 'keydown', (e) => {
    const n = level?.rows.length ?? 0;
    const k = e.key;
    if (k === 'ArrowDown') select(cur + 1);
    else if (k === 'ArrowUp') select(cur - 1);
    else if (k === 'Home') select(0);
    else if (k === 'End') select(n - 1);
    else if (k === 'PageDown') select(cur + 10);
    else if (k === 'PageUp') select(cur - 10);
    else if (k === 'Enter' && e.ctrlKey) {
      const r = level?.rows[cur];
      if (r?.path) (t.close(), void revealInList(r.path));
    } else if (k === 'Enter' || k === 'ArrowRight') void enter(cur);
    else if (k === 'Backspace' || k === 'ArrowLeft') void goUp();
    else if (k === 'Delete') void remove(cur);
    else if (k === 'ContextMenu' || (k === 'F10' && e.shiftKey)) {
      const b = rowsEls[cur]?.getBoundingClientRect();
      if (b) menu(cur, b.left + 40, b.bottom);
    } else return;
    e.preventDefault();
    e.stopPropagation();
  });
  new ResizeObserver(() => drawMap()).observe(map);
  await load(0);
  list.focus();
};
