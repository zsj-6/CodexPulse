import { useCallback, useEffect, useLayoutEffect, useRef, useState, type MouseEvent, type PointerEvent } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Capsule } from "../components/Capsule";
import { DetailCard, type DetailView } from "../components/DetailCard";
import { useAutoCollapse } from "../hooks/useAutoCollapse";
import { useAppSettings } from "../hooks/useAppSettings";
import { useTokenHistory } from "../hooks/useTokenHistory";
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
  const history = useTokenHistory(snapshot, expanded);
  const [detailView, setDetailView] = useState<DetailView>("overview");
  const [measuredContentHeight, setMeasuredContentHeight] = useState<number | undefined>(undefined);
  const [settingsFocusRequest, setSettingsFocusRequest] = useState(0);
  const settingsSection = useRef<HTMLElement>(null);
  const monitorSurface = useRef<HTMLElement>(null);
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
    const capsule = target?.closest(".capsule");
    const interactiveTarget = target?.closest(
      "[data-no-drag], button, [role='button'], [role='tab'], [role='link'], a, input, label, select, textarea, summary, [contenteditable=''], [contenteditable='true']",
    );
    if (
      event.button !== 0 ||
      (interactiveTarget && interactiveTarget !== capsule)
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
      void Promise.resolve(getCurrentWindow().startDragging()).catch(() => {});
    }, WINDOW_DRAG_HOLD_MS);
  }, [clearPendingDrag]);

  const endDragHold = useCallback((pointerId: number) => {
    if (dragPointerId.current !== pointerId) return;
    const completedDrag = dragStarted.current;
    clearPendingDrag();
    suppressNextToggle.current = completedDrag;
  }, [clearPendingDrag]);

  useEffect(() => clearPendingDrag, [clearPendingDrag]);

  useEffect(() => {
    const onPointerEnd = (event: globalThis.PointerEvent) => endDragHold(event.pointerId);
    window.addEventListener("pointerup", onPointerEnd);
    window.addEventListener("pointercancel", onPointerEnd);
    return () => {
      window.removeEventListener("pointerup", onPointerEnd);
      window.removeEventListener("pointercancel", onPointerEnd);
    };
  }, [endDragHold]);

  const suppressDraggedClick = useCallback((event: MouseEvent<HTMLElement>) => {
    if (!suppressNextToggle.current) return;
    suppressNextToggle.current = false;
    event.preventDefault();
    event.stopPropagation();
  }, []);

  useEffect(() => {
    const root = document.documentElement;
    root.style.setProperty("--ui-scale", String(preferences.scale));
    root.style.setProperty("--accent", preferences.accent);
    root.style.setProperty("--surface", preferences.accent);
    root.style.setProperty("--text", contrastForeground(preferences.accent));
  }, [preferences]);

  useEffect(() => {
    void resizeCapsuleWindow(expanded, preferences.scale, detailView, measuredContentHeight);
  }, [detailView, expanded, measuredContentHeight, preferences.scale]);

  useLayoutEffect(() => {
    if (!expanded) {
      setMeasuredContentHeight(undefined);
      return;
    }
    const surface = monitorSurface.current;
    if (!surface) return;
    const measure = () => {
      const logicalHeight = Math.ceil(surface.scrollHeight / preferences.scale);
      setMeasuredContentHeight((current) => current === logicalHeight ? current : logicalHeight);
    };
    measure();
    if ("ResizeObserver" in globalThis) {
      const observer = new ResizeObserver(measure);
      observer.observe(surface);
      return () => observer.disconnect();
    }
    if ("MutationObserver" in globalThis) {
      const observer = new MutationObserver(measure);
      observer.observe(surface, {
        childList: true,
        subtree: true,
        characterData: true,
      });
      return () => observer.disconnect();
    }
  }, [detailView, expanded, preferences.scale]);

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
      ref={monitorSurface}
      className={`monitor${expanded ? " monitor--expanded" : ""}`}
      data-testid="monitor-surface"
      data-detail-view={expanded ? detailView : undefined}
      onPointerEnter={autoCollapse.onPointerEnter}
      onPointerLeave={onPointerLeave}
      onFocusCapture={autoCollapse.onFocusCapture}
      onPointerDown={beginDragHold}
      onPointerUp={(event) => endDragHold(event.pointerId)}
      onPointerCancel={(event) => endDragHold(event.pointerId)}
      onClickCapture={suppressDraggedClick}
    >
      <Capsule
        window={constrainedWindow}
        expanded={expanded}
        onToggle={() => setExpanded((value) => !value)}
      />
      {expanded && snapshot ? (
        <DetailCard snapshot={snapshot} history={history} view={detailView} onViewChange={setDetailView} />
      ) : null}
      {expanded ? (
        <section
          ref={settingsSection}
          className="appearance-settings"
          aria-label="Appearance settings"
          tabIndex={-1}
        >
          <label data-no-drag="">
            <span>Accent</span>
            <input
              aria-label="Accent color"
              data-no-drag=""
              type="color"
              value={preferences.accent}
              onChange={(event) => {
                const accent = event.currentTarget.value.toUpperCase();
                if (isValidAccent(accent)) void updateAppearance({ accent });
              }}
            />
          </label>
          <label className="scale-control" data-no-drag="">
            <span>Scale <output>{Math.round(preferences.scale * 100)}%</output></span>
            <input
              aria-label="Interface scale"
              data-no-drag=""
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
          <label className="autostart-control" data-no-drag="">
            <input
              aria-label="开机启动"
              data-no-drag=""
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
