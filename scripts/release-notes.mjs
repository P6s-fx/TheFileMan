#!/usr/bin/env node
// Turns one version's section of CHANGELOG.md into the release record the
// p6-updates service stores (docs/07-UPDATES.md). Run by .github/workflows/release-notes.yml.
//
//   node scripts/release-notes.mjs 0.12.0 [--since 0.9.0] [--assets assets.txt] [--sums SHA256SUMS.txt] [--repo P6s-fx/TheFileMan]
//
// --since: the previous published release; versions between it and this one are included too.
// --assets: one asset file name per line (from `gh release view`); --sums: sha256sum output.
// Prints JSON on stdout.
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const args = process.argv.slice(2);
const opt = (name) => {
  const i = args.indexOf(name);
  return i >= 0 ? args[i + 1] : undefined;
};
const version = (args[0] ?? '').replace(/^v/, '');
if (!/^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/.test(version)) {
  console.error('usage: release-notes.mjs <version> [--assets file] [--sums file] [--repo owner/name]');
  process.exit(2);
}
const repo = opt('--repo') ?? process.env.GITHUB_REPOSITORY ?? 'P6s-fx/TheFileMan';
const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const changelog = readFileSync(join(root, 'CHANGELOG.md'), 'utf8').replace(/\r\n/g, '\n');

// ── The version's section, and those of versions never released on their own ──

const lines = changelog.split('\n');
const cmp = (a, b) => {
  const pa = a.split(/[.-]/).map((x) => (/^\d+$/.test(x) ? Number(x) : x));
  const pb = b.split(/[.-]/).map((x) => (/^\d+$/.test(x) ? Number(x) : x));
  for (let i = 0; i < 3; i++) if (pa[i] !== pb[i]) return pa[i] < pb[i] ? -1 : 1;
  return 0;
};
/** Every `## [x.y.z] - date` heading: [version, line index], newest first as written. */
const headings = lines.flatMap((l, i) => {
  const m = l.match(/^## \[(\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?)\]/);
  return m ? [[m[1], i]] : [];
});
const own = headings.find(([v]) => v === version);
if (!own) {
  console.error(`CHANGELOG.md has no section for ${version}`);
  process.exit(1);
}
const dateMatch = lines[own[1]].match(/(\d{4}-\d{2}-\d{2})/);
if (!dateMatch) {
  console.error(`The ${version} heading has no date (## [${version}] - YYYY-MM-DD)`);
  process.exit(1);
}
// --since 0.9.0: also carry 0.10.0 … up to this version, which were never released on their own.
const since = opt('--since')?.replace(/^v/, '');
const included = headings
  .filter(([v]) => v === version || (since && cmp(v, since) > 0 && cmp(v, version) < 0))
  .sort((a, b) => cmp(b[0], a[0]));
const sectionOf = (start) => {
  let end = lines.findIndex((l, i) => i > start && /^## /.test(l));
  if (end < 0) end = lines.length;
  return lines.slice(start + 1, end);
};

/** Markdown to plain text: the app and website show notes as text, never HTML. */
const plain = (s) =>
  s
    .replace(/\[([^\]]+)\]\([^)]*\)/g, '$1') // links
    .replace(/\*\*([^*]+)\*\*/g, '$1') // bold
    .replace(/(^|[^*])\*([^*]+)\*/g, '$1$2') // italic
    .replace(/`([^`]+)`/g, '$1') // code
    .replace(/\s+/g, ' ')
    .trim();

const KEYS = { added: 'added', changed: 'changed', fixed: 'fixed', security: 'security', removed: 'changed', deprecated: 'changed' };
const out = { date: dateMatch[1], added: [], changed: [], fixed: [], security: [], assets: [] };

/** One section's notes into `out`; returns its summary text. */
const readSection = (section) => {
  const summary = [];
  let key = null;
  let prefix = ''; // "Removed: " for notes under ### Removed (they are listed with Changed)
  let note = null; // the note being read
  let detail = false; // the last line added was a detail
  for (const raw of section) {
    const heading = raw.match(/^###\s+(.+?)\s*$/);
    if (heading) {
      const k = heading[1].toLowerCase();
      key = KEYS[k] ?? 'changed';
      prefix = k === 'removed' ? 'Removed: ' : k === 'deprecated' ? 'Deprecated: ' : '';
      note = null;
      continue;
    }
    if (!key) {
      // Text between the version heading and the first ###: the summary.
      if (raw.trim() && !raw.startsWith('#')) summary.push(raw.trim());
      continue;
    }
    const top = raw.match(/^- (.*)$/);
    const sub = raw.match(/^\s{2,}[-*] (.*)$/);
    if (top) {
      note = { text: prefix + top[1], details: [] };
      out[key].push(note);
      detail = false;
    } else if (sub && note) {
      note.details.push(sub[1]);
      detail = true;
    } else if (raw.trim() && note) {
      // A wrapped line continues the last text.
      if (detail) note.details[note.details.length - 1] += ` ${raw.trim()}`;
      else note.text += ` ${raw.trim()}`;
    }
  }
  return summary.join(' ');
};

let sum = '';
for (const [v, at] of included) {
  const s = readSection(sectionOf(at));
  if (v === version) sum = s;
}
for (const k of ['added', 'changed', 'fixed', 'security']) {
  out[k] = out[k].map((n) => {
    const r = { text: plain(n.text) };
    const d = n.details.map(plain).filter(Boolean);
    if (d.length) r.details = d;
    return r;
  });
}
const earlier = included.map(([v]) => v).filter((v) => v !== version);
if (earlier.length) {
  const range = earlier.length === 1 ? earlier[0] : `${earlier[earlier.length - 1]} to ${earlier[0]}`;
  sum = `${sum} Also includes everything from ${range}, which were not released on their own.`.trim();
}
sum = plain(sum);
if (sum) out.summary = sum.length > 300 ? `${sum.slice(0, 297)}…` : sum;

// ── Downloads ────────────────────────────────────────────────────────────────

/** Which OS and installer kind a release file is; null for files that are not installers. */
const classify = (name) => {
  const n = name.toLowerCase();
  if (n.endsWith('.sig') || n.endsWith('.json') || n.endsWith('.txt') || n.endsWith('.tar.gz') || n.endsWith('.zip')) return null;
  if (n.endsWith('-setup.exe') || n.endsWith('.exe')) return { os: 'windows', kind: 'setup' };
  if (n.endsWith('.msi')) return { os: 'windows', kind: 'msi' };
  if (n.endsWith('.appimage')) return { os: 'linux', kind: 'appimage' };
  if (n.endsWith('.deb')) return { os: 'linux', kind: 'deb' };
  if (n.endsWith('.rpm')) return { os: 'linux', kind: 'rpm' };
  if (n.endsWith('.dmg')) return { os: 'macos', kind: 'dmg' };
  return null;
};

const sums = new Map();
if (opt('--sums')) {
  for (const l of readFileSync(opt('--sums'), 'utf8').split(/\r?\n/)) {
    const m = l.match(/^([0-9a-f]{64})\s+\*?(.+)$/i);
    if (m) sums.set(m[2].trim(), m[1].toLowerCase());
  }
}
if (opt('--assets')) {
  const names = readFileSync(opt('--assets'), 'utf8').split(/\r?\n/).map((s) => s.trim()).filter(Boolean);
  for (const name of names) {
    const c = classify(name);
    if (!c) continue;
    out.assets.push({
      ...c,
      name,
      url: `https://github.com/${repo}/releases/download/v${version}/${encodeURIComponent(name)}`,
      sha256: sums.get(name) ?? '',
    });
  }
}

process.stdout.write(`${JSON.stringify(out, null, 2)}\n`);
