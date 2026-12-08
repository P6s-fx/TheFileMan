// Folder tabs (like Windows 11 File Explorer). Each tab remembers its folder,
// back/forward history, selection and scroll position. The list, tree and
// breadcrumb always show the active tab; switching swaps that state in and out.
import { getCurrentWindow } from '@tauri-apps/api/window';
import { navigate, ui } from './actions';
import { api } from './api';
import { baseName, h, on, samePath } from './dom';
import { icon } from './icons';
import { cwd, history, selection } from './store';

interface Tab {
  cwd: string;
  back: string[];
  forward: string[];
  sel: string[];
  scroll: number;
  el: HTMLElement;
  label: HTMLElement;
}

const STORE_KEY = 'p6.tabs.v1';
const MAX_TABS = 50;

let tabs: Tab[] = [];
let active: Tab | null = null;
let strip: HTMLElement;
let addBtn: HTMLElement;
let fallbackDir = '';

// Only the main window restores its tabs next time; extra windows are temporary (B8).
const isMain = getCurrentWindow().label === 'main';

const persist = (): void => {
  if (!isMain) return;
  const data = { tabs: tabs.map((t) => t.cwd).filter(Boolean), active: active ? tabs.indexOf(active) : 0 };
  localStorage.setItem(STORE_KEY, JSON.stringify(data));
};

const paintTab = (t: Tab): void => {
  const name = baseName(t.cwd) || t.cwd || 'New tab';
  t.label.textContent = name;
  t.el.title = t.cwd;
  t.el.dataset.path = t.cwd; // lets files be dropped onto a tab
  t.el.classList.toggle('active', t === active);
  t.el.setAttribute('aria-selected', String(t === active));
};

const paintAll = (): void => {
  tabs.forEach(paintTab);
  strip.classList.toggle('single', tabs.length === 1);
};

/** Copy the live list state into the active tab. */
const saveActive = (): void => {
  if (!active) return;
  active.cwd = cwd.get() || active.cwd;
  active.back = [...history.back];
  active.forward = [...history.forward];
  active.sel = [...selection.get()];
  active.scroll = ui.getScroll();
};

export const activateTab = async (t: Tab): Promise<void> => {
  if (t === active) return;
  saveActive();
  active = t;
  history.back.splice(0, history.back.length, ...t.back);
  history.forward.splice(0, history.forward.length, ...t.forward);
  paintAll();
  t.el.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  let ok = await navigate(t.cwd, false);
  if (!ok && active === t && fallbackDir) ok = await navigate(fallbackDir, false); // folder was removed
  if (ok && active === t) {
    selection.set(new Set(t.sel));
    ui.setScroll(t.scroll);
  }
  persist();
  ui.focusList();
};

const makeTab = (dir: string): Tab => {
  const label = h('span', { class: 'tab-label' });
  const close = h('button', { class: 'tab-x', title: 'Close tab (Ctrl+W)', 'aria-label': 'Close tab' }, icon('close'));
  const el = h('div', { class: 'tab', role: 'tab' }, icon('folder', 'k-folder'), label, close);
  const t: Tab = { cwd: dir, back: [], forward: [], sel: [], scroll: 0, el, label };
  on(el, 'pointerdown', (e) => {
    if (e.button === 0 && !(e.target as HTMLElement).closest('.tab-x')) startReorder(t, e);
  });
  on(el, 'auxclick', (e) => {
    if (e.button === 1) closeTab(t); // middle-click closes, like a browser
  });
  on(close, 'click', (e) => {
    e.stopPropagation();
    closeTab(t);
  });
  return t;
};

/** Open `dir` in a new tab next to the active one. */
export const newTab = (dir: string, focus = true): void => {
  if (tabs.length >= MAX_TABS) return;
  const t = makeTab(dir);
  const at = active ? tabs.indexOf(active) + 1 : tabs.length;
  tabs.splice(at, 0, t);
  strip.insertBefore(t.el, tabs[at + 1]?.el ?? addBtn);
  paintAll();
  if (focus) void activateTab(t);
  else persist();
};

export const closeTab = (t: Tab = active as Tab): void => {
  if (!t) return;
  if (tabs.length <= 1) {
    if (!isMain) void getCurrentWindow().close(); // last tab of an extra window closes it
    return;
  }
  const i = tabs.indexOf(t);
  tabs.splice(i, 1);
  t.el.remove();
  if (t === active) {
    active = null; // don't save the closed tab's state into its neighbour
    void activateTab(tabs[Math.min(i, tabs.length - 1)]);
  } else {
    paintAll();
    persist();
  }
};

export const cycleTab = (step: number): void => {
  if (!active || tabs.length < 2) return;
  const i = (tabs.indexOf(active) + step + tabs.length) % tabs.length;
  void activateTab(tabs[i]);
};

/** Ctrl+1..8 picks that tab; Ctrl+9 the last one. */
export const tabByNumber = (n: number): void => {
  const t = n === 9 ? tabs[tabs.length - 1] : tabs[n - 1];
  if (t) void activateTab(t);
};

// ── Drag a tab to reorder ───────────────────────────────────────────────────

const startReorder = (t: Tab, e: PointerEvent): void => {
  const x0 = e.clientX;
  let moved = false;
  t.el.setPointerCapture(e.pointerId);
  const move = (ev: PointerEvent): void => {
    if (!moved && Math.abs(ev.clientX - x0) < 6) return;
    moved = true;
    t.el.classList.add('moving');
    const others = tabs.filter((o) => o !== t);
    let at = others.findIndex((o) => {
      const r = o.el.getBoundingClientRect();
      return ev.clientX < r.left + r.width / 2;
    });
    if (at < 0) at = others.length;
    if (tabs.indexOf(t) !== at) {
      tabs = [...others.slice(0, at), t, ...others.slice(at)];
      strip.insertBefore(t.el, others[at]?.el ?? addBtn);
    }
  };
  const up = (ev: PointerEvent): void => {
    t.el.removeEventListener('pointermove', move);
    t.el.removeEventListener('pointerup', up);
    t.el.removeEventListener('pointercancel', up);
    t.el.classList.remove('moving');
    const r = strip.getBoundingClientRect();
    const away = ev.type === 'pointerup' && (ev.clientY < r.top - 40 || ev.clientY > r.bottom + 40 || ev.clientX < 0 || ev.clientX > innerWidth);
    if (moved && away) void dropOutside(t, ev);
    else if (moved) persist();
    else void activateTab(t);
  };
  on(t.el, 'pointermove', move);
  on(t.el, 'pointerup', up);
  on(t.el, 'pointercancel', up);
};

/** A tab released away from the strip: another window takes it, or it becomes a new window. */
const dropOutside = async (t: Tab, ev: PointerEvent): Promise<void> => {
  if (t === active) saveActive();
  const dpr = devicePixelRatio || 1;
  try {
    const r = await api.tabDrop(t.cwd, Math.round(ev.screenX * dpr), Math.round(ev.screenY * dpr), tabs.length === 1);
    if (r === 'none') return;
    if (tabs.length === 1) void getCurrentWindow().close(); // its only tab left
    else closeTab(t);
  } catch {
    /* folder gone: leave the tab where it is */
  }
};

// ── Build ───────────────────────────────────────────────────────────────────

export const buildTabs = (): HTMLElement => {
  addBtn = h('button', { class: 'icon-btn tab-add', title: 'New tab (Ctrl+T)', 'aria-label': 'New tab' }, icon('plus'));
  on(addBtn, 'click', () => newTab(cwd.get() || fallbackDir));
  strip = h('div', { class: 'tabs', role: 'tablist' }, addBtn);
  // Double-clicking empty strip space maximises the window (it is the title bar).
  on(strip, 'wheel', (e) => (strip.scrollLeft += e.deltaY), { passive: true });
  cwd.sub(() => {
    if (!active || samePath(active.cwd, cwd.get())) return;
    active.cwd = cwd.get();
    paintTab(active);
    persist();
  });
  ui.openInNewTab = (dir) => newTab(dir, false);
  // A tab dragged here from another P6 window.
  void getCurrentWindow().listen<string>('tab-receive', (e) => newTab(e.payload));
  return strip;
};

/** Restore last session's tabs, or open one tab at `home`. */
export const initTabs = async (home: string): Promise<void> => {
  fallbackDir = home;
  let saved: { tabs: string[]; active: number } | null = null;
  try {
    saved = JSON.parse(localStorage.getItem(STORE_KEY) ?? 'null');
  } catch {
    /* corrupt: start fresh */
  }
  // An extra window starts with the folder it was opened for, not the saved session.
  const start = isMain ? null : await api.windowStart().catch(() => null);
  const dirs = start ? [start] : (saved?.tabs?.filter((d) => typeof d === 'string' && d).slice(0, MAX_TABS) ?? []);
  if (!dirs.length) dirs.push(home);
  for (const d of dirs) {
    const t = makeTab(d);
    tabs.push(t);
    strip.insertBefore(t.el, addBtn);
  }
  paintAll();
  const idx = Math.min(Math.max(0, saved?.active ?? 0), tabs.length - 1);
  await activateTab(tabs[idx]);
};
