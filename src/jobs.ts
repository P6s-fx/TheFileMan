// Background jobs (extract / compress): start them, show progress with Cancel
// in the status bar, and report the result. Work happens in Rust (jobs.rs).
import { listen } from '@tauri-apps/api/event';
import { open } from '@tauri-apps/plugin-dialog';
import { api } from './api';
import { refresh, withGuard } from './actions';
import { modal, toast } from './dialogs';
import { baseName, h, on, parentOf, samePath } from './dom';
import { cwd, selection } from './store';

interface Job {
  label: string;
  /** For an extraction: what to retry with a password (A9.5). */
  redo?: (password: string) => void;
  el: HTMLElement;
  bar: HTMLElement;
  text: HTMLElement;
}

interface Done { id: number; ok: boolean; cancelled: boolean; message: string; output: string | null }

const jobs = new Map<number, Job>();
/** A job can finish before its start call returns (a wrong password fails in ~1 ms): hold its result until it is tracked. */
const early = new Map<number, Done>();
let host: HTMLElement;

const ARCHIVE_RE = /\.(zip|7z|rar|tar|tgz|tbz2?|txz|gz|bz2|xz|jar|apk|nupkg)$/i;
export const isArchive = (name: string): boolean => ARCHIVE_RE.test(name);

const track = (id: number, label: string, redo?: Job['redo']): void => {
  const bar = h('span', { class: 'job-fill' });
  const text = h('span', { class: 'job-text', text: label });
  const cancel = h('button', { class: 'job-x', title: 'Cancel', 'aria-label': 'Cancel', text: '✕' });
  on(cancel, 'click', () => void api.jobCancel(id));
  const el = h('span', { class: 'job' }, h('span', { class: 'job-bar' }, bar), text, cancel);
  host.append(el);
  jobs.set(id, { label, el, bar, text, redo });
  const d = early.get(id);
  if (d) (early.delete(id), void finish(d));
};

const finish = async ({ id, ok, cancelled, message, output }: Done): Promise<void> => {
  const job = jobs.get(id);
  job?.el.remove();
  jobs.delete(id);
  if (!ok && job?.redo && (message === 'P6:PASSWORD' || message === 'P6:BADPASSWORD')) {
    const pw = await askPassword(job.label.replace(/^Extracting /, ''), message === 'P6:BADPASSWORD');
    if (pw) job.redo(pw);
    return;
  }
  if (cancelled) toast('Cancelled', 'info');
  else toast(message, ok ? 'ok' : 'error');
  if (output && samePath(parentOf(output) ?? '', cwd.get())) {
    await refresh();
    selection.set(new Set([output]));
  }
};

/** Extract `path` into a new folder next to it (dest = null) or into `dest`. */
export const extractArchive = async (path: string, dest: string | null, password: string | null = null): Promise<void> => {
  const id = await withGuard((force) => api.extract(path, dest, force, password));
  if (id !== undefined) track(id, `Extracting ${baseName(path)}`, (pw) => void extractArchive(path, dest, pw));
};

/** Ask for an archive's password. Kept only in memory for the one extraction. */
const askPassword = async (name: string, wrong: boolean): Promise<string> => {
  const input = h('input', { type: 'password', class: 'ai-input', 'aria-label': 'Password', autocomplete: 'off' }) as HTMLInputElement;
  const body = h('div', {}, h('p', { text: `${wrong ? 'Wrong password. ' : ''}"${name}" is password-protected.` }), input);
  on(input, 'keydown', (e) => {
    if (e.key === 'Enter') (input.closest('.modal')?.querySelector('.btn.primary') as HTMLElement | null)?.click();
  });
  setTimeout(() => input.focus());
  const ok = await modal({ title: 'Password', body, buttons: [{ label: 'Cancel', value: '' }, { label: 'Extract', value: 'ok', primary: true }] });
  return ok ? input.value : '';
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
  void listen<Done>('job-done', (ev) => {
    if (jobs.has(ev.payload.id)) void finish(ev.payload);
    else early.set(ev.payload.id, ev.payload);
  });
  return host;
};
