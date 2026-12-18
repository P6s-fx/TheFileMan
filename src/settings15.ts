// Settings sections added in Phase 15 (docs/02-FEATURES.md A14.6, A14.8,
// A14.10): Shortcuts (your own keys for any palette command), Custom actions,
// and folder aliases for the address bar. Loaded with Settings.
import { open } from '@tauri-apps/plugin-dialog';
import { errText } from './api';
import { ui } from './actions';
import { confirmDialog, toast } from './dialogs';
import { comboOf, h, on } from './dom';
import { settings, updateSettings } from './store';
import type { Action } from './toolsapi';

const row = (label: string, hint: string, control: Node): HTMLElement =>
  h('div', { class: 'set-row' }, h('div', { class: 'set-text' }, h('div', { class: 'set-label', text: label }), hint ? h('div', { class: 'set-hint', text: hint }) : null), h('div', { class: 'set-control' }, control));

// ── Shortcuts ──────────────────────────────────────────────────────────────

export const shortcutsSection = (): HTMLElement => {
  const wrap = h('div', {});
  const filter = h('input', { class: 'ai-input', placeholder: 'Find a command', 'aria-label': 'Find a command', spellcheck: 'false' }) as HTMLInputElement;
  const list = h('div', { class: 'keys-list' });
  wrap.append(h('p', { class: 'set-hint', text: 'Give any command its own keys. Yours come before the built-in ones. Press Change, then the keys (Esc cancels).' }), filter, list);

  const paint = async (): Promise<void> => {
    const m = await import('./commands');
    const ctx = ui.commandCtx() as Parameters<typeof m.commandList>[0] | null;
    if (!ctx) return void list.replaceChildren(h('p', { text: 'Open Settings again to see the commands.' }));
    const base = m.commandList(ctx);
    const mine = settings.get().keys;
    const q = filter.value.trim().toLowerCase();
    list.replaceChildren();
    for (const c of base) {
      const id = m.cmdId(c);
      if (q && !c.label.toLowerCase().includes(q)) continue;
      const own = mine[id];
      const keyEl = h('span', { class: `keys-key${own ? ' own' : ''}`, text: c.keys ?? '' });
      const change = h('button', { class: 'btn', text: 'Change', 'aria-label': `Change the keys of ${c.label}` });
      on(change, 'click', () => capture(change, id, c.label, base.map((x) => ({ id: m.cmdId(x), label: x.label, keys: x.keys ?? '' }))));
      const reset = h('button', { class: 'btn', text: 'Reset', 'aria-label': `Reset the keys of ${c.label}` });
      reset.hidden = !own;
      on(reset, 'click', () => {
        const k = { ...settings.get().keys };
        delete k[id];
        updateSettings({ keys: k });
        void paint();
      });
      list.append(h('div', { class: 'keys-row' }, h('span', { class: 'keys-label', text: c.label }), keyEl, change, reset));
    }
    if (!list.children.length) list.append(h('p', { class: 'set-hint', text: 'No command matches.' }));
  };

  const capture = (b: HTMLElement, id: string, label: string, all: { id: string; label: string; keys: string }[]): void => {
    b.textContent = 'Press keys…';
    b.classList.add('primary');
    const stop = (): void => {
      b.removeEventListener('keydown', onKey, true);
      b.removeEventListener('blur', stop);
      void paint();
    };
    const onKey = (e: KeyboardEvent): void => {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === 'Escape') return stop();
      const c = comboOf(e);
      if (!c) return; // a bare modifier: wait for the key
      if (!/Ctrl|Alt|^F\d/.test(c) && !/^(Delete|Insert|Home|End|PageUp|PageDown)$/.test(c)) {
        toast('Use Ctrl or Alt with a letter, or a function key, so typing still works.');
        return;
      }
      b.removeEventListener('keydown', onKey, true);
      b.removeEventListener('blur', stop);
      void (async () => {
        const keys = { ...settings.get().keys };
        const clash = all.find((x) => x.id !== id && (keys[x.id] ?? x.keys) === c);
        if (clash && !(await confirmDialog('Keys in use', `${c} is used by "${clash.label}". Use it for "${label}" instead?`, 'Use here'))) return void paint();
        if (clash && keys[clash.id]) delete keys[clash.id];
        keys[id] = c;
        updateSettings({ keys });
        toast(`${c}: ${label}`, 'ok');
        void paint();
      })();
    };
    b.addEventListener('keydown', onKey, true);
    b.addEventListener('blur', stop);
  };

  on(filter, 'input', () => void paint());
  void paint();
  return wrap;
};

// ── Custom actions ─────────────────────────────────────────────────────────

export const actionsSection = (): HTMLElement => {
  const wrap = h('div', {});
  const list = h('div', { class: 'act-list' });
  let items: Action[] = [];
  const save = h('button', { class: 'btn primary', text: 'Save actions' });
  const add = h('button', { class: 'btn', text: 'Add action' });
  wrap.append(
    h('p', {
      class: 'set-hint',
      text: 'Run a program of yours on the selection, from the right-click menu, the palette or a toolbar button. Arguments: {path} = each selected item (its own argument), {first}, {name}, {folder} = the open folder. Without any, the items go last. P6 starts the program directly, never through a shell.',
    }),
    list,
    h('div', { class: 'set-inline' }, add, save),
  );
  const paint = (): void => {
    list.replaceChildren();
    items.forEach((a, i) => {
      const name = h('input', { class: 'ai-input', value: a.name, placeholder: 'Name', 'aria-label': `Action ${i + 1} name` }) as HTMLInputElement;
      const prog = h('input', { class: 'ai-input act-prog', value: a.program, placeholder: 'Program (full path)', 'aria-label': `Action ${i + 1} program`, spellcheck: 'false' }) as HTMLInputElement;
      const args = h('input', { class: 'ai-input', value: a.args, placeholder: '{path}', 'aria-label': `Action ${i + 1} arguments`, spellcheck: 'false' }) as HTMLInputElement;
      const tb = h('input', { type: 'checkbox' }) as HTMLInputElement;
      tb.checked = a.toolbar;
      const browse = h('button', { class: 'btn', text: 'Browse…' });
      const del = h('button', { class: 'btn', text: 'Remove', 'aria-label': `Remove action ${i + 1}` });
      on(name, 'input', () => (a.name = name.value));
      on(prog, 'input', () => (a.program = prog.value));
      on(args, 'input', () => (a.args = args.value));
      on(tb, 'change', () => (a.toolbar = tb.checked));
      on(browse, 'click', async () => {
        const f = await open({ multiple: false, directory: false, title: 'Program to run' });
        if (typeof f === 'string') (prog.value = f), (a.program = f);
      });
      on(del, 'click', () => (items.splice(i, 1), paint()));
      list.append(
        h(
          'div',
          { class: 'act-row', role: 'group', 'aria-label': `Action ${i + 1}` },
          h('span', { class: 'act-label', text: 'Name' }),
          name,
          h('div', { class: 'set-inline' }, h('label', { class: 'sync-opt' }, tb, h('span', { text: 'Toolbar button' })), del),
          h('span', { class: 'act-label', text: 'Program' }),
          prog,
          browse,
          h('span', { class: 'act-label', text: 'Arguments' }),
          args,
        ),
      );
    });
    if (!items.length) list.append(h('p', { class: 'set-hint', text: 'No custom actions yet.' }));
  };
  on(add, 'click', () => {
    items.push({ id: Math.random().toString(36).slice(2, 10), name: '', program: '', args: '{path}', toolbar: false });
    paint();
    (list.querySelectorAll('.act-row input')[(items.length - 1) * 4] as HTMLInputElement | undefined)?.focus();
  });
  on(save, 'click', async () => {
    try {
      const m = await import('./custom');
      await m.setActions(items);
      items = m.actions().map((a) => ({ ...a }));
      paint();
      toast('Saved custom actions', 'ok');
    } catch (err) {
      toast(errText(err), 'error');
    }
  });
  void import('./custom').then(async (m) => {
    await m.loadActions();
    items = m.actions().map((a) => ({ ...a }));
    paint();
  });
  return wrap;
};

// ── Aliases ────────────────────────────────────────────────────────────────

export const aliasesRow = (): HTMLElement => {
  const box = h('div', { class: 'alias-list' });
  const paint = (): void => {
    const all = settings.get().aliases;
    box.replaceChildren();
    for (const [name, dir] of Object.entries(all)) {
      const del = h('button', { class: 'btn', text: 'Remove', 'aria-label': `Remove @${name}` });
      on(del, 'click', () => {
        const a = { ...settings.get().aliases };
        delete a[name];
        updateSettings({ aliases: a });
        paint();
      });
      box.append(h('div', { class: 'alias-row' }, h('span', { class: 'alias-name', text: `@${name}` }), h('span', { class: 'alias-dir', text: dir, title: dir }), del));
    }
    const name = h('input', { class: 'ai-input', placeholder: 'name', 'aria-label': 'Alias name', spellcheck: 'false' }) as HTMLInputElement;
    const add = h('button', { class: 'btn', text: 'Add folder…' });
    on(add, 'click', async () => {
      const n = name.value.trim().replace(/^@/, '');
      if (!/^[\w.-]{1,40}$/.test(n)) return toast('Give the alias a short name: letters, digits, - . _');
      const d = await open({ directory: true, multiple: false, title: `Folder for @${n}` });
      if (typeof d !== 'string') return;
      updateSettings({ aliases: { ...settings.get().aliases, [n]: d } });
      paint();
    });
    box.append(h('div', { class: 'set-inline' }, name, add));
  };
  paint();
  return row('Folder aliases', 'Type @name in the address bar to open the folder. Built in: @home, @desktop, @documents, @downloads, @temp. Also works: %APPDATA%, $HOME, ~, and >command to run a command here.', box);
};
