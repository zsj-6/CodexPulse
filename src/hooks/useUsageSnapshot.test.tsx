import { act, renderHook, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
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
  observedAt: 42,
  stale: false,
};

describe("useUsageSnapshot", () => {
  beforeEach(() => vi.clearAllMocks());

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

    const update = { ...snapshot, observedAt: 84 };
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
