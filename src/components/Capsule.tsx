import { useEffect, useState } from "react";
import type { UsageWindow } from "../model/usage";
import { formatCompactWindowDuration, formatResetCountdown } from "../model/usage";

interface CapsuleProps {
  window?: UsageWindow;
  expanded: boolean;
  onToggle: () => void;
}

export function Capsule({ window, expanded, onToggle }: CapsuleProps) {
  const [nowSeconds, setNowSeconds] = useState(() => Date.now() / 1_000);
  useEffect(() => {
    const timer = globalThis.setInterval(() => setNowSeconds(Date.now() / 1_000), 1_000);
    return () => globalThis.clearInterval(timer);
  }, []);
  const remaining = window
    ? Math.min(100, Math.max(0, window.remainingPercent))
    : undefined;

  return (
    <button
      className="capsule"
      type="button"
      aria-label={expanded ? "收起额度详情" : "展开额度详情"}
      aria-expanded={expanded}
      onClick={onToggle}
    >
      <span className="capsule__signal" aria-hidden="true" />
      {window && remaining !== undefined ? (
        <span className="capsule__window" data-testid="capsule-window">
          <span className="capsule__duration">
            {formatCompactWindowDuration(window.windowMinutes)}
          </span>
          <strong>{Math.round(remaining)}%</strong>
          <span className="capsule__countdown" data-testid="reset-countdown">
            {formatResetCountdown(window.resetsAt, nowSeconds)}
          </span>
          <span className="capsule__track" aria-hidden="true">
            <span style={{ width: `${remaining}%` }} />
          </span>
        </span>
      ) : (
        <span className="capsule__waiting">等待 Codex 用量数据</span>
      )}
      <span className="capsule__chevron" aria-hidden="true">
        {expanded ? "−" : "+"}
      </span>
    </button>
  );
}
