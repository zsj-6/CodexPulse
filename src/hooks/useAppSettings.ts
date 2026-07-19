import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useRef, useState } from "react";
import type { AppearancePreferences } from "../app/preferences";
import { loadPreferences, PREFERENCES_KEY } from "../app/preferences";
import type { AppSettings } from "../model/settings";

export const SETTINGS_ERROR = "设置无法保存，请重试。";
export const AUTOSTART_ERROR = "开机启动设置失败，请重试。";

const DEFAULT_SETTINGS: AppSettings = {
  schemaVersion: 1,
  revision: 0,
  appearance: { accent: "#818CF8", scale: 1 },
  desktop: { autostart: false, windowPosition: null },
  migrations: { localStorageAppearance: false },
};

function legacyAppearance(): { accent: string | null; scale: number | null } {
  if (typeof localStorage === "undefined") return { accent: null, scale: null };
  try {
    if (localStorage.getItem(PREFERENCES_KEY) === null) return { accent: null, scale: null };
    return loadPreferences();
  } catch {
    return { accent: null, scale: null };
  }
}

export function useAppSettings(): {
  settings: AppSettings;
  updateAppearance: (patch: Partial<AppearancePreferences>) => Promise<void>;
  setAutostart: (enabled: boolean) => Promise<void>;
  error: string | null;
} {
  const [settings, setSettings] = useState(DEFAULT_SETTINGS);
  const [error, setError] = useState<string | null>(null);
  const settingsRef = useRef(DEFAULT_SETTINGS);
  const acceptedNativeRevisionRef = useRef(-1);
  const draftAppearanceRef = useRef(DEFAULT_SETTINGS.appearance);
  const pendingPatchesRef = useRef(new Map<number, Partial<AppearancePreferences>>());
  const latestFieldTokenRef = useRef<Record<keyof AppearancePreferences, number>>({
    accent: 0,
    scale: 0,
  });
  const nextUpdateTokenRef = useRef(0);
  const latestUpdateTokenRef = useRef(0);
  const mountedRef = useRef(false);

  const reconcileDraft = useCallback(() => {
    let draft = { ...settingsRef.current.appearance };
    for (const [token, patch] of pendingPatchesRef.current) {
      if (patch.accent !== undefined && latestFieldTokenRef.current.accent === token) {
        draft.accent = patch.accent;
      }
      if (patch.scale !== undefined && latestFieldTokenRef.current.scale === token) {
        draft.scale = patch.scale;
      }
    }
    draftAppearanceRef.current = draft;
  }, []);

  const applyIfNewer = useCallback((candidate: AppSettings) => {
    if (candidate.revision <= acceptedNativeRevisionRef.current) return;
    acceptedNativeRevisionRef.current = candidate.revision;
    settingsRef.current = candidate;
    reconcileDraft();
    setSettings(candidate);
  }, [reconcileDraft]);

  useEffect(() => {
    mountedRef.current = true;
    let disposed = false;
    let unlisten: (() => void) | undefined;

    void listen<AppSettings>("settings://changed", (event) => {
      if (!disposed) applyIfNewer(event.payload);
    }).then(async (stopListening) => {
      if (disposed) {
        stopListening();
        return;
      }
      unlisten = stopListening;

      const loaded = await invoke<AppSettings>("get_settings");
      if (disposed) return;
      applyIfNewer(loaded);
      if (loaded.migrations.localStorageAppearance) return;

      const legacy = legacyAppearance();
      try {
        const migrated = await invoke<AppSettings>("migrate_legacy_appearance", legacy);
        if (!disposed) applyIfNewer(migrated);
        try {
          localStorage.removeItem(PREFERENCES_KEY);
        } catch {
          // Native migration is complete even when optional legacy cleanup is unavailable.
        }
      } catch {
        // Keep the legacy key so migration is retried on the next launch.
      }
    }).catch(() => {
      // Startup keeps safe defaults if native settings are temporarily unavailable.
    });

    return () => {
      disposed = true;
      mountedRef.current = false;
      unlisten?.();
    };
  }, [applyIfNewer]);

  const updateAppearance = useCallback(async (patch: Partial<AppearancePreferences>) => {
    const token = nextUpdateTokenRef.current + 1;
    nextUpdateTokenRef.current = token;
    latestUpdateTokenRef.current = token;
    if (patch.accent !== undefined) latestFieldTokenRef.current.accent = token;
    if (patch.scale !== undefined) latestFieldTokenRef.current.scale = token;
    pendingPatchesRef.current.set(token, patch);
    draftAppearanceRef.current = { ...draftAppearanceRef.current, ...patch };
    const requested = draftAppearanceRef.current;
    try {
      const updated = await invoke<AppSettings>("update_appearance", {
        accent: requested.accent,
        scale: requested.scale,
      });
      pendingPatchesRef.current.delete(token);
      if (!mountedRef.current) return;
      applyIfNewer(updated);
      reconcileDraft();
      if (token === latestUpdateTokenRef.current) setError(null);
    } catch {
      pendingPatchesRef.current.delete(token);
      if (!mountedRef.current) return;
      reconcileDraft();
      if (token === latestUpdateTokenRef.current) setError(SETTINGS_ERROR);
    }
  }, [applyIfNewer, reconcileDraft]);

  const setAutostart = useCallback(async (enabled: boolean) => {
    const token = nextUpdateTokenRef.current + 1;
    nextUpdateTokenRef.current = token;
    latestUpdateTokenRef.current = token;
    try {
      const updated = await invoke<AppSettings>("set_autostart", { enabled });
      if (!mountedRef.current) return;
      applyIfNewer(updated);
      if (token === latestUpdateTokenRef.current) setError(null);
    } catch {
      if (!mountedRef.current) return;
      if (token === latestUpdateTokenRef.current) setError(AUTOSTART_ERROR);
    }
  }, [applyIfNewer]);

  return { settings, updateAppearance, setAutostart, error };
}
