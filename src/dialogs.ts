// Toasts and small modal dialogs (confirm / properties). All text via textContent.
import { h, on } from './dom';
import { icon } from './icons';

/** Title row with a ✕ button, shared by every dialog so "close" is always in the same place. */
export const titleBar = (title: string, close: () => void): HTMLElement => {
  const x = h('button', { class: 'modal-x', title: 'Close (Esc)', 'aria-label': 'Close' }, icon('close'));
  on(x, 'click', close);
  return h('div', { class: 'modal-title' }, h('span', { text: title }), x);
};

let toastHost: HTMLElement | null = null;
const host = (): HTMLElement => {
  if (!toastHost) {
    toastHost = h('div', { class: 'toasts', role: 'status', 'aria-live': 'polite' });
    document.body.append(toastHost);
  }
  return toastHost;
};

export const toast = (message: string, kind: 'info' | 'error' | 'ok' = 'info', ms = 3500): void => {
  const t = h('div', { class: `toast ${kind}`, text: message, title: 'Click to dismiss' });
  host().append(t);
  on(t, 'click', () => t.remove());
  const expire = (): void => {
    // Keep an error up while the pointer is on it, so a long message can be read.
    if (kind === 'error' && t.matches(':hover')) setTimeout(expire, 1000);
    else t.remove();
  };
  setTimeout(expire, kind === 'error' ? ms * 2 : ms);
};

/** A toast that stays until the caller removes it ("Copying 3 items…"). */
export const sticky = (message: string): HTMLElement => {
  const t = h('div', { class: 'toast info', text: message });
  host().append(t);
  return t;
};

/** Keeps Tab / Shift+Tab inside a dialog so keys can't reach the list behind it. */
export const trapFocus = (box: HTMLElement, e: KeyboardEvent): void => {
  if (e.key !== 'Tab') return;
  const f = [...box.querySelectorAll<HTMLElement>('button, input, select, textarea, summary, a[href], [tabindex]:not([tabindex="-1"])')].filter((x) => !(x as HTMLButtonElement).disabled && x.offsetParent !== null);
  if (!f.length) return;
  const [first, last] = [f[0], f[f.length - 1]];
  const at = document.activeElement;
  if (e.shiftKey && (at === first || !box.contains(at))) {
    e.preventDefault();
    last.focus();
  } else if (!e.shiftKey && (at === last || !box.contains(at))) {
    e.preventDefault();
    first.focus();
  }
};

/**
 * A blocking "working…" dialog: a title, what is happening now, a bar and Cancel.
 * The overlay also stops the same action being started twice.
 */
export const progressDialog = (title: string, onCancel: () => void): { set: (what: string, done: number, total: number) => void; close: () => void } => {
  const what = h('div', { class: 'prog-what', text: 'Starting…' });
  const fill = h('div', { class: 'prog-fill' });
  const bar = h('div', { class: 'prog-bar', role: 'progressbar', 'aria-label': title }, fill);
  const cancel = h('button', { class: 'btn', text: 'Cancel' });
  const prevFocus = document.activeElement as HTMLElement | null;
  const stop = (): void => {
    cancel.disabled = true;
    cancel.textContent = 'Stopping…';
    onCancel();
  };
  on(cancel, 'click', stop);
  const box = h('div', { class: 'modal prog', role: 'dialog', 'aria-modal': 'true', 'aria-label': title }, h('div', { class: 'modal-title' }, h('span', { text: title })), h('div', { class: 'modal-body' }, what, bar), h('div', { class: 'modal-actions' }, cancel));
  const overlay = h('div', { class: 'overlay' }, box);
  on(overlay, 'keydown', (e) => {
    trapFocus(box, e);
    if (e.key === 'Escape') {
      e.stopPropagation();
      if (!cancel.disabled) stop();
    }
  });
  document.body.append(overlay);
  cancel.focus();
  return {
    set: (text, done, total) => {
      what.textContent = total ? `${text} · ${done} of ${total}` : `${text}…`;
      bar.classList.toggle('indef', !total);
      fill.style.width = total ? `${Math.min(100, Math.round((done / total) * 100))}%` : '';
      if (total) bar.setAttribute('aria-valuenow', String(Math.round((done / total) * 100)));
    },
    close: () => {
      overlay.remove();
      prevFocus?.focus();
    },
  };
};

interface ModalOpts {
  title: string;
  body: Node | string;
  buttons: { label: string; value: string; primary?: boolean; danger?: boolean; focus?: boolean }[];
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
      titleBar(opts.title, () => close('')),
      h('div', { class: 'modal-body' }, opts.body),
      h('div', { class: 'modal-actions' }, ...btns),
    );
    const overlay = h('div', { class: 'overlay' }, box);
    on(overlay, 'mousedown', (e) => {
      if (e.target === overlay) close('');
    });
    on(overlay, 'keydown', (e) => {
      trapFocus(box, e);
      if (e.key === 'Escape') {
        e.stopPropagation();
        close('');
      }
    });
    document.body.append(overlay);
    (btns.find((_, i) => opts.buttons[i].focus) ?? btns.find((_, i) => opts.buttons[i].primary) ?? btns[btns.length - 1])?.focus();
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
      // In a danger dialog Cancel has focus, so a stray Enter can't destroy anything.
      { label: 'Cancel', value: '', focus: danger },
      { label: okLabel, value: 'ok', primary: !danger, danger },
    ],
  })) === 'ok';

export const infoTable = (rows: [string, string][]): HTMLElement =>
  h(
    'table',
    { class: 'kv' },
    ...rows.map(([k, v]) => h('tr', {}, h('th', { text: k }), h('td', { text: v }))),
  );
