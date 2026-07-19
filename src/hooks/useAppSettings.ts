import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useRef, useState } from "react";
import type { AppearancePreferences } from "../app/preferences";
import { loadPreferences, PREFERENCES_KEY } from "../app/preferences";
import type { AppSettings } from "../model/settings";

export const SETTINGS_ERROR = "设置无法保存，请重试。";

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
  updateAppearance: (appearance: AppearancePreferences) => Promise<void>;
  error: string | null;
} {
  const [settings, setSettings] = useState(DEFAULT_SETTINGS);
  const [error, setError] = useState<string | null>(null);
  const settingsRef = useRef(DEFAULT_SETTINGS);

  const applyIfNewer = useCallback((candidate: AppSettings) => {
    if (candidate.revision <= settingsRef.current.revision) return;
    settingsRef.current = candidate;
    setSettings(candidate);
  }, []);

  useEffect(() => {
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
      unlisten?.();
    };
  }, [applyIfNewer]);

  const updateAppearance = useCallback(async (appearance: AppearancePreferences) => {
    try {
      const updated = await invoke<AppSettings>("update_appearance", {
        accent: appearance.accent,
        scale: appearance.scale,
      });
      applyIfNewer(updated);
      setError(null);
    } catch {
      setError(SETTINGS_ERROR);
    }
  }, [applyIfNewer]);

  return { settings, updateAppearance, error };
}
