// Folder tabs (like Windows 11 File Explorer). Each tab remembers its folder,
// back/forward history, selection and scroll position. The list, tree and
// breadcrumb always show the active tab; switching swaps that state in and out.
import { win } from './win';
import { navigate, ui } from './actions';
import { api } from './api';
import { baseName, h, on, samePath } from './dom';
import { icon } from './icons';
import { openMenu } from './menu';
import { activePane, panes } from './store';

// Tabs belong to the left (or top) pane; the second pane of dual view has no tabs.
const { cwd, history, selection } = panes[0];

interface Tab {
  cwd: string;
  back: string[];
  forward: string[];
  sel: string[];
  scroll: number;
  el: HTMLElement;
  label: HTMLElement;
  /** Pinned tabs sit first, show only their icon, and come back next time. */
  pinned: boolean;
}

/** A closed tab, for Ctrl+Shift+T. */
interface Closed { cwd: string; back: string[]; forward: string[]; at: number; pinned: boolean }
const closed: Closed[] = [];

const STORE_KEY = 'p6.tabs.v1';
const MAX_TABS = 50;

let tabs: Tab[] = [];
let active: Tab | null = null;
let strip: HTMLElement;
let addBtn: HTMLElement;
let fallbackDir = '';
/** The folder P6 falls back to (home). */
export const homeFolder = (): string => fallbackDir;

// Only the main window restores its tabs next time; extra windows are temporary (B8).
const isMain = win.label === 'main';

const persist = (): void => {
  if (!isMain) return;
  const data = { tabs: tabs.map((t) => t.cwd), pinned: tabs.map((t) => t.pinned), active: active ? tabs.indexOf(active) : 0 };
  localStorage.setItem(STORE_KEY, JSON.stringify(data));
};

const paintTab = (t: Tab): void => {
  const name = baseName(t.cwd) || t.cwd || 'New tab';
  t.label.textContent = name;
  t.el.title = t.cwd;
  t.el.dataset.path = t.cwd; // lets files be dropped onto a tab
  t.el.classList.toggle('active', t === active);
  t.el.classList.toggle('pinned', t.pinned);
  t.el.setAttribute('aria-selected', String(t === active));
  t.el.setAttribute('aria-label', `${t.pinned ? 'Pinned tab: ' : ''}${name}`);
  // One tab stop for the strip: the active tab; arrows move between tabs.
  t.el.tabIndex = t === active ? 0 : -1;
};

const paintAll = (): void => {
  tabs.forEach(paintTab);
  strip.classList.toggle('single', tabs.length === 1);
};

/** More tabs than fit: show the "all tabs" button. */
const checkOverflow = (): void => {
  strip.classList.toggle('overflow', strip.scrollWidth > strip.clientWidth + 1);
};

/** Every tab in a menu, for when the strip is too full to see them all. */
const allTabsMenu = (x: number, y: number): void =>
  openMenu(
    x,
    y,
    tabs.map((t) => ({
      label: baseName(t.cwd) || t.cwd || 'New tab',
      keys: t === active ? 'Current' : t.pinned ? 'Pinned' : undefined,
      run: () => void activateTab(t),
    })),
  );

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
  activePane.set(0);
  let ok = await navigate(t.cwd, false, 0);
  if (!ok && active === t && fallbackDir) ok = await navigate(fallbackDir, false, 0); // folder was removed
  if (ok && active === t) {
    selection.set(new Set(t.sel));
    ui.setScroll(t.scroll);
  }
  persist();
  ui.focusList();
};

const makeTab = (dir: string, pinned = false): Tab => {
  const label = h('span', { class: 'tab-label' });
  const close = h('button', { class: 'tab-x', title: 'Close tab (Ctrl+W)', 'aria-label': 'Close tab', tabindex: '-1' }, icon('close'));
  const el = h('div', { class: 'tab', role: 'tab' }, icon('folder', 'k-folder'), label, close);
  const t: Tab = { cwd: dir, back: [], forward: [], sel: [], scroll: 0, el, label, pinned };
  on(el, 'contextmenu', (e) => {
    e.preventDefault();
    e.stopPropagation();
    tabMenu(t, e.clientX, e.clientY);
  });
  on(el, 'pointerdown', (e) => {
    if (e.button === 0 && !(e.target as HTMLElement).closest('.tab-x')) startReorder(t, e);
  });
  on(el, 'keydown', (e) => {
    const i = tabs.indexOf(t);
    const go = (j: number): void => tabs[(j + tabs.length) % tabs.length]?.el.focus();
    if (e.key === 'ArrowRight') go(i + 1);
    else if (e.key === 'ArrowLeft') go(i - 1);
    else if (e.key === 'Home') go(0);
    else if (e.key === 'End') go(tabs.length - 1);
    else if (e.key === 'Enter' || e.key === ' ') void activateTab(t);
    else if (e.key === 'Delete') {
      closeTab(t);
      active?.el.focus();
    } else if (e.key === 'ContextMenu' || (e.key === 'F10' && e.shiftKey)) {
      const r = el.getBoundingClientRect();
      tabMenu(t, r.left + 8, r.bottom);
    } else return;
    e.preventDefault();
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
    if (!isMain) void win.close(); // last tab of an extra window closes it
    return;
  }
  const i = tabs.indexOf(t);
  if (t === active) saveActive();
  closed.push({ cwd: t.cwd, back: t.back, forward: t.forward, at: i, pinned: t.pinned });
  if (closed.length > 25) closed.shift();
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

/** Ctrl+Shift+T: bring back the last closed tab, with its history. */
export const reopenClosedTab = (): void => {
  const c = closed.pop();
  if (!c || tabs.length >= MAX_TABS) return;
  const t = makeTab(c.cwd, c.pinned);
  t.back = c.back;
  t.forward = c.forward;
  const at = Math.min(c.at, tabs.length);
  tabs.splice(at, 0, t);
  strip.insertBefore(t.el, tabs[at + 1]?.el ?? addBtn);
  paintAll();
  void activateTab(t);
};

/** Pin or unpin a tab; pinned tabs move to the front. */
export const togglePinTab = (t: Tab | null = active): void => {
  if (!t) return;
  t.pinned = !t.pinned;
  // Goes right after the other pinned tabs: the last pinned one, or the first unpinned one.
  const rest = tabs.filter((x) => x !== t);
  rest.splice(rest.filter((x) => x.pinned).length, 0, t);
  tabs = rest;
  for (const x of tabs) strip.insertBefore(x.el, addBtn);
  paintAll();
  persist();
};

/** Close every tab but `keep` (pinned ones stay too). */
export const closeOtherTabs = (keep: Tab | null = active, rightOnly = false): void => {
  if (!keep) return;
  const from = tabs.indexOf(keep);
  for (const t of [...tabs]) if (t !== keep && !t.pinned && (!rightOnly || tabs.indexOf(t) > from)) closeTab(t);
};

const tabMenu = (t: Tab, x: number, y: number): void =>
  openMenu(x, y, [
    { label: t.pinned ? 'Unpin tab' : 'Pin tab', run: () => togglePinTab(t) },
    { label: 'Duplicate tab', run: () => newTab(t.cwd) },
    'sep',
    { label: 'Close tab', keys: 'Ctrl+W', run: () => closeTab(t), disabled: tabs.length < 2 },
    { label: 'Close other tabs', run: () => closeOtherTabs(t), disabled: tabs.length < 2 },
    { label: 'Close tabs to the right', run: () => closeOtherTabs(t, true), disabled: tabs.indexOf(t) === tabs.length - 1 },
    { label: 'Reopen closed tab', keys: 'Ctrl+Shift+T', run: reopenClosedTab, disabled: !closed.length },
  ]);

/** The open tabs, for saving as a session. */
export const currentTabs = (): { tabs: string[]; active: number } => {
  saveActive();
  return { tabs: tabs.map((t) => t.cwd), active: active ? tabs.indexOf(active) : 0 };
};

/** Replace the unpinned tabs with a saved set. */
export const openTabSet = async (dirs: string[], at: number): Promise<void> => {
  const keep = tabs.filter((t) => t.pinned);
  for (const t of tabs.filter((x) => !x.pinned)) t.el.remove();
  tabs = [...keep];
  active = null;
  for (const d of dirs.slice(0, MAX_TABS - keep.length)) {
    const t = makeTab(d);
    tabs.push(t);
    strip.insertBefore(t.el, addBtn);
  }
  if (!tabs.length) {
    tabs.push(makeTab(fallbackDir));
    strip.insertBefore(tabs[0].el, addBtn);
  }
  paintAll();
  await activateTab(tabs[Math.min(keep.length + Math.max(0, at), tabs.length - 1)]);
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
    if (tabs.length === 1) void win.close(); // its only tab left
    else closeTab(t);
  } catch {
    /* folder gone: leave the tab where it is */
  }
};

// ── Build ───────────────────────────────────────────────────────────────────

export const buildTabs = (): HTMLElement => {
  const plus = h('button', { class: 'icon-btn tab-add', title: 'New tab (Ctrl+T)', 'aria-label': 'New tab' }, icon('plus'));
  on(plus, 'click', () => newTab(cwd.get() || fallbackDir));
  const all = h('button', { class: 'icon-btn tab-all', title: 'All tabs', 'aria-label': 'All tabs', 'aria-haspopup': 'menu' }, icon('down'));
  on(all, 'click', () => {
    const r = all.getBoundingClientRect();
    allTabsMenu(r.left, r.bottom);
  });
  // Stays at the right edge of the strip however many tabs there are.
  addBtn = h('div', { class: 'tab-end' }, all, plus);
  strip = h('div', { class: 'tabs', role: 'tablist' }, addBtn);
  // Double-clicking empty strip space maximises the window (it is the title bar).
  on(strip, 'wheel', (e) => (strip.scrollLeft += e.deltaY), { passive: true });
  new ResizeObserver(checkOverflow).observe(strip);
  new MutationObserver(checkOverflow).observe(strip, { childList: true });
  cwd.sub(() => {
    if (!active || samePath(active.cwd, cwd.get())) return;
    active.cwd = cwd.get();
    paintTab(active);
    persist();
  });
  ui.openInNewTab = (dir) => newTab(dir, false);
  // A tab dragged here from another P6 window.
  void win.listen<string>('tab-receive', (e) => newTab(e.payload));
  return strip;
};

/** Restore last session's tabs, or open one tab at `home`. */
export const initTabs = async (home: string): Promise<void> => {
  fallbackDir = home;
  let saved: { tabs: string[]; active: number; pinned?: boolean[] } | null = null;
  try {
    saved = JSON.parse(localStorage.getItem(STORE_KEY) ?? 'null');
  } catch {
    /* corrupt: start fresh */
  }
  // An extra window starts with the folder it was opened for, not the saved session.
  const start = isMain ? null : await api.windowStart().catch(() => null);
  const dirs = start ? [start] : (saved?.tabs?.slice(0, MAX_TABS) ?? []);
  const pins = start ? [] : (saved?.pinned ?? []);
  if (!dirs.length) dirs.push(home);
  for (const [i, d] of dirs.entries()) {
    if (typeof d !== 'string' || !d) continue;
    const t = makeTab(d, pins[i] === true);
    tabs.push(t);
    strip.insertBefore(t.el, addBtn);
  }
  paintAll();
  const idx = Math.min(Math.max(0, saved?.active ?? 0), tabs.length - 1);
  await activateTab(tabs[idx]);
};
