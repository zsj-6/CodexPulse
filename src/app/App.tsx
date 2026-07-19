import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Capsule } from "../components/Capsule";
import { DetailCard } from "../components/DetailCard";
import { useAutoCollapse } from "../hooks/useAutoCollapse";
import { useAppSettings } from "../hooks/useAppSettings";
import { useUsageSnapshot } from "../hooks/useUsageSnapshot";
import { resizeCapsuleWindow } from "../hooks/windowSizing";
import { selectConstrainedWindow } from "../model/usage";
import {
  clampScale,
  contrastForeground,
  isValidAccent,
} from "./preferences";
import "./App.css";

export default function App() {
  const snapshot = useUsageSnapshot();
  const { settings, updateAppearance, setAutostart, error } = useAppSettings();
  const [expanded, setExpanded] = useState(false);
  const settingsSection = useRef<HTMLElement>(null);
  const focusSettingsAfterExpand = useRef(false);
  const preferences = settings.appearance;
  const collapse = useCallback(() => setExpanded(false), []);
  const autoCollapse = useAutoCollapse({ delayMs: 1000, enabled: expanded, onCollapse: collapse });
  const constrainedWindow = snapshot ? selectConstrainedWindow(snapshot.windows) : undefined;

  useEffect(() => {
    const root = document.documentElement;
    root.style.setProperty("--ui-scale", String(preferences.scale));
    root.style.setProperty("--accent", preferences.accent);
    root.style.setProperty("--surface", preferences.accent);
    root.style.setProperty("--text", contrastForeground(preferences.accent));
  }, [preferences]);

  useEffect(() => {
    void resizeCapsuleWindow(expanded, preferences.scale);
  }, [expanded, preferences.scale]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        autoCollapse.cancel();
        collapse();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [autoCollapse.cancel, collapse]);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void listen("window://open-settings", () => {
      if (disposed) return;
      autoCollapse.cancel();
      focusSettingsAfterExpand.current = true;
      setExpanded(true);
    })
      .then((removeListener) => {
        if (disposed) removeListener();
        else unlisten = removeListener;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [autoCollapse.cancel]);

  useEffect(() => {
    if (expanded && focusSettingsAfterExpand.current) {
      focusSettingsAfterExpand.current = false;
      settingsSection.current?.focus();
    }
  }, [expanded]);

  const onPointerLeave = () => {
    const active = document.activeElement;
    const surface = document.querySelector("[data-testid='monitor-surface']");
    if (active instanceof HTMLElement && surface?.contains(active)) {
      autoCollapse.onFocusCapture();
      return;
    }
    autoCollapse.onPointerLeave();
  };

  return (
    <main
      className={`monitor${expanded ? " monitor--expanded" : ""}`}
      data-testid="monitor-surface"
      onPointerEnter={autoCollapse.onPointerEnter}
      onPointerLeave={onPointerLeave}
      onFocusCapture={autoCollapse.onFocusCapture}
    >
      <button
        className="drag-handle"
        type="button"
        aria-label="移动悬浮窗"
        title="拖动悬浮窗"
        onPointerDown={(event) => {
          if (event.button === 0 && "__TAURI_INTERNALS__" in globalThis) {
            void getCurrentWindow().startDragging();
          } else if (event.button === 0) {
            void Promise.resolve(getCurrentWindow().startDragging()).catch(() => {});
          }
        }}
      >
        <span aria-hidden="true">⋮</span>
      </button>
      <Capsule
        window={constrainedWindow}
        expanded={expanded}
        onToggle={() => setExpanded((value) => !value)}
      />
      {expanded && snapshot ? <DetailCard snapshot={snapshot} /> : null}
      {expanded ? (
        <section
          ref={settingsSection}
          className="appearance-settings"
          aria-label="Appearance settings"
          tabIndex={-1}
        >
          <label>
            <span>Accent</span>
            <input
              aria-label="Accent color"
              type="color"
              value={preferences.accent}
              onChange={(event) => {
                const accent = event.currentTarget.value.toUpperCase();
                if (isValidAccent(accent)) void updateAppearance({ accent });
              }}
            />
          </label>
          <label className="scale-control">
            <span>Scale <output>{Math.round(preferences.scale * 100)}%</output></span>
            <input
              aria-label="Interface scale"
              type="range"
              min="75"
              max="150"
              step="5"
              value={Math.round(preferences.scale * 100)}
              onChange={(event) => {
                const scale = clampScale(Number(event.currentTarget.value) / 100);
                void updateAppearance({ scale });
              }}
            />
          </label>
          <label className="autostart-control">
            <input
              aria-label="开机启动"
              type="checkbox"
              checked={settings.desktop.autostart}
              onChange={(event) => void setAutostart(event.currentTarget.checked)}
            />
            <span>开机启动</span>
          </label>
          {error ? <p role="status">{error}</p> : null}
        </section>
      ) : null}
    </main>
  );
}
