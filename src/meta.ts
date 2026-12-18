// Values the list shows beyond a plain listing: file metadata for the extra
// Details columns (A11.4) and folder sizes (A11.5). Both are read in Rust, on
// demand, and cached here; `metaTick` / `sizeTick` fire when new values arrive.
import { archiveOf } from './archives';
import { api, type DirSize, type Entry, type Meta } from './api';
import { isVirtual } from './dom';
import { Signal, panes, settings, type PaneId } from './store';

// ── Metadata ────────────────────────────────────────────────────────────────

export const metaTick = new Signal(0);
const cache = new Map<string, Meta>();
const CACHE_MAX = 40_000;
const key = (e: Entry): string => `${e.path}\n${e.modified}\n${e.size}`;

export const metaOf = (e: Entry): Meta | undefined => cache.get(key(e));

const pending = new Map<string, Entry>();
let running = false;

const run = async (): Promise<void> => {
  running = true;
  while (pending.size) {
    // Newest requests first: what is on screen now beats what scrolled past.
    const n = pending.size > 1000 ? 400 : 64;
    const batch = [...pending].slice(-n);
    batch.forEach(([k]) => pending.delete(k));
    let got: Meta[] = [];
    try {
      got = await api.metaRead(batch.map(([, e]) => e.path));
    } catch {
      /* unreadable: remembered as blank so it is not asked again */
    }
    batch.forEach(([k], i) => cache.set(k, got[i] ?? {}));
    if (cache.size > CACHE_MAX) [...cache.keys()].slice(0, cache.size - CACHE_MAX + 5000).forEach((k) => cache.delete(k));
    metaTick.set(metaTick.get() + 1);
  }
  running = false;
};

/** Ask for the metadata of these files (folders are skipped); cached ones cost nothing. */
export const wantMeta = (list: Entry[]): void => {
  let added = false;
  for (const e of list) {
    if (e.is_dir || isVirtual(e.path)) continue;
    const k = key(e);
    if (cache.has(k)) continue;
    pending.delete(k); // re-added at the end: asked again means wanted now
    pending.set(k, e);
    added = true;
  }
  if (added && !running) void run();
};

// ── Folder sizes ────────────────────────────────────────────────────────────

export const sizeTick = new Signal(0);
const isWin = navigator.userAgent.includes('Windows');
const norm = (p: string): string => {
  const t = p.replace(/[\\/]+$/, '') || p;
  return isWin ? t.toLowerCase() : t;
};
/** null = being counted. */
const sizes = new Map<string, DirSize | null>();

/** A folder's counted size: undefined = not counted, null = counting. */
export const folderSize = (path: string): DirSize | null | undefined => sizes.get(norm(path));

let tickQueued = false;
const tick = (): void => {
  if (tickQueued) return;
  tickQueued = true;
  requestAnimationFrame(() => {
    tickQueued = false;
    sizeTick.set(sizeTick.get() + 1);
  });
};

const jobs: (number | null)[] = [null, null];
const counting: string[][] = [[], []];

/** Stop pane `which`'s count; folders not finished go back to "not counted". */
export const stopFolderSizes = (which: PaneId): void => {
  const id = jobs[which];
  if (id === null) return;
  jobs[which] = null;
  void api.dirSizeCancel(id);
  for (const k of counting[which]) if (sizes.get(k) === null) sizes.delete(k);
  counting[which] = [];
  tick();
};

/** Count the size of every subfolder shown in pane `which` (again, if already counted). */
export const countFolderSizes = (which: PaneId, onlyMissing = false): void => {
  stopFolderSizes(which);
  // Inside an archive there are no folders on disk to count.
  if (archiveOf(panes[which].cwd.get()) || isVirtual(panes[which].cwd.get())) return;
  const dirs = panes[which].entries.get().filter((e) => e.is_dir && (!onlyMissing || sizes.get(norm(e.path)) === undefined));
  if (!dirs.length) return;
  const id = Math.floor(Math.random() * 2 ** 31);
  jobs[which] = id;
  counting[which] = dirs.map((e) => norm(e.path));
  counting[which].forEach((k) => sizes.set(k, null));
  tick();
  void api
    .dirSizes(id, dirs.map((e) => e.path), (p, s) => {
      sizes.set(norm(p), s);
      tick();
    })
    .catch(() => {})
    .finally(() => {
      if (jobs[which] !== id) return;
      jobs[which] = null;
      // Folders that vanished or could not be read stay "not counted".
      for (const k of counting[which]) if (sizes.get(k) === null) sizes.delete(k);
      counting[which] = [];
      tick();
    });
};

/** Something changed inside `path`: its size and its parents' sizes are stale. */
export const dropFolderSizes = (path: string): void => {
  let k = norm(path);
  let changed = false;
  for (;;) {
    if (sizes.get(k)) changed = sizes.delete(k) || changed;
    const cut = Math.max(k.lastIndexOf('\\'), k.lastIndexOf('/'));
    if (cut <= 0) break;
    k = k.slice(0, cut);
    if (/^[a-z]:$/i.test(k)) break;
  }
  if (changed) tick();
};

/** Automatic folder sizes (Settings → Files): count on arrival, local drives only. */
export const initFolderSizes = (): void => {
  panes.forEach((p, i) => {
    let dir = '';
    p.cwd.sub(() => {
      if (p.cwd.get() !== dir) stopFolderSizes(i as PaneId);
    });
    p.entries.sub(() => {
      const here = p.cwd.get();
      const arrived = here !== dir;
      dir = here;
      if (!arrived || settings.get().folderSizes !== 'auto') return;
      void api
        .isRemote(here)
        .then((remote) => !remote && p.cwd.get() === here && countFolderSizes(i as PaneId, true))
        .catch(() => {});
    });
  });
};
