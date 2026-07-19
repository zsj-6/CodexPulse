import { describe, expect, it } from "vitest";
import { clampWindowPosition, windowPhysicalSize } from "./windowSizing";

describe("window sizing", () => {
  it("uses the exact 228×34 compact size at 100%", () => {
    expect(windowPhysicalSize(false, 1)).toEqual({ width: 228, height: 34 });
  });

  it("scales compact and expanded physical dimensions", () => {
    expect(windowPhysicalSize(false, 0.75)).toEqual({ width: 171, height: 26 });
    expect(windowPhysicalSize(false, 1.5)).toEqual({ width: 342, height: 51 });
    expect(windowPhysicalSize(true, 1.5)).toEqual({ width: 450, height: 570 });
  });

  it("clamps the resized window to an offset monitor work area", () => {
    expect(
      clampWindowPosition(
        { x: 2500, y: 1300 },
        { width: 450, height: 570 },
        { position: { x: 1920, y: 40 }, size: { width: 1920, height: 1040 } },
      ),
    ).toEqual({ x: 2500, y: 510 });
  });

  it("pins oversized windows to the work-area origin", () => {
    expect(
      clampWindowPosition(
        { x: -500, y: -500 },
        { width: 500, height: 500 },
        { position: { x: 0, y: 0 }, size: { width: 300, height: 200 } },
      ),
    ).toEqual({ x: 0, y: 0 });
  });
});
