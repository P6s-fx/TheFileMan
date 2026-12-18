// Address-bar extras (docs/02-FEATURES.md A14.10): `@alias`, environment
// variables and `~`, and `>command` (runs in the open folder in the terminal).
// Loaded when the typed text needs it.
import { errText } from './api';
import { navigate, ui } from './actions';
import { toast } from './dialogs';
import { isVirtual } from './dom';
import { isSmart } from './smart';
import { cwd, settings } from './store';
import { homeFolder } from './tabs';
import { tools } from './toolsapi';

const isWindows = navigator.userAgent.includes('Windows');

/** Built-in aliases; Settings → Files adds your own (they win). */
export const builtInAliases = (): Record<string, string> => ({
  home: '~',
  desktop: '~/Desktop',
  documents: '~/Documents',
  downloads: '~/Downloads',
  temp: isWindows ? '%TEMP%' : '${TMPDIR}',
});

export const aliases = (): Record<string, string> => ({ ...builtInAliases(), ...settings.get().aliases });

export const go = async (text: string): Promise<void> => {
  const v = text.trim();
  if (v.startsWith('>')) {
    const cmd = v.slice(1).trim();
    if (!cmd) return;
    const dir = cwd.get();
    return ui.openTerminal(isSmart(dir) || isVirtual(dir) ? homeFolder() : dir, cmd);
  }
  let path = v;
  if (v.startsWith('@')) {
    const m = /^@([^\\/]+)(.*)$/.exec(v);
    const all = aliases();
    const name = m?.[1].toLowerCase() ?? '';
    const hit = Object.keys(all).find((k) => k.toLowerCase() === name);
    if (!hit) return toast(`No alias "@${m?.[1] ?? ''}". Aliases: ${Object.keys(all).map((k) => '@' + k).join(', ')}. Add your own in Settings → Files.`, 'error');
    path = all[hit] + (m?.[2] ?? '');
  }
  try {
    path = await tools.expandPath(path);
  } catch (err) {
    return toast(errText(err), 'error');
  }
  if (isWindows) path = path.replace(/\//g, '\\');
  if (/[%$]/.test(path) && !/^[a-z]:\\|^\\\\|^\//i.test(path)) return toast(`Unknown variable in "${text}".`, 'error');
  await navigate(path);
};
