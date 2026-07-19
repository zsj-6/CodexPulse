import { useCallback, useEffect, useRef, useState, type PointerEvent } from "react";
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

const WINDOW_DRAG_HOLD_MS = 200;

export default function App() {
  const snapshot = useUsageSnapshot();
  const { settings, updateAppearance, setAutostart, error } = useAppSettings();
  const [expanded, setExpanded] = useState(false);
  const [settingsFocusRequest, setSettingsFocusRequest] = useState(0);
  const settingsSection = useRef<HTMLElement>(null);
  const dragHoldTimer = useRef<number | undefined>(undefined);
  const dragPointerId = useRef<number | undefined>(undefined);
  const dragStarted = useRef(false);
  const suppressNextToggle = useRef(false);
  const preferences = settings.appearance;
  const collapse = useCallback(() => setExpanded(false), []);
  const autoCollapse = useAutoCollapse({ delayMs: 1000, enabled: expanded, onCollapse: collapse });
  const constrainedWindow = snapshot ? selectConstrainedWindow(snapshot.windows) : undefined;

  const clearPendingDrag = useCallback(() => {
    if (dragHoldTimer.current !== undefined) {
      globalThis.clearTimeout(dragHoldTimer.current);
      dragHoldTimer.current = undefined;
    }
    dragPointerId.current = undefined;
    dragStarted.current = false;
  }, []);

  const beginDragHold = useCallback((event: PointerEvent<HTMLElement>) => {
    const target = event.target instanceof Element ? event.target : undefined;
    if (
      event.button !== 0 ||
      target?.closest(
        "[data-no-drag], button, [role='button'], [role='tab'], [role='link'], a[href], input, label, select, textarea, summary, [contenteditable=''], [contenteditable='true']",
      )
    ) {
      clearPendingDrag();
      return;
    }

    clearPendingDrag();
    suppressNextToggle.current = false;
    dragPointerId.current = event.pointerId;
    dragHoldTimer.current = globalThis.setTimeout(() => {
      dragHoldTimer.current = undefined;
      if (dragPointerId.current !== event.pointerId) return;
      dragStarted.current = true;
      suppressNextToggle.current = true;
      void Promise.resolve(getCurrentWindow().startDragging()).catch(() => {});
    }, WINDOW_DRAG_HOLD_MS);
  }, [clearPendingDrag]);

  const endDragHold = useCallback((event: PointerEvent<HTMLElement>) => {
    if (dragPointerId.current === undefined || dragPointerId.current === event.pointerId) {
      clearPendingDrag();
    }
  }, [clearPendingDrag]);

  useEffect(() => clearPendingDrag, [clearPendingDrag]);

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
      setSettingsFocusRequest((request) => request + 1);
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
    if (expanded && settingsFocusRequest > 0) {
      settingsSection.current?.focus();
    }
  }, [expanded, settingsFocusRequest]);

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
      onPointerDown={beginDragHold}
      onPointerUp={endDragHold}
      onPointerCancel={endDragHold}
    >
      <Capsule
        window={constrainedWindow}
        expanded={expanded}
        onToggle={() => {
          if (suppressNextToggle.current) {
            suppressNextToggle.current = false;
            return;
          }
          setExpanded((value) => !value);
        }}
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
