import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import {
  parseTokenHistoryResult,
  type TokenHistoryResult,
  type TokenHistorySnapshot,
} from "../model/history";
import type { UsageSnapshot } from "../model/usage";

const REFRESH_DELAY_MS = 200;
const DAY_SECONDS = 86_400;
const WEEK_SECONDS = 7 * DAY_SECONDS;
const HISTORY_ERROR_MESSAGE = "Token 历史记录暂时无法加载，请稍后重试。";

interface LocalDaySample {
  nowAtSeconds: number;
  todayStartAt: number;
  tomorrowStartAt: number;
  key: string;
}

interface HistoryFlight {
  key: string;
  promise: Promise<unknown>;
}

interface HistoryRequestCoordinator {
  inFlight?: HistoryFlight;
  pending?: HistoryFlight;
  desiredKey?: string;
}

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

function latestWeeklyReset(snapshot: UsageSnapshot | null): number | null {
  return snapshot?.windows
    .filter((window) => window.windowMinutes === 10_080)
    .reduce<number | null>((latest, window) => Math.max(latest ?? window.resetsAt, window.resetsAt), null)
    ?? null;
}

function allowanceDaySample(weeklyResetAt: number, nowAtSeconds: number): {
  key: string;
  nextBoundaryAt: number;
} {
  const cycleStartAt = weeklyResetAt - WEEK_SECONDS;
  const ordinal = Math.floor((nowAtSeconds - cycleStartAt) / DAY_SECONDS);
  return {
    key: `${weeklyResetAt}:${ordinal}`,
    nextBoundaryAt: cycleStartAt + (ordinal + 1) * DAY_SECONDS,
  };
}

function historyRefreshKey(
  snapshot: UsageSnapshot | null,
  allowanceDayKey: string,
): string {
  return `${snapshot?.observedAt ?? "none"}:${latestWeeklyReset(snapshot) ?? "none"}:${allowanceDayKey}`;
}

function localDaySample(now: Date): LocalDaySample {
  const { todayStartAt, tomorrowStartAt } = localMidnightRange(now);
  return {
    nowAtSeconds: Math.floor(now.getTime() / 1_000),
    todayStartAt,
    tomorrowStartAt,
    key: `${todayStartAt}:${tomorrowStartAt}`,
  };
}

export function useTokenHistory(usageSnapshot: UsageSnapshot | null, enabled = true): TokenHistoryState {
  const [state, setState] = useState<TokenHistoryState>({ status: "loading" });
  const requestGeneration = useRef(0);
  const requestCoordinator = useRef<HistoryRequestCoordinator>({});
  const weeklyResetAt = latestWeeklyReset(usageSnapshot);
  const [, setAllowanceBoundaryVersion] = useState(0);
  const allowanceDayKey = weeklyResetAt === null
    ? "none"
    : allowanceDaySample(weeklyResetAt, Math.floor(Date.now() / 1_000)).key;
  const refreshKey = historyRefreshKey(usageSnapshot, allowanceDayKey);
  const [dayKey, setDayKey] = useState(() => localDaySample(new Date()).key);

  useEffect(() => {
    if (!enabled) return;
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
      const nextKey = localDaySample(new Date()).key;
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
  }, [enabled]);

  useEffect(() => {
    if (!enabled || weeklyResetAt === null) return;
    let active = true;
    let allowanceTimer: number | undefined;

    const scheduleNextAllowanceDay = () => {
      const nowAtMilliseconds = Date.now();
      const { nextBoundaryAt } = allowanceDaySample(
        weeklyResetAt,
        Math.floor(nowAtMilliseconds / 1_000),
      );
      allowanceTimer = globalThis.setTimeout(() => {
        if (!active) return;
        setAllowanceBoundaryVersion((version) => version + 1);
        scheduleNextAllowanceDay();
      }, Math.max(0, nextBoundaryAt * 1_000 - nowAtMilliseconds));
    };

    scheduleNextAllowanceDay();
    return () => {
      active = false;
      if (allowanceTimer !== undefined) globalThis.clearTimeout(allowanceTimer);
    };
  }, [enabled, weeklyResetAt]);

  useEffect(() => {
    let active = true;
    let retryTimer: number | undefined;
    let requestKey: string | undefined;
    const generation = ++requestGeneration.current;

    if (!enabled) {
      requestCoordinator.current.desiredKey = undefined;
      return () => { active = false; };
    }

    const invokeHistory = (sample: LocalDaySample, key: string): Promise<unknown> => {
      const coordinator = requestCoordinator.current;
      const start = (): HistoryFlight => {
        const promise = invoke<unknown>("get_token_history", {
          todayStartAt: sample.todayStartAt,
          tomorrowStartAt: sample.tomorrowStartAt,
        });
        const flight = { key, promise };
        coordinator.inFlight = flight;
        void promise.then(
          () => { if (coordinator.inFlight === flight) coordinator.inFlight = undefined; },
          () => { if (coordinator.inFlight === flight) coordinator.inFlight = undefined; },
        );
        return flight;
      };

      const inFlight = coordinator.inFlight;
      if (!inFlight) return start().promise;
      if (inFlight.key === key) {
        coordinator.pending = undefined;
        return inFlight.promise;
      }
      if (coordinator.pending?.key === key) return coordinator.pending.promise;

      let pending: HistoryFlight | undefined;
      const promise = inFlight.promise.catch(() => undefined).then(() => {
        if (coordinator.pending !== pending) throw new Error("superseded token history request");
        if (coordinator.desiredKey !== key) {
          coordinator.pending = undefined;
          throw new Error("cancelled token history request");
        }
        if (coordinator.inFlight === inFlight) coordinator.inFlight = undefined;
        coordinator.pending = undefined;
        return start().promise;
      });
      pending = { key, promise };
      coordinator.pending = pending;
      return promise;
    };

    setState((current) => current.status === "ready"
      ? { ...current, refreshing: true }
      : { status: "loading" });

    const load = async () => {
      try {
        const sample = localDaySample(new Date());
        requestKey = `${refreshKey}:${sample.key}`;
        requestCoordinator.current.desiredKey = requestKey;
        const result = parseTokenHistoryResult(
          await invokeHistory(sample, requestKey),
          sample.nowAtSeconds,
        );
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
      if (requestCoordinator.current.desiredKey === requestKey) {
        requestCoordinator.current.desiredKey = undefined;
      }
      if (retryTimer !== undefined) globalThis.clearTimeout(retryTimer);
    };
  }, [dayKey, enabled, refreshKey]);

  return state;
}
