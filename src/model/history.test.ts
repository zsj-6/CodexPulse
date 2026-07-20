import { describe, expect, it } from "vitest";
import {
  HISTORY_CYCLE_COUNT,
  HISTORY_DAYS_PER_CYCLE,
  parseTokenHistoryResult,
  type TokenHistorySnapshot,
} from "./history";

function snapshot(): TokenHistorySnapshot {
  const cycleEnd = 1_800_000_000;
  return {
    todayTokens: 42,
    observedAt: cycleEnd - 1,
    partial: false,
    cycles: Array.from({ length: HISTORY_CYCLE_COUNT }, (_, cycleIndex) => {
      const endAt = cycleEnd - cycleIndex * 7 * 86_400;
      const startAt = endAt - 7 * 86_400;
      return {
        startAt,
        endAt,
        totalTokens: cycleIndex,
        days: Array.from({ length: HISTORY_DAYS_PER_CYCLE }, (_, dayIndex) => ({
          startAt: startAt + dayIndex * 86_400,
          tokens: dayIndex,
        })),
      };
    }),
  };
}

describe("token history contract", () => {
  it("accepts the camelCase ready payload with exactly twelve seven-day cycles", () => {
    const result = parseTokenHistoryResult({ status: "ready", snapshot: snapshot(), refreshing: false });

    expect(result).toMatchObject({ status: "ready", refreshing: false });
    if (result.status === "ready") {
      expect(result.snapshot.cycles).toHaveLength(12);
      expect(result.snapshot.cycles.every((cycle) => cycle.days.length === 7)).toBe(true);
    }
  });

  it("normalizes missing future token values to null", () => {
    const nullable = snapshot();
    nullable.cycles[0].days[6].tokens = null;
    const missing = snapshot();
    delete (missing.cycles[0].days[6] as { tokens?: number | null }).tokens;
    const nowAtSeconds = nullable.cycles[0].days[6].startAt - 1;

    const nullResult = parseTokenHistoryResult({ status: "ready", snapshot: nullable, refreshing: true }, nowAtSeconds);
    const missingResult = parseTokenHistoryResult({ status: "ready", snapshot: missing, refreshing: true }, nowAtSeconds);

    expect(nullResult).toMatchObject({ status: "ready", refreshing: true });
    expect(missingResult).toMatchObject({ status: "ready", refreshing: true });
    if (nullResult.status === "ready") expect(nullResult.snapshot.cycles[0].days[6].tokens).toBeNull();
    if (missingResult.status === "ready") expect(missingResult.snapshot.cycles[0].days[6].tokens).toBeNull();
  });

  it("rejects null or missing tokens in a past or current day slot", () => {
    const missing = snapshot();
    delete (missing.cycles[0].days[0] as { tokens?: number | null }).tokens;
    const current = snapshot();
    current.cycles[0].days[0].tokens = null;
    const nowAtSeconds = current.cycles[0].days[0].startAt;

    expect(() => parseTokenHistoryResult({ status: "ready", snapshot: missing, refreshing: false }, nowAtSeconds)).toThrow();
    expect(() => parseTokenHistoryResult({ status: "ready", snapshot: current, refreshing: false }, nowAtSeconds)).toThrow();
  });

  it("rejects malformed payloads rather than accepting unsafe numeric values", () => {
    const value = snapshot();
    value.cycles.pop();
    value.todayTokens = Number.POSITIVE_INFINITY;

    expect(() => parseTokenHistoryResult({ status: "ready", snapshot: value, refreshing: false })).toThrow();
    expect(() => parseTokenHistoryResult({ status: "ready", snapshot: snapshot(), refreshing: "false" })).toThrow();
    expect(() => parseTokenHistoryResult({ status: "unavailable", reason: "unknown" })).toThrow();
  });
});
