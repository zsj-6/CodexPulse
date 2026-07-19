import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { UsageSnapshot } from "../model/usage";
import { useUsageSnapshot } from "./useUsageSnapshot";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));

const snapshot: UsageSnapshot = {
  windows: [],
  tokens: {
    inputTokens: 1,
    cachedInputTokens: 2,
    outputTokens: 3,
    reasoningOutputTokens: 4,
    totalTokens: 10,
  },
  observedAt: 2_000_000_000,
  stale: false,
};

describe("useUsageSnapshot", () => {
  beforeEach(() => vi.clearAllMocks());
  afterEach(() => vi.useRealTimers());

  it("subscribes before requesting initial state so registration cannot lose an event", async () => {
    let finishListening: ((value: () => void) => void) | undefined;
    vi.mocked(listen).mockReturnValue(new Promise((resolve) => { finishListening = resolve; }));
    vi.mocked(invoke).mockResolvedValue(snapshot);

    renderHook(() => useUsageSnapshot());
    expect(listen).toHaveBeenCalledOnce();
    expect(invoke).not.toHaveBeenCalled();
    await act(async () => finishListening?.(() => {}));
    expect(invoke).toHaveBeenCalledOnce();
  });

  it("updates freshness as wall time advances without a backend event", async () => {
    vi.useFakeTimers();
    vi.setSystemTime((snapshot.observedAt + 1) * 1_000);
    vi.mocked(listen).mockResolvedValue(() => {});
    vi.mocked(invoke).mockResolvedValue(snapshot);
    const { result } = renderHook(() => useUsageSnapshot());
    await act(async () => Promise.resolve());
    expect(result.current?.stale).toBe(false);
    act(() => vi.advanceTimersByTime(15 * 60 * 1_000));
    expect(result.current?.stale).toBe(true);
    vi.useRealTimers();
  });

  it("keeps a newer event snapshot when the initial invoke resolves late", async () => {
    let finishInvoke: ((value: UsageSnapshot | null) => void) | undefined;
    let emit: ((event: { payload: UsageSnapshot }) => void) | undefined;
    vi.mocked(invoke).mockReturnValue(
      new Promise((resolve) => {
        finishInvoke = resolve;
      }),
    );
    vi.mocked(listen).mockImplementation(async (_event, handler) => {
      emit = handler as (event: { payload: UsageSnapshot }) => void;
      return () => {};
    });

    const { result } = renderHook(() => useUsageSnapshot());
    const newer = { ...snapshot, observedAt: snapshot.observedAt + 42 };

    await waitFor(() => expect(emit).toBeDefined());
    act(() => emit?.({ payload: newer }));
    expect(result.current).toBe(newer);

    await act(async () => finishInvoke?.(snapshot));
    expect(result.current).toBe(newer);
  });

  it("keeps a valid event snapshot when the initial invoke resolves with null", async () => {
    let finishInvoke: ((value: UsageSnapshot | null) => void) | undefined;
    let emit: ((event: { payload: UsageSnapshot }) => void) | undefined;
    vi.mocked(invoke).mockReturnValue(
      new Promise((resolve) => {
        finishInvoke = resolve;
      }),
    );
    vi.mocked(listen).mockImplementation(async (_event, handler) => {
      emit = handler as (event: { payload: UsageSnapshot }) => void;
      return () => {};
    });

    const { result } = renderHook(() => useUsageSnapshot());
    const current = { ...snapshot, observedAt: snapshot.observedAt + 42 };

    await waitFor(() => expect(emit).toBeDefined());
    act(() => emit?.({ payload: current }));
    await act(async () => finishInvoke?.(null));

    expect(result.current).toBe(current);
  });

  it("does not regress to equal or older event snapshots", async () => {
    let emit: ((event: { payload: UsageSnapshot }) => void) | undefined;
    vi.mocked(invoke).mockResolvedValue(snapshot);
    vi.mocked(listen).mockImplementation(async (_event, handler) => {
      emit = handler as (event: { payload: UsageSnapshot }) => void;
      return () => {};
    });

    const { result } = renderHook(() => useUsageSnapshot());
    const current = { ...snapshot, observedAt: snapshot.observedAt + 42 };

    await waitFor(() => expect(emit).toBeDefined());
    act(() => emit?.({ payload: current }));
    act(() => emit?.({ payload: { ...snapshot, observedAt: current.observedAt } }));
    act(() => emit?.({ payload: { ...snapshot, observedAt: snapshot.observedAt - 21 } }));

    expect(result.current).toBe(current);
  });

  it("keeps an event snapshot when the initial invoke rejects", async () => {
    let rejectInvoke: ((reason: Error) => void) | undefined;
    let emit: ((event: { payload: UsageSnapshot }) => void) | undefined;
    vi.mocked(invoke).mockReturnValue(
      new Promise((_resolve, reject) => {
        rejectInvoke = reject;
      }),
    );
    vi.mocked(listen).mockImplementation(async (_event, handler) => {
      emit = handler as (event: { payload: UsageSnapshot }) => void;
      return () => {};
    });

    const { result } = renderHook(() => useUsageSnapshot());
    const current = { ...snapshot, observedAt: snapshot.observedAt + 42 };

    await waitFor(() => expect(emit).toBeDefined());
    act(() => emit?.({ payload: current }));
    await act(async () => rejectInvoke?.(new Error("private invoke detail")));

    expect(result.current).toBe(current);
  });

  it("keeps an invoked snapshot when listener setup rejects", async () => {
    vi.mocked(invoke).mockResolvedValue(snapshot);
    vi.mocked(listen).mockRejectedValue(new Error("private listen detail"));

    const { result } = renderHook(() => useUsageSnapshot());

    await waitFor(() => expect(result.current).toBe(snapshot));
  });

  it("loads once, subscribes once, updates from events, and unlistens", async () => {
    const unlisten = vi.fn();
    let emit: ((event: { payload: UsageSnapshot }) => void) | undefined;
    vi.mocked(invoke).mockResolvedValue(snapshot);
    vi.mocked(listen).mockImplementation(async (_event, handler) => {
      emit = handler as (event: { payload: UsageSnapshot }) => void;
      return unlisten;
    });

    const { result, unmount } = renderHook(() => useUsageSnapshot());

    await waitFor(() => expect(result.current).toBe(snapshot));
    expect(invoke).toHaveBeenCalledOnce();
    expect(invoke).toHaveBeenCalledWith("get_usage_snapshot");
    expect(listen).toHaveBeenCalledOnce();
    expect(listen).toHaveBeenCalledWith("usage://snapshot", expect.any(Function));

    const update = { ...snapshot, observedAt: snapshot.observedAt + 42 };
    act(() => emit?.({ payload: update }));
    expect(result.current).toBe(update);

    unmount();
    expect(unlisten).toHaveBeenCalledOnce();
  });

  it("unlistens when subscription setup resolves after cleanup", async () => {
    const unlisten = vi.fn();
    let finishListening: ((value: () => void) => void) | undefined;
    vi.mocked(invoke).mockResolvedValue(null);
    vi.mocked(listen).mockReturnValue(
      new Promise((resolve) => {
        finishListening = resolve;
      }),
    );

    const { unmount } = renderHook(() => useUsageSnapshot());
    unmount();

    await act(async () => finishListening?.(unlisten));
    expect(unlisten).toHaveBeenCalledOnce();
  });
});
