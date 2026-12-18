// Smart folders (docs/02-FEATURES.md A12.4): saved searches that open like a
// folder. A smart folder's path is virtual: p6://smart/<id>. Tags have built-in
// ones: p6://smart/tag-<n>.
import { api, type Entry } from './api';
import { TAG_COLORS, tagNames } from './tagstate';
import { Signal } from './store';

export interface Smart {
  id: string;
  name: string;
  query: string;
  /** Limit to this folder (and below), or search every indexed folder. */
  scope: string | null;
}

const KEY = 'p6.smart.v1';
export const SMART_PREFIX = 'p6://smart/';
export const isSmart = (path: string): boolean => path.startsWith(SMART_PREFIX);
export const smartPath = (id: string): string => SMART_PREFIX + id;

const read = (): Smart[] => {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? '[]');
    return Array.isArray(v) ? v.filter((s) => s && typeof s.id === 'string' && typeof s.query === 'string') : [];
  } catch {
    return [];
  }
};
export const smartList = new Signal<Smart[]>(read());
const write = (list: Smart[]): void => {
  localStorage.setItem(KEY, JSON.stringify(list));
  smartList.set(list);
};

export const addSmart = (name: string, query: string, scope: string | null): Smart => {
  const s: Smart = { id: Date.now().toString(36), name: name.trim() || query, query, scope };
  write([...smartList.get(), s]);
  return s;
};
export const updateSmart = (id: string, patch: Partial<Smart>): void => write(smartList.get().map((s) => (s.id === id ? { ...s, ...patch } : s)));
export const removeSmart = (id: string): void => write(smartList.get().filter((s) => s.id !== id));

/** The saved search behind a smart path (tag folders included). */
export const smartOf = (path: string): Smart | null => {
  const id = path.slice(SMART_PREFIX.length);
  const t = /^tag-([0-7])$/.exec(id);
  if (t) {
    const n = Number(t[1]);
    return { id, name: tagNames[n], query: `tag:${TAG_COLORS[n]}`, scope: null };
  }
  return smartList.get().find((s) => s.id === id) ?? null;
};

/** The items of a smart folder. */
export const smartEntries = async (path: string): Promise<Entry[]> => {
  const s = smartOf(path);
  if (!s) throw new Error('This smart folder no longer exists.');
  return api.smartList(s.query, s.scope);
};
