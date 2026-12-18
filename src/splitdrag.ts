// Resizing the side panels and the terminal (main.ts splitters), loaded on first use.
import { on } from './dom';
import { settings, updateSettings } from './store';

type Kind = 'tree' | 'right' | 'term';

/** The panel as shown: a small window can show it narrower than its setting. */
const shown = (el: HTMLElement): { tree: number; right: number; term: number } => ({
  tree: (el.previousElementSibling as HTMLElement | null)?.getBoundingClientRect().width ?? settings.get().treeWidth,
  right: (el.nextElementSibling as HTMLElement | null)?.getBoundingClientRect().width ?? settings.get().rightWidth,
  term: (el.nextElementSibling as HTMLElement | null)?.getBoundingClientRect().height || settings.get().terminalHeight,
});

const apply = (kind: Kind, base: ReturnType<typeof shown>, dx: number, dy: number): void => {
  if (kind === 'tree') updateSettings({ treeWidth: Math.round(Math.max(160, Math.min(600, base.tree + dx))) });
  if (kind === 'right') updateSettings({ rightWidth: Math.round(Math.max(260, Math.min(720, base.right - dx))) });
  if (kind === 'term') updateSettings({ terminalHeight: Math.round(Math.max(100, Math.min(innerHeight - 200, base.term - dy))) });
};

export const key = (el: HTMLElement, kind: Kind, e: KeyboardEvent): void => {
  const step = e.shiftKey ? 64 : 16;
  const d = ({ ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] } as Record<string, number[]>)[e.key];
  if (d) apply(kind, shown(el), d[0], d[1]);
};

export const drag = (el: HTMLElement, kind: Kind, e: PointerEvent): void => {
  const base = shown(el);
  const x0 = e.clientX;
  const y0 = e.clientY;
  const move = (ev: PointerEvent): void => apply(kind, base, ev.clientX - x0, ev.clientY - y0);
  const up = (): void => {
    el.removeEventListener('pointermove', move);
    el.removeEventListener('pointerup', up);
  };
  if (!el.hasPointerCapture(e.pointerId)) return; // already let go
  on(el, 'pointermove', move);
  on(el, 'pointerup', up);
};
