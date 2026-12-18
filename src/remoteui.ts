// Remote folders, network places and devices (docs/02-FEATURES.md A15).
// Loaded on first use: the tree's NETWORK section, a remote path, or the palette.
// The Rust core holds connections, sessions and secrets; this page only asks.
import { invoke } from '@tauri-apps/api/core';
import { open } from '@tauri-apps/plugin-dialog';
import { errText } from './api';
import type { Entry } from './api';
import { copyNames, copyPaths, copySel, navigate, openInDefaultApp, refresh, selectAll, selectedPaths, ui } from './actions';
import { confirmDialog, infoTable, modal, toast } from './dialogs';
import { baseName, formatDate, formatSize, h, isDevice, isRemote, isVirtual, on, parentOf, samePath, virtualNames, virtualRoot } from './dom';
import { track } from './jobs';
import { openMenu, type MenuItem } from './menu';
import { clipboard, cwd, osClip, panes, selection, type PaneId } from './store';
import { newTab } from './tabs';
import { runJob } from './toolpane';

export interface Conn {
  id: string;
  name: string;
  kind: 'sftp' | 'ftp' | 'ftps' | 'dav' | 'davs';
  host: string;
  port: number;
  user: string;
  start: string;
  key: string;
  encrypted?: boolean;
  remembered?: boolean;
}

interface NetPlace {
  name: string;
  path: string;
  kind: 'mapped' | 'wsl' | 'mount' | 'device';
  detail: string;
}

const KINDS: [Conn['kind'], string][] = [
  ['sftp', 'SFTP (SSH)'],
  ['ftps', 'FTPS (FTP over TLS)'],
  ['ftp', 'FTP (not encrypted)'],
  ['davs', 'WebDAV over https'],
  ['dav', 'WebDAV over http (not encrypted)'],
];
const SHORT: Record<Conn['kind'], string> = { sftp: 'SFTP', ftp: 'FTP', ftps: 'FTPS', dav: 'WebDAV', davs: 'WebDAV' };
const PORTS: Record<Conn['kind'], number> = { sftp: 22, ftp: 21, ftps: 21, dav: 80, davs: 443 };

let conns: Conn[] = [];
const idOf = (path: string): string => virtualRoot(path).replace(/^remote:\/\//, '').replace(/\/$/, '');
const connOf = (path: string): Conn | undefined => conns.find((c) => c.id === idOf(path));
const plainLabel = (c: Conn): string => c.name || (c.user ? `${c.user}@${c.host}` : c.host);
/** Two unnamed connections to one server read "user@host (FTP)", "user@host (SFTP)". */
const label = (c: Conn): string => {
  const base = plainLabel(c);
  if (c.name || conns.filter((o) => plainLabel(o) === base).length < 2) return base;
  const same = conns.filter((o) => plainLabel(o) === base && o.kind === c.kind).length > 1;
  return `${base} (${SHORT[c.kind]}${same ? `:${c.port}` : ''})`;
};

export const loadConns = async (): Promise<Conn[]> => {
  conns = await invoke<Conn[]>('remote_conns');
  virtualNames.clear();
  for (const c of conns) virtualNames.set(c.id, label(c));
  return conns;
};

// ── Asking for what a connection needs ──────────────────────────────────────

const field = (labelText: string, input: HTMLElement, hint?: string): HTMLElement =>
  h('label', { class: 'rf-field' }, h('span', { class: 'rf-label', text: labelText }), input, ...(hint ? [h('span', { class: 'rf-hint', text: hint })] : []));

/** A password or key passphrase. Resolves with [secret, remember] or null. */
const askSecret = async (c: Conn, what: 'password' | 'passphrase', wrong: boolean): Promise<[string, boolean] | null> => {
  const input = h('input', { type: 'password', class: 'ai-input', autocomplete: 'off', spellcheck: 'false' }) as HTMLInputElement;
  const keep = h('input', { type: 'checkbox' }) as HTMLInputElement;
  const canKeep = c.kind !== 'sftp';
  const who = what === 'passphrase' ? `the key ${baseName(c.key)}` : `${c.user || 'you'} on ${c.host}`;
  const body = h(
    'div',
    { class: 'rf' },
    ...(wrong ? [h('p', { class: 'rf-warn', text: what === 'passphrase' ? 'That passphrase did not unlock the key.' : 'The server did not accept that password.' })] : []),
    field(what === 'passphrase' ? `Passphrase for ${who}` : `Password for ${who}`, input),
    canKeep
      ? h('label', { class: 'sync-opt' }, keep, h('span', { text: "Remember it in this computer's keychain" }))
      : h('p', { class: 'rf-hint', text: 'Kept in memory until P6 closes, never saved.' }),
  );
  on(input, 'keydown', (e) => {
    if (e.key === 'Enter') (e.preventDefault(), body.closest('.modal')?.querySelector<HTMLButtonElement>('.btn.primary')?.click());
  });
  setTimeout(() => input.focus(), 0);
  const r = await modal({ title: `Sign in to ${label(c)}`, body, buttons: [{ label: 'Cancel', value: '' }, { label: 'Sign in', value: 'ok', primary: true }] });
  return r === 'ok' ? [input.value, canKeep && keep.checked] : null;
};

/** First connection to an SFTP server: show its key and ask. */
const askTrust = async (c: Conn, alg: string, fp: string): Promise<boolean> => {
  const body = h(
    'div',
    { class: 'rf' },
    h('p', { text: `This is the first connection to ${c.host}. Its identity (host key) is:` }),
    h('p', { class: 'rf-fp', text: `${alg}  ${fp}` }),
    h('p', { class: 'rf-hint', text: "If you can, compare it with the server's own (ssh-keygen -lf on the server). P6 remembers it, and refuses to connect if it ever changes." }),
  );
  return (await modal({ title: 'Trust this server?', body, buttons: [{ label: 'Cancel', value: '', focus: true }, { label: 'Trust and connect', value: 'ok', primary: true }] })) === 'ok';
};

/**
 * A remote call failed with something the user can fix (P6R:…): ask, then say
 * whether to try again. Anything else is shown as an error.
 */
export const unlock = async (path: string, err: string): Promise<boolean> => {
  if (!conns.length) await loadConns().catch(() => {});
  const c = connOf(path);
  if (!c) return (toast(err.replace(/^P6R:[^:]*:?/, ''), 'error'), false);
  // The list and the tree often ask at once: one prompt per server, the others wait for it.
  const busy = asking.get(c.id);
  if (busy) return busy;
  const p = ask(c, err).finally(() => asking.delete(c.id));
  asking.set(c.id, p);
  return p;
};

const asking = new Map<string, Promise<boolean>>();

const ask = async (c: Conn, err: string): Promise<boolean> => {
  try {
    if (err.startsWith('P6R:unknown-host:')) {
      const [alg, fp] = err.slice('P6R:unknown-host:'.length).split(' ');
      if (!(await askTrust(c, alg, fp))) return false;
      await invoke('remote_trust', { id: c.id, fingerprint: fp });
      return true;
    }
    if (err.startsWith('P6R:need-secret')) {
      const what = err.includes(':passphrase') ? 'passphrase' : 'password';
      const got = await askSecret(c, what, err.endsWith(':wrong'));
      if (!got) return false;
      await invoke('remote_login', { id: c.id, secret: got[0], remember: got[1] });
      return true;
    }
  } catch (e) {
    toast(errText(e), 'error');
    return false;
  }
  toast(err, 'error');
  return false;
};

/** Run a call that may need a password or a host key first. */
const withUnlock = async <T>(path: string, call: () => Promise<T>, tries = 4): Promise<T | null> => {
  try {
    return await call();
  } catch (e) {
    const msg = errText(e);
    if (msg.startsWith('P6R:') && tries > 0 && (await unlock(path, msg))) return withUnlock(path, call, tries - 1);
    if (!msg.startsWith('P6R:')) toast(msg, 'error');
    return null;
  }
};

// ── Connections ─────────────────────────────────────────────────────────────

/** Open a saved server at its start folder. */
export const openConn = async (id: string, which?: PaneId): Promise<void> => {
  const root = `remote://${id}/`;
  const start = await withUnlock(root, () => invoke<string>('remote_start', { id }));
  if (start) await navigate(start, true, which);
};

/** `sftp://user@host:port/path` typed in the address bar → a prefilled connect dialog (or the saved one). */
export const fromUrl = async (text: string): Promise<void> => {
  const m = /^(sftp|ftps?|davs?|webdavs?):\/\/(?:([^@/]*)@)?(\[[^\]]+\]|[^:/]+)(?::(\d+))?(\/.*)?$/i.exec(text.trim());
  if (!m) return toast('Use sftp://user@host, ftp://host, ftps://…, dav://… or davs://…', 'error');
  const scheme = m[1].toLowerCase().replace('webdav', 'dav') as Conn['kind'];
  const kind: Conn['kind'] = scheme;
  const user = decodeURIComponent(m[2] ?? '');
  const host = m[3];
  const port = m[4] ? Number(m[4]) : PORTS[kind];
  const path = m[5] ? decodeURIComponent(m[5]) : '';
  await loadConns();
  const same = conns.find((c) => c.kind === kind && c.host.toLowerCase() === host.toLowerCase() && c.port === port && c.user === user);
  if (same) {
    if (path && path !== '/') return void (await withUnlock(`remote://${same.id}/`, () => navigateOrThrow(`remote://${same.id}${path}`)));
    return openConn(same.id);
  }
  await connectDialog({ kind, host, port, user, start: path });
};

/** A server path as a URL the address bar opens again: sftp://user@host:port/dir. */
export const urlOf = async (path: string): Promise<string> => {
  if (!conns.length) await loadConns().catch(() => {});
  const c = connOf(path);
  if (!c) return path;
  const port = c.port === PORTS[c.kind] ? '' : `:${c.port}`;
  const user = c.user ? `${encodeURIComponent(c.user)}@` : '';
  const host = c.host.includes(':') && !c.host.startsWith('[') ? `[${c.host}]` : c.host;
  const inner = path.slice(virtualRoot(path).length - 1) || '/';
  return `${c.kind}://${user}${host}${port}${encodeURI(inner)}`;
};

const navigateOrThrow = async (p: string): Promise<boolean> => navigate(p);

/** Add or edit a server. */
export const connectDialog = async (pre: Partial<Conn> = {}): Promise<void> => {
  const editing = !!pre.id;
  const kind = h('select', { class: 'ai-input', 'aria-label': 'Kind of server' }) as HTMLSelectElement;
  for (const [k, l] of KINDS) kind.append(h('option', { value: k, text: l }));
  kind.value = pre.kind ?? 'sftp';
  const host = h('input', { class: 'ai-input', value: pre.host ?? '', placeholder: 'nas.local or 192.168.1.20', spellcheck: 'false' }) as HTMLInputElement;
  const port = h('input', { class: 'ai-input rf-port', type: 'number', min: '1', max: '65535', value: String(pre.port ?? '') }) as HTMLInputElement;
  const user = h('input', { class: 'ai-input', value: pre.user ?? '', placeholder: 'Your user name', spellcheck: 'false', autocomplete: 'off' }) as HTMLInputElement;
  const start = h('input', { class: 'ai-input', value: pre.start ?? '', placeholder: 'Home folder', spellcheck: 'false' }) as HTMLInputElement;
  const key = h('input', { class: 'ai-input', value: pre.key ?? '', placeholder: 'Agent and ~/.ssh keys first', spellcheck: 'false' }) as HTMLInputElement;
  const name = h('input', { class: 'ai-input', value: pre.name ?? '', placeholder: 'Shown in the tree', spellcheck: 'false' }) as HTMLInputElement;
  const browse = h('button', { class: 'btn', text: 'Browse…', type: 'button' });
  on(browse, 'click', async () => {
    const f = await open({ multiple: false, directory: false, title: 'Private key file' });
    if (typeof f === 'string') key.value = f;
  });
  const warn = h('p', { class: 'rf-warn' });
  const keyRow = field('Key file (optional)', h('div', { class: 'set-inline' }, key, browse), 'With a passphrase, P6 asks for it when connecting.');
  const sync = (): void => {
    const k = kind.value as Conn['kind'];
    port.placeholder = String(PORTS[k]);
    keyRow.hidden = k !== 'sftp';
    warn.textContent = k === 'ftp' || k === 'dav' ? 'Not encrypted: the password and files cross the network readable by others. Use it only on your own network.' : '';
    warn.hidden = !warn.textContent;
  };
  on(kind, 'change', sync);
  sync();
  const body = h(
    'div',
    { class: 'rf' },
    field('Kind', kind),
    h('div', { class: 'rf-row' }, field('Server', host), field('Port', port)),
    field('User', user),
    keyRow,
    field('Start folder (optional)', start),
    field('Name (optional)', name),
    warn,
    h('p', { class: 'rf-hint', text: 'Passwords are never saved with the connection. SFTP passwords are asked each time P6 starts; FTP and WebDAV can remember theirs in the system keychain.' }),
  );
  setTimeout(() => (editing ? name : host).focus(), 0);
  const r = await modal({ title: editing ? 'Edit server' : 'Connect to server', body, buttons: [{ label: 'Cancel', value: '' }, { label: editing ? 'Save' : 'Connect', value: 'ok', primary: true }] });
  if (r !== 'ok') return;
  const k = kind.value as Conn['kind'];
  const conn: Conn = {
    id: pre.id ?? '',
    name: name.value.trim(),
    kind: k,
    host: host.value.trim().replace(/^\w+:\/\//, '').replace(/\/.*$/, ''),
    port: Number(port.value) || PORTS[k],
    user: user.value.trim(),
    start: start.value.trim(),
    key: k === 'sftp' ? key.value.trim() : '',
  };
  try {
    const saved = await invoke<Conn>('remote_save', { conn });
    await loadConns();
    ui.refreshNet();
    if (!editing) await openConn(saved.id);
  } catch (e) {
    toast(errText(e), 'error');
    return connectDialog({ ...conn, id: pre.id });
  }
};

const removeConn = async (c: Conn): Promise<void> => {
  if (!(await confirmDialog('Remove server', `Remove "${label(c)}" from P6? Files on the server are not touched.`, 'Remove', true))) return;
  await invoke('remote_remove', { id: c.id }).catch((e) => toast(errText(e), 'error'));
  await loadConns();
  ui.refreshNet();
  // Panes showing it go home.
  for (const i of [0, 1] as PaneId[]) if (idOf(panes[i].cwd.get()) === c.id && isRemote(panes[i].cwd.get())) panes[i].cwd.get() && ui.goHome(i);
};

const disconnect = async (c: Conn): Promise<void> => {
  await invoke('remote_disconnect', { id: c.id });
  toast(`Disconnected from ${label(c)}`);
};

// ── Network drives (Windows) ────────────────────────────────────────────────

export const mapDriveDialog = async (): Promise<void> => {
  const v = await invoke<{ free_letters: string[] }>('net_places').catch(() => ({ free_letters: [] as string[] }));
  const letter = h('select', { class: 'ai-input rf-port', 'aria-label': 'Drive letter' }) as HTMLSelectElement;
  for (const l of v.free_letters) letter.append(h('option', { value: l, text: l }));
  const remote = h('input', { class: 'ai-input', placeholder: '\\\\server\\share', spellcheck: 'false' }) as HTMLInputElement;
  const user = h('input', { class: 'ai-input', placeholder: 'Leave empty to use your Windows sign-in', spellcheck: 'false', autocomplete: 'off' }) as HTMLInputElement;
  const pass = h('input', { class: 'ai-input', type: 'password', autocomplete: 'off' }) as HTMLInputElement;
  const again = h('input', { type: 'checkbox', checked: '' }) as HTMLInputElement;
  again.checked = true;
  const body = h(
    'div',
    { class: 'rf' },
    h('div', { class: 'rf-row' }, field('Drive', letter), field('Folder', remote)),
    field('Other user name (optional)', user),
    field('Password', pass),
    h('label', { class: 'sync-opt' }, again, h('span', { text: 'Reconnect when I sign in' })),
    h('p', { class: 'rf-hint', text: 'The password is handed to Windows once; P6 does not keep it.' }),
  );
  setTimeout(() => remote.focus(), 0);
  if ((await modal({ title: 'Map network drive', body, buttons: [{ label: 'Cancel', value: '' }, { label: 'Map', value: 'ok', primary: true }] })) !== 'ok') return;
  try {
    await invoke('net_map', { letter: letter.value, remote: remote.value.trim(), user: user.value.trim(), password: pass.value, reconnect: again.checked });
    toast(`${letter.value} is ${remote.value.trim()}`, 'ok');
    ui.refreshNet();
    await navigate(`${letter.value}\\`);
  } catch (e) {
    toast(errText(e), 'error');
  }
};

const disconnectDrive = async (p: NetPlace): Promise<void> => {
  if (!(await confirmDialog('Disconnect drive', `Disconnect ${p.name} (${p.detail})? Its files stay on the server.`, 'Disconnect'))) return;
  try {
    await invoke('net_disconnect', { letter: p.name });
    toast(`Disconnected ${p.name}`, 'ok');
    ui.refreshNet();
  } catch (e) {
    toast(errText(e), 'error');
  }
};

// ── The tree's NETWORK and DEVICES ──────────────────────────────────────────

type RowMaker = (name: string, path: string, isDir: boolean, iconName: string, title?: string) => HTMLElement;

let places: NetPlace[] = [];
let devices: { name: string; path: string }[] = [];

export const renderNet = async (box: HTMLElement, row: RowMaker, clear: (box: HTMLElement) => void): Promise<void> => {
  await loadConns().catch(() => {});
  const paint = (): void => {
    clear(box);
    box.append(h('div', { class: 'tree-section', text: 'Network' }));
    for (const c of conns) box.append(row(label(c), `remote://${c.id}/`, true, 'server', `${c.kind.toUpperCase()} · ${c.user ? `${c.user}@` : ''}${c.host}:${c.port}${c.encrypted ? '' : ' · not encrypted'}`));
    for (const p of places.filter((x) => x.kind !== 'device')) box.append(row(p.kind === 'mapped' && p.detail ? `${p.name} ${p.detail}` : p.name, p.path, true, p.kind === 'wsl' ? 'terminal' : 'drive', p.detail || p.path));
    box.append(row('Connect to server…', 'p6://action/connect', false, 'plus', 'SFTP, FTP, FTPS or WebDAV'));
    if (navigator.userAgent.includes('Windows')) box.append(row('Map network drive…', 'p6://action/map', false, 'plus', 'Give a \\\\server\\share a drive letter'));
    const devs = [...devices, ...places.filter((x) => x.kind === 'device').map((p) => ({ name: p.name, path: p.path }))];
    if (devs.length) {
      box.append(h('div', { class: 'tree-section', text: 'Devices' }));
      for (const d of devs) box.append(row(d.name, d.path, true, 'phone', d.path));
    }
  };
  paint();
  // Network places and devices can take a moment (a phone, the shell): they fill in after.
  try {
    const v = await invoke<{ places: NetPlace[]; devices: { name: string; path: string }[] }>('net_places');
    places = v.places;
    devices = v.devices;
    paint();
  } catch {
    /* keep what is shown */
  }
};

/** A tree row that is an action rather than a folder. */
export const treeAction = (path: string): void => {
  if (path === 'p6://action/connect') void connectDialog();
  else if (path === 'p6://action/map') void mapDriveDialog();
};

// ── Working in a remote folder ──────────────────────────────────────────────

/** A local copy of a remote or device file (for opening and previewing). */
export const local = async (path: string): Promise<string | null> => {
  const cmd = isDevice(path) ? 'device_fetch' : 'remote_fetch';
  const r = await runJob<{ local: string }>(() => invoke<number>(cmd, { path }), `Downloading ${baseName(path)}`);
  return r?.local ?? null;
};

/** Open a remote file: download it, then open it the usual way (A15.2). */
export const openRemote = async (e: Pick<Entry, 'path' | 'is_dir'>, how?: 'viewer' | 'system'): Promise<void> => {
  const p = await local(e.path);
  if (!p) return;
  if (how === 'viewer') return ui.view(p);
  await openInDefaultApp(p);
};

/** Refresh what shows `dir`, and select `made` there. */
const after = async (dir: string, made: string[] = []): Promise<void> => {
  for (const i of [0, 1] as PaneId[]) {
    if (!samePath(panes[i].cwd.get(), dir)) continue;
    await refresh(i);
    if (made.length) panes[i].selection.set(new Set(made));
  }
};

/** Copy or move with a server or a device on either side. */
export const copyTo = async (paths: string[], dest: string, mv: boolean): Promise<void> => {
  const device = isDevice(dest) || paths.some(isDevice);
  if (device && paths.some(isRemote)) return toast('Copy from the server to this computer first, then to the device.');
  if (device && mv) toast('Items are copied, not moved, to and from a device.');
  const n = paths.length;
  const what = n === 1 ? baseName(paths[0]) : `${n} items`;
  const verb = mv && !device ? 'Moving' : 'Copying';
  try {
    const id = device ? await invoke<number>('device_copy', { sources: paths, dest }) : await invoke<number>('remote_copy', { sources: paths, dest, mv });
    const from = [...new Set(paths.map((p) => parentOf(p) ?? p))];
    track(id, `${verb} ${what}`, undefined, undefined, (data) => {
      const made = (data as { created?: string[] } | null)?.created ?? [];
      void after(dest, made);
      if (mv) for (const f of from) void after(f);
    });
  } catch (e) {
    toast(errText(e), 'error');
  }
};

/** Delete on a server or device: permanent, so always asked. */
export const deleteRemote = async (paths: string[]): Promise<void> => {
  const what = paths.length === 1 ? `"${baseName(paths[0])}"` : `${paths.length} items`;
  const where = isDevice(paths[0]) ? 'the device' : 'the server';
  if (!(await confirmDialog('Delete permanently', `Delete ${what} from ${where}? There is no Recycle Bin there: this cannot be undone.`, 'Delete', true))) return;
  try {
    const id = await invoke<number>(isDevice(paths[0]) ? 'device_delete' : 'remote_delete', { paths });
    const dir = parentOf(paths[0]) ?? '';
    track(id, `Deleting ${what}`, undefined, undefined, () => void after(dir));
  } catch (e) {
    toast(errText(e), 'error');
  }
};

export const mkdirRemote = async (dir: string): Promise<void> => {
  if (isDevice(dir)) return toast('Make folders on the device from the phone itself, or copy a folder onto it.');
  const names = new Set(panes.flatMap((p) => (samePath(p.cwd.get(), dir) ? p.entries.get().map((e) => e.name.toLowerCase()) : [])));
  let name = 'New folder';
  for (let n = 2; names.has(name.toLowerCase()); n++) name = `New folder (${n})`;
  try {
    const p = await invoke<string>('remote_mkdir', { dir, name });
    await after(dir, [p]);
    ui.startRename(p);
  } catch (e) {
    toast(errText(e), 'error');
  }
};

export const renameRemote = async (path: string, name: string): Promise<void> => {
  if (isDevice(path)) return toast('Renaming on a device is not supported. Copy it off, rename, copy back.');
  try {
    const p = await invoke<string>('remote_rename', { path, name });
    await after(parentOf(path) ?? '', [p]);
  } catch (e) {
    toast(errText(e), 'error');
  }
};

// ── Right-click menus ───────────────────────────────────────────────────────

/** The list's menu in a remote or device folder. */
export const listItems = (entry: { path: string; is_dir: boolean } | null, x: number, y: number, viewMenu: (x: number, y: number) => void): MenuItem[] => {
  const dir = cwd.get();
  const clip = clipboard.get() || osClip.get();
  const dev = isDevice(dir);
  if (entry)
    return [
      { label: 'Open', keys: 'Enter', run: () => void (entry.is_dir ? navigate(entry.path) : openRemote(entry)) },
      ...(entry.is_dir ? [{ label: 'Open in new tab', run: () => newTab(entry.path, false) }] : [{ label: 'Open in P6', keys: 'Space', run: () => void openRemote(entry, 'viewer') }]),
      'sep',
      ...(dev ? [] : [{ label: 'Cut', keys: 'Ctrl+X', run: () => copySel(true) }]),
      { label: 'Copy', keys: 'Ctrl+C', run: () => copySel(false) },
      ...(entry.is_dir && clip ? [{ label: 'Paste into folder', run: () => void pasteHere(entry.path) }] : []),
      'sep',
      ...(dev ? [] : [{ label: 'Rename', keys: 'F2', run: () => ui.startRename(entry.path), disabled: selection.get().size > 1 }]),
      { label: 'Delete', keys: 'Delete', run: () => void deleteRemote(selectedPaths()), danger: true },
      'sep',
      { label: 'Copy path', keys: 'Ctrl+Shift+C', run: () => void copyPaths() },
      { label: 'Copy name', run: () => void copyNames() },
      'sep',
      { label: 'Properties', keys: 'Alt+Enter', run: () => void propsRemote(entry.path) },
    ];
  return [
    ...(dev ? [] : [{ label: 'New folder', keys: 'Ctrl+Shift+N', run: () => void mkdirRemote(dir) }]),
    { label: 'Paste', keys: 'Ctrl+V', run: () => void pasteHere(dir), disabled: !clip },
    { label: 'Select all', keys: 'Ctrl+A', run: selectAll },
    'sep',
    { label: 'View…', run: () => viewMenu(x, y) },
    { label: 'Copy folder path', run: () => void copyPaths([dir]) },
    { label: 'Refresh', keys: 'F5', run: () => void refresh() },
    ...(isRemote(dir) ? ['sep' as const, ...connItems(dir)] : []),
  ];
};

const pasteHere = async (dest: string): Promise<void> => {
  const c = clipboard.get();
  if (!c) return toast('Nothing to paste');
  await copyTo(c.paths, dest, c.cut);
  if (c.cut) clipboard.set(null);
};

const connItems = (path: string): MenuItem[] => {
  const c = connOf(path);
  if (!c) return [];
  return [
    { label: 'Edit server…', run: () => void connectDialog(c) },
    { label: 'Disconnect', run: () => void disconnect(c) },
    ...(c.remembered ? [{ label: 'Forget saved password', run: () => void invoke('remote_forget_password', { id: c.id }).then(loadConns) }] : []),
    { label: 'Remove server…', run: () => void removeConn(c), danger: true },
  ];
};

/** The tree's menu for NETWORK and DEVICES rows. Null: not ours. */
export const treeItems = (path: string): MenuItem[] | null => {
  if (path.startsWith('p6://action/')) return [{ label: 'Open', run: () => treeAction(path) }];
  const mapped = places.find((p) => p.kind === 'mapped' && samePath(p.path, path));
  if (mapped)
    return [
      { label: 'Open', run: () => void navigate(path) },
      { label: 'Open in new tab', run: () => newTab(path, false) },
      'sep',
      { label: 'Disconnect drive…', run: () => void disconnectDrive(mapped), danger: true },
    ];
  if (!isVirtual(path)) return null;
  const root = virtualRoot(path) === path;
  return [
    { label: 'Open', run: () => void (isRemote(path) && root ? openConn(idOf(path)) : navigate(path)) },
    { label: 'Open in new tab', run: () => newTab(path, false) },
    ...(clipboard.get() ? [{ label: 'Paste into folder', run: () => void pasteHere(path) }] : []),
    { label: 'Copy path', run: () => void copyPaths([path]) },
    ...(isRemote(path) ? ['sep' as const, ...connItems(path)] : []),
  ];
};

export const showTreeMenu = (x: number, y: number, items: MenuItem[]): void => openMenu(x, y, items);

/** Properties of a remote or device item: what the listing knows (A15.2). */
export const propsRemote = async (path: string): Promise<void> => {
  const e = panes.flatMap((p) => p.entries.get()).find((x) => x.path === path);
  const c = isRemote(path) ? connOf(path) : undefined;
  const inner = path.slice(virtualRoot(path).length - (isRemote(path) ? 1 : 0)) || '/';
  const rows: [string, string][] = [
    ['Name', baseName(path)],
    ['Where', c ? `${label(c)}  ${inner.replace(/\/[^/]*$/, '') || '/'}` : (parentOf(path) ?? path)],
  ];
  if (e && !e.is_dir) rows.push(['Size', formatSize(e.size)]);
  if (e?.modified) rows.push(['Modified', formatDate(e.modified)]);
  if (c) rows.push(['Server', `${c.kind.toUpperCase()} · ${c.user ? `${c.user}@` : ''}${c.host}:${c.port}`], ['Encrypted', c.encrypted ? 'Yes' : 'No']);
  await modal({ title: 'Properties', body: infoTable(rows), buttons: [{ label: 'Close', value: '', primary: true }] });
};
