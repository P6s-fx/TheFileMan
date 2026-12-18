// The address bar: clickable crumbs, and typing a path, @alias or server URL (Ctrl+L).
// Loaded at start-up beside the main bundle.
import { navigate, ui } from './actions';
import { baseName, clear, h, isRemote, isVirtual, on, sep, virtualNames, virtualRoot } from './dom';
import { isSmart, smartOf } from './smart';
import { cwd } from './store';

const askedNames = new Set<string>();

export const buildCrumbs = (): HTMLElement => {
  const bar = h('div', { class: 'crumbs', title: 'Click empty space or press Ctrl+L to type a path' });
  const input = h('input', { class: 'crumb-input', spellcheck: 'false', 'aria-label': 'Folder path' });
  input.hidden = true;
  const segs = h('div', { class: 'crumb-segs' });
  bar.append(segs, input);

  const paint = (): void => {
    clear(segs);
    const path = cwd.get();
    if (!path) return;
    if (isSmart(path)) {
      const sm = smartOf(path);
      segs.append(h('span', { class: 'crumb crumb-static', text: path.includes('/tag-') ? 'Tags' : 'Smart folders' }), h('span', { class: 'crumb-sep', text: '›' }), h('span', { class: 'crumb crumb-static', text: sm?.name ?? 'Missing', title: sm ? sm.query : '' }));
      return;
    }
    // Each crumb: [text, folder]. Servers and devices start at their name; \\server\share at the server.
    const crumbs: [string, string][] = [];
    if (isVirtual(path)) {
      const root = virtualRoot(path);
      const id = root.replace(/^remote:\/\//, '').replace(/\/$/, '');
      if (isRemote(path) && !virtualNames.has(id) && !askedNames.has(id)) {
        askedNames.add(id);
        void import('./remoteui').then((m) => m.loadConns()).then(paint, () => {});
      }
      crumbs.push([baseName(root), root]);
      let acc = root.replace(/\/$/, '');
      for (const part of path.slice(root.length).split('/').filter(Boolean)) crumbs.push([part, (acc += `/${part}`)]);
    } else if (path.startsWith('\\\\') && !path.startsWith('\\\\?\\')) {
      const [server, ...rest] = path.slice(2).split('\\').filter(Boolean);
      let acc = `\\\\${server}`;
      crumbs.push([server, acc]);
      for (const part of rest) crumbs.push([part, (acc += `\\${part}`)]);
    } else {
      const s = sep(path);
      let acc = '';
      path.split(s).filter(Boolean).forEach((part, i) => {
        acc = i === 0 ? (s === '\\' ? `${part}\\` : `/${part}`) : acc.endsWith(s) ? acc + part : acc + s + part;
        crumbs.push([part, acc]);
      });
    }
    crumbs.forEach(([part, target], i) => {
      const b = h('button', { class: 'crumb', 'data-path': target, text: part });
      on(b, 'click', (e) => {
        e.stopPropagation();
        void navigate(target);
      });
      if (i > 0) segs.append(h('span', { class: 'crumb-sep', text: '›' }));
      segs.append(b);
    });
    if (path.startsWith('/')) segs.prepend(h('button', { class: 'crumb', 'data-path': '/', text: '/' }));
    showEnd();
  };
  // A long path keeps its end (the current folder) in view; the start gives way.
  const showEnd = (): void => {
    segs.scrollLeft = segs.scrollWidth;
    segs.classList.toggle('clipped', segs.scrollLeft > 0);
  };
  new ResizeObserver(showEnd).observe(segs);
  on(segs, 'wheel', (e) => {
    segs.scrollLeft += e.deltaY || e.deltaX;
    segs.classList.toggle('clipped', segs.scrollLeft > 0);
  }, { passive: true });
  const edit = (): void => {
    input.value = cwd.get();
    segs.hidden = true;
    input.hidden = false;
    input.focus();
    input.select();
  };
  const stopEdit = (): void => {
    input.hidden = true;
    segs.hidden = false;
  };
  on(bar, 'click', (e) => {
    if (e.target === bar || e.target === segs) edit();
  });
  on(input, 'keydown', (e) => {
    if (e.key === 'Enter') {
      const v = input.value.trim().replace(/^"|"$/g, '');
      stopEdit();
      // @alias, %VAR% / $VAR / ~, >command (A14.10).
      // sftp://, ftp://, ftps://, dav(s):// open or add a server (A15.1).
      if (v && /^(sftp|ftps?|davs?|webdavs?):\/\//i.test(v)) void import('./remoteui').then((m) => m.fromUrl(v));
      else if (v) void (/^[@>~]|[%$]/.test(v) ? import('./addr').then((m) => m.go(v)) : navigate(v));
      ui.focusList();
    } else if (e.key === 'Escape') {
      stopEdit();
      ui.focusList();
    }
    e.stopPropagation();
  });
  on(input, 'blur', stopEdit);
  cwd.sub(paint);
  (bar as HTMLElement & { edit?: () => void }).edit = edit;
  return bar;
};
