// Settings dialog: appearance, files, terminal, AI providers, about.
import { getVersion } from '@tauri-apps/api/app';
import { installedEditors } from './editors';
import { h, on } from './dom';
import { titleBar, trapFocus } from './dialogs';
import { DEFAULT_SETTINGS, settings, updateSettings, type Settings } from './store';
import { ACCENT_PRESETS, SELECTION_PRESETS } from './theme';
import { refresh } from './actions';
import { clearRecent } from './recent';
import { api } from './api';
import { listShells } from './terminal';
import { buildAiSettings } from './aisettings';
import { buildUpdatesSettings } from './updates';
import type { OpenHow } from './filetypes';
import { save as saveDialog } from '@tauri-apps/plugin-dialog';
import { TAG_COLORS, tagNames, tagTick, tagsCount } from './tagstate';
import { confirmDialog, toast } from './dialogs';
import { errText } from './api';
import { indexStatus } from './indexstate';
import { actionsSection, aliasesRow, shortcutsSection } from './settings15';

const row = (label: string, hint: string, control: Node): HTMLElement =>
  h('div', { class: 'set-row' }, h('div', { class: 'set-text' }, h('div', { class: 'set-label', text: label }), hint ? h('div', { class: 'set-hint', text: hint }) : null), h('div', { class: 'set-control' }, control));

const segmented = <K extends keyof Settings>(key: K, options: [Settings[K], string][]): HTMLElement => {
  const wrap = h('div', { class: 'seg', role: 'radiogroup' });
  const paint = (): void => {
    for (const b of wrap.children) b.classList.toggle('on', (b as HTMLElement).dataset.v === String(settings.get()[key]));
  };
  for (const [v, label] of options) {
    const b = h('button', { 'data-v': String(v), role: 'radio', text: label });
    on(b, 'click', () => updateSettings({ [key]: v } as Partial<Settings>));
    wrap.append(b);
  }
  paint();
  settings.sub(paint);
  return wrap;
};

const colorPicker = (key: 'accent' | 'selection', presets: string[]): HTMLElement => {
  const custom = h('input', { type: 'color', class: 'swatch-input', 'aria-label': 'Custom colour' });
  const wrap = h('div', { class: 'swatches' });
  const paint = (): void => {
    const cur = settings.get()[key].toLowerCase();
    custom.value = cur;
    for (const s of wrap.querySelectorAll<HTMLElement>('.swatch')) s.classList.toggle('on', s.dataset.v === cur);
  };
  for (const c of presets) {
    const s = h('button', { class: 'swatch', 'data-v': c.toLowerCase(), title: c, 'aria-label': `Colour ${c}` });
    s.style.background = c;
    on(s, 'click', () => updateSettings({ [key]: c } as Partial<Settings>));
    wrap.append(s);
  }
  on(custom, 'input', () => updateSettings({ [key]: custom.value } as Partial<Settings>));
  wrap.append(custom);
  paint();
  settings.sub(paint);
  return wrap;
};

const toggle = (key: 'showHidden' | 'showExtensions' | 'recentFiles' | 'queueCopies' | 'thumbnails' | 'rememberViews' | 'archivesAsFolders', after?: () => void): HTMLElement => {
  const input = h('input', { type: 'checkbox', class: 'switch', role: 'switch' });
  input.checked = settings.get()[key];
  on(input, 'change', () => {
    updateSettings({ [key]: input.checked });
    after?.();
  });
  return input;
};

const clearRecentBtn = (): HTMLElement => {
  const b = h('button', { class: 'btn', text: 'Clear list' });
  on(b, 'click', () => {
    clearRecent();
    b.textContent = 'Cleared';
  });
  return b;
};

const fontSize = (): HTMLElement => {
  const out = h('span', { class: 'range-val' });
  const input = h('input', { type: 'range', min: '12', max: '16', step: '1', 'aria-label': 'Font size' });
  input.value = String(settings.get().fontSize);
  out.textContent = `${input.value}px`;
  on(input, 'input', () => {
    out.textContent = `${input.value}px`;
    updateSettings({ fontSize: Number(input.value) });
  });
  return h('div', { class: 'range' }, input, out);
};

const shellPicker = (): HTMLElement => {
  const host = h('div', { text: 'Detecting…' });
  void listShells().then((list) => {
    if (!list.length) return void (host.textContent = 'No shells found');
    // Show the effective default as selected when the setting is still empty.
    if (!list.some((s) => s.id === settings.get().shell)) updateSettings({ shell: list[0].id });
    const seg = segmented('shell', list.map((s) => [s.id, s.name] as [string, string]));
    seg.classList.add('seg-col');
    host.replaceChildren(seg);
  });
  return host;
};

const HOW_LABEL: Record<OpenHow, string> = { viewer: 'Open in P6', system: 'Default app', ask: 'Ask every time' };

/** Per-extension "open with" rules (A3.1). */
const openRules = (): HTMLElement => {
  const host = h('div', { class: 'rules' });
  const howSelect = (value: OpenHow, label: string): HTMLSelectElement => {
    const sel = h('select', { class: 'ai-input', 'aria-label': label }, ...(['viewer', 'system', 'ask'] as OpenHow[]).map((v) => h('option', { value: v, text: HOW_LABEL[v] })));
    sel.value = value;
    return sel;
  };
  const paint = (): void => {
    const rules = settings.get().openRules;
    const rows = Object.keys(rules)
      .sort()
      .map((ext) => {
        const sel = howSelect(rules[ext], `How to open .${ext} files`);
        on(sel, 'change', () => updateSettings({ openRules: { ...settings.get().openRules, [ext]: sel.value as OpenHow } }));
        const del = h('button', { class: 'btn', text: 'Remove', 'aria-label': `Remove rule for .${ext}` });
        on(del, 'click', () => {
          const next = { ...settings.get().openRules };
          delete next[ext];
          updateSettings({ openRules: next });
        });
        return h('div', { class: 'rule-row' }, h('code', { class: 'rule-ext', text: `.${ext}` }), sel, del);
      });
    const ext = h('input', { class: 'ai-input rule-new', placeholder: 'Extension, e.g. pdf or dwg', spellcheck: 'false', 'aria-label': 'Extension' });
    const how = howSelect('system', 'How to open it');
    const add = h('button', { class: 'btn primary', text: 'Add rule' });
    const doAdd = (): void => {
      const x = ext.value.trim().toLowerCase().replace(/^\*?\./, '');
      if (!/^[a-z0-9][a-z0-9._-]{0,19}$/.test(x)) return void ext.focus();
      updateSettings({ openRules: { ...settings.get().openRules, [x]: how.value as OpenHow } });
      host.querySelector<HTMLInputElement>('.rule-new')?.focus();
    };
    on(add, 'click', doAdd);
    on(ext, 'keydown', (e) => {
      if (e.key === 'Enter') doAdd();
    });
    host.replaceChildren(...(rows.length ? rows : [h('div', { class: 'set-hint', text: 'No rules yet. Rules win over the two settings above.' })]), h('div', { class: 'rule-row' }, ext, how, add));
  };
  paint();
  settings.sub(() => {
    if (!host.contains(document.activeElement) || document.activeElement?.classList.contains('rule-new')) paint();
  });
  return host;
};

const copyBox = (text: string, label: string): HTMLElement => {
  const code = h('code', { class: 'int-code', text });
  const b = h('button', { class: 'btn', text: 'Copy', 'aria-label': `Copy ${label}` });
  on(b, 'click', () => {
    void navigator.clipboard.writeText(text).then(
      () => (b.textContent = 'Copied'),
      () => (b.textContent = 'Copy failed'),
    );
  });
  return h('div', { class: 'int-row' }, code, b);
};

/** Version line, read from the app itself so it never goes stale. */
const aboutVersion = (): HTMLElement => {
  const p = h('p', { text: 'P6 File Manager' });
  void getVersion().then((v) => (p.textContent = `P6 File Manager · version ${v}`));
  return p;
};

const integrations = (): HTMLElement => {
  const host = h('div', { class: 'int' });
  const cli = h('input', { class: 'ai-input', value: settings.get().aiCli, spellcheck: 'false', 'aria-label': 'AI command-line tool' });
  on(cli, 'change', () => updateSettings({ aiCli: cli.value.trim() || 'claude' }));
  const eds = installedEditors();
  const ed = h(
    'select',
    { class: 'ai-input', 'aria-label': 'Code editor' },
    h('option', { value: '', text: eds.length ? `First found (${eds[0].name})` : 'None found' }),
    ...eds.map((e) => h('option', { value: e.id, text: e.name })),
  );
  ed.value = eds.some((e) => e.id === settings.get().editor) ? settings.get().editor : '';
  on(ed, 'change', () => updateSettings({ editor: ed.value }));
  host.append(
    row('Code editor', `Ctrl+Shift+E opens the current folder in it. Found on this computer: ${eds.map((e) => e.name).join(', ') || 'none'}.`, ed),
    row('AI command-line tool', '"Launch AI CLI here" (folder menu) opens a terminal in that folder and runs this command.', cli),
    h('div', { class: 'set-label set-sub', text: 'Use P6 from Claude Code or Claude Desktop (MCP)' }),
    h('p', { class: 'set-hint', text: 'Your own Claude subscription can then search and read files P6 has indexed. Read-only: private folders and sensitive files are excluded, and nothing is moved or changed. P6 never sees your Claude login.' }),
  );
  void api.mcpCommand().then((exe) => {
    const q = exe.includes(' ') ? `"${exe}"` : exe;
    host.append(
      h('div', { class: 'set-hint', text: 'Claude Code: run once in any terminal' }),
      copyBox(`claude mcp add --scope user p6 -- ${q} --mcp`, 'Claude Code command'),
      h('div', { class: 'set-hint', text: 'Claude Desktop: add to claude_desktop_config.json under "mcpServers"' }),
      copyBox(JSON.stringify({ p6: { command: exe, args: ['--mcp'] } }, null, 2), 'Claude Desktop config'),
    );
  });
  return host;
};

/** About → Third-party notices (generated by scripts/notices.mjs, loaded on demand). */
const noticesButton = (): HTMLElement => {
  const b = h('button', { class: 'btn', text: 'Third-party notices' });
  on(b, 'click', async () => {
    const text = (await import('../THIRD-PARTY-NOTICES.md?raw')).default;
    const pre = h('pre', { class: 'notices', tabindex: '0', text });
    b.replaceWith(pre);
    pre.focus();
  });
  return b;
};

/** Tags (A12.3): names, how many items carry each, remove one everywhere, export. */
const tagSettings = (): HTMLElement => {
  const host = h('div', { class: 'tag-set' });
  const paint = (): void => {
    const counts = tagsCount();
    host.replaceChildren(
      h('p', { class: 'set-hint', text: 'Tags are kept in P6\'s own data, never written into your files. They follow items renamed or moved, in P6 or in another program. Ctrl+G tags the selection.' }),
      ...TAG_COLORS.map((c, i) => {
        const name = h('input', { class: 'ai-input', value: tagNames[i], spellcheck: 'false', maxlength: '40', 'aria-label': `Name of the ${c} tag` });
        on(name, 'change', () => {
          const names = [...tagNames];
          names[i] = name.value;
          void api.tagsNamesSet(names).catch((e) => toast(errText(e), 'error'));
        });
        const clearBtn = h('button', { class: 'btn', text: 'Remove from all', disabled: !counts[i] });
        on(clearBtn, 'click', async () => {
          const n = counts[i];
          if (!(await confirmDialog('Remove tag', `Remove the tag "${tagNames[i]}" from ${n === 1 ? '1 item' : `${n} items`}? The files themselves are not touched.`, 'Remove', true))) return;
          void api.tagsClear(i).catch((e) => toast(errText(e), 'error'));
        });
        const dot = h('span', { class: 'tag-dot big' });
        dot.style.background = `var(--tag-${c})`;
        return h('div', { class: 'set-row tag-row' }, dot, name, h('span', { class: 'set-hint', text: counts[i] === 1 ? '1 item' : `${counts[i]} items` }), clearBtn);
      }),
    );
    const exp = h('button', { class: 'btn', text: 'Export tags as JSON…' });
    on(exp, 'click', async () => {
      const path = await saveDialog({ defaultPath: 'p6-tags.json', filters: [{ name: 'JSON', extensions: ['json'] }] });
      if (!path) return;
      try {
        await api.tagsExport(path);
        toast('Tags exported', 'ok');
      } catch (e) {
        toast(errText(e), 'error');
      }
    });
    host.append(h('div', { class: 'set-inline' }, exp));
  };
  paint();
  tagTick.sub(() => {
    // Don't repaint under the user's typing.
    if (!host.contains(document.activeElement) || (document.activeElement as HTMLElement).tagName !== 'INPUT') paint();
  });
  return host;
};

/** OCR (A12.6) and meaning search (A12.7), both off by default. */
const indexingSettings = (): HTMLElement => {
  const host = h('div');
  const ocr = h('input', { type: 'checkbox', class: 'switch', role: 'switch', 'aria-label': 'Read text in pictures and scanned PDFs' });
  const sem = h('input', { type: 'checkbox', class: 'switch', role: 'switch', 'aria-label': 'Search by meaning' });
  const ocrNote = h('div', { class: 'set-hint' });
  const semNote = h('div', { class: 'set-hint' });
  const remove = h('button', { class: 'btn', text: 'Remove the model' });
  const apply = (): void => void api.indexFeaturesSet(ocr.checked, sem.checked).catch((e) => toast(errText(e), 'error'));
  on(ocr, 'change', apply);
  on(sem, 'change', apply);
  on(remove, 'click', () => void api.semanticRemove().catch((e) => toast(errText(e), 'error')));
  const paint = (): void => {
    const st = indexStatus.get();
    if (!st) return;
    ocr.checked = st.ocr;
    ocr.disabled = !st.ocr_available;
    ocrNote.textContent = !st.ocr_available
      ? navigator.userAgent.includes('Windows')
        ? 'Windows OCR is not available: add an OCR language in Windows Settings → Time & language → Language.'
        : 'Install tesseract (and poppler-utils for PDFs) to use this.'
      : st.ocr && st.ocr_pending
        ? `Reading text in ${st.ocr_pending} picture${st.ocr_pending === 1 ? '' : 's'} and scanned PDFs…`
        : '';
    const s = st.semantic;
    sem.checked = s.enabled;
    remove.hidden = !s.model;
    semNote.textContent =
      s.downloading !== null
        ? `Downloading the model… ${Math.round(s.downloading * 100)}%`
        : s.error
          ? s.error
          : s.enabled && s.model
            ? `${s.docs.toLocaleString()} document${s.docs === 1 ? '' : 's'} ready for meaning search.`
            : '';
  };
  host.append(
    row('Read text in pictures and scanned PDFs', "OCR on this computer (Windows' own OCR; tesseract on Linux). Runs slowly in the background, after normal indexing. Off: nothing is read from pictures.", ocr),
    h('div', { class: 'set-status' }, ocrNote),
    row('Search by meaning', 'Finds documents about what you typed even when they use other words. The first time, P6 downloads a 30 MB open model (potion-base-8M, MIT licence) and checks it; it then runs on this computer and no text leaves it.', sem),
    h('div', { class: 'set-status' }, semNote, remove),
    h('p', { class: 'set-hint', text: 'Indexed folders, exclusions, sensitive files and private folders are managed in the Index tab of the right panel.' }),
  );
  paint();
  indexStatus.sub(paint);
  return host;
};

let open = false;

export const openSettings = (section?: string): void => {
  if (open) return;
  open = true;
  const prevFocus = document.activeElement as HTMLElement | null;
  const sections: [string, HTMLElement][] = [
    [
      'Appearance',
      h(
        'div',
        {},
        row('Theme', 'System follows your operating system setting.', segmented('theme', [['dark', 'Dark'], ['light', 'Light'], ['system', 'System']])),
        row('Dark shade', 'Tone of the dark theme. Matte is soft and low-glare; Black suits OLED screens.', segmented('darkShade', [['matte', 'Matte'], ['graphite', 'Graphite'], ['charcoal', 'Charcoal'], ['black', 'Black']])),
        row('Corners', 'Roundness of buttons, tabs, menus and selection.', segmented('corners', [['square', 'Square'], ['soft', 'Soft'], ['round', 'Round']])),
        row('Icon style', 'Filled icons are solid and colour-coded by file type.', segmented('iconStyle', [['line', 'Line'], ['filled', 'Filled']])),
        row('Accent colour', 'Buttons, focus and highlights.', colorPicker('accent', ACCENT_PRESETS)),
        row('Selection colour', 'Background of selected files.', colorPicker('selection', SELECTION_PRESETS)),
        row('Density', 'Row height in lists and the tree.', segmented('density', [['compact', 'Compact'], ['comfortable', 'Comfortable']])),
        row('Font size', '', fontSize()),
      ),
    ],
    [
      'Files',
      h(
        'div',
        {},
        row('Show hidden files', 'Dot-files and files with the Hidden or System attribute.', toggle('showHidden', () => void refresh())),
        row('Show file extensions', '', toggle('showExtensions')),
        row('Typing in the list', 'Jump selects the first name that starts with what you type. Filter keeps only names that contain it (/ always opens the filter).', segmented('typing', [['jump', 'Jump to name'], ['filter', 'Filter']])),
        row('Remember the view of each folder', 'Layout, sort, groups and columns are kept per folder. Off: one view for every folder.', toggle('rememberViews')),
        row('Folder sizes in the list', 'When I ask: View menu → Calculate folder sizes (Ctrl+Shift+B). Always: counted when a folder opens, on this computer\'s drives only (never network folders).', segmented('folderSizes', [['ask', 'When I ask'], ['auto', 'Always']])),
        row('Show thumbnails', 'Pictures, videos and documents show a preview in Tiles, Large icons and Photos. Made on this computer and kept in a small cache.', toggle('thumbnails')),
        row('Open archives as folders', 'Double-clicking a ZIP, 7z, RAR, TAR, ISO or comic book shows what is inside, like a folder. Off: archives open the way other files do.', toggle('archivesAsFolders')),
        row('Ctrl+Space', 'Peek shows the focused file in a quick preview, like PowerToys Peek (Space does the same). Ctrl+Click still adds or removes items.', segmented('ctrlSpace', [['peek', 'Peek'], ['select', 'Add / remove item']])),
        row('Remember recent files', 'Files you open from P6, for Ctrl+P. Kept only on this computer.', h('div', { class: 'set-inline' }, toggle('recentFiles', () => settings.get().recentFiles || clearRecent()), clearRecentBtn())),
        aliasesRow(),
      ),
    ],
    [
      'Copy and move',
      h(
        'div',
        {},
        row('When names clash', 'What to do when a copied or moved item has the same name as one already there.', segmented('clashDefault', [['ask', 'Ask'], ['both', 'Keep both'], ['skip', 'Skip']])),
        row('Check copies', 'Quick compares size and date; Full reads both files byte for byte (slower).', segmented('verify', [['off', 'Off'], ['quick', 'Quick'], ['full', 'Full']])),
        row('One copy at a time', 'Copies started while another runs wait their turn. Off: they run side by side.', toggle('queueCopies')),
      ),
    ],
    [
      'Opening files',
      h(
        'div',
        {},
        row('Files P6 can show', 'Images, PDF, video, audio, Word, Excel, PowerPoint, CSV, text and code, archives.', segmented('openSupported', [['viewer', 'Open in P6'], ['system', 'Default app']])),
        row('Other files', 'Files P6 cannot show itself.', segmented('openOther', [['ask', 'Ask every time'], ['system', 'Default app']])),
        h('div', { class: 'set-label set-sub', text: 'Rules by file type' }),
        openRules(),
      ),
    ],
    ['Tags', tagSettings()],
    ['Shortcuts', shortcutsSection()],
    ['Custom actions', actionsSection()],
    ['Terminal', h('div', {}, row('Default shell', 'Used by the + button, Ctrl+` and "Open in Terminal". The ⌄ button opens any other shell.', shellPicker()))],
    ['AI', buildAiSettings()],
    ['Integrations', integrations()],
    ['Software updates', buildUpdatesSettings()],
    ['Indexing', indexingSettings()],
    [
      'About',
      h(
        'div',
        { class: 'about' },
        aboutVersion(),
        h('p', { text: 'An open-source project by P6s (p6s.in). Source code, releases and issues: github.com/P6s-fx/TheFileMan' }),
        h('p', { text: 'No telemetry and no accounts. Your files stay on this computer. The only thing P6 asks a server for by itself is whether a new version exists (Software updates, can be turned off).' }),
        h('p', { text: 'Licence: MIT. Built with open-source components; RAR extraction uses UnRAR by Alexander Roshal.' }),
        noticesButton(),
      ),
    ],
  ];

  const tabs = h('div', { class: 'set-tabs', role: 'tablist' });
  // Settings search (A14.7): every section's rows whose text matches.
  const find = h('input', { class: 'ai-input set-find', type: 'search', placeholder: 'Search settings', 'aria-label': 'Search settings', spellcheck: 'false' }) as HTMLInputElement;
  const nav = h('div', { class: 'set-nav' }, find, tabs);
  const content = h('div', { class: 'set-content' });
  const reset = h('button', { class: 'btn', text: 'Reset appearance' });
  let current = 0;
  const show = (i: number): void => {
    current = i;
    find.value = '';
    sections.forEach(([, el]) => el.querySelectorAll<HTMLElement>('.set-row').forEach((r) => (r.hidden = false)));
    [...tabs.children].forEach((b, j) => b.classList.toggle('on', i === j));
    content.replaceChildren(h('h2', { text: sections[i][0] }), sections[i][1]);
    // Only Appearance owns this button: elsewhere it would reset a page you aren't looking at.
    reset.hidden = sections[i][0] !== 'Appearance';
  };
  const search = (): void => {
    const q = find.value.trim().toLowerCase();
    if (!q) return show(current);
    [...tabs.children].forEach((b) => b.classList.remove('on'));
    const parts: HTMLElement[] = [];
    for (const [name, el] of sections) {
      const rows = [...el.querySelectorAll<HTMLElement>('.set-row')];
      let any = false;
      for (const r of rows) {
        r.hidden = !(r.textContent ?? '').toLowerCase().includes(q);
        any ||= !r.hidden;
      }
      // A section without rows (Shortcuts, Custom actions…) matches by its name.
      if (any || (!rows.length && name.toLowerCase().includes(q))) parts.push(h('h2', { text: name }), el);
    }
    content.replaceChildren(...(parts.length ? parts : [h('p', { class: 'set-hint', text: 'No setting matches.' })]));
  };
  on(find, 'input', search);
  sections.forEach(([name], i) => {
    const b = h('button', { role: 'tab', text: name });
    on(b, 'click', () => show(i));
    tabs.append(b);
  });
  on(reset, 'click', () => {
    const d = DEFAULT_SETTINGS;
    updateSettings({ theme: d.theme, darkShade: d.darkShade, corners: d.corners, iconStyle: d.iconStyle, accent: d.accent, selection: d.selection, density: d.density, fontSize: d.fontSize });
    close();
    openSettings();
  });
  const done = h('button', { class: 'btn primary', text: 'Done' });
  const box = h(
    'div',
    { class: 'modal settings', role: 'dialog', 'aria-modal': 'true', 'aria-label': 'Settings' },
    titleBar('Settings', () => close()),
    h('div', { class: 'set-wrap' }, nav, content),
    h('div', { class: 'modal-actions' }, reset, done),
  );
  const overlay = h('div', { class: 'overlay' }, box);
  const close = (): void => {
    overlay.remove();
    open = false;
    prevFocus?.focus();
  };
  on(done, 'click', close);
  on(overlay, 'mousedown', (e) => {
    if (e.target === overlay) close();
  });
  on(overlay, 'keydown', (e) => {
    trapFocus(box, e);
    if (e.key === 'Escape') {
      e.stopPropagation();
      close();
    }
  });
  document.body.append(overlay);
  show(Math.max(0, sections.findIndex(([n]) => n === section)));
  done.focus();
};
