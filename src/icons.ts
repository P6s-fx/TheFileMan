// Minimal line icons (16px grid, stroke = currentColor). Static markup only.
const P: Record<string, string> = {
  folder: '<path d="M1.5 4.5v8a1 1 0 0 0 1 1h11a1 1 0 0 0 1-1v-6.5a1 1 0 0 0-1-1H8L6.5 3.5h-4a1 1 0 0 0-1 1z"/>',
  file: '<path d="M4 1.5h5l3.5 3.5v9a.5.5 0 0 1-.5.5H4a.5.5 0 0 1-.5-.5V2a.5.5 0 0 1 .5-.5z"/><path d="M9 1.5V5h3.5"/>',
  drive: '<rect x="1.5" y="5" width="13" height="6" rx="1"/><path d="M11.5 8h.01"/>',
  server: '<rect x="2" y="2.5" width="12" height="4.5" rx="1"/><rect x="2" y="9" width="12" height="4.5" rx="1"/><path d="M4.5 4.75h.01M4.5 11.25h.01"/>',
  phone: '<rect x="4.5" y="1.5" width="7" height="13" rx="1.2"/><path d="M7.25 12.25h1.5"/>',
  home: '<path d="M2 7.5 8 2.5l6 5"/><path d="M3.5 6.5v7h9v-7"/>',
  chevron: '<path d="m6 3.5 4.5 4.5L6 12.5"/>',
  pin: '<path d="M6 1.5h4M6.5 1.5v4L4 8.5h8L9.5 5.5v-4M8 8.5v6"/>',
  back: '<path d="M13 8H3M7.5 3.5 3 8l4.5 4.5"/>',
  forward: '<path d="M3 8h10M8.5 3.5 13 8l-4.5 4.5"/>',
  up: '<path d="M8 13V3M3.5 7.5 8 3l4.5 4.5"/>',
  refresh: '<path d="M13.5 8A5.5 5.5 0 1 1 11.9 4.1"/><path d="M12.5 1.5v3h-3"/>',
  settings:
    // A gear (8 teeth), not a sun: the old rays read as brightness.
    '<path d="M6.49 3.34L6.74 1.52L9.26 1.52L9.51 3.34L10.22 3.63L11.69 2.53L13.47 4.31L12.37 5.78L12.66 6.49L14.48 6.74L14.48 9.26L12.66 9.51L12.37 10.22L13.47 11.69L11.69 13.47L10.22 12.37L9.51 12.66L9.26 14.48L6.74 14.48L6.49 12.66L5.78 12.37L4.31 13.47L2.53 11.69L3.63 10.22L3.34 9.51L1.52 9.26L1.52 6.74L3.34 6.49L3.63 5.78L2.53 4.31L4.31 2.53L5.78 3.63Z" stroke-linejoin="round"/><circle cx="8" cy="8" r="2.1"/>',
  terminal: '<rect x="1.5" y="2.5" width="13" height="11" rx="1"/><path d="m4.5 6 2 2-2 2M8 10.5h3.5"/>',
  panel: '<rect x="1.5" y="2.5" width="13" height="11" rx="1"/><path d="M10 2.5v11"/>',
  search: '<circle cx="7" cy="7" r="4.5"/><path d="m10.5 10.5 3.5 3.5"/>',
  smart: '<path d="M1.5 4.5v8a1 1 0 0 0 1 1h5M1.5 4.5V3.5a1 1 0 0 1 1-1h3l1.5 1.5h6a1 1 0 0 1 1 1v2"/><circle cx="11" cy="11" r="2.5"/><path d="m12.8 12.8 1.7 1.7"/>',
  index: '<ellipse cx="8" cy="3.5" rx="5.5" ry="2"/><path d="M2.5 3.5v9c0 1.1 2.5 2 5.5 2s5.5-.9 5.5-2v-9M2.5 8c0 1.1 2.5 2 5.5 2s5.5-.9 5.5-2"/>',
  chat: '<path d="M2 3.5a1 1 0 0 1 1-1h10a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1H6l-3 2.5v-2.5H3a1 1 0 0 1-1-1z"/>',
  newfolder: '<path d="M1.5 4.5v8a1 1 0 0 0 1 1h11a1 1 0 0 0 1-1v-6.5a1 1 0 0 0-1-1H8L6.5 3.5h-4a1 1 0 0 0-1 1z"/><path d="M8 7.5v4M6 9.5h4"/>',
  copy: '<rect x="5" y="5" width="9" height="9" rx="1"/><path d="M11 5V3a1 1 0 0 0-1-1H3a1 1 0 0 0-1 1v7a1 1 0 0 0 1 1h2"/>',
  close: '<path d="m4 4 8 8M12 4l-8 8"/>',
  down: '<path d="m3.5 6 4.5 4.5L12.5 6"/>',
  // Bullets on the left so it reads as "list view", not a hamburger menu.
  'v-details': '<path d="M5.5 3.5h9M5.5 8h9M5.5 12.5h9"/><circle cx="2.5" cy="3.5" r=".6"/><circle cx="2.5" cy="8" r=".6"/><circle cx="2.5" cy="12.5" r=".6"/>',
  // Hide a bottom panel (not ✕, which on a terminal tab ends the shell).
  'panel-down': '<rect x="1.5" y="2.5" width="13" height="11" rx="1"/><path d="M1.5 9.5h13M6 5.5l2 2 2-2"/>',
  // Copy path: a folder path, distinct from Copy (Ctrl+C).
  'copy-path': '<path d="M2 13 6 3M7 13l4-10"/><path d="M11.5 13h3"/>',
  'v-tiles': '<rect x="1.5" y="2" width="4" height="4" rx=".5"/><path d="M7.5 3h7M7.5 5h4"/><rect x="1.5" y="10" width="4" height="4" rx=".5"/><path d="M7.5 11h7M7.5 13h4"/>',
  'v-icons': '<rect x="1.5" y="1.5" width="5.5" height="5.5" rx=".8"/><rect x="9" y="1.5" width="5.5" height="5.5" rx=".8"/><rect x="1.5" y="9" width="5.5" height="5.5" rx=".8"/><rect x="9" y="9" width="5.5" height="5.5" rx=".8"/>',
  'v-photos': '<rect x="1.5" y="2.5" width="13" height="11" rx="1"/><circle cx="5.5" cy="6" r="1.2"/><path d="M2 12l4-4 3 3 2-2 3.5 3.5"/>',
  plus: '<path d="M8 3v10M3 8h10"/>',
  'win-min': '<path d="M3.5 8h9"/>',
  'win-max': '<rect x="3.5" y="3.5" width="9" height="9" rx="1"/>',
  'win-restore': '<rect x="3.5" y="5.5" width="7" height="7" rx="1"/><path d="M5.5 5.5v-1a1 1 0 0 1 1-1h5a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1h-1"/>',
  code: '<path d="m5.5 4.5-4 3.5 4 3.5M10.5 4.5l4 3.5-4 3.5"/>',
  window: '<rect x="1.5" y="2.5" width="13" height="11" rx="1"/><path d="M1.5 5.5h13"/>',
  dual: '<rect x="1.5" y="2.5" width="13" height="11" rx="1"/><path d="M8 2.5v11"/>',
};

const cache = new Map<string, SVGSVGElement>();

export const icon = (name: keyof typeof P | string, cls = ''): SVGSVGElement => {
  let tpl = cache.get(name);
  if (!tpl) {
    tpl = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    tpl.setAttribute('viewBox', '0 0 16 16');
    tpl.setAttribute('fill', 'none');
    tpl.setAttribute('stroke', 'currentColor');
    tpl.setAttribute('stroke-width', '1.2');
    tpl.setAttribute('stroke-linecap', 'round');
    tpl.setAttribute('stroke-linejoin', 'round');
    tpl.setAttribute('aria-hidden', 'true');
    tpl.innerHTML = P[name] ?? P.file; // static, trusted markup
    cache.set(name, tpl);
  }
  const el = tpl.cloneNode(true) as SVGSVGElement;
  el.setAttribute('class', `ic i-${name} ${cls}`.trim());
  return el;
};

/** Colour group for a file extension (drives the small type tint). */
export const fileKind = (ext: string): string => {
  if (ext === 'pdf') return 'k-pdf';
  if (['doc', 'docx', 'odt', 'rtf', 'txt', 'md'].includes(ext)) return 'k-doc';
  if (['xls', 'xlsx', 'xlsm', 'csv', 'ods'].includes(ext)) return 'k-sheet';
  if (['ppt', 'pptx', 'odp', 'key'].includes(ext)) return 'k-slide';
  if (['png', 'jpg', 'jpeg', 'gif', 'webp', 'svg', 'bmp', 'ico', 'ai', 'psd', 'eps'].includes(ext)) return 'k-img';
  if (['zip', 'rar', '7z', 'tar', 'gz', 'tgz', 'bz2', 'xz', 'txz'].includes(ext)) return 'k-zip';
  if (['mp4', 'mov', 'mkv', 'avi', 'webm', 'mp3', 'wav', 'flac', 'ogg', 'm4a', 'aac'].includes(ext)) return 'k-media';
  if (['exe', 'msi', 'bat', 'ps1', 'sh'].includes(ext)) return 'k-exec';
  if (['ts', 'js', 'rs', 'py', 'json', 'html', 'css', 'java', 'go', 'cs', 'php', 'xml', 'yml', 'yaml'].includes(ext))
    return 'k-code';
  return 'k-other';
};

export const typeLabel = (isDir: boolean, ext: string): string =>
  isDir ? 'Folder' : ext ? `${ext.toUpperCase()} file` : 'File';
