// Toasts and small modal dialogs (confirm / properties). All text via textContent.
import { h, on } from './dom';

let toastHost: HTMLElement | null = null;

export const toast = (message: string, kind: 'info' | 'error' | 'ok' = 'info', ms = 3500): void => {
  if (!toastHost) {
    toastHost = h('div', { class: 'toasts', role: 'status', 'aria-live': 'polite' });
    document.body.append(toastHost);
  }
  const t = h('div', { class: `toast ${kind}`, text: message });
  toastHost.append(t);
  setTimeout(() => t.remove(), kind === 'error' ? ms * 2 : ms);
};

interface ModalOpts {
  title: string;
  body: Node | string;
  buttons: { label: string; value: string; primary?: boolean; danger?: boolean }[];
}

/** Shows a modal and resolves with the clicked button's value ('' on Esc). */
export const modal = (opts: ModalOpts): Promise<string> =>
  new Promise((resolve) => {
    const prevFocus = document.activeElement as HTMLElement | null;
    const close = (v: string): void => {
      overlay.remove();
      prevFocus?.focus();
      resolve(v);
    };
    const btns = opts.buttons.map((b) => {
      const el = h('button', {
        class: `btn${b.primary ? ' primary' : ''}${b.danger ? ' danger' : ''}`,
        text: b.label,
      });
      on(el, 'click', () => close(b.value));
      return el;
    });
    const box = h(
      'div',
      { class: 'modal', role: 'dialog', 'aria-modal': 'true', 'aria-label': opts.title },
      h('div', { class: 'modal-title', text: opts.title }),
      h('div', { class: 'modal-body' }, opts.body),
      h('div', { class: 'modal-actions' }, ...btns),
    );
    const overlay = h('div', { class: 'overlay' }, box);
    on(overlay, 'mousedown', (e) => {
      if (e.target === overlay) close('');
    });
    on(overlay, 'keydown', (e) => {
      if (e.key === 'Escape') {
        e.stopPropagation();
        close('');
      }
    });
    document.body.append(overlay);
    (btns.find((_, i) => opts.buttons[i].primary) ?? btns[btns.length - 1])?.focus();
  });

export const confirmDialog = async (
  title: string,
  message: string,
  okLabel = 'OK',
  danger = false,
): Promise<boolean> =>
  (await modal({
    title,
    body: message,
    buttons: [
      { label: 'Cancel', value: '' },
      { label: okLabel, value: 'ok', primary: !danger, danger },
    ],
  })) === 'ok';

export const infoTable = (rows: [string, string][]): HTMLElement =>
  h(
    'table',
    { class: 'kv' },
    ...rows.map(([k, v]) => h('tr', {}, h('th', { text: k }), h('td', { text: v }))),
  );
