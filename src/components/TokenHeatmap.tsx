import { useId, useState } from "react";
import type { TokenHistorySnapshot } from "../model/history";

interface TokenHeatmapProps {
  snapshot: TokenHistorySnapshot;
}

interface TooltipState {
  id: string;
  text: string;
}

const number = new Intl.NumberFormat();
const localDate = new Intl.DateTimeFormat(undefined, { year: "numeric", month: "numeric", day: "numeric" });

function cellText(startAt: number, dayIndex: number, tokens: number | null) {
  const prefix = `${localDate.format(new Date(startAt * 1_000))}，周期第 ${dayIndex + 1} 天，`;
  return tokens === null ? `${prefix}未来，暂无数据` : `${prefix}${number.format(tokens)} Token`;
}

export function TokenHeatmap({ snapshot }: TokenHeatmapProps) {
  const tooltipBaseId = useId();
  const [tooltip, setTooltip] = useState<TooltipState | null>(null);
  const chronological = snapshot.cycles.map((cycle, originalIndex) => ({ cycle, originalIndex })).reverse();
  const positive = snapshot.cycles.flatMap((cycle) => cycle.days.flatMap((day) => day.tokens && day.tokens > 0 ? [day.tokens] : []));
  const maximum = Math.max(1, ...positive);
  const aggregate = snapshot.cycles.reduce((total, cycle) => total + cycle.totalTokens, 0);

  return (
    <section className="token-heatmap" aria-label="Token 热力图">
      <header className="data-card__heading">
        <div><span>每列一个额度周期</span><small>旧 → 新</small></div>
        <div><span>十二周期合计</span><strong>{number.format(aggregate)}</strong></div>
      </header>
      <div className="heatmap__layout">
        <div className="heatmap__days" aria-hidden="true">
          {Array.from({ length: 7 }, (_, index) => <span key={index}>D{index + 1}</span>)}
        </div>
        <div
          className="heatmap__grid"
          role="grid"
          aria-label="十二周期 Token 热力图"
          aria-colcount={12}
          aria-rowcount={7}
        >
          {chronological.flatMap(({ cycle, originalIndex }, columnIndex) => cycle.days.map((day, dayIndex) => {
            const level = day.tokens === null ? "empty" : day.tokens === 0 ? "0" : String(Math.max(1, Math.min(4, Math.ceil((day.tokens / maximum) * 4))));
            const text = cellText(day.startAt, dayIndex, day.tokens);
            const id = `${tooltipBaseId}-${columnIndex}-${dayIndex}`;
            return (
              <button
                key={day.startAt}
                type="button"
                role="gridcell"
                className="heatmap__cell"
                aria-label={text}
                aria-colindex={columnIndex + 1}
                aria-rowindex={dayIndex + 1}
                aria-current={originalIndex === 0 ? "true" : undefined}
                aria-describedby={tooltip?.id === id ? id : undefined}
                data-level={level}
                data-no-drag=""
                onFocus={() => setTooltip({ id, text })}
                onBlur={() => setTooltip(null)}
                onMouseEnter={() => setTooltip({ id, text })}
                onMouseLeave={() => setTooltip(null)}
              />
            );
          }))}
        </div>
      </div>
      <div className="heatmap__cycle-labels" aria-hidden="true">
        <span>最早</span><span className="heatmap__current-label">当前周期</span>
      </div>
      <div className="heatmap__legend">
        <span>Token 强度</span>
        <div aria-label="低到高"><span>低</span>{[0, 1, 2, 3, 4].map((level) => <i key={level} data-level={level} />)}<span>高</span></div>
      </div>
      {tooltip ? <div id={tooltip.id} className="heatmap__tooltip" role="tooltip" data-no-drag="">{tooltip.text}</div> : null}
    </section>
  );
}
