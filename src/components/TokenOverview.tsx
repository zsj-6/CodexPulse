import type { TokenHistoryState } from "../hooks/useTokenHistory";

interface TokenOverviewProps {
  sessionTokens: number;
  remainingPercent: number | null;
  history: TokenHistoryState;
  weeklyAvailable: boolean;
}

const number = new Intl.NumberFormat();

function todayValue(history: TokenHistoryState) {
  if (history.status === "ready") return <strong>{number.format(history.snapshot.todayTokens)}</strong>;
  if (history.status === "loading") return <span className="token-metric__state" role="status" aria-live="polite">今日数据加载中</span>;
  if (history.status === "unavailable") return <span className="token-metric__state" role="status" aria-live="polite">今日数据不可用</span>;
  return <span className="token-metric__state" role="status" aria-live="polite">今日数据加载失败</span>;
}

export function TokenOverview({ sessionTokens, remainingPercent, history, weeklyAvailable }: TokenOverviewProps) {
  return (
    <section className="token-overview" aria-label="Token 概览">
      {weeklyAvailable ? (
        <div className="token-overview__allowance">
          <span>剩余额度</span>
          <strong>{remainingPercent === null ? "—" : `${remainingPercent}%`}</strong>
        </div>
      ) : null}
      <div className="token-overview__metrics" data-layout={weeklyAvailable ? "two-column" : "single-column"}>
        <div className="token-metric">
          <span>当前会话 Token</span>
          <strong>{number.format(sessionTokens)}</strong>
        </div>
        {weeklyAvailable ? (
          <div className="token-metric">
            <span>今日消耗 Token</span>
            {todayValue(history)}
          </div>
        ) : null}
      </div>
      {weeklyAvailable && history.status === "ready" ? (
        <div className="history-badges" aria-live="polite">
          {history.snapshot.partial ? <span role="status">历史数据不完整</span> : null}
          {history.refreshing ? <span>正在更新</span> : null}
        </div>
      ) : null}
      {weeklyAvailable ? <p className="history-privacy">仅汇总本机每日 Token，不读取或保存会话内容。</p> : null}
    </section>
  );
}
