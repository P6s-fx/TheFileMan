// Applies appearance settings as CSS variables on <html>.
import { settings } from './store';

const media = window.matchMedia('(prefers-color-scheme: dark)');

/** Readable text colour (black/white) on top of a background colour. */
const contrastText = (hex: string): string => {
  const m = /^#?([0-9a-f]{6})$/i.exec(hex.trim());
  if (!m) return '#ffffff';
  const n = parseInt(m[1], 16);
  const lum = (0.299 * ((n >> 16) & 255) + 0.587 * ((n >> 8) & 255) + 0.114 * (n & 255)) / 255;
  return lum > 0.6 ? '#111111' : '#ffffff';
};

export const applyTheme = (): void => {
  const s = settings.get();
  const root = document.documentElement;
  const dark = s.theme === 'system' ? media.matches : s.theme === 'dark';
  root.dataset.theme = dark ? 'dark' : 'light';
  root.dataset.density = s.density;
  root.dataset.shade = s.darkShade;
  root.dataset.corners = s.corners;
  root.dataset.icons = s.iconStyle;
  root.style.setProperty('--accent', s.accent);
  root.style.setProperty('--sel', s.selection);
  root.style.setProperty('--sel-text', contrastText(s.selection));
  root.style.setProperty('--fs', `${s.fontSize}px`);
  root.style.setProperty('--row', `${s.density === 'compact' ? s.fontSize + 9 : s.fontSize + 15}px`);
  root.style.setProperty('--tree-w', `${s.treeWidth}px`);
  root.style.setProperty('--right-w', `${s.rightWidth}px`);
  root.style.setProperty('--term-h', `${s.terminalHeight}px`);
};

export const ACCENT_PRESETS = ['#4c8dff', '#22a06b', '#e5484d', '#f5a524', '#8e4ec6', '#12a5b0', '#d6409f', '#8b8d98'];
export const SELECTION_PRESETS = ['#264f78', '#1f3a5f', '#2d4a3e', '#4a2d2d', '#3d2d4a', '#094771', '#cce4ff', '#e3d7ff'];

export const initTheme = (): void => {
  applyTheme();
  settings.sub(applyTheme);
  media.addEventListener('change', applyTheme);
};

/** Current row height in px (matches --row). */
export const rowHeight = (): number => {
  const s = settings.get();
  return s.density === 'compact' ? s.fontSize + 9 : s.fontSize + 15;
};
