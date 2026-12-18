// "How do you want to open this?" (docs/02-FEATURES.md A3.1), asked the first
// time a file type has no rule. Loaded on first use.
import { baseName, h } from './dom';
import { modal } from './dialogs';
import { extOf, viewKind, type OpenHow } from './filetypes';
import { settings, updateSettings } from './store';

const isWindowsUA = navigator.userAgent.includes('Windows');

/** "How do you want to open this?" with an optional "always" for the extension. */
export const askOpen = async (path: string): Promise<OpenHow | 'choose' | ''> => {
  const name = baseName(path);
  const ext = extOf(name);
  const viewable = !!viewKind(name, true, true);
  const always = h('input', { type: 'checkbox' });
  const body = h(
    'div',
    { class: 'ask-open' },
    h('p', { text: viewable ? `How do you want to open "${name}"?` : `P6 can't show "${name}" itself. Open it in another app?` }),
    ext ? h('label', { class: 'ix-check' }, always, h('span', { text: `Always do this for .${ext} files (change it in Settings → Opening files)` })) : null,
  );
  const v = await modal({
    title: 'Open file',
    body,
    buttons: [
      { label: 'Cancel', value: '' },
      ...(isWindowsUA ? [{ label: 'Choose app…', value: 'choose' }] : []),
      ...(viewable ? [{ label: 'Open in P6', value: 'viewer' }] : []),
      { label: 'Open in default app', value: 'system', primary: true },
    ],
  });
  if (ext && always.checked && (v === 'viewer' || v === 'system')) {
    updateSettings({ openRules: { ...settings.get().openRules, [ext]: v } });
  }
  return v as OpenHow | 'choose' | '';
};
