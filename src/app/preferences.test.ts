import { beforeEach, describe, expect, it } from "vitest";
import {
  DEFAULT_PREFERENCES,
  clampScale,
  contrastForeground,
  isValidAccent,
  loadPreferences,
} from "./preferences";

describe("appearance preferences", () => {
  beforeEach(() => localStorage.clear());

  it("clamps scale to the supported 75–150% range", () => {
    expect(clampScale(0.4)).toBe(0.75);
    expect(clampScale(1.2)).toBe(1.2);
    expect(clampScale(2)).toBe(1.5);
    expect(clampScale(Number.NaN)).toBe(1);
  });

  it("accepts only complete six-digit hex accents", () => {
    expect(isValidAccent("#12AbEF")).toBe(true);
    expect(isValidAccent("#fff")).toBe(false);
    expect(isValidAccent("12ABEF")).toBe(false);
    expect(isValidAccent("#12ABEG")).toBe(false);
  });

  it("parses and normalizes valid legacy preferences for migration", () => {
    localStorage.setItem("codex-pulse.appearance", JSON.stringify({ accent: "#12abef", scale: 1.25 }));
    expect(loadPreferences()).toEqual({ accent: "#12ABEF", scale: 1.25 });
  });

  it("sanitizes invalid stored preferences", () => {
    localStorage.setItem("codex-pulse.appearance", JSON.stringify({ accent: "red", scale: 9 }));
    expect(loadPreferences()).toEqual({ ...DEFAULT_PREFERENCES, scale: 1.5 });
  });

  it("falls back safely when storage cannot be parsed", () => {
    localStorage.setItem("codex-pulse.appearance", "private-corrupt-value");
    expect(loadPreferences()).toEqual(DEFAULT_PREFERENCES);
  });

  it("chooses the higher-contrast black or white foreground", () => {
    expect(contrastForeground("#FFFFFF")).toBe("#000000");
    expect(contrastForeground("#000000")).toBe("#FFFFFF");
    expect(contrastForeground("#818CF8")).toBe("#000000");
  });
});
