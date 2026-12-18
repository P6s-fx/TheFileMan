// Details columns, sorting by several keys and grouping (docs/02-FEATURES.md
// A11.2–A11.4). Pure functions over entries: the list decides what to draw.
import type { Entry } from './api';
import { formatDate, formatSize, parentOf } from './dom';
import { tagLabel, tagsOf } from './tagstate';
import { folderSize, metaOf } from './meta';
import { typeLabel } from './icons';
import { GIT_WORDS, gitMark } from './gitmark';
import type { ColKey, GroupKey, SortRule } from './store';

const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });

type Val = number | string | undefined;

export interface ColDef {
  label: string;
  /** Width in px (Name takes the rest). */
  w: number;
  right?: boolean;
  /** Kept longest when the pane is narrow (1 = last to go). */
  prio: number;
  /** Needs file metadata (read on demand). */
  meta?: boolean;
  text: (e: Entry) => string;
  val: (e: Entry) => Val;
}

const dur = (s: number): string => {
  const t = Math.round(s);
  const h = Math.floor(t / 3600);
  const m = Math.floor((t % 3600) / 60);
  const sec = String(t % 60).padStart(2, '0');
  return h ? `${h}:${String(m).padStart(2, '0')}:${sec}` : `${m}:${sec}`;
};

const folderBytes = (e: Entry): number | undefined => {
  const s = folderSize(e.path);
  return s ? s.bytes : undefined;
};

export const COLS: Record<ColKey, ColDef> = {
  name: { label: 'Name', w: 0, prio: 0, text: (e) => e.name, val: (e) => e.name },
  modified: { label: 'Date modified', w: 172, prio: 2, text: (e) => formatDate(e.modified), val: (e) => e.modified || undefined },
  type: { label: 'Type', w: 110, prio: 3, text: (e) => typeLabel(e.is_dir, e.ext), val: (e) => (e.is_dir ? '' : e.ext) },
  size: {
    label: 'Size',
    w: 84,
    right: true,
    prio: 1,
    text: (e) => {
      if (!e.is_dir) return formatSize(e.size);
      const s = folderSize(e.path);
      return s === null ? 'Counting…' : s ? formatSize(s.bytes) : '';
    },
    val: (e) => (e.is_dir ? folderBytes(e) : e.size),
  },
  created: { label: 'Date created', w: 172, prio: 4, text: (e) => (e.created ? formatDate(e.created) : ''), val: (e) => e.created || undefined },
  dims: {
    label: 'Dimensions',
    w: 112,
    prio: 4,
    meta: true,
    text: (e) => {
      const m = metaOf(e);
      return m?.w && m.h ? `${m.w} × ${m.h}` : '';
    },
    val: (e) => {
      const m = metaOf(e);
      return m?.w && m.h ? m.w * m.h : undefined;
    },
  },
  duration: { label: 'Duration', w: 84, right: true, prio: 4, meta: true, text: (e) => (metaOf(e)?.dur ? dur(metaOf(e)!.dur!) : ''), val: (e) => metaOf(e)?.dur },
  taken: { label: 'Date taken', w: 172, prio: 4, meta: true, text: (e) => (metaOf(e)?.taken ? formatDate(metaOf(e)!.taken!) : ''), val: (e) => metaOf(e)?.taken },
  author: { label: 'Authors / artist', w: 150, prio: 5, meta: true, text: (e) => metaOf(e)?.author ?? '', val: (e) => metaOf(e)?.author },
  title: { label: 'Title', w: 180, prio: 5, meta: true, text: (e) => metaOf(e)?.title ?? '', val: (e) => metaOf(e)?.title },
  album: { label: 'Album', w: 150, prio: 5, meta: true, text: (e) => metaOf(e)?.album ?? '', val: (e) => metaOf(e)?.album },
  camera: { label: 'Camera', w: 150, prio: 5, meta: true, text: (e) => metaOf(e)?.camera ?? '', val: (e) => metaOf(e)?.camera },
  tags: { label: 'Tags', w: 120, prio: 5, text: (e) => tagLabel(tagsOf(e.path)), val: (e) => tagsOf(e.path) || undefined },
  // The cell is drawn right-to-left so a long path keeps its end in view; the mark keeps the text itself left-to-right.
  git: { label: 'Git', w: 88, prio: 3, text: (e) => GIT_WORDS[gitMark(e.path)] ?? '', val: (e) => gitMark(e.path) || undefined },
  folder: { label: 'Folder', w: 240, prio: 4, text: (e) => '\u200e' + (parentOf(e.path) ?? '') + '\u200e', val: (e) => parentOf(e.path) ?? undefined },
};

/** Every column but Name, in menu order. */
export const COL_ORDER: ColKey[] = ['modified', 'type', 'size', 'created', 'folder', 'tags', 'dims', 'duration', 'taken', 'author', 'title', 'album', 'camera', 'git'];

/**
 * The chosen columns to show in `width` px. In a narrow pane Type, then Date
 * modified, step aside so Name and Size stay readable; any other column the
 * user chose stays, and the list scrolls sideways instead.
 */
export const fitColumns = (cols: ColKey[], width: number): ColKey[] => {
  const keep = [...cols];
  const total = (): number => keep.reduce((n, k) => n + COLS[k].w, NAME_MIN);
  for (const k of ['type', 'modified'] as ColKey[]) if (total() > width && keep.includes(k)) keep.splice(keep.indexOf(k), 1);
  return keep;
};

/** Narrowest Name column in Details. */
export const NAME_MIN = 200;

/** Width of Name plus `cols`: wider than the pane means sideways scrolling. */
export const columnsWidth = (cols: ColKey[]): number => cols.reduce((n, k) => n + COLS[k].w, NAME_MIN);

const cmpVal = (a: Val, b: Val): number => (typeof a === 'string' && typeof b === 'string' ? collator.compare(a, b) : (a as number) - (b as number));

/** Sort comparator for up to 3 rules. Unknown values go last whatever the direction; ties go by name. */
export const comparator = (rules: SortRule[]): ((a: Entry, b: Entry) => number) => {
  const rs = rules.length ? rules : [{ key: 'name' as ColKey, asc: true }];
  return (a, b) => {
    for (const r of rs) {
      const va = COLS[r.key].val(a);
      const vb = COLS[r.key].val(b);
      if (va === undefined || vb === undefined) {
        if (va !== vb) return va === undefined ? 1 : -1;
        continue;
      }
      const c = cmpVal(va, vb) * (r.asc ? 1 : -1);
      if (c) return c;
    }
    return collator.compare(a.name, b.name);
  };
};

/** True when sorting needs file metadata for the whole folder. */
export const needsMeta = (rules: SortRule[]): boolean => rules.some((r) => COLS[r.key].meta);

// ── Grouping ────────────────────────────────────────────────────────────────

export const GROUPS: [GroupKey, string][] = [
  ['none', 'None'],
  ['name', 'Name'],
  ['type', 'Type'],
  ['kind', 'Kind'],
  ['modified', 'Date modified'],
  ['size', 'Size'],
];

const KINDS: [string, string[]][] = [
  ['Pictures', ['png', 'jpg', 'jpeg', 'jfif', 'gif', 'webp', 'svg', 'bmp', 'ico', 'heic', 'heif', 'avif', 'tif', 'tiff', 'psd', 'ai', 'eps', 'raw', 'dng', 'cr2', 'cr3', 'nef', 'arw', 'orf', 'rw2', 'raf']],
  ['Videos', ['mp4', 'mov', 'mkv', 'avi', 'wmv', 'webm', 'm4v', 'mts', 'm2ts', '3gp', 'mpg', 'mpeg', 'flv']],
  ['Music', ['mp3', 'wav', 'flac', 'ogg', 'oga', 'opus', 'm4a', 'aac', 'wma', 'aiff', 'aif', 'mid', 'midi']],
  ['Documents', ['pdf', 'doc', 'docx', 'odt', 'rtf', 'txt', 'md', 'xls', 'xlsx', 'xlsm', 'csv', 'ods', 'ppt', 'pptx', 'odp', 'key', 'epub', 'pages', 'numbers']],
  ['Archives', ['zip', 'rar', '7z', 'tar', 'gz', 'tgz', 'bz2', 'xz', 'txz', 'zst', 'iso', 'cab']],
  ['Code', ['ts', 'tsx', 'js', 'jsx', 'mjs', 'rs', 'py', 'json', 'html', 'css', 'scss', 'java', 'kt', 'go', 'cs', 'php', 'rb', 'xml', 'yml', 'yaml', 'toml', 'c', 'cpp', 'h', 'hpp', 'sh', 'ps1', 'sql', 'swift', 'lua', 'vue', 'svelte']],
  ['Apps', ['exe', 'msi', 'bat', 'cmd', 'appimage', 'deb', 'rpm', 'apk', 'msix', 'lnk']],
];
const KIND_OF = new Map<string, number>();
KINDS.forEach(([, exts], i) => exts.forEach((x) => KIND_OF.set(x, i)));

export interface GroupOf {
  /** Groups sort by rank, then by label. */
  rank: number;
  label: string;
}

const day = 86_400_000;

export interface Grouper {
  of: (e: Entry) => GroupOf;
  /** 1 or -1: the order of labels within one rank (Name and Type groups follow their sort). */
  labelDir: number;
}

/** What puts an entry in its group, for `key` and the current sort. */
export const grouper = (key: GroupKey, rules: SortRule[]): Grouper | null => {
  const of = groupFn(key, rules);
  if (!of) return null;
  const lead = rules[0];
  const labelDir = (key === 'name' && lead?.key === 'name') || (key === 'type' && lead?.key === 'type') ? (lead.asc ? 1 : -1) : 1;
  return { of, labelDir };
};

const groupFn = (key: GroupKey, rules: SortRule[]): ((e: Entry) => GroupOf) | null => {
  if (key === 'none') return null;
  // Groups follow the sort when it sorts by the grouping key (folders always first).
  const lead = rules[0];
  const flip = (k: ColKey, naturalAsc: boolean): number => (lead?.key === k && lead.asc !== naturalAsc ? -1 : 1);
  if (key === 'name') {
    const f = flip('name', true);
    return (e) => {
      const c = e.name.charAt(0).toLocaleUpperCase();
      const letter = /\p{L}/u.test(c);
      return { rank: (letter ? 1 : 0) * f, label: letter ? c : '#' };
    };
  }
  if (key === 'type') return (e) => (e.is_dir ? { rank: -1, label: 'Folders' } : { rank: 0, label: typeLabel(false, e.ext) });
  if (key === 'kind') return (e) => (e.is_dir ? { rank: -1, label: 'Folders' } : { rank: KIND_OF.get(e.ext) ?? KINDS.length, label: KINDS[KIND_OF.get(e.ext) ?? -1]?.[0] ?? 'Other' });
  if (key === 'modified') {
    const f = flip('modified', false);
    const now = new Date();
    const today = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
    const dow = (now.getDay() + 6) % 7; // Monday = 0
    const week = today - dow * day;
    const month = new Date(now.getFullYear(), now.getMonth(), 1).getTime();
    const lastMonth = new Date(now.getFullYear(), now.getMonth() - 1, 1).getTime();
    const year = new Date(now.getFullYear(), 0, 1).getTime();
    const B: [number, string][] = [
      [today, 'Today'],
      [today - day, 'Yesterday'],
      [week, 'Earlier this week'],
      [week - 7 * day, 'Last week'],
      [month, 'Earlier this month'],
      [lastMonth, 'Last month'],
      [year, 'Earlier this year'],
    ];
    return (e) => {
      const i = B.findIndex(([t]) => e.modified >= t);
      return i < 0 ? { rank: 7 * f, label: 'A long time ago' } : { rank: i * f, label: B[i][1] };
    };
  }
  // Size: largest first unless sorted by size ascending; folders first.
  const f = flip('size', false);
  const B: [number, string][] = [
    [2 ** 30, 'Huge (over 1 GB)'],
    [128 * 2 ** 20, 'Large (128 MB – 1 GB)'],
    [2 ** 20, 'Medium (1 – 128 MB)'],
    [16 * 2 ** 10, 'Small (16 KB – 1 MB)'],
    [1, 'Tiny (under 16 KB)'],
  ];
  return (e) => {
    if (e.is_dir) return { rank: -100, label: 'Folders' };
    const i = B.findIndex(([t]) => e.size >= t);
    return i < 0 ? { rank: 5 * f, label: 'Empty' } : { rank: i * f, label: B[i][1] };
  };
};
