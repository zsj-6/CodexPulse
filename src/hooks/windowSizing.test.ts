import { waitFor } from "@testing-library/react";
import { LogicalSize, PhysicalPosition, PhysicalSize } from "@tauri-apps/api/dpi";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  clampWindowPosition,
  createLatestWindowResizer,
  resizeCapsuleWindow,
  windowLogicalSize,
} from "./windowSizing";

const native = vi.hoisted(() => ({
  currentMonitor: vi.fn(),
  outerPosition: vi.fn(),
  setPosition: vi.fn(),
  setSize: vi.fn(),
}));

vi.mock("@tauri-apps/api/window", () => ({
  currentMonitor: native.currentMonitor,
  getCurrentWindow: () => ({
    outerPosition: native.outerPosition,
    setPosition: native.setPosition,
    setSize: native.setSize,
  }),
}));

function deferred() {
  let resolve!: () => void;
  const promise = new Promise<void>((done) => { resolve = done; });
  return { promise, resolve };
}

describe("window sizing", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    Object.defineProperty(globalThis, "__TAURI_INTERNALS__", { configurable: true, value: {} });
    native.outerPosition.mockResolvedValue(new PhysicalPosition(100, 100));
    native.currentMonitor.mockResolvedValue(null);
    native.setPosition.mockResolvedValue(undefined);
    native.setSize.mockResolvedValue(undefined);
  });

  afterEach(() => {
    Reflect.deleteProperty(globalThis, "__TAURI_INTERNALS__");
  });

  it("uses the exact 228×34 logical compact size at 100%", () => {
    expect(windowLogicalSize(false, 1)).toEqual({ width: 228, height: 34 });
  });

  it("scales compact and expanded logical dimensions", () => {
    expect(windowLogicalSize(false, 0.75)).toEqual({ width: 171, height: 26 });
    expect(windowLogicalSize(false, 1.5)).toEqual({ width: 342, height: 51 });
    expect(windowLogicalSize(true, 1.5)).toEqual({ width: 450, height: 570 });
  });

  it("resizes with logical CSS dimensions and clamps with physical monitor coordinates", async () => {
    native.outerPosition.mockResolvedValue(new PhysicalPosition(1800, 1040));
    native.currentMonitor.mockResolvedValue({
      scaleFactor: 1.5,
      workArea: {
        position: new PhysicalPosition(0, 0),
        size: new PhysicalSize(1920, 1080),
      },
    });

    await resizeCapsuleWindow(false, 1);

    const size = native.setSize.mock.calls[0][0];
    expect(size).toBeInstanceOf(LogicalSize);
    expect(size).toMatchObject({ width: 228, height: 34 });
    expect(native.setPosition.mock.calls[0][0]).toMatchObject({ x: 1578, y: 1029 });
  });

  it("serializes native resizes and skips obsolete queued requests", async () => {
    const firstGate = deferred();
    const applied: number[] = [];
    const operation = vi.fn(async (_expanded: boolean, scale: number) => {
      if (scale === 1) await firstGate.promise;
      applied.push(scale);
    });
    const resize = createLatestWindowResizer(operation);

    const first = resize(false, 1);
    await waitFor(() => expect(operation).toHaveBeenCalledTimes(1));
    const obsolete = resize(false, 0.75);
    const latest = resize(false, 1.5);
    expect(operation).toHaveBeenCalledTimes(1);
    firstGate.resolve();
    await Promise.all([first, obsolete, latest]);

    expect(applied).toEqual([1, 1.5]);
  });

  it("clamps the resized window to an offset monitor work area", () => {
    expect(clampWindowPosition(
      { x: 2500, y: 1300 },
      { width: 450, height: 570 },
      { position: { x: 1920, y: 40 }, size: { width: 1920, height: 1040 } },
    )).toEqual({ x: 2500, y: 510 });
  });

  it("pins oversized windows to the work-area origin", () => {
    expect(clampWindowPosition(
      { x: -500, y: -500 },
      { width: 500, height: 500 },
      { position: { x: 0, y: 0 }, size: { width: 300, height: 200 } },
    )).toEqual({ x: 0, y: 0 });
  });
});
