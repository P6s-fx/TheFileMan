// Minimal line icons (16px grid, stroke = currentColor). Static markup only.
const P: Record<string, string> = {
  folder: '<path d="M1.5 4.5v8a1 1 0 0 0 1 1h11a1 1 0 0 0 1-1v-6.5a1 1 0 0 0-1-1H8L6.5 3.5h-4a1 1 0 0 0-1 1z"/>',
  file: '<path d="M4 1.5h5l3.5 3.5v9a.5.5 0 0 1-.5.5H4a.5.5 0 0 1-.5-.5V2a.5.5 0 0 1 .5-.5z"/><path d="M9 1.5V5h3.5"/>',
  drive: '<rect x="1.5" y="5" width="13" height="6" rx="1"/><path d="M11.5 8h.01"/>',
  home: '<path d="M2 7.5 8 2.5l6 5"/><path d="M3.5 6.5v7h9v-7"/>',
  chevron: '<path d="m6 3.5 4.5 4.5L6 12.5"/>',
  pin: '<path d="M6 1.5h4M6.5 1.5v4L4 8.5h8L9.5 5.5v-4M8 8.5v6"/>',
  back: '<path d="M13 8H3M7.5 3.5 3 8l4.5 4.5"/>',
  forward: '<path d="M3 8h10M8.5 3.5 13 8l-4.5 4.5"/>',
  up: '<path d="M8 13V3M3.5 7.5 8 3l4.5 4.5"/>',
  refresh: '<path d="M13.5 8A5.5 5.5 0 1 1 11.9 4.1"/><path d="M12.5 1.5v3h-3"/>',
  settings:
    '<circle cx="8" cy="8" r="2"/><path d="M8 1.5v2M8 12.5v2M1.5 8h2M12.5 8h2M3.4 3.4l1.4 1.4M11.2 11.2l1.4 1.4M3.4 12.6l1.4-1.4M11.2 4.8l1.4-1.4"/>',
  terminal: '<rect x="1.5" y="2.5" width="13" height="11" rx="1"/><path d="m4.5 6 2 2-2 2M8 10.5h3.5"/>',
  panel: '<rect x="1.5" y="2.5" width="13" height="11" rx="1"/><path d="M10 2.5v11"/>',
  search: '<circle cx="7" cy="7" r="4.5"/><path d="m10.5 10.5 3.5 3.5"/>',
  index: '<ellipse cx="8" cy="3.5" rx="5.5" ry="2"/><path d="M2.5 3.5v9c0 1.1 2.5 2 5.5 2s5.5-.9 5.5-2v-9M2.5 8c0 1.1 2.5 2 5.5 2s5.5-.9 5.5-2"/>',
  chat: '<path d="M2 3.5a1 1 0 0 1 1-1h10a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1H6l-3 2.5v-2.5H3a1 1 0 0 1-1-1z"/>',
  newfolder: '<path d="M1.5 4.5v8a1 1 0 0 0 1 1h11a1 1 0 0 0 1-1v-6.5a1 1 0 0 0-1-1H8L6.5 3.5h-4a1 1 0 0 0-1 1z"/><path d="M8 7.5v4M6 9.5h4"/>',
  copy: '<rect x="5" y="5" width="9" height="9" rx="1"/><path d="M11 5V3a1 1 0 0 0-1-1H3a1 1 0 0 0-1 1v7a1 1 0 0 0 1 1h2"/>',
  close: '<path d="m4 4 8 8M12 4l-8 8"/>',
  down: '<path d="m3.5 6 4.5 4.5L12.5 6"/>',
  'v-details': '<path d="M2 3.5h12M2 8h12M2 12.5h12"/>',
  'v-tiles': '<rect x="1.5" y="2" width="4" height="4" rx=".5"/><path d="M7.5 3h7M7.5 5h4"/><rect x="1.5" y="10" width="4" height="4" rx=".5"/><path d="M7.5 11h7M7.5 13h4"/>',
  'v-icons': '<rect x="1.5" y="1.5" width="5.5" height="5.5" rx=".8"/><rect x="9" y="1.5" width="5.5" height="5.5" rx=".8"/><rect x="1.5" y="9" width="5.5" height="5.5" rx=".8"/><rect x="9" y="9" width="5.5" height="5.5" rx=".8"/>',
  plus: '<path d="M8 3v10M3 8h10"/>',
  'win-min': '<path d="M3.5 8h9"/>',
  'win-max': '<rect x="3.5" y="3.5" width="9" height="9" rx="1"/>',
  'win-restore': '<rect x="3.5" y="5.5" width="7" height="7" rx="1"/><path d="M5.5 5.5v-1a1 1 0 0 1 1-1h5a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1h-1"/>',
  code: '<path d="m5.5 4.5-4 3.5 4 3.5M10.5 4.5l4 3.5-4 3.5"/>',
  window: '<rect x="1.5" y="2.5" width="13" height="11" rx="1"/><path d="M1.5 5.5h13"/>',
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
