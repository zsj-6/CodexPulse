import { act, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useAutoCollapse } from "./useAutoCollapse";

describe("useAutoCollapse", () => {
  afterEach(() => vi.useRealTimers());

  it("collapses 1000 ms after pointer leave", () => {
    vi.useFakeTimers();
    const onCollapse = vi.fn();
    const { result } = renderHook(() => useAutoCollapse({ delayMs: 1000, enabled: true, onCollapse }));
    act(() => result.current.onPointerLeave());
    act(() => vi.advanceTimersByTime(999));
    expect(onCollapse).not.toHaveBeenCalled();
    act(() => vi.advanceTimersByTime(1));
    expect(onCollapse).toHaveBeenCalledOnce();
  });

  it("cancels collapse when the pointer returns", () => {
    vi.useFakeTimers();
    const onCollapse = vi.fn();
    const { result } = renderHook(() => useAutoCollapse({ delayMs: 1000, enabled: true, onCollapse }));
    act(() => result.current.onPointerLeave());
    act(() => result.current.onPointerEnter());
    act(() => vi.advanceTimersByTime(1000));
    expect(onCollapse).not.toHaveBeenCalled();
  });

  it("holds the expanded state while focus is inside", () => {
    vi.useFakeTimers();
    const onCollapse = vi.fn();
    const { result } = renderHook(() => useAutoCollapse({ delayMs: 1000, enabled: true, onCollapse }));
    act(() => result.current.onPointerLeave());
    act(() => result.current.onFocusCapture());
    act(() => vi.advanceTimersByTime(1000));
    expect(onCollapse).not.toHaveBeenCalled();
  });

  it("does not schedule collapse when disabled", () => {
    vi.useFakeTimers();
    const onCollapse = vi.fn();
    const { result } = renderHook(() => useAutoCollapse({ delayMs: 1000, enabled: false, onCollapse }));
    act(() => result.current.onPointerLeave());
    act(() => vi.advanceTimersByTime(1000));
    expect(onCollapse).not.toHaveBeenCalled();
  });

  it("cancels a pending collapse when disabled", () => {
    vi.useFakeTimers();
    const onCollapse = vi.fn();
    const { result, rerender } = renderHook(
      ({ enabled }) => useAutoCollapse({ delayMs: 1000, enabled, onCollapse }),
      { initialProps: { enabled: true } },
    );
    act(() => result.current.onPointerLeave());
    rerender({ enabled: false });
    act(() => vi.advanceTimersByTime(1000));
    expect(onCollapse).not.toHaveBeenCalled();
  });

  it("clears a pending collapse when unmounted", () => {
    vi.useFakeTimers();
    const onCollapse = vi.fn();
    const { result, unmount } = renderHook(() => useAutoCollapse({ delayMs: 1000, enabled: true, onCollapse }));
    act(() => result.current.onPointerLeave());
    unmount();
    act(() => vi.advanceTimersByTime(1000));
    expect(onCollapse).not.toHaveBeenCalled();
  });
});
