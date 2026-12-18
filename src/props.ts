// Properties: details, folder size counted in Rust, and file checksums.
// Its own module so it loads only when Properties opens.
import { api, errText, type DirSize } from './api';
import { infoTable, modal, toast } from './dialogs';
import { formatDate, formatSize, h, on, parentOf } from './dom';
import { typeLabel } from './icons';

const ALGOS: [string, string][] = [['md5', 'MD5'], ['sha1', 'SHA-1'], ['sha256', 'SHA-256'], ['crc32', 'CRC32']];

const newId = (): number => crypto.getRandomValues(new Uint32Array(1))[0] || 1;

/** The checksum section: pick an algorithm, see the value, compare it with the clipboard. */
const checksums = (path: string, running: Set<number>): HTMLElement => {
  const out = h('code', { class: 'hs-value', text: '' });
  const status = h('div', { class: 'hs-status ix-dim', role: 'status', text: 'Pick one to calculate it.' });
  const copy = h('button', { class: 'btn', text: 'Copy', disabled: true });
  const compare = h('button', { class: 'btn', text: 'Compare with clipboard', disabled: true });
  const seg = h('div', { class: 'seg', role: 'radiogroup', 'aria-label': 'Checksum' });
  let current = 0;
  const run = (algo: string, label: string): void => {
    if (current) void api.dirSizeCancel(current).catch(() => {});
    const id = newId();
    current = id;
    running.add(id);
    for (const b of seg.children) b.classList.toggle('on', (b as HTMLElement).dataset.v === algo);
    out.textContent = '';
    copy.disabled = compare.disabled = true;
    status.className = 'hs-status ix-dim';
    status.textContent = `Calculating ${label}…`;
    api
      .fileHash(id, path, algo, ([d, t]) => {
        if (current === id) status.textContent = `Calculating ${label}… ${t ? Math.round((d / t) * 100) : 0}%`;
      })
      .then(
        (v) => {
          if (current !== id) return;
          out.textContent = v;
          status.textContent = label;
          copy.disabled = compare.disabled = false;
        },
        (e) => {
          if (current === id && errText(e) !== 'Cancelled') status.textContent = errText(e);
        },
      )
      .finally(() => running.delete(id));
  };
  for (const [v, label] of ALGOS) {
    const b = h('button', { 'data-v': v, role: 'radio', text: label });
    on(b, 'click', () => run(v, label));
    seg.append(b);
  }
  on(copy, 'click', () => void navigator.clipboard.writeText(out.textContent ?? '').then(() => toast('Checksum copied', 'ok')));
  on(compare, 'click', async () => {
    const clip = (await navigator.clipboard.readText().catch(() => '')).trim().toLowerCase().replace(/^0x/, '');
    const same = !!clip && clip === (out.textContent ?? '').toLowerCase();
    status.className = `hs-status ${same ? 'hs-ok' : 'hs-bad'}`;
    status.textContent = clip ? (same ? 'Match: the clipboard has the same checksum.' : 'No match: the clipboard has a different value.') : 'The clipboard has no text.';
  });
  return h('div', { class: 'hs' }, h('div', { class: 'set-label', text: 'Checksum' }), seg, out, status, h('div', { class: 'ix-actions' }, copy, compare));
};

const sizeText = (bytes: number): string =>
  bytes < 1024 ? `${bytes} ${bytes === 1 ? 'byte' : 'bytes'}` : `${formatSize(bytes)} (${bytes.toLocaleString()} bytes)`;

export const properties = async (path: string): Promise<void> => {
  const running = new Set<number>();
  try {
    const e = await api.stat(path);
    const table = infoTable([
      ['Name', e.name],
      ['Type', typeLabel(e.is_dir, e.ext)],
      ['Location', parentOf(e.path) ?? e.path],
      ['Size', e.is_dir ? 'Counting…' : sizeText(e.size)],
      ...(e.is_dir ? ([['Contains', '']] as [string, string][]) : []),
      ['Modified', formatDate(e.modified)],
      ['Hidden', e.hidden ? 'Yes' : 'No'],
    ]);
    // Folder size on demand: counted in Rust while the dialog is open, stopped on close.
    let id = 0;
    if (e.is_dir) {
      id = newId();
      const [sizeCell, inCell] = [3, 4].map((i) => (table as HTMLTableElement).rows[i].cells[1]);
      const show = (s: DirSize, done: boolean): void => {
        sizeCell.textContent = `${sizeText(s.bytes)}${done ? '' : ' …'}`;
        inCell.textContent = `${s.files.toLocaleString()} files, ${s.dirs.toLocaleString()} folders${s.skipped ? ` (${s.skipped.toLocaleString()} could not be read)` : ''}`;
      };
      api.dirSize(id, e.path, (s) => show(s, false)).then(
        (s) => show(s, true),
        (er) => {
          if (errText(er) !== 'Cancelled') sizeCell.textContent = errText(er);
        },
      );
    }
    const body = e.is_dir ? table : h('div', {}, table, checksums(e.path, running));
    await modal({ title: `${e.name} · Properties`, body, buttons: [{ label: 'Close', value: 'close', primary: true }] });
    if (id) void api.dirSizeCancel(id).catch(() => {});
    for (const r of running) void api.dirSizeCancel(r).catch(() => {});
  } catch (err) {
    toast(errText(err), 'error');
  }
};

