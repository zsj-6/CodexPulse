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
  if (minutes === 10_080) return "7天";
  if (minutes >= 1_440 && minutes % 1_440 === 0) return `${minutes / 1_440}d`;
  if (minutes >= 60 && minutes % 60 === 0) return `${minutes / 60}h`;
  return `${minutes}m`;
}
