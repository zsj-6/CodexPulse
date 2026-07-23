export interface UsageWindow {
  id: string;
  usedPercent: number;
  remainingPercent: number;
  windowMinutes: number;
  resetsAt: number;
}

export interface TokenUsage {
  inputTokens: number;
  cachedInputTokens: number;
  outputTokens: number;
  reasoningOutputTokens: number;
  totalTokens: number;
}

export interface UsageSnapshot {
  windows: UsageWindow[];
  tokens: TokenUsage;
  observedAt: number;
  stale: boolean;
}

export const STALE_AFTER_SECONDS = 15 * 60;

export function isSnapshotStale(observedAt: number, nowSeconds: number): boolean {
  return nowSeconds - observedAt >= STALE_AFTER_SECONDS;
}

export function formatResetCountdown(resetsAt: number, nowSeconds: number): string {
  const remaining = Math.max(0, Math.ceil(resetsAt - nowSeconds));
  if (remaining === 0) return "已重置";
  const days = Math.floor(remaining / 86_400);
  const hours = Math.floor((remaining % 86_400) / 3_600);
  const minutes = Math.floor((remaining % 3_600) / 60);
  const seconds = remaining % 60;
  if (days > 0) return `${days}days ${hours}h`;
  if (hours > 0) return `${hours}h ${minutes}m`;
  if (minutes > 0) return `${minutes}m${seconds ? ` ${seconds}s` : ""}`;
  return `${seconds}s`;
}

export function selectConstrainedWindow(
  windows: UsageWindow[],
): UsageWindow | undefined {
  return windows.reduce<UsageWindow | undefined>((selected, candidate) => {
    if (!selected) return candidate;
    if (candidate.remainingPercent < selected.remainingPercent) return candidate;
    if (
      candidate.remainingPercent === selected.remainingPercent &&
      candidate.resetsAt < selected.resetsAt
    ) {
      return candidate;
    }
    return selected;
  }, undefined);
}

export function formatWindowDuration(minutes: number): string {
  if (minutes === 10_080) return "1周";
  return formatCompactWindowDuration(minutes);
}

export function formatCompactWindowDuration(minutes: number): string {
  if (minutes >= 1_440 && minutes % 1_440 === 0) return `${minutes / 1_440}d`;
  if (minutes >= 60 && minutes % 60 === 0) return `${minutes / 60}h`;
  return `${minutes}m`;
}
