// Bottom terminal panel: xterm.js tabs connected to Rust PTY sessions.
import { listen } from '@tauri-apps/api/event';
import type { FitAddon } from '@xterm/addon-fit';
import type { Terminal } from '@xterm/xterm';
import { api, errText, type ShellInfo } from './api';
import { ui } from './actions';
import { toast } from './dialogs';
import { baseName, h, on } from './dom';
import { icon } from './icons';
import { openMenu } from './menu';
import { settings, updateSettings } from './store';

interface Tab {
  id: number;
  term: Terminal;
  fit: FitAddon;
  pane: HTMLElement;
  tab: HTMLElement;
}

const tabs = new Map<number, Tab>();
let activeId = -1;
let panel: HTMLElement;
let tabBar: HTMLElement;
let body: HTMLElement;

let shellList: Promise<ShellInfo[]> | null = null;
/** Installed shells (detected once by Rust); the first is the system default. */
export const listShells = (): Promise<ShellInfo[]> => (shellList ??= api.listShells().catch(() => []));

const css = (name: string): string => getComputedStyle(document.documentElement).getPropertyValue(name).trim();

const xtermTheme = () => ({
  background: css('--bg-panel'),
  foreground: css('--fg'),
  cursor: css('--accent'),
  selectionBackground: css('--sel'),
  selectionForeground: css('--sel-text'),
});

const b64ToBytes = (b64: string): Uint8Array => {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
};

const activate = (id: number): void => {
  activeId = id;
  for (const t of tabs.values()) {
    const on_ = t.id === id;
    t.pane.hidden = !on_;
    t.tab.classList.toggle('active', on_);
  }
  const t = tabs.get(id);
  if (t) {
    requestAnimationFrame(() => {
      t.fit.fit();
      t.term.focus();
    });
  }
};

const closeTab = (id: number): void => {
  const t = tabs.get(id);
  if (!t) return;
  api.ptyClose(id).catch(() => {});
  t.term.dispose();
  t.pane.remove();
  t.tab.remove();
  tabs.delete(id);
  const next = [...tabs.keys()].pop();
  if (next !== undefined) activate(next);
  else showPanel(false);
};

export const showPanel = (show: boolean): void => {
  updateSettings({ terminalOpen: show });
};

/** Open a terminal tab in `dir`, using `shell` or the default from settings. */
/** Open a shell in `dir`; `run` (one line) is typed into it once it starts. */
export const openTerminal = async (dir: string, shell = settings.get().shell, run = ''): Promise<void> => {
  showPanel(true);
  // xterm.js is loaded on first use so it never slows down app start.
  const [{ Terminal }, { FitAddon }] = await Promise.all([
    import('@xterm/xterm'),
    import('@xterm/addon-fit'),
    import('@xterm/xterm/css/xterm.css'),
  ]);
  await new Promise((r) => requestAnimationFrame(r));
  const term = new Terminal({
    // Nerd Fonts first so shell prompt icons (oh-my-posh, starship) render.
    fontFamily:
      '"CaskaydiaCove Nerd Font Mono", "JetBrainsMono Nerd Font Mono", "AdwaitaMono Nerd Font Mono", "MesloLGS NF", "FiraCode Nerd Font Mono", "Cascadia Mono", Consolas, "DejaVu Sans Mono", monospace',
    fontSize: Math.max(11, settings.get().fontSize - 1),
    cursorBlink: true,
    scrollback: 5000,
    theme: xtermTheme(),
    allowProposedApi: false,
  });
  const fit = new FitAddon();
  term.loadAddon(fit);
  const pane = h('div', { class: 'term-pane' });
  body.append(pane);
  term.open(pane);
  fit.fit();
  let id: number;
  let info: ShellInfo;
  try {
    ({ id, shell: info } = await api.ptyOpen(dir, term.cols, term.rows, shell));
  } catch (e) {
    term.dispose();
    pane.remove();
    toast(errText(e), 'error');
    return;
  }
  const close = h('button', { class: 'tab-x', title: 'Close terminal', 'aria-label': 'Close terminal' }, icon('close'));
  const tab = h(
    'div',
    { class: 'term-tab', title: `${info.name} · ${dir}` },
    h('span', { class: 'term-shell', text: info.short }),
    h('span', { text: baseName(dir) || dir }),
    close,
  );
  on(tab, 'click', () => activate(id));
  on(close, 'click', (e) => {
    e.stopPropagation();
    closeTab(id);
  });
  tabBar.insertBefore(tab, tabBar.querySelector('.term-actions'));
  term.onData((data) => void api.ptyWrite(id, data).catch(() => {}));
  term.onResize(({ cols, rows }) => void api.ptyResize(id, cols, rows).catch(() => {}));
  tabs.set(id, { id, term, fit, pane, tab });
  activate(id);
  const line = run.replace(/[\u0000-\u001f]/g, '').trim();
  if (line) void api.ptyWrite(id, line + String.fromCharCode(13)).catch(() => {});
};

export const buildTerminal = (host: HTMLElement, currentDir: () => string): void => {
  const newBtn = h('button', { class: 'icon-btn', title: 'New terminal', 'aria-label': 'New terminal' }, icon('plus'));
  const hideBtn = h('button', { class: 'icon-btn', title: 'Hide panel (Ctrl+`)', 'aria-label': 'Hide terminal' }, icon('panel-down'));
  const pickBtn = h('button', { class: 'icon-btn', title: 'New terminal with…', 'aria-label': 'Choose shell' }, icon('down'));
  on(newBtn, 'click', () => void openTerminal(currentDir()));
  on(pickBtn, 'click', async () => {
    const r = pickBtn.getBoundingClientRect();
    const list = await listShells();
    const def = settings.get().shell || list[0]?.id;
    openMenu(
      r.left,
      r.bottom + 2,
      list.length
        ? list.map((s) => ({ label: s.name, keys: s.id === def ? 'default' : '', run: () => void openTerminal(currentDir(), s.id) }))
        : [{ label: 'No shells found', run: () => {}, disabled: true }],
    );
  });
  on(hideBtn, 'click', () => showPanel(false));
  tabBar = h('div', { class: 'term-tabs' }, h('span', { class: 'panel-title', text: 'TERMINAL' }), h('div', { class: 'term-actions' }, newBtn, pickBtn, hideBtn));
  body = h('div', { class: 'term-body' });
  panel = h('div', { class: 'terminal' }, tabBar, body);
  host.append(panel);

  void listen<{ id: number; data: string }>('pty-output', (ev) => {
    tabs.get(ev.payload.id)?.term.write(b64ToBytes(ev.payload.data));
  });
  void listen<number>('pty-exit', (ev) => closeTab(ev.payload));

  new ResizeObserver(() => tabs.get(activeId)?.fit.fit()).observe(body);
  settings.sub(() => {
    const theme = xtermTheme();
    for (const t of tabs.values()) t.term.options.theme = theme;
  });
  ui.openTerminal = (dir, run) => void openTerminal(dir, undefined, run);
  // Shells do not survive a restart: never come back to an open, empty panel.
  if (settings.get().terminalOpen) showPanel(false);
};

/** Toggle: show the panel, creating a terminal in `dir` if none exists. */
export const toggleTerminal = (dir: string): void => {
  const open = !settings.get().terminalOpen;
  if (open && tabs.size === 0) void openTerminal(dir);
  else showPanel(open);
  if (open) requestAnimationFrame(() => activate(activeId));
};
