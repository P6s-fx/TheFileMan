// Git state as the file list sees it (docs/02-FEATURES.md A14.1): a letter
// per item and the repository of each pane. Filled by the lazy gitstate.ts
// after every listing; this part is only the lookup the Git column needs.
import { panes, Signal, type PaneId } from './store';

export interface GitHere {
  root: string;
  branch: string;
  upstream: string | null;
  ahead: number;
  behind: number;
  changed: number;
  /** Name in this folder → state letter ("" = this folder itself). */
  states: Record<string, string>;
}

const key = (p: string): string => p.replace(/\\/g, '/').toLowerCase();
const marks = new Map<string, string>();
/** Each pane's repository, or null outside one. */
export const gitOf: [GitHere | null, GitHere | null] = [null, null];
export const gitTick = new Signal(0);

export const GIT_WORDS: Record<string, string> = { M: 'Modified', A: 'Added', D: 'Deleted', R: 'Renamed', '?': 'Untracked', '!': 'Ignored', U: 'Conflict' };
export const gitMark = (path: string): string => marks.get(key(path)) ?? '';

/** Replace one pane's marks (gitstate.ts). */
export const setGit = (pane: PaneId, dir: string, g: GitHere | null): void => {
  const pre = key(dir).replace(/\/$/, '') + '/';
  for (const k of [...marks.keys()]) if (k.startsWith(pre) && !k.slice(pre.length).includes('/')) marks.delete(k);
  gitOf[pane] = g;
  if (g) for (const [name, c] of Object.entries(g.states)) if (name) marks.set(pre + name.toLowerCase(), c);
  gitTick.set(gitTick.get() + 1);
};

/** Ask for each pane's Git state after it lists a folder (nothing loads until then). */
export const watchGit = (): void => {
  for (const i of [0, 1] as PaneId[]) panes[i].entries.sub(() => void import('./gitstate').then((m) => m.refresh(i)));
};
