import type { TokenHistoryState } from "../hooks/useTokenHistory";

interface TokenOverviewProps {
  sessionTokens: number;
  remainingPercent: number | null;
  history: TokenHistoryState;
}

const number = new Intl.NumberFormat();

function todayValue(history: TokenHistoryState) {
  if (history.status === "ready") return <strong>{number.format(history.snapshot.todayTokens)}</strong>;
  if (history.status === "loading") return <span className="token-metric__state">今日数据加载中</span>;
  if (history.status === "unavailable") return <span className="token-metric__state">今日数据不可用</span>;
  return <span className="token-metric__state">今日数据加载失败</span>;
}

export function TokenOverview({ sessionTokens, remainingPercent, history }: TokenOverviewProps) {
  return (
    <section className="token-overview" aria-label="Token 概览">
      <div className="token-overview__allowance">
        <span>剩余额度</span>
        <strong>{remainingPercent === null ? "—" : `${remainingPercent}%`}</strong>
      </div>
      <div className="token-overview__metrics">
        <div className="token-metric">
          <span>当前会话 Token</span>
          <strong>{number.format(sessionTokens)}</strong>
        </div>
        <div className="token-metric">
          <span>今日消耗 Token</span>
          {todayValue(history)}
        </div>
      </div>
      {history.status === "ready" ? (
        <div className="history-badges" aria-live="polite">
          {history.snapshot.partial ? <span role="status">历史数据不完整</span> : null}
          {history.refreshing ? <span>正在更新</span> : null}
        </div>
      ) : null}
      <p className="history-privacy">仅汇总本机每日 Token，不读取或保存会话内容。</p>
    </section>
  );
}
