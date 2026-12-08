// Shared AI config state (kept out of the lazily loaded settings UI).
import { listen } from '@tauri-apps/api/event';
import { api, errText, type AiConfigView } from './api';
import { toast } from './dialogs';
import { Signal } from './store';

export const aiConfig = new Signal<AiConfigView | null>(null);

export const loadAiConfig = async (): Promise<AiConfigView | null> => {
  try {
    const c = await api.aiGetConfig();
    aiConfig.set(c);
    return c;
  } catch (e) {
    toast(errText(e), 'error');
    return null;
  }
};

// The backend switches models by itself (busy / retired / rate-limited); keep the UI in step.
void listen('ai-config-changed', () => void loadAiConfig());
