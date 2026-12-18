// Which files the built-in viewer can show (docs/02-FEATURES.md A8), and how
// a file opens (A3.1, configurable in Settings → Opening files).
export const IMAGE = ['png', 'jpg', 'jpeg', 'jfif', 'gif', 'webp', 'bmp', 'ico', 'svg', 'avif'];
export const AUDIO = ['mp3', 'wav', 'ogg', 'oga', 'opus', 'flac', 'm4a', 'aac'];
export const VIDEO = ['mp4', 'm4v', 'mov', 'webm', 'mkv', 'ogv'];
export const SHEET = ['xlsx', 'xlsm', 'xls', 'ods'];
export const DOC = ['docx', 'odt', 'pptx', 'odp'];
export const TABLE_TEXT = ['csv', 'tsv'];
export const ARCHIVE = /\.(zip|7z|rar|tar|tgz|tbz2?|txz|tzst|gz|bz2|xz|zst|jar|apk|nupkg|cbz|cbr|cb7|cbt|iso)$|\.(zip|7z)\.001$/i;
export const FONT = ['ttf', 'otf', 'woff', 'woff2', 'ttc'];
export const CERT = ['cer', 'crt', 'pem', 'der'];
export const PROGRAM = ['exe', 'dll', 'sys', 'ocx', 'cpl', 'scr'];

/** Plain-text formats shown as text (code, config, logs, notes). */
export const TEXT = [
  'txt', 'md', 'markdown', 'log', 'json', 'jsonc', 'xml', 'yaml', 'yml', 'toml', 'ini', 'cfg', 'conf', 'env.example',
  'html', 'htm', 'css', 'scss', 'less', 'js', 'mjs', 'cjs', 'ts', 'tsx', 'jsx', 'vue', 'svelte',
  'py', 'rs', 'go', 'java', 'kt', 'c', 'h', 'cpp', 'hpp', 'cc', 'cs', 'php', 'rb', 'swift', 'dart', 'lua', 'r', 'sql',
  'sh', 'bash', 'zsh', 'ps1', 'psm1', 'bat', 'cmd', 'gitignore', 'gitattributes', 'editorconfig', 'dockerfile',
  'srt', 'vtt', 'rtf', 'tex', 'bib', 'properties', 'gradle', 'lock',
];

export const extOf = (name: string): string => {
  const i = name.lastIndexOf('.');
  return i > 0 ? name.slice(i + 1).toLowerCase() : name.startsWith('.') ? name.slice(1).toLowerCase() : '';
};

/** Viewer renderer for a file name, or null when P6 cannot show it.
 * Programs, fonts, certificates and mail can be previewed, but `forOpen`
 * leaves them out: double-clicking those still opens them in their app. */
export const viewKind = (name: string, windows: boolean, forOpen = false): string | null => {
  const x = extOf(name);
  if (!forOpen) {
    if (FONT.includes(x)) return 'font';
    if (CERT.includes(x)) return 'cert';
    if (PROGRAM.includes(x)) return 'program';
    if (x === 'eml') return 'mail';
  }
  if (x === 'md' || x === 'markdown') return 'markdown';
  if (IMAGE.includes(x)) return 'image';
  if (x === 'pdf') return windows ? 'pdf' : 'doc';
  if (AUDIO.includes(x)) return 'audio';
  if (VIDEO.includes(x)) return 'video';
  if (SHEET.includes(x)) return 'sheet';
  if (DOC.includes(x)) return 'doc';
  if (TABLE_TEXT.includes(x)) return 'csv';
  if (ARCHIVE.test(name)) return 'archive';
  if (TEXT.includes(x) || /^(readme|license|licence|changelog|makefile|dockerfile)$/i.test(name)) return 'text';
  return null;
};

export type OpenHow = 'viewer' | 'system' | 'ask';
