// Tags as the UI sees them (docs/02-FEATURES.md A12.3). The store lives in Rust;
// this keeps a path → tag bits map for drawing dots and the Tags column.
import { listen } from '@tauri-apps/api/event';
import { api } from './api';
import { Signal } from './store';

/** Theme variables for the 8 tag colours (styles.css --tag-*). */
export const TAG_COLORS = ['red', 'orange', 'yellow', 'green', 'blue', 'purple', 'grey', 'pink'];

const key = (p: string): string => p.replace(/\\/g, '/').toLowerCase();
let bits = new Map<string, number>();
/** Display names, one per colour. */
export let tagNames: string[] = TAG_COLORS.map((c) => c[0].toUpperCase() + c.slice(1));
/** Bumped whenever tags change anywhere. */
export const tagTick = new Signal(0);

export const tagsOf = (path: string): number => bits.get(key(path)) ?? 0;
/** Bits in use by at least one item. */
export const usedTags = (): number => {
  let u = 0;
  for (const b of bits.values()) u |= b;
  return u;
};
/** How many items carry each tag. */
export const tagsCount = (): number[] => {
  const n = TAG_COLORS.map(() => 0);
  for (const b of bits.values()) for (let i = 0; i < 8; i++) if (b & (1 << i)) n[i]++;
  return n;
};
export const tagLabel = (b: number): string =>
  TAG_COLORS.map((_, i) => (b & (1 << i) ? tagNames[i] : ''))
    .filter(Boolean)
    .join(', ');

const load = async (): Promise<void> => {
  const v = await api.tagsGet();
  tagNames = v.names;
  bits = new Map(v.items.map(([p, b]) => [key(p), b]));
  tagTick.set(tagTick.get() + 1);
};

export const initTags = (): void => {
  void load().catch(() => {});
  void listen('tags-changed', () => void load().catch(() => {}));
};

/** Small coloured dots for a tag bit set (empty when untagged). */
export const tagDots = (b: number, into: HTMLElement): void => {
  into.replaceChildren();
  for (let i = 0; i < 8; i++) {
    if (!(b & (1 << i))) continue;
    const d = document.createElement('span');
    d.className = 'tag-dot';
    d.style.background = `var(--tag-${TAG_COLORS[i]})`;
    into.append(d);
  }
  into.hidden = !b;
};
