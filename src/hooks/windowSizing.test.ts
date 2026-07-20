import { waitFor } from "@testing-library/react";
import { LogicalSize } from "@tauri-apps/api/dpi";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  createLatestWindowResizer,
  resizeCapsuleWindow,
  windowLogicalSize,
} from "./windowSizing";

const native = vi.hoisted(() => ({
  setSize: vi.fn(),
}));

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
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
    native.setSize.mockResolvedValue(undefined);
  });

  afterEach(() => {
    Reflect.deleteProperty(globalThis, "__TAURI_INTERNALS__");
  });

  it("keeps the approved exact 228×40 logical compact size at 100%", () => {
    expect(windowLogicalSize(false, 1)).toEqual({ width: 228, height: 40 });
  });

  it("scales compact and expanded logical dimensions", () => {
    expect(windowLogicalSize(false, 0.75)).toEqual({ width: 171, height: 30 });
    expect(windowLogicalSize(false, 1.5)).toEqual({ width: 342, height: 60 });
    expect(windowLogicalSize(true, 1.5, "overview")).toEqual({ width: 420, height: 495 });
    expect(windowLogicalSize(true, 1.5, "trend")).toEqual({ width: 420, height: 525 });
    expect(windowLogicalSize(true, 1.5, "heatmap")).toEqual({ width: 420, height: 552 });
  });

  it("resizes with only a logical size and leaves position to Rust", async () => {
    await resizeCapsuleWindow(false, 1);

    const size = native.setSize.mock.calls[0][0];
    expect(size).toBeInstanceOf(LogicalSize);
    expect(size).toMatchObject({ width: 228, height: 40 });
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

});
