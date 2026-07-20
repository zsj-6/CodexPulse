import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import {
  parseTokenHistoryResult,
  type TokenHistoryResult,
  type TokenHistorySnapshot,
} from "../model/history";
import type { UsageSnapshot } from "../model/usage";

const REFRESH_DELAY_MS = 200;
const HISTORY_ERROR_MESSAGE = "Token 历史记录暂时无法加载，请稍后重试。";

export type TokenHistoryState =
  | { status: "loading" }
  | { status: "ready"; snapshot: TokenHistorySnapshot; refreshing: boolean }
  | { status: "unavailable"; reason: Extract<TokenHistoryResult, { status: "unavailable" }>["reason"] }
  | { status: "error"; message: typeof HISTORY_ERROR_MESSAGE };

export function localMidnightRange(now = new Date()): {
  todayStartAt: number;
  tomorrowStartAt: number;
} {
  const year = now.getFullYear();
  const month = now.getMonth();
  const day = now.getDate();
  return {
    todayStartAt: new Date(year, month, day).getTime() / 1_000,
    tomorrowStartAt: new Date(year, month, day + 1).getTime() / 1_000,
  };
}

function historyRefreshKey(snapshot: UsageSnapshot | null): string {
  const weeklyReset = snapshot?.windows
    .filter((window) => window.windowMinutes === 10_080)
    .reduce<number | null>((latest, window) => Math.max(latest ?? window.resetsAt, window.resetsAt), null);
  return `${snapshot?.observedAt ?? "none"}:${weeklyReset ?? "none"}`;
}

function localDayKey(now = new Date()): string {
  const { todayStartAt, tomorrowStartAt } = localMidnightRange(now);
  return `${todayStartAt}:${tomorrowStartAt}`;
}

export function useTokenHistory(usageSnapshot: UsageSnapshot | null): TokenHistoryState {
  const [state, setState] = useState<TokenHistoryState>({ status: "loading" });
  const requestGeneration = useRef(0);
  const refreshKey = historyRefreshKey(usageSnapshot);
  const [dayKey, setDayKey] = useState(() => localDayKey());

  useEffect(() => {
    let active = true;
    let midnightTimer: number | undefined;

    const scheduleNextMidnight = () => {
      if (midnightTimer !== undefined) globalThis.clearTimeout(midnightTimer);
      const now = new Date();
      const nextMidnight = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1).getTime();
      midnightTimer = globalThis.setTimeout(checkLocalDay, Math.max(0, nextMidnight - Date.now()));
    };

    const checkLocalDay = () => {
      if (!active) return;
      const nextKey = localDayKey();
      setDayKey((current) => current === nextKey ? current : nextKey);
      scheduleNextMidnight();
    };

    scheduleNextMidnight();
    const timezoneCheck = globalThis.setInterval(checkLocalDay, 60_000);
    return () => {
      active = false;
      if (midnightTimer !== undefined) globalThis.clearTimeout(midnightTimer);
      globalThis.clearInterval(timezoneCheck);
    };
  }, []);

  useEffect(() => {
    let active = true;
    let retryTimer: number | undefined;
    const generation = ++requestGeneration.current;

    setState((current) => current.status === "ready"
      ? { ...current, refreshing: true }
      : { status: "loading" });

    const load = async () => {
      try {
        const nowAtSeconds = Math.floor(Date.now() / 1_000);
        const { todayStartAt, tomorrowStartAt } = localMidnightRange();
        const result = parseTokenHistoryResult(await invoke<unknown>("get_token_history", {
          todayStartAt,
          tomorrowStartAt,
        }), nowAtSeconds);
        if (!active || requestGeneration.current !== generation) return;
        if (result.status === "ready") {
          setState(result);
          if (result.refreshing) {
            retryTimer = globalThis.setTimeout(() => { void load(); }, REFRESH_DELAY_MS);
          }
        } else {
          setState(result);
        }
      } catch {
        if (active && requestGeneration.current === generation) {
          setState({ status: "error", message: HISTORY_ERROR_MESSAGE });
        }
      }
    };

    void load();
    return () => {
      active = false;
      if (retryTimer !== undefined) globalThis.clearTimeout(retryTimer);
    };
  }, [dayKey, refreshKey]);

  return state;
}
