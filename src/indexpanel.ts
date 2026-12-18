// Index tab (docs/02-FEATURES.md A5): indexed folders, live progress with
// pause/cancel, exclusions and the sensitive-file list. Work happens in Rust.
import { listen } from '@tauri-apps/api/event';
import { open } from '@tauri-apps/plugin-dialog';
import { api, errText, type IndexProgress, type IndexStatus, type RootStatus } from './api';
import { navigate } from './actions';
import { confirmDialog, toast } from './dialogs';
import { baseName, formatSize, h, on } from './dom';
import { icon } from './icons';
import { Signal, cwd } from './store';

export const indexStatus = new Signal<IndexStatus | null>(null);
export const indexProgress = new Signal<IndexProgress | null>(null);

const ago = (ms: number): string => {
  if (!ms) return 'never';
  const s = Math.max(0, (Date.now() - ms) / 1000);
  if (s < 60) return 'just now';
  if (s < 3600) return `${Math.floor(s / 60)} min ago`;
  if (s < 86400) return `${Math.floor(s / 3600)} h ago`;
  return `${Math.floor(s / 86400)} d ago`;
};

const n = (x: number): string => x.toLocaleString();

/** The indexed root that already covers `path` (the root itself or a parent), if any. */
export const coveringRoot = (path: string): string | null => {
  const norm = (p: string): string => p.replace(/[\\/]+$/, '').toLowerCase().replace(/\\/g, '/');
  const k = norm(path);
  return indexStatus.get()?.roots.map((r) => r.path).find((r) => k === norm(r) || k.startsWith(norm(r) + '/')) ?? null;
};

/** Menu item: "Index this folder", or "Re-index this folder" when an indexed root already covers it. */
export const indexMenuItem = (path: string): { label: string; run: () => void } =>
  coveringRoot(path) ? { label: 'Re-index this folder', run: () => void indexFolder(path) } : { label: 'Index this folder', run: () => void indexFolder(path) };

export const indexFolder = async (path: string): Promise<void> => {
  const root = coveringRoot(path);
  try {
    if (root) {
      // Already covered (e.g. P:\ is indexed): refresh just this folder, nothing new is added.
      await api.indexRescan(path);
      toast(root.toLowerCase() === path.toLowerCase() ? `Re-indexing ${root}: only new and changed files are read` : `Already indexed as part of ${root}. Refreshing this folder only.`, 'ok');
      return;
    }
    await api.indexAddRoot(path);
    toast(`Indexing ${baseName(path) || path}`, 'ok');
  } catch (e) {
    toast(errText(e), 'error');
  }
};

const btn = (label: string, run: () => void, cls = 'btn'): HTMLButtonElement => {
  const b = h('button', { class: cls, text: label });
  on(b, 'click', run);
  return b;
};

/**
 * The progress card is built once per run and then only its text and bar change:
 * progress arrives every 250 ms, and rebuilding it would steal focus from Pause/Cancel.
 */
/**
 * A path in a box that is right-to-left only so the ellipsis cuts the start of a long path.
 * The <bdi dir="ltr"> keeps the path itself in order: without it "P:\" shows as "\:P".
 */
const ltrPath = (path: string): HTMLElement => h('bdi', { dir: 'ltr', text: path });

const progressCard = (): { el: HTMLElement; update: (p: IndexProgress) => void } => {
  let paused = false;
  const name = h('strong');
  const state = h('span', { class: 'ix-dim' });
  const fill = h('div', { class: 'ix-fill' });
  const bar = h('div', { class: 'ix-bar' }, fill);
  const current = h('div', { class: 'ix-current' });
  const pause = btn('Pause', () => void api.indexPause(!paused));
  const el = h('div', { class: 'ix-progress' }, h('div', { class: 'ix-row' }, name, state), bar, current, h('div', { class: 'ix-actions' }, pause, btn('Cancel', () => void api.indexCancel())));
  const update = (p: IndexProgress): void => {
    paused = p.paused;
    name.textContent = baseName(p.root) || p.root;
    state.textContent = p.paused ? 'Paused' : p.phase === 'names' ? `Reading names · ${n(p.done)} found` : `Reading contents · ${n(p.done)} / ${n(p.total)}${p.rate ? ` · ${p.rate.toFixed(0)}/s` : ''}`;
    bar.classList.toggle('busy', p.phase === 'names');
    fill.style.width = `${p.phase === 'content' && p.total ? Math.min(100, (p.done / p.total) * 100) : 0}%`;
    current.replaceChildren(ltrPath(p.current));
    current.title = p.current;
    pause.textContent = p.paused ? 'Resume' : 'Pause';
  };
  return { el, update };
};

const STATE: Record<RootStatus['state'], string> = {
  queued: 'Queued',
  names: 'Reading names',
  content: 'Reading contents',
  idle: 'Up to date',
  missing: 'Folder not found',
};

const rootCard = (r: RootStatus): HTMLElement => {
  const name = baseName(r.path) || r.path;
  const link = h('button', { class: 'ix-name', title: r.path }, icon('folder', 'k-folder'), h('span', { text: name }));
  on(link, 'click', () => void navigate(r.path));
  return h(
    'div',
    { class: 'ix-root' },
    h('div', { class: 'ix-row' }, link, h('span', { class: `ix-chip s-${r.state}`, text: STATE[r.state] })),
    h('div', { class: 'ix-path', title: r.path }, ltrPath(r.path)),
    h(
      'div',
      { class: 'ix-dim' },
      `${n(r.files)} files · ${n(r.folders)} folders · ${formatSize(r.bytes)} · ${n(r.content_docs)} with text · updated ${ago(r.last_indexed)}`,
    ),
    h(
      'div',
      { class: 'ix-actions' },
      btn('Re-index', () => void api.indexRescan(r.path)),
      btn('Remove', async () => {
        const ok = await confirmDialog('Remove from index', `Stop indexing "${r.path}"? Files are not touched; only the index entries are removed.`, 'Remove', true);
        if (ok) await api.indexRemoveRoot(r.path);
      }),
    ),
  );
};

const settingsBox = (s: IndexStatus): HTMLElement => {
  const ex = h('textarea', { class: 'ix-text', rows: '4', spellcheck: 'false', placeholder: 'One pattern per line, e.g.\n*.tmp\nOld Backups' });
  ex.value = s.exclude.join('\n');
  const sens = h('textarea', { class: 'ix-text', rows: '3', spellcheck: 'false', placeholder: 'e.g. salary*\n*.bak' });
  sens.value = s.sensitive.join('\n');
  const priv = h('textarea', { class: 'ix-text', rows: '3', spellcheck: 'false', placeholder: 'Full folder paths, one per line' });
  priv.value = s.private.join('\n');
  const hidden = h('input', { type: 'checkbox' });
  hidden.checked = s.include_hidden;
  const lines = (t: HTMLTextAreaElement): string[] => t.value.split('\n').map((x) => x.trim()).filter(Boolean);
  const save = btn('Save', async () => {
    try {
      await api.indexSettingsSet(lines(ex), lines(sens), hidden.checked);
      await api.indexPrivateSet(lines(priv));
      toast('Saved. Re-index a folder to apply exclusions.', 'ok');
    } catch (e) {
      toast(errText(e), 'error');
    }
  });
  return h(
    'details',
    { class: 'ix-settings' },
    h('summary', { text: 'Exclusions and privacy' }),
    h('div', { class: 'ix-label', text: 'Never entered (built in)' }),
    h('div', { class: 'ix-dim ix-small', text: `${s.builtin_excludes.join(', ')}, and folders with CACHEDIR.TAG` }),
    h('div', { class: 'ix-label', text: 'Also skip (names or * patterns)' }),
    ex,
    h('div', { class: 'ix-label', text: 'Name only, never read (sensitive)' }),
    h('div', { class: 'ix-dim ix-small', text: 'Built in: .env, keys and certificates, password databases, *password*, *secret*, *credential*, *token*' }),
    sens,
    h('div', { class: 'ix-label', text: 'Never send to AI (private folders)' }),
    h('div', { class: 'ix-dim ix-small', text: 'Still searchable in P6, but hidden from every AI tool.' }),
    priv,
    h('label', { class: 'ix-check' }, hidden, h('span', { text: 'Include hidden files and folders' })),
    h('div', { class: 'ix-actions' }, save),
  );
};

export const buildIndexPanel = (): HTMLElement => {
  const root = h('div', { class: 'ix' });
  const progressHost = h('div');
  const listHost = h('div');
  let settingsEl: HTMLElement | null = null;

  const addBtn = btn('Add folder…', async () => {
    const dir = await open({ directory: true, multiple: false, title: 'Choose a folder to index' });
    if (typeof dir === 'string') await indexFolder(dir);
  });
  const hereBtn = btn('Index current folder', () => void indexFolder(cwd.get()), 'btn primary');
  const head = h('div', { class: 'ix-head' }, h('div', { class: 'rp-title', text: 'Indexed folders' }), h('div', { class: 'ix-actions' }, hereBtn, addBtn));
  const foot = h('div', { class: 'ix-foot ix-dim' });
  root.append(head, progressHost, listHost, foot);

  let card: ReturnType<typeof progressCard> | null = null;
  const paintProgress = (p: IndexProgress | null): void => {
    if (!p) {
      card = null;
      return progressHost.replaceChildren();
    }
    if (!card) {
      card = progressCard();
      progressHost.replaceChildren(card.el);
    }
    card.update(p);
  };

  const paint = (): void => {
    const s = indexStatus.get();
    if (!s) return;
    listHost.replaceChildren(
      ...(s.roots.length
        ? s.roots.map(rootCard)
        : [
            h(
              'div',
              { class: 'rp-placeholder' },
              h('p', { text: 'Choose the folders that matter and click Index.' }),
              h('p', { text: 'Names are ready in seconds; text inside PDF, Word, Excel and PowerPoint files follows in the background. Everything stays on this computer.' }),
            ),
          ]),
    );
    if (!settingsEl || !settingsEl.hasAttribute('open')) {
      const next = settingsBox(s);
      settingsEl?.replaceWith(next);
      if (!settingsEl) root.append(next);
      settingsEl = next;
    }
    foot.textContent = s.content_available
      ? `${n(s.total_names)} names · ${n(s.total_docs)} documents with text`
      : `${n(s.total_names)} names · content index unavailable`;
  };

  // Inside an already indexed root the button refreshes that folder instead of adding it.
  const paintHere = (): void => {
    const covered = coveringRoot(cwd.get());
    const here = baseName(cwd.get()) || cwd.get();
    hereBtn.textContent = covered ? `Re-index "${here}"` : `Index "${here}"`;
    hereBtn.title = covered ? `Already indexed as part of ${covered}. Re-index reads only new and changed files in this folder.` : cwd.get();
  };
  indexStatus.sub(paint);
  indexStatus.sub(paintHere);
  cwd.sub(paintHere);
  indexProgress.sub(() => paintProgress(indexProgress.get()));
  void listen<IndexStatus>('index-status', (ev) => {
    indexStatus.set(ev.payload);
    indexProgress.set(ev.payload.progress);
  });
  void listen<IndexProgress | null>('index-progress', (ev) => indexProgress.set(ev.payload));
  void api.indexStatus().then((s) => {
    indexStatus.set(s);
    indexProgress.set(s.progress);
  });
  return root;
};
