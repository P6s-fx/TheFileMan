// Settings → AI (docs/02-FEATURES.md A7.3–A7.7). Keys go straight to the OS
// keychain through Rust; the UI only ever learns `has_key`.
import { api, errText, type AiConfigView, type AiProvider } from './api';
import { confirmDialog, toast } from './dialogs';
import { h, on } from './dom';
import { aiConfig, loadAiConfig } from './aistate';

const plain = (c: AiConfigView): { providers: AiProvider[]; active: string; fallback: boolean } => ({
  providers: c.providers.map(({ id, preset, name, base_url, model, auto }) => ({ id, preset, name, base_url, model, auto })),
  active: c.active,
  fallback: c.fallback,
});

const save = async (c: AiConfigView): Promise<boolean> => {
  try {
    await api.aiSetConfig(plain(c));
    await loadAiConfig();
    return true;
  } catch (e) {
    toast(errText(e), 'error');
    return false;
  }
};

const ago = (ms: number): string => {
  const m = Math.round((Date.now() - ms) / 60000);
  if (m < 1) return 'just now';
  if (m < 60) return `${m} min ago`;
  const hr = Math.round(m / 60);
  return hr < 48 ? `${hr} h ago` : `${Math.round(hr / 24)} days ago`;
};

const field = (label: string, control: HTMLElement): HTMLElement => h('label', { class: 'ai-field' }, h('span', { class: 'ai-flabel', text: label }), control);

const providerCard = (c: AiConfigView, i: number, repaint: () => void): HTMLElement => {
  const p = c.providers[i];
  const preset = c.presets.find((x) => x.id === p.preset);
  const listId = `ai-models-${p.id}`;
  const model = h('input', { class: 'ai-input', value: p.model, list: listId, spellcheck: 'false', placeholder: 'Model id' });
  const models = h('datalist', { id: listId });
  const url = h('input', { class: 'ai-input', value: p.base_url, spellcheck: 'false', placeholder: 'https://…/v1' });
  const status = h('div', { class: 'ai-status ix-dim' });
  const auto = h('input', { type: 'checkbox', class: 'switch', role: 'switch', 'aria-label': 'Pick model automatically' });
  auto.checked = p.auto;
  const autoInfo = h('div', { class: 'ix-dim ix-small ai-autoinfo' });
  const showAuto = (): void => {
    if (!p.auto) {
      autoInfo.textContent = 'Fixed model: P6 uses exactly this model.';
    } else if (p.models > 0) {
      autoInfo.textContent = `Auto: using ${p.model || 'the best available model'} · ${p.models} chat models, checked ${ago(p.checked_at)}. If it is busy or retired, P6 switches to the next one.`;
    } else {
      autoInfo.textContent = p.has_key || p.local ? 'Auto: models not checked yet. Press Check models.' : 'Auto: P6 picks a working model once the key is saved.';
    }
  };
  showAuto();
  /** Pull the model the backend picked into this card without repainting it (keeps the status line). */
  const refreshCard = async (): Promise<void> => {
    await loadAiConfig();
    const fresh = aiConfig.get()?.providers.find((x) => x.id === p.id);
    if (!fresh) return;
    Object.assign(p, { model: fresh.model, auto: fresh.auto, models: fresh.models, checked_at: fresh.checked_at });
    model.value = p.model;
    auto.checked = p.auto;
    showAuto();
  };
  on(auto, 'change', async () => {
    p.auto = auto.checked;
    showAuto();
    await save(c);
  });

  const commit = async (): Promise<void> => {
    if (model.value.trim() === p.model && url.value.trim() === p.base_url) return;
    // Typing a model by hand means "use this one".
    if (model.value.trim() !== p.model) p.auto = auto.checked = false;
    p.model = model.value.trim();
    p.base_url = url.value.trim();
    if (await save(c)) toast('Saved', 'ok');
  };
  on(model, 'change', () => void commit());
  on(url, 'change', () => void commit());

  const keyRow = (): HTMLElement => {
    if (p.local && !p.has_key) return h('div', { class: 'ix-dim ix-small', text: 'Runs on this computer. No key needed, and nothing leaves the machine.' });
    if (p.has_key) {
      const remove = h('button', { class: 'btn', text: 'Remove key' });
      on(remove, 'click', async () => {
        try {
          await api.aiSetKey(p.id, '');
          await loadAiConfig();
          repaint();
        } catch (e) {
          toast(errText(e), 'error');
        }
      });
      return h('div', { class: 'ai-keyrow' }, h('span', { class: 'ix-chip s-idle', text: 'Key saved in system keychain' }), remove);
    }
    const key = h('input', { class: 'ai-input', type: 'password', placeholder: 'Paste API key', autocomplete: 'off', spellcheck: 'false' });
    const saveKey = h('button', { class: 'btn primary', text: 'Save key' });
    const doSave = async (): Promise<void> => {
      if (!key.value.trim()) return;
      try {
        saveKey.setAttribute('disabled', '');
        saveKey.textContent = 'Checking models…';
        const msg = await api.aiSetKey(p.id, key.value);
        key.value = '';
        await loadAiConfig();
        repaint();
        toast(msg || 'Key saved in the system keychain', 'ok');
      } catch (e) {
        toast(errText(e), 'error');
        saveKey.removeAttribute('disabled');
        saveKey.textContent = 'Save key';
      }
    };
    on(saveKey, 'click', () => void doSave());
    on(key, 'keydown', (e) => {
      if (e.key === 'Enter') void doSave();
    });
    return h('div', { class: 'ai-keyrow' }, key, saveKey);
  };

  const test = h('button', { class: 'btn', text: 'Test connection' });
  on(test, 'click', async () => {
    await commit();
    test.setAttribute('disabled', '');
    status.className = 'ai-status ix-dim';
    status.textContent = 'Testing…';
    try {
      const r = await api.aiTest(p.id);
      status.className = `ai-status ${r.ok ? (r.tools ? 'ok' : 'warn') : 'bad'}`;
      status.textContent = r.message;
      models.replaceChildren(...r.models.map((m) => h('option', { value: m })));
      await refreshCard();
    } catch (e) {
      status.className = 'ai-status bad';
      status.textContent = errText(e);
    } finally {
      test.removeAttribute('disabled');
    }
  });

  const check = h('button', { class: 'btn', text: 'Check models' });
  on(check, 'click', async () => {
    check.setAttribute('disabled', '');
    status.className = 'ai-status ix-dim';
    status.textContent = 'Asking the provider which models are available…';
    try {
      const ids = await api.aiRefreshModels(p.id);
      models.replaceChildren(...ids.map((m) => h('option', { value: m })));
      await refreshCard();
      status.className = `ai-status ${ids.length ? 'ok' : 'warn'}`;
      status.textContent = ids.length ? `${ids.length} chat models available. Best: ${ids.slice(0, 3).join(', ')}.` : 'The provider listed no chat models.';
    } catch (e) {
      status.className = 'ai-status bad';
      status.textContent = errText(e);
    } finally {
      check.removeAttribute('disabled');
    }
  });

  const remove = h('button', { class: 'btn', text: 'Remove' });
  on(remove, 'click', async () => {
    if (!(await confirmDialog('Remove provider', `Remove ${p.name}? Its key is deleted from the system keychain.`, 'Remove', true))) return;
    c.providers.splice(i, 1);
    if (c.active === p.id) c.active = c.providers[0]?.id ?? '';
    await save(c);
    repaint();
  });

  const first = h('input', { type: 'radio', name: 'ai-active' });
  first.checked = c.active === p.id;
  on(first, 'change', async () => {
    c.active = p.id;
    await save(c);
    repaint();
  });

  return h(
    'div',
    { class: 'ai-card' },
    h(
      'div',
      { class: 'ix-row' },
      h('strong', { text: p.name }),
      p.local ? h('span', { class: 'ix-chip s-idle', text: 'Local only' }) : null,
      h('label', { class: 'ix-check ai-first' }, first, h('span', { text: 'Use first' })),
    ),
    preset?.warn ? h('div', { class: 'ai-warn', text: preset.warn }) : null,
    field('Model', model),
    models,
    h('label', { class: 'ix-check ai-auto' }, auto, h('span', { text: 'Pick automatically and switch when a model is busy' })),
    autoInfo,
    field('Address', url),
    keyRow(),
    h('div', { class: 'ix-actions' }, test, check, remove),
    status,
  );
};

export const buildAiSettings = (): HTMLElement => {
  const root = h('div', { class: 'ai-settings' });
  const paint = (): void => {
    const c = aiConfig.get();
    if (!c) {
      root.replaceChildren(h('div', { class: 'set-soon', text: 'Loading…' }));
      return;
    }
    const pick = h('select', { class: 'ai-input', 'aria-label': 'Provider type' }, ...c.presets.map((p) => h('option', { value: p.id, text: p.name })));
    const add = h('button', { class: 'btn primary', text: 'Add provider' });
    on(add, 'click', async () => {
      const pr = c.presets.find((x) => x.id === pick.value);
      if (!pr) return;
      if (pr.warn && !(await confirmDialog(`Before you use ${pr.name}`, pr.warn, 'Add anyway', false))) return;
      const id = `${pr.id}-${Math.random().toString(36).slice(2, 7)}`;
      c.providers.push({ id, preset: pr.id, name: pr.name, base_url: pr.base_url, model: pr.model, auto: true, has_key: false, local: false, models: 0, checked_at: 0 });
      if (!c.active) c.active = id;
      await save(c);
      paint();
    });
    const fb = h('input', { type: 'checkbox', class: 'switch', role: 'switch' });
    fb.checked = c.fallback;
    on(fb, 'change', async () => {
      c.fallback = fb.checked;
      await save(c);
    });
    root.replaceChildren(
      h(
        'p',
        { class: 'set-hint ai-intro' },
        'The assistant sends your question, plus the file names and text excerpts it looks up, to the provider below. Folders marked "Never send to AI" (Index tab) and sensitive files are never sent. Local providers (Ollama, LM Studio) keep everything on this computer.',
      ),
      ...(c.providers.length ? c.providers.map((_, i) => providerCard(c, i, paint)) : [h('div', { class: 'set-soon', text: 'No provider yet. Free options: Gemini, OpenRouter and Groq give free API keys; Ollama runs models locally.' })]),
      h('div', { class: 'ai-add' }, pick, add),
      h(
        'div',
        { class: 'set-row' },
        h('div', { class: 'set-text' }, h('div', { class: 'set-label', text: 'Switch provider on rate limit' }), h('div', { class: 'set-hint', text: 'When a free tier says "too many requests", try the next provider.' })),
        h('div', { class: 'set-control' }, fb),
      ),
    );
  };
  paint();
  void loadAiConfig().then(paint);
  return root;
};
