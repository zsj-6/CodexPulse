import { useId, useRef, useState, type KeyboardEvent } from "react";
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
  const cellRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const chronological = snapshot.cycles.map((cycle, originalIndex) => ({ cycle, originalIndex })).reverse();
  const positive = snapshot.cycles.flatMap((cycle) => cycle.days.flatMap((day) => day.tokens && day.tokens > 0 ? [day.tokens] : []));
  const maximum = Math.max(1, ...positive);
  const aggregate = snapshot.cycles.reduce((total, cycle) => total + cycle.totalTokens, 0);

  const onCellKeyDown = (event: KeyboardEvent<HTMLButtonElement>, rowIndex: number, columnIndex: number) => {
    let nextRow = rowIndex;
    let nextColumn = columnIndex;
    if (event.key === "ArrowLeft") nextColumn = Math.max(0, columnIndex - 1);
    else if (event.key === "ArrowRight") nextColumn = Math.min(11, columnIndex + 1);
    else if (event.key === "ArrowUp") nextRow = Math.max(0, rowIndex - 1);
    else if (event.key === "ArrowDown") nextRow = Math.min(6, rowIndex + 1);
    else if (event.key === "Home") nextColumn = 0;
    else if (event.key === "End") nextColumn = 11;
    else return;
    event.preventDefault();
    cellRefs.current[nextRow * 12 + nextColumn]?.focus();
  };

  return (
    <section className="token-heatmap" aria-label="Token 热力图">
      <header className="data-card__heading">
        <div><span>每列一个额度周期</span><small>旧 → 新</small></div>
        <div><span>十二周期合计</span><strong>{number.format(aggregate)}</strong></div>
      </header>
      <div
        className="heatmap__tooltip-status"
        data-testid="heatmap-tooltip-status"
        data-layout="reserved"
        data-no-drag=""
        aria-live="polite"
        aria-atomic="true"
      >
        {tooltip ? (
          <span id={tooltip.id} role="tooltip">{tooltip.text}</span>
        ) : (
          <span>聚焦或悬停方格查看详情</span>
        )}
      </div>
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
          {Array.from({ length: 7 }, (_, dayIndex) => (
            <div key={dayIndex} className="heatmap__row" role="row" aria-rowindex={dayIndex + 1}>
              {chronological.map(({ cycle, originalIndex }, columnIndex) => {
                const day = cycle.days[dayIndex];
                const level = day.tokens === null ? "empty" : day.tokens === 0 ? "0" : String(Math.max(1, Math.min(4, Math.ceil((day.tokens / maximum) * 4))));
                const text = cellText(day.startAt, dayIndex, day.tokens);
                const id = `${tooltipBaseId}-${dayIndex}-${columnIndex}`;
                return (
                  <button
                    key={day.startAt}
                    ref={(element) => { cellRefs.current[dayIndex * 12 + columnIndex] = element; }}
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
                    onKeyDown={(event) => onCellKeyDown(event, dayIndex, columnIndex)}
                    onFocus={() => setTooltip({ id, text })}
                    onBlur={() => setTooltip(null)}
                    onMouseEnter={() => setTooltip({ id, text })}
                    onMouseLeave={() => setTooltip(null)}
                  />
                );
              })}
            </div>
          ))}
        </div>
      </div>
      <div className="heatmap__cycle-labels" aria-hidden="true">
        <span>最早</span><span className="heatmap__current-label">当前周期</span>
      </div>
      <div className="heatmap__legend">
        <span>Token 强度</span>
        <div aria-label="低到高"><span>低</span>{[0, 1, 2, 3, 4].map((level) => <i key={level} data-level={level} />)}<span>高</span></div>
      </div>
    </section>
  );
}
