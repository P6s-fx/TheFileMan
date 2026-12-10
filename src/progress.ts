// Progress dialog with "Run in background", and a notice that waits for the user.
// Its own module so it loads only with the features that use it (the organiser).
import { host, trapFocus } from './dialogs';
import { h, on } from './dom';

/**
 * A "working…" dialog: a title, what is happening now, a bar, Cancel, and
 * "Run in background", which moves it to a small item in the status bar (click
 * it to bring the dialog back). While either is showing, the caller refuses a
 * second start.
 */
export interface Progress {
  set: (what: string, done: number, total: number) => void;
  close: () => void;
  /** True if the user sent it to the background (and has not brought it back). */
  inBackground: () => boolean;
}

export const progressDialog = (title: string, onCancel: () => void): Progress => {
  const what = h('div', { class: 'prog-what', text: 'Starting…' });
  const fill = h('div', { class: 'prog-fill' });
  const bar = h('div', { class: 'prog-bar indef', role: 'progressbar', 'aria-label': title }, fill);
  const cancel = h('button', { class: 'btn', text: 'Cancel' });
  const hide = h('button', { class: 'btn', text: 'Run in background', title: 'Keep working; progress shows in the status bar' });
  const prevFocus = document.activeElement as HTMLElement | null;
  // The status-bar item used while in the background.
  const chipFill = h('span', { class: 'job-fill' });
  const chipText = h('button', { class: 'job-text job-open', text: title, title: 'Show progress' });
  const chipX = h('button', { class: 'job-x', title: 'Cancel', 'aria-label': `Cancel: ${title}`, text: '✕' });
  const chip = h('span', { class: 'job' }, h('span', { class: 'job-bar' }, chipFill), chipText, chipX);
  let bg = false;
  const stop = (): void => {
    cancel.disabled = true;
    cancel.textContent = 'Stopping…';
    chipText.textContent = 'Stopping…';
    chipX.remove();
    onCancel();
  };
  on(cancel, 'click', stop);
  on(chipX, 'click', stop);
  const box = h('div', { class: 'modal prog', role: 'dialog', 'aria-modal': 'true', 'aria-label': title }, h('div', { class: 'modal-title' }, h('span', { text: title })), h('div', { class: 'modal-body' }, what, bar), h('div', { class: 'modal-actions' }, hide, cancel));
  const overlay = h('div', { class: 'overlay' }, box);
  const toBackground = (): void => {
    bg = true;
    overlay.remove();
    (document.querySelector('.jobs') ?? host()).append(chip);
    prevFocus?.focus();
  };
  const toFront = (): void => {
    bg = false;
    chip.remove();
    document.body.append(overlay);
    cancel.focus();
  };
  on(hide, 'click', toBackground);
  on(chipText, 'click', toFront);
  on(overlay, 'keydown', (e) => {
    trapFocus(box, e);
    if (e.key === 'Escape') {
      // Esc hides rather than cancels: stopping work is always an explicit click.
      e.stopPropagation();
      toBackground();
    }
  });
  document.body.append(overlay);
  cancel.focus();
  return {
    set: (text, done, total) => {
      what.textContent = total ? `${text} · ${done} of ${total}` : `${text}…`;
      const pct = total ? Math.min(100, Math.round((done / total) * 100)) : 0;
      // Nothing finished yet (e.g. the first AI batch): move the bar so it doesn't look stuck.
      bar.classList.toggle('indef', !pct);
      fill.style.width = pct ? `${pct}%` : '';
      chipFill.style.width = `${pct}%`;
      chipText.textContent = total ? `${title} · ${done}/${total}` : title;
      if (total) bar.setAttribute('aria-valuenow', String(pct));
    },
    close: () => {
      const wasFront = overlay.isConnected;
      overlay.remove();
      chip.remove();
      if (wasFront) prevFocus?.focus();
    },
    inBackground: () => bg,
  };
};

/**
 * A toast that waits for the user: "Sort plan ready [Review] [✕]".
 * Resolves true for the action, false when dismissed.
 */
export const notify = (message: string, action: string): Promise<boolean> =>
  new Promise((resolve) => {
    const go = h('button', { class: 'btn primary', text: action });
    const x = h('button', { class: 'job-x', title: 'Dismiss', 'aria-label': 'Dismiss', text: '✕' });
    const t = h('div', { class: 'toast ok toast-act' }, h('span', { text: message }), go, x);
    const end = (v: boolean): void => {
      t.remove();
      resolve(v);
    };
    on(go, 'click', () => end(true));
    on(x, 'click', () => end(false));
    host().append(t);
  });
