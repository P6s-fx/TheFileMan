// Background jobs (extract / compress): start them, show progress with Cancel
// in the status bar, and report the result. Work happens in Rust (jobs.rs).
import { listen } from '@tauri-apps/api/event';
import { open } from '@tauri-apps/plugin-dialog';
import { api } from './api';
import { refresh, withGuard } from './actions';
import { toast } from './dialogs';
import { baseName, h, on, parentOf, samePath } from './dom';
import { cwd, selection } from './store';

interface Job {
  label: string;
  el: HTMLElement;
  bar: HTMLElement;
  text: HTMLElement;
}

const jobs = new Map<number, Job>();
let host: HTMLElement;

const ARCHIVE_RE = /\.(zip|7z|rar|tar|tgz|tbz2?|txz|gz|bz2|xz|jar|apk|nupkg)$/i;
export const isArchive = (name: string): boolean => ARCHIVE_RE.test(name);

const track = (id: number, label: string): void => {
  const bar = h('span', { class: 'job-fill' });
  const text = h('span', { class: 'job-text', text: label });
  const cancel = h('button', { class: 'job-x', title: 'Cancel', 'aria-label': 'Cancel', text: '✕' });
  on(cancel, 'click', () => void api.jobCancel(id));
  const el = h('span', { class: 'job' }, h('span', { class: 'job-bar' }, bar), text, cancel);
  host.append(el);
  jobs.set(id, { label, el, bar, text });
};

/** Extract `path` into a new folder next to it (dest = null) or into `dest`. */
export const extractArchive = async (path: string, dest: string | null): Promise<void> => {
  const id = await withGuard((force) => api.extract(path, dest, force));
  if (id !== undefined) track(id, `Extracting ${baseName(path)}`);
};

export const extractTo = async (path: string): Promise<void> => {
  const dir = await open({ directory: true, multiple: false, defaultPath: parentOf(path) ?? undefined, title: 'Extract to' });
  if (typeof dir === 'string') await extractArchive(path, dir);
};

export const compressPaths = async (paths: string[]): Promise<void> => {
  if (!paths.length) return;
  const id = await withGuard((force) => api.compress(paths, force));
  if (id !== undefined) track(id, `Compressing ${paths.length === 1 ? baseName(paths[0]) : `${paths.length} items`}`);
};

export const buildJobs = (): HTMLElement => {
  host = h('span', { class: 'jobs' });
  void listen<{ id: number; done: number; total: number; current: string }>('job-progress', (ev) => {
    const j = jobs.get(ev.payload.id);
    if (!j) return;
    const { done, total, current } = ev.payload;
    const pct = total ? Math.min(100, Math.round((done / total) * 100)) : 0;
    j.bar.style.width = `${pct}%`;
    j.text.textContent = `${j.label} · ${pct}%`;
    j.el.title = current;
  });
  void listen<{ id: number; ok: boolean; cancelled: boolean; message: string; output: string | null }>('job-done', async (ev) => {
    const { id, ok, cancelled, message, output } = ev.payload;
    jobs.get(id)?.el.remove();
    jobs.delete(id);
    if (cancelled) toast('Cancelled', 'info');
    else toast(message, ok ? 'ok' : 'error');
    if (output && samePath(parentOf(output) ?? '', cwd.get())) {
      await refresh();
      selection.set(new Set([output]));
    }
  });
  return host;
};
