// IPC for the Phase 15 tools (docs/02-FEATURES.md A14). Kept out of api.ts so
// the start-up bundle does not carry it; every module here loads on first use.
import { invoke } from '@tauri-apps/api/core';
import type { GitHere } from './gitmark';

export interface GitChange {
  path: string;
  code: string;
  staged: boolean;
}

export interface DuRow {
  name: string;
  path: string;
  size: number;
  is_dir: boolean;
  files: number;
  mtime: number;
}
export interface DuLevel {
  path: string;
  size: number;
  files: number;
  rows: DuRow[];
}

export interface DupeGroup {
  size: number;
  files: { path: string; mtime: number }[];
}
export interface Dupes {
  groups: DupeGroup[];
  waste: number;
  scanned: number;
  more: boolean;
}

export interface SyncLine {
  op: 'copy' | 'replace' | 'recycle' | 'skip';
  rel: string;
  to_right: boolean;
  is_dir: boolean;
  size: number;
  why: string;
}
export interface SyncPlan {
  id: number;
  left: string;
  right: string;
  lines: SyncLine[];
  same: number;
}
export interface SyncOptions {
  direction: 'right' | 'left' | 'both';
  mirror: boolean;
  content: boolean;
}

export interface Rule {
  query: string;
  action: 'move' | 'rename' | 'recycle';
  target: string;
}
export interface RulesPlan {
  id: number;
  dir: string;
  lines: { rule: number; action: string; from: string; to: string }[];
  looked_at: number;
}

export interface Action {
  id: string;
  name: string;
  program: string;
  args: string;
  toolbar: boolean;
}

export const tools = {
  gitHere: (dir: string, fresh = false) => invoke<GitHere | null>('git_here', { dir, fresh }),
  gitChanges: (dir: string) => invoke<GitChange[]>('git_changes', { dir }),
  gitCommit: (dir: string, message: string, files: string[]) => invoke<string>('git_commit', { dir, message, files }),
  gitRemote: (dir: string, op: 'pull' | 'push' | 'fetch') => invoke<number>('git_remote', { dir, op }),
  gitHeadCopy: (path: string) => invoke<string>('git_head_copy', { path }),
  duScan: (dir: string) => invoke<number>('du_scan', { dir }),
  duLevel: (scan: number, path: string) => invoke<DuLevel>('du_level', { scan, path }),
  duForget: (scan: number, path: string) => invoke<void>('du_forget', { scan, path }),
  dupesFind: (dir: string, minSize: number) => invoke<number>('dupes_find', { dir, minSize }),
  syncPlan: (left: string, right: string, options: SyncOptions) => invoke<number>('sync_plan', { left, right, options }),
  syncRun: (id: number, skip: number[]) => invoke<number>('sync_run', { id, skip }),
  rulesPlan: (dir: string, deep: boolean, rules: Rule[]) => invoke<RulesPlan>('rules_plan', { dir, deep, rules }),
  rulesApply: (id: number, skip: number[]) => invoke<{ done: number; failed: string[] }>('rules_apply', { id, skip }),
  actionsGet: () => invoke<Action[]>('actions_get'),
  actionsSet: (list: Action[]) => invoke<Action[]>('actions_set', { list }),
  actionRun: (id: string, paths: string[], folder: string) => invoke<string>('action_run', { id, paths, folder }),
  expandPath: (text: string) => invoke<string>('expand_path', { text }),
};
