import type { UsageWindow } from "../model/usage";
import { formatWindowDuration } from "../model/usage";

interface AllowanceBarProps {
  window: UsageWindow;
}

const percent = (value: number) => `${Math.round(value)}%`;

export function AllowanceBar({ window }: AllowanceBarProps) {
  const remaining = Math.min(100, Math.max(0, window.remainingPercent));
  const resetTime = new Intl.DateTimeFormat(undefined, {
    dateStyle: "short",
    timeStyle: "medium",
  }).format(new Date(window.resetsAt * 1_000));

  return (
    <section className="allowance" data-testid="allowance-window">
      <div className="allowance__heading">
        <span className="allowance__duration">
          {formatWindowDuration(window.windowMinutes)} 窗口
        </span>
        <strong>{percent(remaining)}</strong>
      </div>
      <div
        className="allowance__track"
        role="progressbar"
        aria-label={`${formatWindowDuration(window.windowMinutes)} 剩余额度`}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.round(remaining)}
      >
        <span className="allowance__fill" style={{ width: `${remaining}%` }} />
      </div>
      <div className="allowance__reset">
        <span>重置</span>
        <time dateTime={new Date(window.resetsAt * 1_000).toISOString()}>
          {resetTime}
        </time>
      </div>
    </section>
  );
}
