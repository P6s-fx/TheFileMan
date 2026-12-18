// Files dropped from another app (Explorer, the desktop) onto a folder, row,
// crumb or tab. Loaded once at start-up, off the main bundle.
import { moveOrCopy } from './actions';
import { isDraggingOut, listFolderAt } from './list';
import { cwd } from './store';
import { onDragDrop } from './win';

export const osDrop = async (): Promise<void> => {
  let hover: HTMLElement | null = null;
  const at = (x: number, y: number): { target: string; el: HTMLElement | null } => {
    const r = window.devicePixelRatio || 1;
    const el = document.elementFromPoint(x / r, y / r);
    const row = el?.closest<HTMLElement>('.row[data-dir="1"], .tree-row[data-dir="1"], .crumb[data-path], .tab[data-path], .list-body[data-path]') ?? null;
    return { target: row?.dataset.path ?? listFolderAt(x / r, y / r) ?? cwd.get(), el: row };
  };
  await onDragDrop((p) => {
    // Files we are dragging out to another app must not be copied back in here.
    if (isDraggingOut()) {
      if (p.type !== 'over') document.body.classList.remove('os-drag');
      return;
    }
    if (p.type === 'over') {
      const { el } = at(p.position.x, p.position.y);
      if (el !== hover) {
        hover?.classList.remove('drop');
        el?.classList.add('drop');
        hover = el;
      }
      document.body.classList.add('os-drag');
    } else if (p.type === 'drop') {
      hover?.classList.remove('drop');
      hover = null;
      document.body.classList.remove('os-drag');
      const { target } = at(p.position.x, p.position.y);
      if (p.paths.length && target) void moveOrCopy(p.paths, target, false);
    } else if (p.type === 'leave') {
      hover?.classList.remove('drop');
      hover = null;
      document.body.classList.remove('os-drag');
    }
  });
};
