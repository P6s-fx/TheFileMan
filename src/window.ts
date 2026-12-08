// Own title bar (B6): the tab strip is the title bar. Empty space drags the
// window (double-click maximises, handled by Tauri's drag region); minimise,
// maximise and close sit on the right. Alt+F4 and Win+arrows keep working.
import { getCurrentWindow } from '@tauri-apps/api/window';
import { h, on } from './dom';
import { icon } from './icons';

export const buildTitlebar = (tabs: HTMLElement): HTMLElement => {
  const win = getCurrentWindow();
  const btn = (name: string, label: string, run: () => unknown, cls = ''): HTMLElement => {
    const b = h('button', { class: `win-btn ${cls}`.trim(), title: label, 'aria-label': label, tabindex: '-1' }, icon(name));
    on(b, 'click', () => void run());
    return b;
  };
  const max = btn('win-max', 'Maximise', () => win.toggleMaximize());
  const paintMax = async (): Promise<void> => {
    const m = await win.isMaximized();
    max.replaceChildren(icon(m ? 'win-restore' : 'win-max'));
    max.title = m ? 'Restore' : 'Maximise';
    max.setAttribute('aria-label', max.title);
    document.documentElement.classList.toggle('maximised', m);
  };
  void paintMax();
  void win.onResized(() => void paintMax());

  tabs.setAttribute('data-tauri-drag-region', '');
  const grip = h('div', { class: 'title-grip', 'data-tauri-drag-region': '' });
  return h(
    'div',
    { class: 'titlebar' },
    tabs,
    grip,
    h('div', { class: 'win-ctrls' }, btn('win-min', 'Minimise', () => win.minimize()), max, btn('close', 'Close window', () => win.close(), 'win-close')),
  );
};
