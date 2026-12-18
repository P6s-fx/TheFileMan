// Chat tab (docs/02-FEATURES.md A7). The agent loop runs in Rust; this file
// renders the conversation. Model output is untrusted: it is rendered as text
// nodes only (a tiny markdown subset), and every cited path was checked by Rust.
import { listen } from '@tauri-apps/api/event';
import { api, errText, type AiCited, type AiSent } from './api';
import { openEntry, ui } from './actions';
import { aiConfig, loadAiConfig } from './aistate';
import { toast } from './dialogs';
import { baseName, h, on, parentOf } from './dom';
import { fileKind, icon } from './icons';
import { revealInList } from './searchpanel';
import { cwd } from './store';
import { indexStatus } from './indexpanel';

const openSettings = (section?: string): void => void import('./settings').then((m) => m.openSettings(section));

interface Msg {
  role: 'user' | 'assistant' | 'error';
  text: string;
  cited?: AiCited[];
  sent?: AiSent[];
  steps?: string[];
  mode?: string;
}

const copyPath = async (p: string): Promise<void> => {
  try {
    await navigator.clipboard.writeText(p);
    toast('Path copied', 'ok');
  } catch (e) {
    toast(errText(e), 'error');
  }
};

/** Inline text: `code` (paths become chips) and **bold**. Text nodes only. */
const inline = (text: string, cited: Map<string, AiCited>): Node[] => {
  const out: Node[] = [];
  text.split('`').forEach((seg, i) => {
    if (i % 2 === 1) {
      const c = cited.get(seg.trim());
      if (c?.exists) {
        const chip = h('button', { class: 'ai-chip', title: `${c.path}\nClick: show in folder · Double-click: open` }, icon(c.is_dir ? 'folder' : 'file', c.is_dir ? 'k-folder' : fileKind((c.path.split('.').pop() ?? '').toLowerCase())), h('span', { text: baseName(c.path) || c.path }));
        on(chip, 'click', () => void revealInList(c.path));
        on(chip, 'dblclick', () => void openEntry({ path: c.path, is_dir: c.is_dir }));
        out.push(chip);
      } else if (c) {
        out.push(h('s', { class: 'ai-missing', title: 'This path does not exist', text: c.path }), document.createTextNode(' (not found)'));
      } else {
        out.push(h('code', { text: seg }));
      }
      return;
    }
    seg.split('**').forEach((part, j) => {
      if (!part) return;
      out.push(j % 2 === 1 ? h('strong', { text: part }) : document.createTextNode(part));
    });
  });
  return out;
};

/** Paragraphs, headings and lists from plain model text. */
const renderText = (text: string, cited: AiCited[]): HTMLElement => {
  const map = new Map(cited.map((c) => [c.path, c]));
  const root = h('div', { class: 'ai-text' });
  let list: HTMLElement | null = null;
  let para: HTMLElement | null = null;
  for (const raw of text.split('\n')) {
    const t = raw.trim();
    const item = /^(?:[-*•]|(\d+)[.)])\s+(.*)$/.exec(t);
    const head = /^#{1,6}\s+(.*)$/.exec(t);
    if (!t) {
      list = para = null;
    } else if (item) {
      para = null;
      const tag = item[1] ? 'ol' : 'ul';
      if (!list || list.tagName.toLowerCase() !== tag) {
        list = h(tag);
        root.append(list);
      }
      list.append(h('li', {}, ...inline(item[2], map)));
    } else if (head) {
      list = para = null;
      root.append(h('div', { class: 'ai-h' }, ...inline(head[1], map)));
    } else {
      list = null;
      if (para) para.append(h('br'));
      else {
        para = h('p');
        root.append(para);
      }
      para.append(...inline(t, map));
    }
  }
  return root;
};

const fileCard = (c: AiCited): HTMLElement => {
  const ext = (c.path.split('.').pop() ?? '').toLowerCase();
  const b = (label: string, run: () => void): HTMLElement => {
    const x = h('button', { class: 'btn', text: label });
    on(x, 'click', run);
    return x;
  };
  return h(
    'div',
    { class: 'ai-card-file', title: c.path },
    icon(c.is_dir ? 'folder' : 'file', c.is_dir ? 'k-folder' : fileKind(ext)),
    h('div', { class: 'sr-main' }, h('div', { class: 'sr-name', text: baseName(c.path) || c.path }), h('div', { class: 'sr-path', text: parentOf(c.path) ?? '' })),
    h('div', { class: 'ai-card-actions' }, b('Open', () => void openEntry({ path: c.path, is_dir: c.is_dir })), b('Show', () => void revealInList(c.path)), b('Copy path', () => void copyPath(c.path))),
  );
};

const sentView = (sent: AiSent[]): HTMLElement => {
  const d = h('details', { class: 'ai-sent' }, h('summary', { text: 'What was sent' }));
  for (const s of sent) {
    d.append(
      h('div', { class: 'ai-sent-head', text: s.local ? `Stayed on this computer: ${s.provider} (${s.model})` : `Sent to ${s.provider} (${s.model}) at ${s.host}` }),
      h('div', { class: 'ix-dim', text: `Your question (${s.question_chars} characters)${s.history_turns ? ` and ${s.history_turns} earlier messages` : ''}` }),
    );
    const ul = h('ul');
    for (const it of s.items) {
      const li = h('li', {}, h('span', { text: `${it.what} · ${it.chars.toLocaleString()} characters` }));
      if (it.paths.length) {
        const inner = h('ul', { class: 'ai-sent-paths' }, ...it.paths.slice(0, 12).map((p) => h('li', { text: p })));
        if (it.paths.length > 12) inner.append(h('li', { text: `… and ${it.paths.length - 12} more` }));
        li.append(inner);
      }
      ul.append(li);
    }
    if (s.items.length) d.append(ul);
  }
  return d;
};

export const buildChatPanel = (): { el: HTMLElement; focus: () => void } => {
  let msgs: Msg[] = [];
  let busy = false;
  let pending: { steps: HTMLElement; list: string[]; live: HTMLElement; think: HTMLElement; text: string; frame: number } | null = null;

  const banner = h('div', { class: 'ai-banner' });
  const log = h('div', { class: 'ai-log', 'aria-live': 'polite' });
  const input = h('textarea', { class: 'ai-ask', rows: '2', placeholder: 'Ask about your files…', title: 'Enter sends; Shift+Enter starts a new line', spellcheck: 'true', 'aria-label': 'Question (Enter sends, Shift+Enter for a new line)' });
  const send = h('button', { class: 'btn primary', text: 'Send' });
  const fresh = h('button', { class: 'btn', text: 'New chat', title: 'Start over (clears this conversation)' });
  const el = h('div', { class: 'ai' }, banner, log, h('div', { class: 'ai-input-row' }, input, h('div', { class: 'ai-btns' }, send, fresh)));

  const paintBanner = (): void => {
    const c = aiConfig.get();
    const p = c?.providers.find((x) => x.id === c.active) ?? c?.providers[0];
    send.disabled = !c || !p;
    if (!c || !p) {
      const setup = h('button', { class: 'btn primary', text: 'Set up AI' });
      on(setup, 'click', () => openSettings('AI'));
      banner.className = 'ai-banner none';
      banner.replaceChildren(h('span', { text: 'No AI provider yet. Nothing is sent anywhere.', title: 'No AI provider yet. Nothing is sent anywhere.' }), setup);
      return;
    }
    const gear = h('button', { class: 'btn', text: 'Change' });
    on(gear, 'click', () => openSettings('AI'));
    banner.className = `ai-banner ${p.local ? 'local' : 'cloud'}`;
    banner.replaceChildren(h('span', { text: p.local ? `Local only · ${p.name} (${p.model || 'loaded model'})` : `Sending to: ${p.name} (${p.model})` }), gear);
  };

  const messageEl = (m: Msg): HTMLElement => {
    if (m.role === 'user') return h('div', { class: 'ai-msg user' }, h('div', { class: 'ai-bubble', text: m.text }));
    if (m.role === 'error') return h('div', { class: 'ai-msg error' }, h('div', { class: 'ai-bubble', text: m.text }));
    const cited = m.cited ?? [];
    const box = h('div', { class: 'ai-msg assistant' });
    if (m.steps?.length) box.append(h('details', { class: 'ai-steps' }, h('summary', { text: `Looked at ${m.steps.length} thing${m.steps.length === 1 ? '' : 's'}` }), h('ol', {}, ...m.steps.map((s) => h('li', { text: s })))));
    box.append(renderText(m.text, cited));
    const files = cited.filter((c) => c.exists);
    if (files.length) box.append(h('div', { class: 'ai-files' }, ...files.slice(0, 8).map(fileCard)));
    if (m.mode === 'retrieval') box.append(h('div', { class: 'ix-dim ix-small', text: 'This model cannot use tools, so the answer is based on one quick search.' }));
    if (m.sent?.length) box.append(sentView(m.sent));
    return box;
  };

  const paint = (): void => {
    if (!msgs.length) {
      log.replaceChildren(
        h(
          'div',
          { class: 'rp-placeholder' },
          h('div', { class: 'rp-title', text: 'Ask about your files' }),
          h('p', { text: '"Where is the GST certificate?"' }),
          h('p', { text: '"Which NDAs were signed in 2025?"' }),
          h('p', { text: '"What does the incubation agreement say about fees?"' }),
          h('p', { class: 'ix-dim', text: 'The assistant can only search and read files in indexed folders. It cannot change, move or delete anything.' }),
          indexStatus.get()?.roots.length ? null : h('p', { class: 'ai-warn', text: 'Index a folder first (Index tab, Alt+1): the assistant can only see indexed files.' }),
        ),
      );
      return;
    }
    log.replaceChildren(...msgs.map(messageEl));
    log.scrollTop = log.scrollHeight;
  };

  const persist = (): void => {
    void api.aiHistorySet(msgs.slice(-100)).catch(() => {});
  };

  const setBusy = (b: boolean): void => {
    busy = b;
    send.textContent = b ? 'Stop' : 'Send';
    send.classList.toggle('primary', !b);
    input.toggleAttribute('readonly', b);
    fresh.disabled = b;
  };

  const ask = async (): Promise<void> => {
    const q = input.value.trim();
    if (!q || busy) return;
    if (send.disabled) return void banner.querySelector<HTMLButtonElement>('button')?.focus();
    const history = msgs.filter((m) => m.role !== 'error').map((m) => ({ role: m.role, content: m.text }));
    msgs.push({ role: 'user', text: q });
    input.value = '';
    paint();
    const steps = h('ol');
    const think = h('div', { class: 'ai-thinking', text: 'Thinking…' });
    const live = h('div', { class: 'ai-live' });
    const thinking = h('div', { class: 'ai-msg assistant pending' }, think, steps, live);
    log.append(thinking);
    log.scrollTop = log.scrollHeight;
    pending = { steps, list: [], live, think, text: '', frame: 0 };
    setBusy(true);
    try {
      const a = await api.aiChat(history, q, cwd.get() || null);
      msgs.push({ role: 'assistant', text: a.text, cited: a.cited, sent: a.sent, mode: a.mode, steps: pending.list });
    } catch (e) {
      msgs.push({ role: 'error', text: errText(e) });
    } finally {
      if (pending?.frame) cancelAnimationFrame(pending.frame);
      pending = null;
      setBusy(false);
      paint();
      persist();
      input.focus();
    }
  };

  void listen<{ text: string }>('ai-step', (ev) => {
    if (!pending) return;
    pending.list.push(ev.payload.text);
    pending.steps.append(h('li', { text: ev.payload.text }));
    log.scrollTop = log.scrollHeight;
  });

  // Streamed answer text (A7.8): painted at most once per frame. The final answer,
  // with checked file cards, replaces it when the request completes.
  void listen<{ t?: string; reset?: boolean }>('ai-delta', (ev) => {
    const p = pending;
    if (!p) return;
    p.text = ev.payload.reset ? '' : p.text + (ev.payload.t ?? '');
    p.frame ||= requestAnimationFrame(() => {
      p.frame = 0;
      const stick = log.scrollHeight - log.scrollTop - log.clientHeight < 40;
      p.live.textContent = p.text;
      p.think.hidden = !!p.text;
      if (stick) log.scrollTop = log.scrollHeight;
    });
  });

  on(send, 'click', () => (busy ? void api.aiStop() : void ask()));
  // New chat keeps the old one for a few seconds: a click on the toast brings it back.
  on(fresh, 'click', () => {
    if (busy || !msgs.length) return;
    const old = msgs;
    msgs = [];
    paint();
    persist();
    input.focus();
    let restored = false;
    toast('Chat cleared. Click here to undo.', 'info', 6000);
    const t = document.querySelector<HTMLElement>('.toasts .toast:last-child');
    t?.addEventListener('click', () => {
      if (restored || msgs.length) return;
      restored = true;
      msgs = old;
      paint();
      persist();
    });
  });
  on(input, 'keydown', (e) => {
    if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      void ask();
    } else if (e.key === 'Escape') {
      e.preventDefault();
      if (busy) void api.aiStop();
      else ui.focusList();
    }
    e.stopPropagation();
  });

  aiConfig.sub(paintBanner);
  paintBanner();
  void loadAiConfig();
  void api
    .aiHistoryGet()
    .then((v) => {
      if (Array.isArray(v)) msgs = (v as Msg[]).filter((m) => m && typeof m.text === 'string' && ['user', 'assistant', 'error'].includes(m.role));
      paint();
    })
    .catch(() => paint());

  return {
    el,
    focus: () => {
      void loadAiConfig();
      input.focus();
    },
  };
};
