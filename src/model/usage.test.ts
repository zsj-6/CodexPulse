import { describe, expect, it } from "vitest";
import { formatResetCountdown, isSnapshotStale, STALE_AFTER_SECONDS } from "./usage";

describe("usage presentation", () => {
  it("formats a compact reset countdown and handles a past reset", () => {
    expect(formatResetCountdown(10_000, 6_339)).toBe("1h 1m");
    expect(formatResetCountdown(10_000, 9_939)).toBe("1m 1s");
    expect(formatResetCountdown(10_000, 10_000)).toBe("已重置");
  });

  it("marks a snapshot stale after the documented freshness threshold", () => {
    expect(isSnapshotStale(1_000, 1_000 + STALE_AFTER_SECONDS - 1)).toBe(false);
    expect(isSnapshotStale(1_000, 1_000 + STALE_AFTER_SECONDS)).toBe(true);
  });
});
