// Richer previews (docs/02-FEATURES.md A13.6–A13.11): code with colours,
// Markdown, fonts, hex, mail, certificates and programs. Loaded by the viewer
// on first use. Everything is built with DOM calls and text nodes only.
import { api, errText, type CodeView, type DetailSection, type Entry, type MdNode } from './api';
import { formatSize, h, on } from './dom';

const note = (text: string): HTMLElement => h('div', { class: 'v-note', text });

// ── Code (A13.6) ────────────────────────────────────────────────────────────

const CLS = ['', 'kw', 'str', 'com', 'num', 'ty', 'meta', 'tag', 'attr', 'key', 'fn'];
/** More spans than this and the rest is shown plain (keeps very busy files quick). */
const MAX_SPANS = 60_000 * 3;

const coloured = (c: CodeView): DocumentFragment => {
  const frag = document.createDocumentFragment();
  const t = c.text;
  let at = 0;
  const n = Math.min(c.spans.length, MAX_SPANS);
  for (let i = 0; i + 2 < n; i += 3) {
    const s = c.spans[i];
    const len = c.spans[i + 1];
    if (s < at) continue;
    if (s > at) frag.append(t.slice(at, s));
    frag.append(h('span', { class: `sx-${CLS[c.spans[i + 2]] ?? ''}`, text: t.slice(s, s + len) }));
    at = s + len;
  }
  if (at < t.length) frag.append(t.slice(at));
  return frag;
};

let wrapCode = false;

export const code = async (e: Entry): Promise<Node> => {
  const c = await api.viewCode(e.path);
  if (c.binary) return hex(e);
  const lines = c.text.length ? c.text.split('\n').length - (c.text.endsWith('\n') ? 1 : 0) : 0;
  const gutter = h('pre', { class: 'v-gutter', 'aria-hidden': 'true' });
  gutter.textContent = Array.from({ length: Math.max(1, lines) }, (_, i) => i + 1).join('\n');
  const pre = h('pre', { class: 'v-code' });
  pre.append(coloured(c));
  const body = h('div', { class: `v-codebox${wrapCode ? ' wrap' : ''}` }, gutter, pre);
  const wrap = h('button', { class: 'btn', text: 'Wrap', 'aria-pressed': String(wrapCode), title: 'Wrap long lines' });
  on(wrap, 'click', () => {
    wrapCode = !wrapCode;
    body.classList.toggle('wrap', wrapCode);
    wrap.setAttribute('aria-pressed', String(wrapCode));
  });
  const info = [c.lang, `${lines.toLocaleString()} line${lines === 1 ? '' : 's'}`].filter(Boolean).join(' · ');
  const bar = h('div', { class: 'v-bar' }, h('span', { class: 'muted', text: info }), wrap);
  const scroll = h('div', { class: 'v-scroll' }, body);
  if (c.truncated) scroll.append(note('Large file: only the first 5 MB is shown.'));
  else if (!c.spans.length && c.lang && c.text.length > 1024 * 1024) scroll.append(note('Large file: shown without colours.'));
  return h('div', { class: 'v-col' }, bar, scroll);
};

// ── Markdown (A13.7) ────────────────────────────────────────────────────────

const SAFE_LINK = /^(https?:|mailto:)/i;
const TAGS = new Set(['p', 'h1', 'h2', 'h3', 'h4', 'h5', 'h6', 'blockquote', 'ul', 'li', 'em', 'strong', 'del', 'table', 'tr', 'th', 'td', 'sup']);

const plainText = (n: MdNode): string => (n.text ?? '') + (n.c ?? []).map(plainText).join('');

const mdNode = (n: MdNode): Node => {
  const kids = (el: HTMLElement): HTMLElement => {
    for (const c of n.c ?? []) el.append(mdNode(c));
    return el;
  };
  switch (n.t) {
    case 'text':
      return document.createTextNode(n.text ?? '');
    case 'code':
      return h('code', { text: n.text ?? '' });
    case 'br':
      return h('br');
    case 'hr':
      return h('hr');
    case 'pre':
      return h('pre', { class: 'v-md-pre', title: n.href ?? '' }, h('code', { text: plainText(n) }));
    case 'ol':
      return kids(h('ol', n.n && n.n !== 1 ? { start: String(n.n) } : {}));
    case 'task':
      return h('input', { type: 'checkbox', disabled: '', ...(n.n ? { checked: '' } : {}), 'aria-label': n.n ? 'Done' : 'Not done' });
    case 'img':
      // Pictures are never fetched: show what they are.
      return h('span', { class: 'v-md-img', text: `[Picture: ${plainText(n) || n.href || ''}]`, title: n.href ?? '' });
    case 'a': {
      const href = n.href ?? '';
      if (!SAFE_LINK.test(href)) return kids(h('span', { class: 'v-md-link-off', title: href }));
      const a = kids(h('a', { href: '#', title: href }));
      on(a, 'click', (ev) => {
        ev.preventDefault();
        void api.openLink(href);
      });
      return a;
    }
    case 'footnote':
      return kids(h('div', { class: 'v-md-foot' }, h('sup', { text: n.text ?? '' })));
    case 'note':
      return note(n.text ?? '');
    case 'doc':
      return kids(h('div', { class: 'v-md' }));
    default:
      if (n.t === 'tr' && n.text === 'head') return kids(h('tr', { class: 'head' }));
      return kids(h((TAGS.has(n.t) ? n.t : 'span') as keyof HTMLElementTagNameMap));
  }
};

export const markdown = async (e: Entry): Promise<Node> => {
  const tree = await api.viewMarkdown(e.path);
  const rendered = h('div', { class: 'v-scroll' }, mdNode(tree));
  let source: Node | null = null;
  const holder = h('div', { class: 'v-col' }, rendered);
  const btn = h('button', { class: 'btn', text: 'Source', 'aria-pressed': 'false' });
  on(btn, 'click', async () => {
    const showing = btn.getAttribute('aria-pressed') === 'true';
    btn.setAttribute('aria-pressed', String(!showing));
    if (showing) return void holder.replaceChildren(rendered);
    source ??= await code(e).catch((err) => note(errText(err)));
    holder.replaceChildren(source);
  });
  return h('div', { class: 'v-col' }, h('div', { class: 'v-bar' }, h('span', { class: 'muted', text: 'Markdown' }), btn), holder);
};

// ── Hex (A13.9) ─────────────────────────────────────────────────────────────

const ROW = 16;
const PAGE = 64 * 1024;
const LINE_H = 20;

export const hex = async (e: Entry): Promise<Node> => {
  const first = await api.viewHex(e.path, 0, PAGE);
  const size = first.size;
  const rows = Math.ceil(size / ROW);
  const pages = new Map<number, Uint8Array>([[0, Uint8Array.from(first.bytes)]]);
  const loading = new Set<number>();
  const digits = Math.max(8, size.toString(16).length);
  const scroll = h('div', { class: 'v-scroll v-hex', tabindex: '0', role: 'region', 'aria-label': `Hex view of ${e.name}` });
  const spacer = h('div', { class: 'v-hex-spacer' });
  const lines = h('pre', { class: 'v-hex-lines' });
  spacer.style.height = `${rows * LINE_H}px`;
  spacer.append(lines);
  scroll.append(spacer);
  const byteAt = (i: number): number | undefined => pages.get(Math.floor(i / PAGE))?.[i % PAGE];
  const paint = (): void => {
    const top = Math.max(0, Math.floor(scroll.scrollTop / LINE_H) - 5);
    const end = Math.min(rows, top + Math.ceil(scroll.clientHeight / LINE_H) + 10);
    const want = new Set<number>();
    const out: string[] = [];
    for (let r = top; r < end; r++) {
      const off = r * ROW;
      let hx = '';
      let tx = '';
      for (let j = 0; j < ROW; j++) {
        const i = off + j;
        if (i >= size) {
          hx += '   ';
          continue;
        }
        const b = byteAt(i);
        if (b === undefined) {
          want.add(Math.floor(i / PAGE));
          hx += '.. ';
          tx += ' ';
        } else {
          hx += b.toString(16).padStart(2, '0') + ' ';
          tx += b >= 32 && b < 127 ? String.fromCharCode(b) : '·';
        }
        if (j === 7) hx += ' ';
      }
      out.push(`${off.toString(16).padStart(digits, '0')}  ${hx} ${tx}`);
    }
    lines.style.transform = `translateY(${top * LINE_H}px)`;
    lines.textContent = out.join('\n');
    for (const p of want)
      if (!loading.has(p)) {
        loading.add(p);
        void api.viewHex(e.path, p * PAGE, PAGE).then((pg) => {
          pages.set(p, Uint8Array.from(pg.bytes));
          // Keep memory bounded on huge files: drop pages far from view.
          if (pages.size > 64) for (const k of pages.keys()) if (Math.abs(k - p) > 16) pages.delete(k);
          loading.delete(p);
          paint();
        }, () => loading.delete(p));
      }
  };
  let raf = 0;
  on(scroll, 'scroll', () => {
    cancelAnimationFrame(raf);
    raf = requestAnimationFrame(paint);
  });
  requestAnimationFrame(paint);
  const bar = h('div', { class: 'v-bar' }, h('span', { class: 'muted', text: `${formatSize(size)} · ${size.toLocaleString()} bytes` }));
  return h('div', { class: 'v-col' }, bar, scroll);
};

// ── Mail (A13.10) ───────────────────────────────────────────────────────────

export const mail = async (e: Entry): Promise<Node> => {
  const m = await api.viewMail(e.path);
  const rows: [string, string][] = [
    ['From', m.from],
    ['To', m.to],
    ['Cc', m.cc],
    ['Date', m.date],
  ].filter(([, v]) => v) as [string, string][];
  const head = h('div', { class: 'v-mail-head' }, h('h2', { text: m.subject || '(no subject)' }), table(rows));
  const parts: Node[] = [head];
  if (m.attachments.length)
    parts.push(
      h(
        'div',
        { class: 'v-mail-att' },
        h('span', { class: 'muted', text: `${m.attachments.length} attachment${m.attachments.length === 1 ? '' : 's'}: ` }),
        ...m.attachments.map((a) => h('span', { class: 'chip', title: a.mime, text: `${a.name} (${formatSize(a.size)})` })),
      ),
    );
  parts.push(h('pre', { class: 'v-text', text: m.text || '(This message has no text.)' }));
  return h('div', { class: 'v-scroll' }, h('div', { class: 'v-doc' }, ...parts));
};

// ── Details: certificates, programs (A13.11) and fonts (A13.8) ──────────────

const table = (rows: [string, string][]): HTMLElement =>
  h('table', { class: 'v-kv' }, ...rows.map(([k, v]) => h('tr', {}, h('th', { text: k }), h('td', { text: v }))));

const sections = (list: DetailSection[]): HTMLElement =>
  h(
    'div',
    { class: 'v-doc' },
    ...list.map((s) =>
      h('section', { class: 'v-page' }, h('h3', { text: s.title }, ...(s.warn ? [h('span', { class: 'v-warn', text: s.warn })] : [])), table(s.rows)),
    ),
  );

export const details = async (e: Entry, kind: 'cert' | 'program'): Promise<Node> => h('div', { class: 'v-scroll' }, sections(await api.viewDetails(e.path, kind)));

let fontSeq = 0;
let lastFace: FontFace | null = null;
const SAMPLE = 'The quick brown fox jumps over the lazy dog.';

export const font = async (e: Entry): Promise<Node> => {
  const family = `p6-preview-${++fontSeq}`;
  const url = await api.viewOpen(e.path);
  const face = new FontFace(family, `url("${url}")`);
  const info = api.viewDetails(e.path, 'font').catch(() => [] as DetailSection[]);
  try {
    await face.load();
    if (lastFace) document.fonts.delete(lastFace);
    document.fonts.add(face);
    lastFace = face;
  } catch {
    return note('This font could not be loaded.');
  }
  const sample = (text: string, px: number): HTMLElement => {
    const el = h('div', { class: 'v-font-line', text });
    el.style.fontFamily = `"${family}"`;
    el.style.fontSize = `${px}px`;
    return el;
  };
  const doc = h(
    'div',
    { class: 'v-doc' },
    sample('ABCDEFGHIJKLMNOPQRSTUVWXYZ', 28),
    sample('abcdefghijklmnopqrstuvwxyz', 28),
    sample('0123456789 .,;:!?&@()[]{}', 28),
    ...[12, 16, 24, 36, 48].map((px) => sample(SAMPLE, px)),
  );
  const list = await info;
  if (list.length) doc.prepend(sections(list));
  return h('div', { class: 'v-scroll' }, doc);
};
