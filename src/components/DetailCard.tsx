import type { UsageSnapshot } from "../model/usage";
import { AllowanceBar } from "./AllowanceBar";

interface DetailCardProps {
  snapshot: UsageSnapshot;
}

const number = new Intl.NumberFormat();

export function DetailCard({ snapshot }: DetailCardProps) {
  return (
    <aside className="detail-card" aria-label="Codex 额度详情">
      <header className="detail-card__header">
        <div>
          <span className="eyebrow">CODEX / ALLOWANCE</span>
          <h1>用量详情</h1>
        </div>
        <span className={`freshness${snapshot.stale ? " freshness--stale" : ""}`}>
          {snapshot.stale ? "数据已过期" : "数据新鲜"}
        </span>
      </header>

      <div className="detail-card__windows">
        {snapshot.windows.map((window) => (
          <AllowanceBar key={window.id} window={window} />
        ))}
      </div>

      <section className="tokens" aria-labelledby="token-heading">
        <div className="tokens__total">
          <span id="token-heading">当前会话 Token</span>
          <strong>{number.format(snapshot.tokens.totalTokens)}</strong>
        </div>
        <dl className="tokens__grid">
          <div><dt>输入</dt><dd>{number.format(snapshot.tokens.inputTokens)}</dd></div>
          <div><dt>缓存输入</dt><dd>{number.format(snapshot.tokens.cachedInputTokens)}</dd></div>
          <div><dt>输出</dt><dd>{number.format(snapshot.tokens.outputTokens)}</dd></div>
          <div><dt>推理输出</dt><dd>{number.format(snapshot.tokens.reasoningOutputTokens)}</dd></div>
        </dl>
      </section>

      <footer className="detail-card__footer">
        采样于 {new Intl.DateTimeFormat(undefined, { timeStyle: "medium" }).format(new Date(snapshot.observedAt * 1_000))}
      </footer>
    </aside>
  );
}
