// The few window calls P6 needs, made directly. Importing Tauri's window and
// webview classes instead adds ~25 KB (dpi, image, menu helpers) to start-up.
import { invoke } from '@tauri-apps/api/core';
import { listen, type EventCallback, type UnlistenFn } from '@tauri-apps/api/event';

interface Meta { currentWindow: { label: string }; currentWebview: { label: string } }
const meta = (window as unknown as { __TAURI_INTERNALS__: { metadata: Meta } }).__TAURI_INTERNALS__.metadata;
const label = meta.currentWindow.label;
const webview = meta.currentWebview.label;
const call = <T = void>(cmd: string): Promise<T> => invoke<T>(`plugin:window|${cmd}`, { label });

export const win = {
  label,
  close: () => call('close'),
  minimize: () => call('minimize'),
  toggleMaximize: () => call('toggle_maximize'),
  isMaximized: () => call<boolean>('is_maximized'),
  /** An event sent to this window. */
  listen: <T>(event: string, handler: EventCallback<T>): Promise<UnlistenFn> => listen<T>(event, handler, { target: { kind: 'Window', label } }),
  onResized: (handler: () => void): Promise<UnlistenFn> => listen('tauri://resize', handler, { target: { kind: 'Window', label } }),
};

interface Pos { x: number; y: number }
export type DragDrop = { type: 'enter' | 'drop'; paths: string[]; position: Pos } | { type: 'over'; position: Pos } | { type: 'leave' };

/** Files dragged in from the OS (positions in physical pixels). */
export const onDragDrop = (handler: (p: DragDrop) => void): Promise<unknown> => {
  const on = <T>(ev: string, f: (p: T) => void) => listen<T>(`tauri://drag-${ev}`, (e) => f(e.payload), { target: { kind: 'Webview', label: webview } });
  return Promise.all([
    on<{ paths: string[]; position: Pos }>('enter', (p) => handler({ type: 'enter', ...p })),
    on<{ position: Pos }>('over', (p) => handler({ type: 'over', position: p.position })),
    on<{ paths: string[]; position: Pos }>('drop', (p) => handler({ type: 'drop', ...p })),
    on<unknown>('leave', () => handler({ type: 'leave' })),
  ]);
};
