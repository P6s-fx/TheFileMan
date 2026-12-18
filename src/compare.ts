// Compare panes (dual pane): marks items missing on the other side, newer,
// older or different, and selects what is missing or newer. Loaded on first use.
import type { Entry } from './api';
import { toast } from './dialogs';
import { samePath } from './dom';
import { isDual, toggleDual } from './dual';
import { listOf, type Mark } from './list';
import { panes, settings, type PaneId } from './store';

const isWindowsUA = navigator.userAgent.includes('Windows');

let comparing = false;

const nameKey = (n: string): string => (isWindowsUA ? n.toLowerCase() : n);

/** File times differ by up to 2 s across file systems (FAT, network shares). */
const SAME_TIME_MS = 2000;

/** Marks for `list` against `other`: missing there, newer, older, or different. */
const marksFor = (list: Entry[], other: Entry[]): Map<string, Mark> => {
  const byName = new Map(other.map((e) => [nameKey(e.name), e]));
  const out = new Map<string, Mark>();
  for (const e of list) {
    const o = byName.get(nameKey(e.name));
    if (!o) out.set(e.path, 'only');
    else if (e.is_dir !== o.is_dir) out.set(e.path, 'diff');
    else if (e.is_dir) continue; // folders: only whether they exist
    else if (e.modified - o.modified > SAME_TIME_MS) out.set(e.path, 'newer');
    else if (o.modified - e.modified > SAME_TIME_MS) out.set(e.path, 'older');
    else if (e.size !== o.size) out.set(e.path, 'diff');
  }
  return out;
};

const count = (m: Map<string, Mark>, k: Mark): number => [...m.values()].filter((v) => v === k).length;

const paintMarks = (): Array<Map<string, Mark>> => {
  const [a, b] = [panes[0].entries.get(), panes[1].entries.get()];
  const marks = [marksFor(a, b), marksFor(b, a)];
  marks.forEach((m, i) => listOf(i as PaneId)?.setMarks(m));
  return marks;
};

const stopCompare = (say = true): void => {
  comparing = false;
  for (const i of [0, 1] as PaneId[]) listOf(i)?.setMarks(null);
  if (say) toast('Compare ended');
};

/**
 * Compare the two folders by name: items missing on the other side, newer,
 * older or a different size are marked, and what is missing or newer is
 * selected, so Alt+F5 copies just that across.
 */
export const comparePanes = async (): Promise<void> => {
  if (comparing) return stopCompare();
  if (!isDual()) await toggleDual();
  if (samePath(panes[0].cwd.get(), panes[1].cwd.get())) return toast('Both panes show the same folder');
  comparing = true;
  const marks = paintMarks();
  marks.forEach((m, i) => {
    const pick = [...m].filter(([, k]) => k === 'only' || k === 'newer').map(([p]) => p);
    panes[i].selection.set(new Set(pick));
  });
  const side = (i: number): string => {
    const m = marks[i];
    const parts = [
      [count(m, 'only'), 'only here'],
      [count(m, 'newer'), 'newer'],
      [count(m, 'diff'), 'different'],
    ].filter(([n]) => n) as [number, string][];
    return parts.length ? parts.map(([n, t]) => `${n} ${t}`).join(', ') : 'nothing extra';
  };
  const names = settings.get().dualStacked ? ['Top', 'Bottom'] : ['Left', 'Right'];
  const same = marks.every((m) => m.size === 0);
  toast(
    same
      ? 'The two folders have the same files'
      : `${names[0]}: ${side(0)}. ${names[1]}: ${side(1)}. What is missing or newer is selected: Alt+F5 copies it across.`,
    same ? 'ok' : 'info',
    same ? 3500 : 9000,
  );
};

// A compare is about the two folders shown: new folders end it, changes update it.
for (const p of panes) {
  p.cwd.sub(() => comparing && stopCompare(false));
  p.entries.sub(() => comparing && void paintMarks());
}
