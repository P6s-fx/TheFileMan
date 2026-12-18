// Update notices (docs/07-UPDATES.md): a quiet notice when a new version is out,
// never forced, and Settings → Software updates with every newer version's notes.
// Loaded on demand. All text from the service is shown with textContent.
import { getVersion } from '@tauri-apps/api/app';
import { api, errText, type UpdAsset, type UpdNote, type UpdRelease, type Updates } from './api';
import { host } from './dialogs';
import { h, on } from './dom';
import { settings, updateSettings } from './store';

const CACHE_KEY = 'p6.updates.cache';
const DAY = 24 * 3600 * 1000;

interface Cache {
  at: number;
  channel: string;
  data: Updates;
}

/** Last answer, kept so the status bar and Settings can show it without asking again. */
let last: Cache | null = (() => {
  try {
    return JSON.parse(localStorage.getItem(CACHE_KEY) ?? 'null') as Cache | null;
  } catch {
    return null;
  }
})();
const listeners = new Set<() => void>();

/** SemVer order: -1, 0 or 1. A pre-release sorts before its release. */
export const compareVersions = (a: string, b: string): number => {
  const parse = (v: string): [number[], string] => {
    const [core, pre = ''] = v.replace(/^v/, '').split('-', 2);
    return [core.split('.').map((n) => Number(n) || 0), pre];
  };
  const [ca, pa] = parse(a);
  const [cb, pb] = parse(b);
  for (let i = 0; i < 3; i++) if (ca[i] !== cb[i]) return ca[i] < cb[i] ? -1 : 1;
  if (pa === pb) return 0;
  if (!pa) return 1;
  if (!pb) return -1;
  return pa.localeCompare(pb, undefined, { numeric: true }) < 0 ? -1 : 1;
};

/** The version worth telling about: recommended, and not skipped. */
const offered = (): string | null => {
  const rec = last?.data.recommended;
  if (!rec || last?.channel !== settings.get().updateChannel) return null;
  // An answer saved by an older P6 may name the version now running.
  if (compareVersions(rec, last.data.current) <= 0) return null;
  const skip = settings.get().updateSkip;
  if (skip && compareVersions(rec, skip) <= 0) return null;
  return rec;
};

const save = (c: Cache): void => {
  last = c;
  localStorage.setItem(CACHE_KEY, JSON.stringify(c));
  listeners.forEach((l) => l());
};

/** Ask the service now. */
export const checkNow = async (): Promise<Updates> => {
  const channel = settings.get().updateChannel;
  const data = await api.updatesCheck(channel);
  save({ at: Date.now(), channel, data });
  return data;
};

// ── Status bar item and the one-time notice ─────────────────────────────────

let statusBtn: HTMLButtonElement | null = null;

const paintStatus = (): void => {
  const v = settings.get().updateCheck ? offered() : null;
  if (!v) {
    statusBtn?.remove();
    statusBtn = null;
    return;
  }
  if (!statusBtn) {
    statusBtn = h('button', { class: 'status-upd' }) as HTMLButtonElement;
    on(statusBtn, 'click', () => void import('./settings').then((m) => m.openSettings('Software updates')));
    const bar = document.querySelector('.status');
    bar?.insertBefore(statusBtn, bar.lastElementChild);
  }
  statusBtn.textContent = `Update available: ${v}`;
  statusBtn.title = `P6 ${v} is available. Click to see what's new (Settings → Software updates).`;
};

const notice = (v: string): void => {
  const what = h('button', { class: 'btn primary', text: "What's new" });
  const later = h('button', { class: 'btn', text: 'Later' });
  const skip = h('button', { class: 'btn', text: 'Skip this version' });
  const t = h('div', { class: 'toast info toast-act upd-note', role: 'status' }, h('span', { text: `P6 ${v} is available.` }), what, later, skip);
  const close = (): void => t.remove();
  on(what, 'click', () => (close(), void import('./settings').then((m) => m.openSettings('Software updates'))));
  on(later, 'click', close);
  on(skip, 'click', () => (close(), updateSettings({ updateSkip: v })));
  host().append(t);
  updateSettings({ updateNotified: v });
};

/** At start-up: show what is known, and ask the service if the last answer is a day old. */
export const backgroundCheck = async (): Promise<void> => {
  // P6 was updated since the last answer: that answer is about another version.
  const running = await getVersion().catch(() => '');
  if (last && running && last.data.current !== running) last = null;
  listeners.add(paintStatus);
  settings.sub(paintStatus);
  paintStatus();
  const s = settings.get();
  if (!s.updateCheck || !(await api.updatesConfigured().catch(() => false))) return;
  if (!last || last.channel !== s.updateChannel || Date.now() - last.at > DAY) {
    try {
      await checkNow();
    } catch {
      return; // offline or the service is down: try again next start
    }
  }
  const v = offered();
  if (v && settings.get().updateNotified !== v) notice(v);
};

// ── Settings → Software updates ─────────────────────────────────────────────

const KIND_LABEL: Record<string, string> = {
  setup: 'Installer (.exe)',
  msi: 'MSI',
  appimage: 'AppImage',
  deb: '.deb (Debian, Ubuntu)',
  rpm: '.rpm (Fedora, openSUSE)',
  dmg: '.dmg',
};
/** The download to suggest first on each system. */
const PREFERRED = ['setup', 'appimage', 'deb', 'dmg'];

const dateText = (d: string): string => {
  const t = Date.parse(`${d}T00:00:00`);
  return Number.isNaN(t) ? d : new Date(t).toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' });
};

const ago = (ms: number): string => {
  const m = Math.round((Date.now() - ms) / 60000);
  if (m < 1) return 'just now';
  if (m < 60) return `${m} minute${m === 1 ? '' : 's'} ago`;
  const hrs = Math.round(m / 60);
  if (hrs < 48) return `${hrs} hour${hrs === 1 ? '' : 's'} ago`;
  return `${Math.round(hrs / 24)} days ago`;
};

const noteList = (title: string, notes: UpdNote[]): HTMLElement | null =>
  notes.length
    ? h(
        'div',
        { class: 'upd-group' },
        h('div', { class: 'upd-group-title', text: title }),
        h('ul', {}, ...notes.map((n) => h('li', {}, h('span', { text: n.text }), n.details?.length ? h('ul', {}, ...n.details.map((d) => h('li', { text: d }))) : null))),
      )
    : null;

const openUrl = (url: string, status: HTMLElement): void =>
  void api.updatesOpen(url).catch((e) => (status.textContent = errText(e)));

const card = (r: UpdRelease, recommended: boolean, status: HTMLElement): HTMLElement => {
  const sorted = [...r.assets].sort((a, b) => {
    const pa = PREFERRED.indexOf(a.kind);
    const pb = PREFERRED.indexOf(b.kind);
    return (pa < 0 ? 99 : pa) - (pb < 0 ? 99 : pb);
  });
  const dl = (a: UpdAsset, primary: boolean): HTMLElement => {
    const b = h('button', { class: primary ? 'btn primary' : 'btn', text: primary ? `Get ${r.version}: ${KIND_LABEL[a.kind] ?? a.kind}` : KIND_LABEL[a.kind] ?? a.kind, title: a.name });
    on(b, 'click', () => openUrl(a.url, status));
    return b;
  };
  const page = h('button', { class: 'btn', text: 'Release page' });
  on(page, 'click', () => openUrl(`https://github.com/P6s-fx/TheFileMan/releases/tag/v${r.version}`, status));
  const actions = h('div', { class: 'upd-actions' }, ...sorted.map((a, i) => dl(a, i === 0)), page);
  if (recommended) {
    const skip = h('button', { class: 'btn', text: 'Skip this version' });
    on(skip, 'click', () => {
      updateSettings({ updateSkip: r.version });
      skip.replaceWith(h('span', { class: 'set-hint', text: 'Skipped: no notice until a newer version.' }));
    });
    if (settings.get().updateSkip !== r.version) actions.append(skip);
  }
  const head = h(
    'summary',
    { class: 'upd-head' },
    h('span', { class: 'upd-ver', text: `P6 ${r.version}` }),
    recommended ? h('span', { class: 'upd-badge', text: 'Recommended' }) : null,
    r.version.includes('-') ? h('span', { class: 'upd-badge beta', text: 'Beta' }) : null,
    h('span', { class: 'upd-date', text: dateText(r.date) }),
  );
  const body = h(
    'div',
    { class: 'upd-body' },
    r.summary ? h('p', { class: 'upd-summary', text: r.summary }) : null,
    noteList('Security', r.security),
    noteList('New', r.added),
    noteList('Improved', r.changed),
    noteList('Fixed', r.fixed),
    actions,
  );
  const el = h('details', { class: `upd-card${recommended ? ' rec' : ''}` }, head, body) as HTMLDetailsElement;
  el.open = recommended;
  return el;
};

export const buildUpdatesSettings = (): HTMLElement => {
  const wrap = h('div', { class: 'upd' });
  const status = h('div', { class: 'set-hint upd-status', role: 'status', 'aria-live': 'polite' });
  const list = h('div', { class: 'upd-list' });
  const versionLine = h('div', { class: 'set-label' });
  void import('@tauri-apps/api/app').then((m) => m.getVersion()).then((v) => (versionLine.textContent = `You have P6 ${v}`));

  const sw = h('input', { type: 'checkbox', class: 'switch', role: 'switch', 'aria-label': 'Check for updates' }) as HTMLInputElement;
  sw.checked = settings.get().updateCheck;
  on(sw, 'change', () => updateSettings({ updateCheck: sw.checked }));

  const chan = h('div', { class: 'seg', role: 'radiogroup', 'aria-label': 'Channel' });
  for (const [v, label] of [['stable', 'Stable'], ['beta', 'Beta']] as const) {
    const b = h('button', { 'data-v': v, role: 'radio', text: label });
    on(b, 'click', () => {
      if (settings.get().updateChannel === v) return;
      updateSettings({ updateChannel: v });
      void run();
    });
    chan.append(b);
  }
  const paintChan = (): void => {
    for (const b of chan.children) {
      const onNow = (b as HTMLElement).dataset.v === settings.get().updateChannel;
      b.classList.toggle('on', onNow);
      b.setAttribute('aria-checked', String(onNow));
    }
  };
  paintChan();
  settings.sub(paintChan);

  const checkBtn = h('button', { class: 'btn', text: 'Check now' }) as HTMLButtonElement;

  const paint = (): void => {
    list.replaceChildren();
    if (!last || last.channel !== settings.get().updateChannel) {
      status.textContent = 'Not checked yet.';
      return;
    }
    const d = last.data;
    if (d.current_yanked)
      list.append(h('div', { class: 'upd-warn', text: `Your version was withdrawn${d.current_yank_reason ? `: ${d.current_yank_reason}` : ''}. Please update.` }));
    if (!d.releases.length) {
      status.textContent = `You have the latest version. Checked ${ago(last.at)}.`;
      return;
    }
    status.textContent =
      d.behind > 1
        ? `${d.behind} newer versions. Each one's changes are below; the recommended (newest) one includes everything before it. Checked ${ago(last.at)}.`
        : `A newer version is available. Checked ${ago(last.at)}.`;
    for (const r of d.releases) list.append(card(r, r.version === d.recommended, status));
  };

  const run = async (): Promise<void> => {
    checkBtn.disabled = true;
    status.textContent = 'Checking…';
    try {
      await checkNow();
      paint();
    } catch (e) {
      status.textContent = errText(e);
    } finally {
      checkBtn.disabled = false;
    }
  };
  on(checkBtn, 'click', () => void run());

  void api.updatesConfigured().then((ok) => {
    if (ok) return;
    checkBtn.disabled = true;
    status.textContent = 'Update checks are not set up in this build. New versions are listed at github.com/P6s-fx/TheFileMan/releases.';
  });

  const row = (label: string, hint: string, control: Node): HTMLElement =>
    h('div', { class: 'set-row' }, h('div', { class: 'set-text' }, h('div', { class: 'set-label', text: label }), h('div', { class: 'set-hint', text: hint })), h('div', { class: 'set-control' }, control));

  wrap.append(
    row('Check for updates', 'Once a day. P6 sends only its version number, your system (Windows or Linux) and the channel: nothing about you or your files. Updates are never installed without you.', sw),
    row('Channel', 'Beta gets test versions before they are released.', chan),
    h('div', { class: 'set-row' }, h('div', { class: 'set-text' }, versionLine, status), h('div', { class: 'set-control' }, checkBtn)),
    list,
  );
  paint();
  // Repaint when a check finishes; forget the dialog once it is closed.
  const onCheck = (): void => void (wrap.isConnected ? paint() : listeners.delete(onCheck));
  listeners.add(onCheck);
  return wrap;
};
