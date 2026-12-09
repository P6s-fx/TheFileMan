// Recent files (Ctrl+P): paths opened from P6, newest first. Local only.
import { settings } from './store';

const KEY = 'p6.recent.v1';
const MAX = 50;
const WIN = navigator.userAgent.includes('Windows');

export const recentFiles = (): string[] => {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? '[]') as unknown;
    return Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : [];
  } catch {
    return [];
  }
};

export const addRecent = (path: string): void => {
  if (!settings.get().recentFiles) return;
  // Windows paths are case-insensitive; Linux paths are not.
  const fold = (p: string): string => (WIN ? p.toLowerCase() : p);
  const k = fold(path);
  const list = [path, ...recentFiles().filter((p) => fold(p) !== k)].slice(0, MAX);
  localStorage.setItem(KEY, JSON.stringify(list));
};

export const dropRecent = (path: string): void =>
  localStorage.setItem(KEY, JSON.stringify(recentFiles().filter((p) => p !== path)));

export const clearRecent = (): void => localStorage.removeItem(KEY);
