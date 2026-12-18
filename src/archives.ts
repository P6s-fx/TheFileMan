// Archives as folders (docs/02-FEATURES.md A13.1–A13.3). A folder inside an
// archive has an ordinary-looking path (…\photos.zip\2024). Rust reports which
// archive a listed folder belongs to; this module remembers those archives so
// the UI knows which paths are inside one.
import { ARCHIVE } from './filetypes';

const isWin = navigator.userAgent.includes('Windows');
const key = (p: string): string => (isWin ? p.toLowerCase() : p);
const sep = isWin ? '\\' : '/';

/** Archive files that have been opened as folders. */
const roots = new Set<string>();

export const noteArchive = (root: string): void => void roots.add(key(root));

/** The archive file a path is in (or is), else null. */
export const archiveOf = (path: string): string | null => {
  const k = key(path);
  for (const r of roots) if (k === r || k.startsWith(r + sep)) return path.slice(0, r.length);
  return null;
};

/** True for a path inside an archive (not the archive file itself). */
export const insideArchive = (path: string): boolean => {
  const a = archiveOf(path);
  return !!a && a.length < path.length;
};

export const isArchiveName = (name: string): boolean => ARCHIVE.test(name);

/** ZIPs (and ZIP-based formats) can be changed in place; the rest are read-only. */
export const canChange = (archive: string): boolean => /\.(zip|cbz|jar|apk|nupkg)$/i.test(archive);
