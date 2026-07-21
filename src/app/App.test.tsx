import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useAppSettings } from "../hooks/useAppSettings";
import type { UsageSnapshot } from "../model/usage";
import type { AppSettings } from "../model/settings";
import { useUsageSnapshot } from "../hooks/useUsageSnapshot";
import { useTokenHistory, type TokenHistoryState } from "../hooks/useTokenHistory";
import App from "./App";

vi.mock("../hooks/useUsageSnapshot", () => ({ useUsageSnapshot: vi.fn() }));
vi.mock("../hooks/useAppSettings", () => ({ useAppSettings: vi.fn() }));
vi.mock("../hooks/useTokenHistory", () => ({ useTokenHistory: vi.fn() }));
const sizingMocks = vi.hoisted(() => ({ resize: vi.fn() }));
vi.mock("../hooks/windowSizing", () => ({ resizeCapsuleWindow: sizingMocks.resize }));
const startDragging = vi.fn();
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ startDragging }) }));
const eventMocks = vi.hoisted(() => ({ listen: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => eventMocks);
const mockUseUsageSnapshot = vi.mocked(useUsageSnapshot);
const mockUseTokenHistory = vi.mocked(useTokenHistory);
const mockUseAppSettings = vi.mocked(useAppSettings);
const updateAppearance = vi.fn();
const setAutostart = vi.fn();
const unlistenOpenSettings = vi.fn();
let emitOpenSettings: (() => void) | undefined;
let emitResize: (() => void) | undefined;
const observeResize = vi.fn();
const disconnectResize = vi.fn();
let emitMutation: (() => void) | undefined;
const observeMutation = vi.fn();
const disconnectMutation = vi.fn();

class MockResizeObserver {
  constructor(callback: ResizeObserverCallback) {
    emitResize = () => callback([], this as unknown as ResizeObserver);
  }
  observe = observeResize;
  disconnect = disconnectResize;
  unobserve = vi.fn();
}

class MockMutationObserver {
  constructor(callback: MutationCallback) {
    emitMutation = () => callback([], this as unknown as MutationObserver);
  }
  observe = observeMutation;
  disconnect = disconnectMutation;
  takeRecords = vi.fn(() => []);
}

const SETTINGS: AppSettings = {
  schemaVersion: 1,
  revision: 1,
  appearance: { accent: "#818CF8", scale: 1 },
  desktop: { autostart: false, windowPosition: null },
  migrations: { localStorageAppearance: true },
};

const DUAL_WINDOW_SNAPSHOT: UsageSnapshot = {
  windows: [
    { id: "primary", usedPercent: 25, remainingPercent: 75, windowMinutes: 300, resetsAt: 1_900_000_000 },
    { id: "secondary", usedPercent: 80, remainingPercent: 20, windowMinutes: 10_080, resetsAt: 1_900_100_000 },
  ],
  tokens: { inputTokens: 1_200, cachedInputTokens: 400, outputTokens: 300, reasoningOutputTokens: 100, totalTokens: 2_000 },
  observedAt: 1_900_000_000,
  stale: false,
};

const READY_HISTORY: TokenHistoryState = {
  status: "ready",
  refreshing: false,
  snapshot: {
    todayTokens: 3_400,
    observedAt: 1_900_000_000,
    partial: false,
    cycles: Array.from({ length: 12 }, (_, cycleIndex) => {
      const endAt = 1_900_100_000 - cycleIndex * 7 * 86_400;
      const startAt = endAt - 7 * 86_400;
      return {
        startAt,
        endAt,
        totalTokens: 700,
        days: Array.from({ length: 7 }, (_, dayIndex) => ({ startAt: startAt + dayIndex * 86_400, tokens: 100 })),
      };
    }),
  },
};

describe("App", () => {
  beforeEach(() => {
    localStorage.clear();
    startDragging.mockReset();
    sizingMocks.resize.mockReset();
    sizingMocks.resize.mockResolvedValue(undefined);
    observeResize.mockReset();
    disconnectResize.mockReset();
    emitResize = undefined;
    observeMutation.mockReset();
    disconnectMutation.mockReset();
    emitMutation = undefined;
    Object.defineProperty(globalThis, "ResizeObserver", { configurable: true, value: MockResizeObserver });
    Object.defineProperty(globalThis, "MutationObserver", { configurable: true, value: MockMutationObserver });
    mockUseUsageSnapshot.mockReset();
    mockUseTokenHistory.mockReset();
    updateAppearance.mockReset();
    setAutostart.mockReset();
    eventMocks.listen.mockReset();
    unlistenOpenSettings.mockReset();
    emitOpenSettings = undefined;
    eventMocks.listen.mockImplementation(async (event, handler) => {
      if (event === "window://open-settings") {
        emitOpenSettings = () => handler({ event, id: 1, payload: null });
      }
      return unlistenOpenSettings;
    });
    mockUseAppSettings.mockReturnValue({ settings: SETTINGS, updateAppearance, setAutostart, error: null });
    mockUseTokenHistory.mockReturnValue(READY_HISTORY);
  });

  afterEach(() => {
    cleanup();
    vi.useRealTimers();
    Reflect.deleteProperty(globalThis, "ResizeObserver");
    Reflect.deleteProperty(globalThis, "MutationObserver");
  });

  it("shows the constrained window in the capsule and all windows when expanded", async () => {
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    render(<App />);
    expect(screen.getByTestId("capsule-window")).toHaveTextContent("20%");
    expect(screen.getByTestId("reset-countdown")).toBeInTheDocument();
    expect(screen.getByTestId("capsule-window")).not.toHaveTextContent("1周");
    await userEvent.click(screen.getByRole("button", { name: "展开额度详情" }));
    expect(screen.getAllByTestId("allowance-window")).toHaveLength(2);
    expect(screen.getByText("1周 窗口")).toBeInTheDocument();
    expect(screen.getByText("当前会话 Token")).toBeInTheDocument();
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

  it("starts native dragging after a long press on the compact capsule surface", () => {
    vi.useFakeTimers();
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    render(<App />);

    const capsule = screen.getByRole("button", { name: "展开额度详情" });
    fireEvent.pointerDown(capsule, { button: 0 });
    act(() => vi.advanceTimersByTime(199));
    expect(startDragging).not.toHaveBeenCalled();
    act(() => vi.advanceTimersByTime(1));
    expect(startDragging).toHaveBeenCalledOnce();
    expect(screen.queryByRole("complementary")).not.toBeInTheDocument();
  });

  it("keeps a short capsule click available without starting a drag", () => {
    vi.useFakeTimers();
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    render(<App />);

    const capsule = screen.getByRole("button", { name: "展开额度详情" });
    fireEvent.pointerDown(capsule, { button: 0 });
    act(() => vi.advanceTimersByTime(100));
    fireEvent.pointerUp(capsule, { button: 0 });
    fireEvent.click(capsule);

    expect(startDragging).not.toHaveBeenCalled();
    expect(screen.getByRole("complementary", { name: "Codex 额度详情" })).toBeInTheDocument();
  });

  it("also starts native dragging from a long press on the expanded detail surface", () => {
    vi.useFakeTimers();
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: "展开额度详情" }));

    const detail = screen.getByRole("complementary", { name: "Codex 额度详情" });
    fireEvent.pointerDown(detail, { button: 0 });
    act(() => vi.advanceTimersByTime(200));

    expect(startDragging).toHaveBeenCalledOnce();
  });

  it("does not start dragging from interactive targets or no-drag descendants", () => {
    vi.useFakeTimers();
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: "展开额度详情" }));

    const surface = screen.getByTestId("monitor-surface");
    const noDrag = document.createElement("div");
    noDrag.dataset.noDrag = "";
    const noDragChild = document.createElement("span");
    noDrag.append(noDragChild);
    const link = document.createElement("a");
    link.href = "#details";
    const tab = document.createElement("div");
    tab.setAttribute("role", "tab");
    const button = document.createElement("button");
    button.textContent = "Secondary action";
    surface.append(noDrag, link, tab, button);

    for (const target of [
      button,
      screen.getByLabelText("Accent color"),
      screen.getByText("Accent"),
      screen.getByRole("link"),
      tab,
      noDragChild,
    ]) {
      fireEvent.pointerDown(target, { button: 0, pointerId: 1 });
      act(() => vi.advanceTimersByTime(200));
    }

    expect(startDragging).not.toHaveBeenCalled();
  });

  it("drags from real settings padding while labels and controls stay no-drag", () => {
    vi.useFakeTimers();
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: "展开额度详情" }));
    const settings = screen.getByRole("region", { name: "Appearance settings" });

    expect(settings).not.toHaveAttribute("data-no-drag");
    fireEvent.pointerDown(settings, { button: 0, pointerId: 11 });
    act(() => vi.advanceTimersByTime(200));
    expect(startDragging).toHaveBeenCalledOnce();
    fireEvent.pointerUp(window, { pointerId: 11 });

    startDragging.mockReset();
    const controls = Array.from(settings.querySelectorAll("label, input"));
    expect(controls.every((control) => control.hasAttribute("data-no-drag"))).toBe(true);
    for (const control of controls) {
      fireEvent.pointerDown(control, { button: 0, pointerId: 12 });
      act(() => vi.advanceTimersByTime(200));
      fireEvent.pointerUp(window, { pointerId: 12 });
    }
    expect(startDragging).not.toHaveBeenCalled();
  });

  it("clears the pending drag when release or cancellation happens outside the surface", () => {
    vi.useFakeTimers();
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    render(<App />);
    const capsule = screen.getByRole("button", { name: "展开额度详情" });

    fireEvent.pointerDown(capsule, { button: 0, pointerId: 1 });
    fireEvent.pointerUp(window, { button: 0, pointerId: 1 });
    act(() => vi.advanceTimersByTime(200));
    expect(startDragging).not.toHaveBeenCalled();

    fireEvent.pointerDown(capsule, { button: 0, pointerId: 2 });
    fireEvent.pointerCancel(window, { pointerId: 2 });
    act(() => vi.advanceTimersByTime(200));
    expect(startDragging).not.toHaveBeenCalled();
  });

  it("suppresses the click following a completed drag before it reaches another control", () => {
    vi.useFakeTimers();
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: "展开额度详情" }));
    const capsule = screen.getByRole("button", { name: "收起额度详情" });
    const checkbox = screen.getByRole("checkbox");
    fireEvent.pointerDown(capsule, { button: 0, pointerId: 1 });
    act(() => vi.advanceTimersByTime(200));
    fireEvent.pointerUp(window, { button: 0, pointerId: 1 });
    fireEvent.click(checkbox);

    expect(startDragging).toHaveBeenCalledOnce();
    expect(setAutostart).not.toHaveBeenCalled();
    expect(screen.getByRole("complementary", { name: "Codex 额度详情" })).toBeInTheDocument();
  });

  it("removes the old dedicated drag control and uses compact copy", () => {
    vi.useFakeTimers();
    vi.setSystemTime((DUAL_WINDOW_SNAPSHOT.windows[1].resetsAt - (6 * 86_400 + 16 * 3_600)) * 1_000);
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    render(<App />);

    expect(screen.queryByRole("button", { name: "移动悬浮窗" })).not.toBeInTheDocument();
    expect(screen.getByTestId("capsule-window")).not.toHaveTextContent("1周");
    expect(screen.getByTestId("capsule-window")).not.toHaveTextContent("7天");
    expect(screen.getByTestId("reset-countdown")).toHaveTextContent("6days 16h");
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

  it("loads token history from the usage snapshot and passes ready today data to the card", () => {
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    render(<App />);
    expect(mockUseTokenHistory).toHaveBeenCalledWith(DUAL_WINDOW_SNAPSHOT, false);
    fireEvent.click(screen.getByRole("button", { name: "展开额度详情" }));
    expect(mockUseTokenHistory).toHaveBeenLastCalledWith(DUAL_WINDOW_SNAPSHOT, true);
    expect(screen.getByText("今日消耗 Token").parentElement).toHaveTextContent("3,400");
  });

  it("measures normal-flow content, grows above target, and reports shrinkage after a tab change", () => {
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    let measuredPixels = 410;
    render(<App />);
    const surface = screen.getByTestId("monitor-surface");
    Object.defineProperty(surface, "scrollHeight", { configurable: true, get: () => measuredPixels });

    fireEvent.click(screen.getByRole("button", { name: "展开额度详情" }));
    expect(observeResize).toHaveBeenCalledWith(surface);
    act(() => emitResize?.());
    expect(sizingMocks.resize).toHaveBeenLastCalledWith(true, 1, "overview", 410);

    measuredPixels = 300;
    fireEvent.click(screen.getByRole("tab", { name: "本周趋势" }));
    act(() => emitResize?.());
    expect(sizingMocks.resize).toHaveBeenLastCalledWith(true, 1, "trend", 300);
  });

  it("remeasures async content mutations when ResizeObserver is unavailable", () => {
    Reflect.deleteProperty(globalThis, "ResizeObserver");
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    let measuredPixels = 300;
    render(<App />);
    const surface = screen.getByTestId("monitor-surface");
    Object.defineProperty(surface, "scrollHeight", { configurable: true, get: () => measuredPixels });

    fireEvent.click(screen.getByRole("button", { name: "展开额度详情" }));
    expect(observeMutation).toHaveBeenCalledWith(surface, {
      childList: true,
      subtree: true,
      characterData: true,
    });
    measuredPixels = 410;
    act(() => emitMutation?.());
    expect(sizingMocks.resize).toHaveBeenLastCalledWith(true, 1, "overview", 410);

    fireEvent.click(screen.getByRole("button", { name: "收起额度详情" }));
    expect(disconnectMutation).toHaveBeenCalledOnce();
  });

  it("converts measured CSS pixels back to logical height before scaled resizing", () => {
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    mockUseAppSettings.mockReturnValue({
      settings: { ...SETTINGS, appearance: { ...SETTINGS.appearance, scale: 1.5 } },
      updateAppearance,
      setAutostart,
      error: null,
    });
    render(<App />);
    const surface = screen.getByTestId("monitor-surface");
    Object.defineProperty(surface, "scrollHeight", { configurable: true, value: 615 });

    fireEvent.click(screen.getByRole("button", { name: "展开额度详情" }));
    act(() => emitResize?.());

    expect(sizingMocks.resize).toHaveBeenLastCalledWith(true, 1.5, "overview", 410);
  });

  it.each([
    ["本周趋势", "trend"],
    ["热力图", "heatmap"],
  ] as const)("keeps the %s view and its sizing after collapse and reopen", (tabName, view) => {
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: "展开额度详情" }));
    fireEvent.click(screen.getByRole("tab", { name: tabName }));
    fireEvent.click(screen.getByRole("button", { name: "收起额度详情" }));
    sizingMocks.resize.mockClear();

    fireEvent.click(screen.getByRole("button", { name: "展开额度详情" }));

    expect(screen.getByRole("tab", { name: tabName })).toHaveAttribute("aria-selected", "true");
    expect(sizingMocks.resize).toHaveBeenLastCalledWith(true, 1, view, expect.any(Number));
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

  it("derives appearance from native settings and sends validated control updates", () => {
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: "展开额度详情" }));
    fireEvent.change(screen.getByLabelText("Accent color"), { target: { value: "#12ABEF" } });
    fireEvent.change(screen.getByLabelText("Interface scale"), { target: { value: "125" } });
    expect(document.documentElement.style.getPropertyValue("--accent")).toBe("#818CF8");
    expect(document.documentElement.style.getPropertyValue("--ui-scale")).toBe("1");
    expect(updateAppearance).toHaveBeenNthCalledWith(1, { accent: "#12ABEF" });
    expect(updateAppearance).toHaveBeenNthCalledWith(2, { scale: 1.25 });
    expect(localStorage.getItem("codex-pulse.appearance")).toBeNull();
  });

  it("shows only the fixed non-sensitive native settings failure", () => {
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    mockUseAppSettings.mockReturnValue({
      settings: SETTINGS,
      updateAppearance,
      setAutostart,
      error: "设置无法保存，请重试。",
    });

    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: "展开额度详情" }));

    expect(screen.getByText("设置无法保存，请重试。")).toHaveAttribute("role", "status");
  });

  it("shows autostart off by default and invokes an explicit enable", () => {
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: "展开额度详情" }));

    const checkbox = screen.getByRole("checkbox", { name: "开机启动" });
    expect(checkbox).not.toBeChecked();

    fireEvent.click(checkbox);
    expect(setAutostart).toHaveBeenCalledWith(true);
  });

  it("renders the native autostart success state and rejection status", () => {
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    mockUseAppSettings.mockReturnValue({
      settings: {
        ...SETTINGS,
        desktop: { ...SETTINGS.desktop, autostart: true },
      },
      updateAppearance,
      setAutostart,
      error: "开机启动设置失败，请重试。",
    });
    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: "展开额度详情" }));

    expect(screen.getByRole("checkbox", { name: "开机启动" })).toBeChecked();
    expect(screen.getByText("开机启动设置失败，请重试。")).toHaveAttribute("role", "status");
  });

  it("opens and focuses settings from the native tray event", () => {
    vi.useFakeTimers();
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    render(<App />);

    expect(eventMocks.listen).toHaveBeenCalledTimes(1);
    expect(eventMocks.listen).toHaveBeenCalledWith("window://open-settings", expect.any(Function));
    expect(screen.queryByRole("region", { name: "Appearance settings" })).not.toBeInTheDocument();

    act(() => emitOpenSettings?.());

    const settings = screen.getByRole("region", { name: "Appearance settings" });
    expect(settings).toHaveFocus();
    fireEvent.pointerLeave(screen.getByTestId("monitor-surface"));
    act(() => vi.advanceTimersByTime(500));
    act(() => emitOpenSettings?.());
    act(() => vi.advanceTimersByTime(500));
    expect(settings).toBeInTheDocument();
  });

  it("renews settings focus and the collapse deadline when already expanded", () => {
    vi.useFakeTimers();
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    render(<App />);
    act(() => emitOpenSettings?.());
    const settings = screen.getByRole("region", { name: "Appearance settings" });
    settings.blur();
    expect(settings).not.toHaveFocus();

    fireEvent.pointerLeave(screen.getByTestId("monitor-surface"));
    act(() => vi.advanceTimersByTime(500));
    act(() => emitOpenSettings?.());

    expect(settings).toHaveFocus();
    act(() => vi.advanceTimersByTime(500));
    expect(settings).toBeInTheDocument();
  });

  it("cleans up a listener that resolves after unmount", async () => {
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    let resolveListen: ((unlisten: () => void) => void) | undefined;
    eventMocks.listen.mockReturnValueOnce(
      new Promise((resolve) => {
        resolveListen = resolve;
      }),
    );
    const lateUnlisten = vi.fn();
    const view = render(<App />);

    view.unmount();
    await act(async () => resolveListen?.(lateUnlisten));

    expect(lateUnlisten).toHaveBeenCalledOnce();
  });
});
