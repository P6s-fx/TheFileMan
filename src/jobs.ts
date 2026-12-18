// Background jobs (extract / compress): start them, show progress with Cancel
// in the status bar, and report the result. Work happens in Rust (jobs.rs).
import { listen } from '@tauri-apps/api/event';
import { open } from '@tauri-apps/plugin-dialog';
import { api, errText, type XferData } from './api';
import { refresh, withGuard } from './actions';
import { modal, toast } from './dialogs';
import { baseName, formatSize, h, on, parentOf, samePath } from './dom';
import { cwd, panes, selection, settings, type PaneId } from './store';
import { ARCHIVE } from './filetypes';

interface Job {
  label: string;
  /** For an extraction: what to retry with a password (A9.5). */
  redo?: (password: string) => void;
  el: HTMLElement;
  bar: HTMLElement;
  text: HTMLElement;
  /** Transfers: bytes per second from the last samples. */
  speed?: { at: number; done: number; bps: number };
  /** Folders to refresh after a transfer (source folder of a move). */
  from?: string[];
  /** Run when the job ends well (archive changes refresh the panes showing them). */
  after?: () => void;
}

interface Done { id: number; ok: boolean; cancelled: boolean; message: string; output: string | null; data?: XferData | null }

const jobs = new Map<number, Job>();
/** A job can finish before its start call returns (a wrong password fails in ~1 ms): hold its result until it is tracked. */
const early = new Map<number, Done>();
let host: HTMLElement;

export const isArchive = (name: string): boolean => ARCHIVE.test(name);

export const track = (id: number, label: string, redo?: Job['redo'], from?: string[], after?: () => void): void => {
  const bar = h('span', { class: 'job-fill' });
  const text = h('span', { class: 'job-text', text: label });
  const cancel = h('button', { class: 'job-x', title: 'Cancel', 'aria-label': `Cancel: ${label}`, text: '✕' });
  on(cancel, 'click', () => void api.jobCancel(id));
  const parts: HTMLElement[] = [h('span', { class: 'job-bar' }, bar), text];
  if (from) {
    // Transfers can pause.
    let paused = false;
    const p = h('button', { class: 'job-x', title: 'Pause', 'aria-label': `Pause: ${label}`, text: '❚❚' });
    on(p, 'click', () => {
      paused = !paused;
      p.textContent = paused ? '▶' : '❚❚';
      p.title = paused ? 'Resume' : 'Pause';
      p.setAttribute('aria-label', `${p.title}: ${label}`);
      el.classList.toggle('paused', paused);
      void api.jobPause(id, paused);
    });
    parts.push(p);
  }
  const el = h('span', { class: 'job' }, ...parts, cancel);
  host.append(el);
  jobs.set(id, { label, el, bar, text, redo, from, after, speed: from ? { at: performance.now(), done: 0, bps: 0 } : undefined });
  const d = early.get(id);
  if (d) (early.delete(id), void finish(d));
};

const finish = async ({ id, ok, cancelled, message, output, data }: Done): Promise<void> => {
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
  if (ok && job?.after) return job.after();
  if (job?.from) {
    // A transfer: refresh where it touched, select what it made, list what failed.
    // Each pane that shows a folder it touched (dual pane: often both).
    for (const i of [0, 1] as PaneId[]) {
      const here = panes[i].cwd.get();
      if (!here) continue;
      if (job.from.some((d) => samePath(d, here)) || (data && samePath(data.dest, here))) await refresh(i);
      if (data && samePath(data.dest, here) && data.select.length) panes[i].selection.set(new Set(data.select));
    }
    if (data && (data.failed.length || data.lostOld)) void import('./transfer').then((m) => m.showProblems(data.failed, data.lostOld));
    return;
  }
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

export const compressPaths = async (paths: string[], format: 'zip' | '7z' | 'tar.zst' = 'zip'): Promise<void> => {
  if (!paths.length) return;
  const id = await withGuard((force) => api.compress(paths, force, format));
  if (id !== undefined) track(id, `Compressing ${paths.length === 1 ? baseName(paths[0]) : `${paths.length} items`}`);
};

/** Copy or move with the transfer engine: ask about clashes, then run it as a job. */
export const startTransfer = async (paths: string[], dest: string, isMove: boolean): Promise<boolean> => {
  const s = settings.get();
  let choices: Record<string, 'replace' | 'skip' | 'both'> = {};
  const clashes = await api.xferClashes(paths, dest, isMove).catch((e) => (toast(errText(e), 'error'), null));
  if (!clashes) return false;
  if (clashes.length) {
    if (s.clashDefault === 'ask') {
      const got = await import('./transfer').then((m) => m.askClashes(clashes, isMove));
      if (!got) return false;
      choices = got;
    } else for (const c of clashes) choices[c.src] = s.clashDefault;
  }
  const id = await withGuard((force) => api.xferStart(paths, dest, isMove, choices, s.verify, s.queueCopies, force));
  if (id === undefined) return false;
  const what = paths.length === 1 ? baseName(paths[0]) : `${paths.length} items`;
  const from = [...new Set(paths.map((p) => parentOf(p) ?? ''))];
  track(id, `${isMove ? 'Moving' : 'Copying'} ${what}`, undefined, isMove ? from : []);
  return true;
};

/** Resume a transfer a crash interrupted. */
export const resumeTransfer = async (xid: string): Promise<void> => {
  const id = await withGuard((force) => api.xferResume(xid, force));
  if (id !== undefined) track(id, 'Finishing an interrupted transfer', undefined, []);
};

export const buildJobs = (): HTMLElement => {
  host = h('span', { class: 'jobs' });
  void listen<{ id: number; done: number; total: number; current: string }>('job-progress', (ev) => {
    const j = jobs.get(ev.payload.id);
    if (!j) return;
    const { done, total, current } = ev.payload;
    const pct = total ? Math.min(100, Math.round((done / total) * 100)) : 0;
    j.bar.style.width = `${pct}%`;
    let rate = '';
    if (j.speed) {
      const now = performance.now();
      const dt = (now - j.speed.at) / 1000;
      if (dt >= 0.5) {
        const bps = Math.max(0, done - j.speed.done) / dt;
        j.speed.bps = j.speed.bps ? j.speed.bps * 0.6 + bps * 0.4 : bps;
        j.speed = { at: now, done, bps: j.speed.bps };
      }
      if (j.speed.bps > 0 && !j.el.classList.contains('paused')) rate = ` · ${formatSize(j.speed.bps)}/s`;
    }
    j.text.textContent = total ? `${j.label} · ${pct}%${rate}` : `${j.label} · ${current}`;
    j.el.title = j.speed ? `${current}${total ? `\n${formatSize(done)} of ${formatSize(total)}` : ''}` : current;
  });
  void listen<Done>('job-done', (ev) => {
    if (jobs.has(ev.payload.id)) void finish(ev.payload);
    else early.set(ev.payload.id, ev.payload);
  });
  return host;
};
