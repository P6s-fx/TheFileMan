// Context menu: positioned at the pointer, clamped to the window, keyboard navigable.
import { h, on } from './dom';

export type MenuItem =
  | { label: string; keys?: string; run: () => void; disabled?: boolean; danger?: boolean }
  | 'sep';

let current: HTMLElement | null = null;

let returnFocus: HTMLElement | null = null;
let keyboardOpenedAt = 0;

/** Call when a menu is opened from the keyboard: the browser's own
 * contextmenu event that follows the Menu key is then ignored. */
export const markKeyboardMenu = (): void => {
  keyboardOpenedAt = performance.now();
};
export const isEchoOfKeyboardMenu = (): boolean => performance.now() - keyboardOpenedAt < 600;

export const closeMenu = (): void => {
  if (!current) return;
  const hadFocus = current.contains(document.activeElement);
  current.remove();
  current = null;
  // Keyboard users land back where they opened the menu.
  if (hadFocus && returnFocus?.isConnected) returnFocus.focus({ preventScroll: true });
  returnFocus = null;
};

export const openMenu = (x: number, y: number, items: MenuItem[]): void => {
  closeMenu();
  returnFocus = document.activeElement as HTMLElement | null;
  const buttons: HTMLButtonElement[] = [];
  const menu = h('div', { class: 'menu', role: 'menu' });
  for (const it of items) {
    if (it === 'sep') {
      menu.append(h('div', { class: 'menu-sep', role: 'separator' }));
      continue;
    }
    const b = h(
      'button',
      { class: `menu-item${it.danger ? ' danger' : ''}`, role: 'menuitem', disabled: it.disabled },
      h('span', { class: 'menu-label', text: it.label }),
      h('span', { class: 'menu-keys', text: it.keys ?? '' }),
    );
    on(b, 'click', () => {
      closeMenu();
      it.run();
    });
    buttons.push(b);
    menu.append(b);
  }
  on(menu, 'keydown', (e) => {
    const enabled = buttons.filter((b) => !b.disabled);
    const i = enabled.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === 'ArrowDown') enabled[(i + 1) % enabled.length]?.focus();
    else if (e.key === 'ArrowUp') enabled[(i - 1 + enabled.length) % enabled.length]?.focus();
    else if (e.key === 'Home') enabled[0]?.focus();
    else if (e.key === 'End') enabled[enabled.length - 1]?.focus();
    else if (e.key === 'Escape' || e.key === 'Tab') closeMenu();
    else if (e.key.length === 1 && /\S/.test(e.key)) {
      // First-letter jump, cycling through items with the same letter.
      const k = e.key.toLowerCase();
      const from = i + 1;
      const order = [...enabled.slice(from), ...enabled.slice(0, from)];
      // Match the label itself: skip a leading tick mark ("✓  Name") and spaces.
      const label = (b: HTMLElement): string => (b.querySelector('.menu-label')?.textContent ?? b.textContent ?? '').replace(/^[\s✓]+/, '').toLowerCase();
      order.find((b) => label(b).startsWith(k))?.focus();
    } else return;
    e.preventDefault();
    e.stopPropagation();
  });
  on(menu, 'contextmenu', (e) => e.preventDefault());
  document.body.append(menu);
  const r = menu.getBoundingClientRect();
  menu.style.left = `${Math.max(4, Math.min(x, innerWidth - r.width - 4))}px`;
  menu.style.top = `${Math.max(4, Math.min(y, innerHeight - r.height - 4))}px`;
  current = menu;
  buttons.find((b) => !b.disabled)?.focus({ preventScroll: true });
};

on(window, 'mousedown', (e) => {
  if (current && !current.contains(e.target as Node)) closeMenu();
});
on(window, 'blur', closeMenu);
on(window, 'resize', closeMenu);
