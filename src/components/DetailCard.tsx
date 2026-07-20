import { useLayoutEffect, useRef, type KeyboardEvent } from "react";
import type { TokenHistoryState } from "../hooks/useTokenHistory";
import type { UsageSnapshot } from "../model/usage";
import { AllowanceBar } from "./AllowanceBar";
import { TokenHeatmap } from "./TokenHeatmap";
import { TokenOverview } from "./TokenOverview";
import { WeeklyTokenTrend } from "./WeeklyTokenTrend";

export type DetailView = "overview" | "trend" | "heatmap";

interface DetailCardProps {
  snapshot: UsageSnapshot;
  history: TokenHistoryState;
  view: DetailView;
  onViewChange: (view: DetailView) => void;
}

const TABS: ReadonlyArray<{ id: DetailView; label: string }> = [
  { id: "overview", label: "概览" },
  { id: "trend", label: "本周趋势" },
  { id: "heatmap", label: "热力图" },
];

function HistoryState({ history }: { history: Exclude<TokenHistoryState, { status: "ready" }> }) {
  const copy = history.status === "loading"
    ? "Token 历史正在加载"
    : history.status === "unavailable"
      ? history.reason === "weeklyAllowanceUnavailable"
        ? "暂无每周额度周期"
        : "本机 Token 历史不可用"
      : "Token 历史加载失败，请稍后重试";
  return <div className={`history-state history-state--${history.status}`} role="status">{copy}</div>;
}

export function DetailCard({ snapshot, history, view, onViewChange }: DetailCardProps) {
  const weeklyWindow = snapshot.windows.find((window) => window.windowMinutes === 10_080);
  const tabs = weeklyWindow ? TABS : TABS.slice(0, 1);
  const activeView = weeklyWindow ? view : "overview";
  const tabRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const tablistHadFocus = useRef(false);

  useLayoutEffect(() => {
    if (weeklyWindow || view === "overview") return;
    const restoreFocus = tablistHadFocus.current;
    onViewChange("overview");
    if (restoreFocus) tabRefs.current[0]?.focus();
  }, [onViewChange, view, weeklyWindow]);

  const selectView = (next: DetailView, focus = false) => {
    onViewChange(next);
    if (focus) {
      const index = tabs.findIndex((tab) => tab.id === next);
      tabRefs.current[index]?.focus();
    }
  };

  const onTabKeyDown = (event: KeyboardEvent<HTMLButtonElement>, index: number) => {
    let nextIndex: number | undefined;
    if (event.key === "ArrowRight") nextIndex = (index + 1) % tabs.length;
    else if (event.key === "ArrowLeft") nextIndex = (index - 1 + tabs.length) % tabs.length;
    else if (event.key === "Home") nextIndex = 0;
    else if (event.key === "End") nextIndex = tabs.length - 1;
    if (nextIndex === undefined) return;
    event.preventDefault();
    selectView(tabs[nextIndex].id, true);
  };

  return (
    <aside className="detail-card" aria-label="Codex 额度详情" data-view={activeView}>
      <header className="detail-card__header">
        <div>
          <span className="eyebrow">CODEX PULSE</span>
          <h1>Token 统计</h1>
        </div>
        <span className={`freshness${snapshot.stale ? " freshness--stale" : ""}`}>
          {history.status === "ready" && history.snapshot.partial ? "部分历史" : snapshot.stale ? "数据已过期" : "本机数据"}
        </span>
      </header>

      <div
        className="detail-tabs"
        role="tablist"
        aria-label="Token 统计视图"
        data-no-drag=""
        onFocusCapture={() => { tablistHadFocus.current = true; }}
        onBlurCapture={(event) => {
          if (!event.currentTarget.contains(event.relatedTarget)) tablistHadFocus.current = false;
        }}
      >
        {tabs.map((tab, index) => (
          <button
            key={tab.id}
            ref={(element) => { tabRefs.current[index] = element; }}
            id={`detail-tab-${tab.id}`}
            type="button"
            role="tab"
            aria-selected={activeView === tab.id}
            aria-controls="detail-panel"
            tabIndex={activeView === tab.id ? 0 : -1}
            data-no-drag=""
            onClick={() => selectView(tab.id)}
            onKeyDown={(event) => onTabKeyDown(event, index)}
          >
            {tab.label}
          </button>
        ))}
      </div>

      <div
        id="detail-panel"
        className="detail-card__panel"
        role="tabpanel"
        aria-labelledby={`detail-tab-${activeView}`}
      >
        {activeView === "overview" ? (
          <>
            <TokenOverview
              sessionTokens={snapshot.tokens.totalTokens}
              remainingPercent={weeklyWindow?.remainingPercent ?? null}
              history={history}
              weeklyAvailable={Boolean(weeklyWindow)}
            />
            {weeklyWindow ? (
              <div className="detail-card__windows">
                {snapshot.windows.map((window) => <AllowanceBar key={window.id} window={window} />)}
              </div>
            ) : null}
          </>
        ) : null}
        {activeView === "trend" ? (
          history.status === "ready" ? <WeeklyTokenTrend cycle={history.snapshot.cycles[0]} /> : <HistoryState history={history} />
        ) : null}
        {activeView === "heatmap" ? (
          history.status === "ready" ? <TokenHeatmap snapshot={history.snapshot} /> : <HistoryState history={history} />
        ) : null}
      </div>

      {!weeklyWindow ? <p className="detail-card__notice">暂无每周额度周期，当前仅显示会话 Token。</p> : null}
    </aside>
  );
}
