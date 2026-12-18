// The shell the Phase 15 tools open in (disk usage, duplicates, sync, rules):
// a panel over the file area like the viewer, Esc closes, focus comes back.
// Loaded with the first tool used.
import { listen } from '@tauri-apps/api/event';
import { errText } from './api';
import { toast } from './dialogs';
import { h, on } from './dom';
import { icon } from './icons';
import { track } from './jobs';

export interface Tool {
  panel: HTMLElement;
  body: HTMLElement;
  /** Right side of the title bar (before Close). */
  actions: HTMLElement;
  /** Short status next to the title. */
  info: HTMLElement;
  close: () => void;
  closed: () => boolean;
}

let current: Tool | null = null;

export const closeTool = (): void => current?.close();

export const openTool = (title: string, cls: string): Tool | null => {
  current?.close();
  const host = document.querySelector<HTMLElement>('.center');
  if (!host) return null;
  const back = document.activeElement as HTMLElement | null;
  const info = h('span', { class: 'v-count' });
  const actions = h('div', { class: 'v-actions' });
  const x = h('button', { class: 'icon-btn', title: 'Close (Esc)', 'aria-label': 'Close' }, icon('close'));
  const body = h('div', { class: 'v-body tool-body' });
  const panel = h('div', { class: `viewer tool ${cls}`, tabindex: '-1', role: 'dialog', 'aria-label': title }, h('div', { class: 'v-head' }, h('span', { class: 'v-title', text: title }), info, actions, x), body);
  let gone = false;
  const t: Tool = {
    panel,
    body,
    actions,
    info,
    close: () => {
      if (gone) return;
      gone = true;
      panel.remove();
      if (current === t) current = null;
      back?.focus();
    },
    closed: () => gone,
  };
  on(x, 'click', t.close);
  on(panel, 'keydown', (e) => {
    // Keys pressed in a tool stay in it (Delete here must not delete in the file list);
    // function keys (F1 help…) still reach P6.
    if (!/^F\d+$/.test(e.key)) e.stopPropagation();
    if (e.key !== 'Escape' || e.defaultPrevented) return;
    e.preventDefault();
    t.close();
  });
  host.append(panel);
  panel.focus();
  current = t;
  return t;
};

export const note = (text: string): HTMLElement => h('div', { class: 'v-note', text });

/** A button for a tool's title bar or body. */
export const btn = (label: string, run: () => void, primary = false, title?: string): HTMLButtonElement => {
  const b = h('button', { class: `btn${primary ? ' primary' : ''}`, text: label, ...(title ? { title } : {}) }) as HTMLButtonElement;
  on(b, 'click', run);
  return b;
};

/** Start a Rust job and resolve with its result data (null when it failed or was cancelled). */
export const runJob = <T>(start: () => Promise<number>, label: string): Promise<T | null> =>
  new Promise((resolve) => {
    let settled = false;
    let stop: (() => void) | null = null;
    const done = (v: T | null): void => {
      if (settled) return;
      settled = true;
      stop?.();
      resolve(v);
    };
    // Listen before starting: a job can fail before its start call returns.
    let jobId = -1;
    const failed = new Set<number>();
    void listen<{ id: number; ok: boolean }>('job-done', (ev) => {
      if (ev.payload.ok) return;
      if (ev.payload.id === jobId) done(null);
      else failed.add(ev.payload.id);
    })
      .then((un) => {
        stop = un;
        if (settled) un();
        return start();
      })
      .then((id) => {
        jobId = id;
        if (failed.has(id)) return done(null);
        track(id, label, undefined, undefined, (data) => done(data as T));
      })
      .catch((e) => {
        toast(errText(e), 'error');
        done(null);
      });
  });

/** Send `paths` to the Recycle Bin as one undoable change (asks first for system places). */
export const recycle = async (paths: string[]): Promise<boolean> => {
  const [{ api }, { withGuard, refresh }] = await Promise.all([import('./api'), import('./actions')]);
  const res = await withGuard((force) => api.delete(paths, false, force)).catch((e) => (toast(errText(e), 'error'), undefined));
  if (res === undefined) return false;
  toast(`Moved ${paths.length === 1 ? '1 item' : `${paths.length} items`} to the Recycle Bin (Ctrl+Z puts ${paths.length === 1 ? 'it' : 'them'} back)`, 'ok');
  void refresh();
  return true;
};
