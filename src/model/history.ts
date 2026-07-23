export const HISTORY_CYCLE_COUNT = 12;
export const HISTORY_DAYS_PER_CYCLE = 7;

const DAY_SECONDS = 86_400;
const CYCLE_SECONDS = HISTORY_DAYS_PER_CYCLE * DAY_SECONDS;
const MAX_TIMESTAMP_SECONDS = 10_000_000_000;

export interface DailyTokenTotal {
  startAt: number;
  tokens: number | null;
}

export interface TokenCycle {
  startAt: number;
  endAt: number;
  days: DailyTokenTotal[];
  totalTokens: number;
}

export interface TokenHistorySnapshot {
  todayTokens: number;
  cycles: TokenCycle[];
  observedAt: number;
  partial: boolean;
}

export type TokenHistoryResult =
  | { status: "ready"; snapshot: TokenHistorySnapshot; refreshing: boolean }
  | { status: "unavailable"; reason: "sessionsUnavailable" | "weeklyAllowanceUnavailable" };

function record(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== "object" || Array.isArray(value)) {
    throw new Error("invalid token history payload");
  }
  return value as Record<string, unknown>;
}

function nonNegativeInteger(value: unknown): number {
  if (!Number.isSafeInteger(value) || (value as number) < 0) {
    throw new Error("invalid token history number");
  }
  return value as number;
}

function timestamp(value: unknown): number {
  const seconds = nonNegativeInteger(value);
  if (seconds > MAX_TIMESTAMP_SECONDS) throw new Error("invalid token history timestamp");
  return seconds;
}

function parseDay(value: unknown, expectedStartAt: number, nowAtSeconds: number): DailyTokenTotal {
  const day = record(value);
  const startAt = timestamp(day.startAt);
  if (startAt !== expectedStartAt) throw new Error("invalid token history day");
  const tokens = day.tokens;
  if ((tokens === undefined || tokens === null) && startAt <= nowAtSeconds) {
    throw new Error("missing token history day total");
  }
  return {
    startAt,
    tokens: tokens === undefined || tokens === null ? null : nonNegativeInteger(tokens),
  };
}

function parseCycle(value: unknown, expectedEndAt: number, nowAtSeconds: number): TokenCycle {
  const cycle = record(value);
  const endAt = timestamp(cycle.endAt);
  const startAt = timestamp(cycle.startAt);
  if (endAt !== expectedEndAt || startAt !== endAt - CYCLE_SECONDS) {
    throw new Error("invalid token history cycle");
  }
  if (!Array.isArray(cycle.days) || cycle.days.length !== HISTORY_DAYS_PER_CYCLE) {
    throw new Error("invalid token history days");
  }
  return {
    startAt,
    endAt,
    totalTokens: nonNegativeInteger(cycle.totalTokens),
    days: cycle.days.map((day, index) => parseDay(day, startAt + index * DAY_SECONDS, nowAtSeconds)),
  };
}

function parseSnapshot(value: unknown, nowAtSeconds: number): TokenHistorySnapshot {
  const snapshot = record(value);
  if (!Array.isArray(snapshot.cycles) || snapshot.cycles.length !== HISTORY_CYCLE_COUNT) {
    throw new Error("invalid token history cycles");
  }
  const newestEndAt = timestamp(record(snapshot.cycles[0]).endAt);
  return {
    todayTokens: nonNegativeInteger(snapshot.todayTokens),
    observedAt: timestamp(snapshot.observedAt),
    partial: typeof snapshot.partial === "boolean" ? snapshot.partial : (() => { throw new Error("invalid token history partial"); })(),
    cycles: snapshot.cycles.map((cycle, index) => parseCycle(cycle, newestEndAt - index * CYCLE_SECONDS, nowAtSeconds)),
  };
}

export function parseTokenHistoryResult(
  value: unknown,
  nowAtSeconds = Math.floor(Date.now() / 1_000),
): TokenHistoryResult {
  const result = record(value);
  if (result.status === "ready") {
    if (typeof result.refreshing !== "boolean") throw new Error("invalid token history refreshing");
    return { status: "ready", snapshot: parseSnapshot(result.snapshot, timestamp(nowAtSeconds)), refreshing: result.refreshing };
  }
  if (
    result.status === "unavailable" &&
    (result.reason === "sessionsUnavailable" || result.reason === "weeklyAllowanceUnavailable")
  ) {
    return { status: "unavailable", reason: result.reason };
  }
  throw new Error("invalid token history result");
}
