import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { UsageSnapshot } from "../model/usage";
import { useUsageSnapshot } from "../hooks/useUsageSnapshot";
import App from "./App";

vi.mock("../hooks/useUsageSnapshot", () => ({ useUsageSnapshot: vi.fn() }));
const startDragging = vi.fn();
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ startDragging }) }));
const mockUseUsageSnapshot = vi.mocked(useUsageSnapshot);

const DUAL_WINDOW_SNAPSHOT: UsageSnapshot = {
  windows: [
    { id: "primary", usedPercent: 25, remainingPercent: 75, windowMinutes: 300, resetsAt: 1_900_000_000 },
    { id: "secondary", usedPercent: 80, remainingPercent: 20, windowMinutes: 10_080, resetsAt: 1_900_100_000 },
  ],
  tokens: { inputTokens: 1_200, cachedInputTokens: 400, outputTokens: 300, reasoningOutputTokens: 100, totalTokens: 2_000 },
  observedAt: 1_900_000_000,
  stale: false,
};

describe("App", () => {
  beforeEach(() => {
    localStorage.clear();
    mockUseUsageSnapshot.mockReset();
  });

  afterEach(() => {
    cleanup();
    vi.useRealTimers();
  });

  it("shows the constrained window in the capsule and all windows when expanded", async () => {
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    render(<App />);
    expect(screen.getByTestId("capsule-window")).toHaveTextContent("20%");
    expect(screen.getByTestId("reset-countdown")).toBeInTheDocument();
    expect(screen.getByTestId("capsule-window")).toHaveTextContent("7天");
    await userEvent.click(screen.getByRole("button", { name: "展开额度详情" }));
    expect(screen.getAllByTestId("allowance-window")).toHaveLength(2);
    expect(screen.getByText("2,000")).toBeInTheDocument();
  });

  it("updates the compact countdown every second", () => {
    vi.useFakeTimers();
    vi.setSystemTime((DUAL_WINDOW_SNAPSHOT.windows[1].resetsAt - 61) * 1_000);
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    render(<App />);
    expect(screen.getByTestId("reset-countdown")).toHaveTextContent("1m 1s");
    act(() => vi.advanceTimersByTime(1_000));
    expect(screen.getByTestId("reset-countdown")).toHaveTextContent("1m");
  });

  it("has a native drag handle separate from click-to-expand", () => {
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    render(<App />);
    fireEvent.pointerDown(screen.getByRole("button", { name: "移动悬浮窗" }), { button: 0 });
    expect(startDragging).toHaveBeenCalledOnce();
    expect(screen.queryByRole("complementary")).not.toBeInTheDocument();
  });

  it("breaks equally constrained windows by the earliest reset time", () => {
    mockUseUsageSnapshot.mockReturnValue({
      ...DUAL_WINDOW_SNAPSHOT,
      windows: [
        { ...DUAL_WINDOW_SNAPSHOT.windows[0], remainingPercent: 20 },
        { ...DUAL_WINDOW_SNAPSHOT.windows[1], remainingPercent: 20 },
      ],
    });
    render(<App />);
    expect(screen.getByTestId("capsule-window")).toHaveTextContent("5h");
  });

  it("labels missing data instead of showing zero", () => {
    mockUseUsageSnapshot.mockReturnValue(null);
    render(<App />);
    expect(screen.getByText("等待 Codex 用量数据")).toBeInTheDocument();
    expect(screen.queryByText("0%")).not.toBeInTheDocument();
  });

  it("collapses with Escape", () => {
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: "展开额度详情" }));
    expect(screen.getByRole("complementary", { name: "Codex 额度详情" })).toBeInTheDocument();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("complementary", { name: "Codex 额度详情" })).not.toBeInTheDocument();
  });

  it("cancels the old leave deadline when Escape closes and the capsule reopens", () => {
    vi.useFakeTimers();
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: "展开额度详情" }));
    fireEvent.pointerLeave(screen.getByTestId("monitor-surface"));
    act(() => vi.advanceTimersByTime(500));
    fireEvent.keyDown(window, { key: "Escape" });
    fireEvent.click(screen.getByRole("button", { name: "展开额度详情" }));
    act(() => vi.advanceTimersByTime(500));
    expect(screen.getByRole("complementary", { name: "Codex 额度详情" })).toBeInTheDocument();
  });

  it("collapses exactly one second after leaving the expanded surface", () => {
    vi.useFakeTimers();
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: "展开额度详情" }));
    fireEvent.pointerLeave(screen.getByTestId("monitor-surface"));
    act(() => vi.advanceTimersByTime(999));
    expect(screen.getByRole("complementary", { name: "Codex 额度详情" })).toBeInTheDocument();
    act(() => vi.advanceTimersByTime(1));
    expect(screen.queryByRole("complementary", { name: "Codex 额度详情" })).not.toBeInTheDocument();
  });

  it("keeps the expanded surface open when focus moves inside", () => {
    vi.useFakeTimers();
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: "展开额度详情" }));
    fireEvent.pointerLeave(screen.getByTestId("monitor-surface"));
    fireEvent.focus(screen.getByLabelText("Interface scale"));
    act(() => vi.advanceTimersByTime(1000));
    expect(screen.getByRole("complementary", { name: "Codex 额度详情" })).toBeInTheDocument();
  });

  it("validates and persists accent and scale controls", () => {
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: "展开额度详情" }));
    fireEvent.change(screen.getByLabelText("Accent color"), { target: { value: "#12ABEF" } });
    fireEvent.change(screen.getByLabelText("Interface scale"), { target: { value: "125" } });
    expect(document.documentElement.style.getPropertyValue("--accent")).toBe("#12ABEF");
    expect(document.documentElement.style.getPropertyValue("--ui-scale")).toBe("1.25");
    expect(JSON.parse(localStorage.getItem("codex-pulse.appearance") ?? "{}")).toEqual({ accent: "#12ABEF", scale: 1.25 });
  });
});
