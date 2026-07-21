import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import type { UsageSnapshot } from "../model/usage";
import { localMidnightRange, useTokenHistory } from "./useTokenHistory";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

const usage: UsageSnapshot = {
  windows: [{ id: "weekly", usedPercent: 5, remainingPercent: 95, windowMinutes: 10_080, resetsAt: 1_800_000_000 }],
  tokens: { inputTokens: 1, cachedInputTokens: 2, outputTokens: 3, reasoningOutputTokens: 4, totalTokens: 10 },
  observedAt: 1_700_000_000,
  stale: false,
};

const allowanceBoundaryUsage: UsageSnapshot = {
  ...usage,
  windows: [{
    ...usage.windows[0],
    resetsAt: new Date(2026, 0, 5, 18).getTime() / 1_000,
  }],
};

function ready(todayTokens = 42, refreshing = false) {
  const endAt = 1_800_000_000;
  return {
    status: "ready",
    refreshing,
    snapshot: {
      todayTokens,
      observedAt: endAt - 1,
      partial: false,
      cycles: Array.from({ length: 12 }, (_, cycleIndex) => {
        const cycleEnd = endAt - cycleIndex * 7 * 86_400;
        const startAt = cycleEnd - 7 * 86_400;
        return {
          startAt,
          endAt: cycleEnd,
          totalTokens: cycleIndex,
          days: Array.from({ length: 7 }, (_, dayIndex) => ({ startAt: startAt + dayIndex * 86_400, tokens: dayIndex })),
        };
      }),
    },
  };
}

describe("useTokenHistory", () => {
  beforeEach(() => vi.resetAllMocks());
  afterEach(() => vi.useRealTimers());

  it("uses consecutive local calendar midnights rather than a fixed millisecond day", () => {
    const date = new Date(2026, 2, 8, 12);
    const range = localMidnightRange(date);

    expect(range).toEqual({
      todayStartAt: new Date(2026, 2, 8).getTime() / 1_000,
      tomorrowStartAt: new Date(2026, 2, 9).getTime() / 1_000,
    });
  });

  it("keeps loading until the first validated response arrives and passes only native command arguments", async () => {
    vi.mocked(invoke).mockResolvedValue(ready());
    const { result } = renderHook(() => useTokenHistory(usage));

    expect(result.current).toEqual({ status: "loading" });
    await waitFor(() => expect(result.current).toMatchObject({ status: "ready", refreshing: false }));
    expect(invoke).toHaveBeenCalledWith("get_token_history", {
      todayStartAt: expect.any(Number),
      tomorrowStartAt: expect.any(Number),
    });
  });

  it("does not invoke or schedule local-day polling while disabled, then loads when enabled", async () => {
    vi.useFakeTimers();
    vi.mocked(invoke).mockResolvedValue(ready());
    const { result, rerender } = renderHook(
      ({ enabled }) => useTokenHistory(usage, enabled),
      { initialProps: { enabled: false } },
    );

    expect(result.current).toEqual({ status: "loading" });
    await act(async () => { await vi.advanceTimersByTimeAsync(86_400_000); });
    expect(invoke).not.toHaveBeenCalled();

    rerender({ enabled: true });
    await act(async () => Promise.resolve());
    expect(invoke).toHaveBeenCalledOnce();
  });

  it("stops consuming an in-flight response when disabled", async () => {
    let resolveInvoke: ((value: ReturnType<typeof ready>) => void) | undefined;
    vi.mocked(invoke).mockReturnValue(new Promise((resolve) => { resolveInvoke = resolve; }));
    const { result, rerender } = renderHook(
      ({ enabled }) => useTokenHistory(usage, enabled),
      { initialProps: { enabled: true } },
    );
    expect(invoke).toHaveBeenCalledOnce();

    rerender({ enabled: false });
    await act(async () => resolveInvoke?.(ready(99)));

    expect(result.current).not.toMatchObject({ status: "ready", snapshot: { todayTokens: 99 } });
  });

  it("shares a pending local-day request across StrictMode effect replay", async () => {
    let resolveInvoke: ((value: ReturnType<typeof ready>) => void) | undefined;
    vi.mocked(invoke).mockReturnValue(new Promise((resolve) => { resolveInvoke = resolve; }));
    const { result } = renderHook(() => useTokenHistory(usage), { reactStrictMode: true });

    expect(invoke).toHaveBeenCalledOnce();
    await act(async () => resolveInvoke?.(ready(11)));
    await waitFor(() => expect(result.current).toMatchObject({ status: "ready", snapshot: { todayTokens: 11 } }));
  });

  it("waits for a pending local-day request before issuing the latest day request", async () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date(2026, 0, 1, 12));
    let resolveFirst: ((value: ReturnType<typeof ready>) => void) | undefined;
    vi.mocked(invoke)
      .mockReturnValueOnce(new Promise((resolve) => { resolveFirst = resolve; }))
      .mockResolvedValueOnce(ready(20));
    renderHook(() => useTokenHistory(usage));
    await act(async () => Promise.resolve());
    expect(invoke).toHaveBeenCalledOnce();

    vi.setSystemTime(new Date(2026, 0, 2, 12));
    await act(async () => { await vi.advanceTimersByTimeAsync(60_000); });
    expect(invoke).toHaveBeenCalledOnce();
    await act(async () => {
      resolveFirst?.(ready(10));
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(invoke).toHaveBeenCalledTimes(2);
    expect(invoke).toHaveBeenLastCalledWith("get_token_history", {
      todayStartAt: new Date(2026, 0, 2).getTime() / 1_000,
      tomorrowStartAt: new Date(2026, 0, 3).getTime() / 1_000,
    });
  });

  it("retries a native refreshing response until it becomes current", async () => {
    vi.useFakeTimers();
    vi.mocked(invoke).mockResolvedValueOnce(ready(10, true)).mockResolvedValueOnce(ready(20, false));
    const { result } = renderHook(() => useTokenHistory(usage));

    await act(async () => Promise.resolve());
    expect(result.current).toMatchObject({ status: "ready", refreshing: true });
    await act(async () => { await vi.advanceTimersByTimeAsync(200); });
    expect(result.current).toMatchObject({ status: "ready", refreshing: false, snapshot: { todayTokens: 20 } });
    expect(invoke).toHaveBeenCalledTimes(2);
  });

  it("refreshes once when the local calendar crosses midnight", async () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date(2026, 0, 1, 23, 59, 59));
    vi.mocked(invoke).mockResolvedValue(ready());
    renderHook(() => useTokenHistory(usage));
    await act(async () => Promise.resolve());
    expect(invoke).toHaveBeenCalledTimes(1);

    await act(async () => { await vi.advanceTimersByTimeAsync(1_000); });
    expect(invoke).toHaveBeenCalledTimes(2);
  });

  it("refreshes exactly when the active allowance day crosses 18:00", async () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date(2026, 0, 1, 17, 59, 59));
    vi.mocked(invoke).mockResolvedValue(ready());
    renderHook(() => useTokenHistory(allowanceBoundaryUsage));
    await act(async () => Promise.resolve());
    expect(invoke).toHaveBeenCalledOnce();

    await act(async () => { await vi.advanceTimersByTimeAsync(999); });
    expect(invoke).toHaveBeenCalledOnce();
    await act(async () => { await vi.advanceTimersByTimeAsync(1); });
    expect(invoke).toHaveBeenCalledTimes(2);
  });

  it("keeps one non-overlapping allowance timer through StrictMode replay", async () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date(2026, 0, 1, 17, 59, 59));
    vi.mocked(invoke).mockResolvedValue(ready());
    renderHook(() => useTokenHistory(allowanceBoundaryUsage), { reactStrictMode: true });
    await act(async () => Promise.resolve());

    expect(vi.getTimerCount()).toBe(3);
    expect(invoke).toHaveBeenCalledOnce();
    await act(async () => { await vi.advanceTimersByTimeAsync(1_000); });
    expect(invoke).toHaveBeenCalledTimes(2);
    expect(vi.getTimerCount()).toBe(3);
    await act(async () => { await vi.advanceTimersByTimeAsync(1_000); });
    expect(invoke).toHaveBeenCalledTimes(2);
  });

  it("cancels the allowance boundary timer when the expanded history collapses", async () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date(2026, 0, 1, 17, 59, 59));
    vi.mocked(invoke).mockResolvedValue(ready());
    const { rerender } = renderHook(
      ({ enabled }) => useTokenHistory(allowanceBoundaryUsage, enabled),
      { initialProps: { enabled: true } },
    );
    await act(async () => Promise.resolve());
    expect(invoke).toHaveBeenCalledOnce();

    rerender({ enabled: false });
    expect(vi.getTimerCount()).toBe(0);
    await act(async () => { await vi.advanceTimersByTimeAsync(1_000); });
    expect(invoke).toHaveBeenCalledOnce();
  });

  it("does not schedule an allowance refresh without a weekly window", async () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date(2026, 0, 1, 17, 59, 59));
    vi.mocked(invoke).mockResolvedValue({ status: "unavailable", reason: "weeklyAllowanceUnavailable" });
    renderHook(() => useTokenHistory({ ...usage, windows: [] }));
    await act(async () => Promise.resolve());

    expect(vi.getTimerCount()).toBe(2);
    await act(async () => { await vi.advanceTimersByTimeAsync(1_000); });
    expect(invoke).toHaveBeenCalledOnce();
  });

  it("detects a runtime local day change once without polling the command every minute", async () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date(2026, 0, 1, 12));
    vi.mocked(invoke).mockResolvedValue(ready());
    renderHook(() => useTokenHistory(usage));
    await act(async () => Promise.resolve());
    expect(invoke).toHaveBeenCalledTimes(1);

    vi.setSystemTime(new Date(2026, 0, 2, 12));
    await act(async () => { await vi.advanceTimersByTimeAsync(60_000); });
    expect(invoke).toHaveBeenCalledTimes(2);
    await act(async () => { await vi.advanceTimersByTimeAsync(60_000); });
    expect(invoke).toHaveBeenCalledTimes(2);
  });

  it("does not refresh after unmount", async () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date(2026, 0, 1, 23, 59, 59));
    vi.mocked(invoke).mockResolvedValue(ready());
    const { unmount } = renderHook(() => useTokenHistory(usage));
    await act(async () => Promise.resolve());
    unmount();

    await act(async () => { await vi.advanceTimersByTimeAsync(61_000); });
    expect(invoke).toHaveBeenCalledOnce();
  });

  it("retains ready data while an allowance update starts a refresh", async () => {
    let resolveSecond: ((value: ReturnType<typeof ready>) => void) | undefined;
    vi.mocked(invoke).mockResolvedValueOnce(ready(10)).mockReturnValueOnce(new Promise((resolve) => { resolveSecond = resolve; }));
    const { result, rerender } = renderHook(({ value }) => useTokenHistory(value), { initialProps: { value: usage } });
    await waitFor(() => expect(result.current).toMatchObject({ status: "ready", snapshot: { todayTokens: 10 } }));

    rerender({ value: { ...usage, observedAt: usage.observedAt + 1 } });
    expect(result.current).toMatchObject({ status: "ready", refreshing: true, snapshot: { todayTokens: 10 } });
    await act(async () => resolveSecond?.(ready(20)));
    expect(result.current).toMatchObject({ status: "ready", refreshing: false, snapshot: { todayTokens: 20 } });
  });

  it("queues a same-day allowance refresh behind its pending request", async () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date(2026, 0, 1, 12));
    let resolveFirst: ((value: ReturnType<typeof ready>) => void) | undefined;
    let resolveSecond: ((value: ReturnType<typeof ready>) => void) | undefined;
    vi.mocked(invoke)
      .mockReturnValueOnce(new Promise((resolve) => { resolveFirst = resolve; }))
      .mockReturnValueOnce(new Promise((resolve) => { resolveSecond = resolve; }));
    const { result, rerender } = renderHook(({ value }) => useTokenHistory(value), { initialProps: { value: usage } });
    await act(async () => Promise.resolve());

    rerender({ value: { ...usage, observedAt: usage.observedAt + 1 } });
    expect(invoke).toHaveBeenCalledOnce();
    await act(async () => {
      resolveFirst?.(ready(10));
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(invoke).toHaveBeenCalledTimes(2);
    expect(invoke).toHaveBeenLastCalledWith("get_token_history", {
      todayStartAt: new Date(2026, 0, 1).getTime() / 1_000,
      tomorrowStartAt: new Date(2026, 0, 2).getTime() / 1_000,
    });
    await act(async () => resolveSecond?.(ready(20)));
    expect(result.current).toMatchObject({ status: "ready", snapshot: { todayTokens: 20 } });
  });

  it("cancels a queued refresh before it invokes when history becomes disabled", async () => {
    let resolveFirst: ((value: ReturnType<typeof ready>) => void) | undefined;
    vi.mocked(invoke).mockReturnValueOnce(new Promise((resolve) => { resolveFirst = resolve; }));
    const { rerender } = renderHook(
      ({ value, enabled }) => useTokenHistory(value, enabled),
      { initialProps: { value: usage, enabled: true } },
    );
    await act(async () => Promise.resolve());

    rerender({ value: { ...usage, observedAt: usage.observedAt + 1 }, enabled: true });
    expect(invoke).toHaveBeenCalledOnce();
    rerender({ value: { ...usage, observedAt: usage.observedAt + 1 }, enabled: false });
    await act(async () => {
      resolveFirst?.(ready(10));
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(invoke).toHaveBeenCalledOnce();
  });

  it("lets a re-enabled subscriber reclaim a queued refresh", async () => {
    let resolveFirst: ((value: ReturnType<typeof ready>) => void) | undefined;
    vi.mocked(invoke)
      .mockReturnValueOnce(new Promise((resolve) => { resolveFirst = resolve; }))
      .mockResolvedValueOnce(ready(20));
    const nextUsage = { ...usage, observedAt: usage.observedAt + 1 };
    const { result, rerender } = renderHook(
      ({ value, enabled }) => useTokenHistory(value, enabled),
      { initialProps: { value: usage, enabled: true } },
    );
    await act(async () => Promise.resolve());

    rerender({ value: nextUsage, enabled: true });
    rerender({ value: nextUsage, enabled: false });
    rerender({ value: nextUsage, enabled: true });
    await act(async () => {
      resolveFirst?.(ready(10));
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(invoke).toHaveBeenCalledTimes(2);
    await waitFor(() => expect(result.current).toMatchObject({ status: "ready", snapshot: { todayTokens: 20 } }));
  });

  it("uses discriminated unavailable and fixed error states without exposing invoke details", async () => {
    vi.mocked(invoke).mockResolvedValueOnce({ status: "unavailable", reason: "sessionsUnavailable" });
    const unavailable = renderHook(() => useTokenHistory(usage));
    await waitFor(() => expect(unavailable.result.current).toEqual({ status: "unavailable", reason: "sessionsUnavailable" }));
    unavailable.unmount();

    vi.mocked(invoke).mockRejectedValueOnce(new Error("private filesystem path"));
    const failed = renderHook(() => useTokenHistory(usage));
    await waitFor(() => expect(failed.result.current).toEqual({ status: "error", message: "Token 历史记录暂时无法加载，请稍后重试。" }));
  });
});
