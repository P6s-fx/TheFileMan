// Tiny DOM helpers. Text is always set with textContent (never innerHTML) so
// file names, search results and AI text can never inject markup (05-SECURITY S7).

type Attrs = Record<string, string | number | boolean | undefined | null>;
type Child = Node | string | null | undefined | false;

export const h = <K extends keyof HTMLElementTagNameMap>(
  tag: K,
  attrs: Attrs = {},
  ...children: Child[]
): HTMLElementTagNameMap[K] => {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v === undefined || v === null || v === false) continue;
    if (k === 'class') el.className = String(v);
    else if (k === 'text') el.textContent = String(v);
    else el.setAttribute(k, v === true ? '' : String(v));
  }
  for (const c of children) {
    if (c === null || c === undefined || c === false) continue;
    el.append(typeof c === 'string' ? document.createTextNode(c) : c);
  }
  return el;
};

export const clear = (el: Element): void => {
  while (el.firstChild) el.removeChild(el.firstChild);
};

export const on = <K extends keyof HTMLElementEventMap>(
  el: EventTarget,
  type: K,
  fn: (e: HTMLElementEventMap[K]) => void,
  opts?: AddEventListenerOptions,
): void => el.addEventListener(type, fn as EventListener, opts);

export const formatSize = (bytes: number): string => {
  if (bytes < 1024) return `${bytes} B`;
  const units = ['KB', 'MB', 'GB', 'TB'];
  let v = bytes / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v < 10 ? v.toFixed(1) : Math.round(v)} ${units[i]}`;
};

const dateFmt = new Intl.DateTimeFormat(undefined, {
  year: 'numeric',
  month: 'short',
  day: '2-digit',
  hour: '2-digit',
  minute: '2-digit',
});
export const formatDate = (ms: number): string => (ms > 0 ? dateFmt.format(ms) : '');

export const sep = (path: string): string => (path.includes('\\') && !VROOT.test(path) ? '\\' : '/');

// Remote and device folders (A15): `remote://<id>/<path>`, `device://<name>/<folders>`.
const VROOT = /^(remote|device):\/\/[^/]*/;
/** Not on this computer's disks: a server or a phone. */
export const isVirtual = (path: string): boolean => VROOT.test(path);
export const isRemote = (path: string): boolean => path.startsWith('remote://');
export const isDevice = (path: string): boolean => path.startsWith('device://');
/** Names for remote roots (connection id → name), filled when the connections load. */
export const virtualNames = new Map<string, string>();
/** "remote://abc/" or "device://Phone". */
export const virtualRoot = (path: string): string => {
  const m = VROOT.exec(path)?.[0] ?? '';
  return isRemote(path) ? `${m}/` : m;
};

export const joinPath = (dir: string, name: string): string => {
  const s = sep(dir);
  return dir.endsWith(s) ? dir + name : dir + s + name;
};

export const parentOf = (path: string): string | null => {
  if (isVirtual(path)) {
    const root = virtualRoot(path);
    const rest = path.slice(root.length).replace(/\/+$/, '');
    if (!rest) return null;
    const i = rest.lastIndexOf('/');
    return i <= 0 ? root : root.replace(/\/$/, '') + (rest.startsWith('/') ? '' : '/') + rest.slice(0, i);
  }
  // \\server is the top: its shares are listed there.
  if (/^\\\\[^\\]+\\?$/.test(path)) return null;
  const s = sep(path);
  const trimmed = path.length > 3 && path.endsWith(s) ? path.slice(0, -1) : path;
  const i = trimmed.lastIndexOf(s);
  if (i < 0) return null;
  if (s === '\\' && i === 2 && /^[A-Za-z]:/.test(trimmed)) {
    return trimmed.length > 3 ? trimmed.slice(0, 3) : null; // "C:\x" -> "C:\"
  }
  if (s === '/' && i === 0) return trimmed.length > 1 ? '/' : null;
  return trimmed.slice(0, i);
};

export const baseName = (path: string): string => {
  if (isVirtual(path) && path.length <= virtualRoot(path).length) {
    const id = virtualRoot(path).replace(/^\w+:\/\//, '').replace(/\/$/, '');
    return virtualNames.get(id) ?? id;
  }
  const s = sep(path);
  const t = path.length > 3 && path.endsWith(s) ? path.slice(0, -1) : path;
  return t.slice(t.lastIndexOf(s) + 1) || t;
};

/** Case-insensitive on Windows-style paths, exact otherwise. */
export const samePath = (a: string, b: string): boolean =>
  a.includes('\\') || b.includes('\\') ? a.toLowerCase() === b.toLowerCase() : a === b;

export const isInside = (child: string, parent: string): boolean => {
  const s = sep(parent);
  const p = parent.endsWith(s) ? parent : parent + s;
  return child.includes('\\') ? child.toLowerCase().startsWith(p.toLowerCase()) : child.startsWith(p);
};

/** A key press as Settings → Shortcuts writes it: "Ctrl+Shift+G", "F7", "Alt+ArrowUp" ("" for a bare modifier). */
export const comboOf = (e: KeyboardEvent): string => {
  const k = /^Key[A-Z]$/.test(e.code) ? e.code.slice(3) : /^Digit\d$/.test(e.code) ? e.code.slice(5) : e.key === ' ' ? 'Space' : e.key.length === 1 ? e.key.toUpperCase() : e.key;
  if (['Control', 'Shift', 'Alt', 'Meta', 'AltGraph', 'Dead', 'Unidentified'].includes(k)) return '';
  return [e.ctrlKey || e.metaKey ? 'Ctrl' : '', e.altKey ? 'Alt' : '', e.shiftKey ? 'Shift' : '', k].filter(Boolean).join('+');
};
