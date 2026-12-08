#!/usr/bin/env node
// Draws .github/readme/contributors.svg: the project's initiator in the centre,
// every other contributor on orbits around them, sized by commits.
//
//   node scripts/contributors-map.mjs            # real data from the GitHub API
//   node scripts/contributors-map.mjs --demo 14  # fake contributors, to check the layout
//
// GITHUB_TOKEN (or GH_TOKEN) is optional; it only raises the API rate limit.
// Avatars are embedded as data URIs because GitHub shows README SVGs as images,
// and images inside an image may not load anything from outside.

import { writeFile, mkdir } from 'node:fs/promises';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const REPO = process.env.REPO || 'P6s-fx/TheFileMan';
const INITIATOR = 'P6s-fx';
const INITIATOR_NAME = 'Param Suthar · P6s';
const OUT = resolve(dirname(fileURLToPath(import.meta.url)), '../.github/readme/contributors.svg');

const W = 960, H = 724, CX = W / 2, CY = 338;
const ORBITS = [ // radius and how many seats each orbit holds
  { rx: 230, ry: 172, seats: 8 },
  { rx: 385, ry: 252, seats: 14 },
];
const C = {
  bg: '#141416', panel: '#1b1b1e', line: '#2a2a2f', text: '#e9e9ec', dim: '#8d8d96',
  amber: '#f2b33d', blue: '#3d8bfd', sky: '#7cc4ff',
};

const token = process.env.GITHUB_TOKEN || process.env.GH_TOKEN;
const headers = { 'User-Agent': 'p6-contributors-map', Accept: 'application/vnd.github+json', ...(token ? { Authorization: `Bearer ${token}` } : {}) };

const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&apos;' })[c]);

async function contributors() {
  const demo = process.argv.indexOf('--demo');
  if (demo > 0) {
    const n = Number(process.argv[demo + 1] || 10);
    return [{ login: INITIATOR, contributions: 120, avatar: null },
      ...Array.from({ length: n }, (_, i) => ({ login: `contributor-${i + 1}`, contributions: Math.max(1, 40 - i * 3), avatar: null }))];
  }
  const res = await fetch(`https://api.github.com/repos/${REPO}/contributors?per_page=100`, { headers });
  if (!res.ok) throw new Error(`GitHub API ${res.status}: ${await res.text()}`);
  const list = (await res.json()).filter((u) => u.type === 'User' && !u.login.endsWith('[bot]'));
  return Promise.all(list.map(async (u) => ({ login: u.login, contributions: u.contributions, avatar: await avatar(u.avatar_url) })));
}

async function avatar(url) {
  try {
    const res = await fetch(`${url}${url.includes('?') ? '&' : '?'}s=128`);
    if (!res.ok) return null;
    const type = res.headers.get('content-type') || 'image/png';
    return `data:${type};base64,${Buffer.from(await res.arrayBuffer()).toString('base64')}`;
  } catch { return null; }
}

// One round face: the avatar clipped to a circle, or initials if it could not load.
function face(id, x, y, r, u, ring) {
  const initials = esc(u.login.replace(/[^a-z0-9]/gi, '').slice(0, 2).toUpperCase());
  return `
    <clipPath id="c${id}"><circle cx="${x}" cy="${y}" r="${r}"/></clipPath>
    <circle cx="${x}" cy="${y}" r="${r + 4}" fill="${C.bg}" stroke="${ring}" stroke-width="2"/>
    ${u.avatar
      ? `<image href="${u.avatar}" x="${x - r}" y="${y - r}" width="${2 * r}" height="${2 * r}" clip-path="url(#c${id})" preserveAspectRatio="xMidYMid slice"/>`
      : `<circle cx="${x}" cy="${y}" r="${r}" fill="${C.line}"/><text x="${x}" y="${y + r * 0.3}" text-anchor="middle" class="mono" font-size="${r * 0.8}" fill="${C.text}">${initials}</text>`}`;
}

function draw(all) {
  const lead = all.find((u) => u.login.toLowerCase() === INITIATOR.toLowerCase()) || { login: INITIATOR, contributions: 0, avatar: null };
  const crew = all.filter((u) => u !== lead).sort((a, b) => b.contributions - a.contributions);
  const commits = all.reduce((n, u) => n + u.contributions, 0);
  const max = Math.max(1, ...crew.map((u) => u.contributions));

  // Seat everyone: inner orbit first. Unused seats on the inner orbit stay open.
  const seats = [];
  let left = crew.slice();
  ORBITS.forEach((o, k) => {
    const take = left.splice(0, o.seats);
    const count = k === 0 ? o.seats : take.length;
    for (let i = 0; i < count; i++) {
      const a = (-90 + (360 / count) * i + 360 / count / 2) * Math.PI / 180;
      seats.push({ x: CX + o.rx * Math.cos(a), y: CY + o.ry * Math.sin(a), user: take[i] || null, orbit: k });
    }
  });
  const extra = left.length; // more than the orbits hold: shown as "+N"

  let out = '';
  // orbits
  ORBITS.forEach((o, k) => {
    out += `<ellipse class="orbit o${k}" cx="${CX}" cy="${CY}" rx="${o.rx}" ry="${o.ry}"/>`;
  });
  // spokes and people
  seats.forEach((s, i) => {
    if (s.user) {
      const r = 18 + Math.round(10 * Math.log1p(s.user.contributions) / Math.log1p(max));
      out += `<line class="spoke" x1="${CX}" y1="${CY}" x2="${s.x.toFixed(1)}" y2="${s.y.toFixed(1)}" style="animation-delay:${(i * 0.15).toFixed(2)}s"/>`;
      out += `<g class="pop" style="animation-delay:${(0.3 + i * 0.12).toFixed(2)}s">
        <a href="https://github.com/${esc(s.user.login)}">${face(i, s.x.toFixed(1), s.y.toFixed(1), r, s.user, s.orbit ? C.sky : C.blue)}</a>
        <text x="${s.x.toFixed(1)}" y="${(s.y + r + 18).toFixed(1)}" text-anchor="middle" class="mono" font-size="12" fill="${C.text}">@${esc(s.user.login)}</text>
        <text x="${s.x.toFixed(1)}" y="${(s.y + r + 32).toFixed(1)}" text-anchor="middle" class="mono" font-size="10.5" fill="${C.dim}">${s.user.contributions} commit${s.user.contributions === 1 ? '' : 's'}</text>
      </g>`;
    } else {
      out += `<g class="seat" style="animation-delay:${(i * 0.4).toFixed(1)}s">
        <circle cx="${s.x.toFixed(1)}" cy="${s.y.toFixed(1)}" r="20" fill="${C.bg}" stroke="${C.dim}" stroke-width="1.5" stroke-dasharray="4 4"/>
        <text x="${s.x.toFixed(1)}" y="${(s.y + 6).toFixed(1)}" text-anchor="middle" class="mono" font-size="18" fill="${C.dim}">+</text>
      </g>`;
    }
  });
  if (extra > 0) {
    out += `<text x="${W - 40}" y="${H - 78}" text-anchor="end" class="mono" font-size="13" fill="${C.sky}">+${extra} more on GitHub</text>`;
  }

  // the initiator
  const R = 52;
  out += `
    <circle class="pulse" cx="${CX}" cy="${CY}" r="${R + 10}" fill="none" stroke="${C.amber}" stroke-width="2"/>
    <a href="https://github.com/${esc(lead.login)}">${face('lead', CX, CY, R, lead, C.amber)}</a>
    <rect x="${CX - 62}" y="${CY + R + 14}" width="124" height="22" rx="11" fill="${C.amber}"/>
    <text x="${CX}" y="${CY + R + 29}" text-anchor="middle" class="mono" font-size="11.5" font-weight="700" fill="#1a1407">INITIATOR</text>
    <text x="${CX}" y="${CY + R + 56}" text-anchor="middle" class="sans" font-size="15" font-weight="600" fill="${C.text}">@${esc(lead.login)}</text>
    <text x="${CX}" y="${CY + R + 74}" text-anchor="middle" class="sans" font-size="12" fill="${C.dim}">${esc(INITIATOR_NAME)}</text>`;

  const people = all.length;
  const open = seats.filter((s) => !s.user).length;
  const date = new Date().toISOString().slice(0, 10);

  return `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}" role="img" aria-label="P6 File Manager contributor map: ${people} contributor${people === 1 ? '' : 's'}, initiator @${esc(lead.login)} in the centre">
  <style>
    .mono { font-family: 'Cascadia Code', 'JetBrains Mono', Consolas, ui-monospace, monospace; }
    .sans { font-family: 'Segoe UI', -apple-system, 'Helvetica Neue', Ubuntu, sans-serif; }
    .orbit { fill: none; stroke: ${C.line}; stroke-width: 1.5; stroke-dasharray: 2 7; }
    .o0 { animation: drift 40s linear infinite; }
    .o1 { animation: drift 60s linear infinite reverse; }
    .spoke { stroke: ${C.amber}; stroke-opacity: .35; stroke-width: 1.2; stroke-dasharray: 400; stroke-dashoffset: 400; animation: draw 1.4s ease-out forwards; }
    .pop { opacity: 0; animation: pop .6s ease-out forwards; }
    .seat { animation: breathe 4s ease-in-out infinite; }
    .pulse { transform-origin: ${CX}px ${CY}px; animation: pulse 3s ease-out infinite; }
    @keyframes drift { to { stroke-dashoffset: -180; } }
    @keyframes draw { to { stroke-dashoffset: 0; } }
    @keyframes pop { to { opacity: 1; } }
    @keyframes breathe { 0%, 100% { opacity: .35; } 50% { opacity: .8; } }
    @keyframes pulse { 0% { opacity: .7; transform: scale(1); } 100% { opacity: 0; transform: scale(1.35); } }
    @media (prefers-reduced-motion: reduce) { * { animation: none !important; } .spoke { stroke-dashoffset: 0; } .pop { opacity: 1; } }
  </style>
  <rect width="${W}" height="${H}" rx="14" fill="${C.bg}"/>
  <rect x=".5" y=".5" width="${W - 1}" height="${H - 1}" rx="14" fill="none" stroke="${C.line}"/>
  <text x="28" y="40" class="mono" font-size="13" fill="${C.dim}">PS C:\\&gt; <tspan fill="${C.text}">p6 contributors --map</tspan></text>
  ${out}
  <line x1="28" y1="${H - 52}" x2="${W - 28}" y2="${H - 52}" stroke="${C.line}"/>
  <text x="28" y="${H - 24}" class="mono" font-size="12.5" fill="${C.dim}"><tspan fill="${C.amber}">${people}</tspan> contributor${people === 1 ? '' : 's'}  ·  <tspan fill="${C.amber}">${commits}</tspan> commits${open ? `  ·  <tspan fill="${C.sky}">${open}</tspan> open seat${open === 1 ? '' : 's'} on the inner orbit` : ''}</text>
  <text x="${W - 28}" y="${H - 24}" text-anchor="end" class="mono" font-size="12.5" fill="${C.dim}">updated ${date}</text>
</svg>
`;
}

const svg = draw(await contributors());
await mkdir(dirname(OUT), { recursive: true });
await writeFile(OUT, svg);
console.log(`wrote ${OUT} (${(svg.length / 1024).toFixed(1)} KB)`);
