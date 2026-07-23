import type { TokenCycle } from "../model/history";

interface WeeklyTokenTrendProps {
  cycle: TokenCycle;
}

const number = new Intl.NumberFormat();
const date = new Intl.DateTimeFormat(undefined, { month: "numeric", day: "numeric" });

export function WeeklyTokenTrend({ cycle }: WeeklyTokenTrendProps) {
  const values = cycle.days.flatMap((day) => day.tokens === null ? [] : [day.tokens]);
  const maximum = Math.max(1, ...values);
  const points = cycle.days.map((day, index) => ({
    x: 12 + index * 36,
    y: day.tokens === null ? null : 76 - (day.tokens / maximum) * 58,
    day,
    index,
  }));
  const plottedPoints = points.filter((point): point is typeof point & { y: number } => point.y !== null);

  return (
    <section className="weekly-trend" aria-label="本周 Token 趋势">
      <header className="data-card__heading">
        <div>
          <span>{date.format(new Date(cycle.startAt * 1_000))}–{date.format(new Date((cycle.endAt - 1) * 1_000))}</span>
          <small>当前额度周期</small>
        </div>
        <div>
          <span>周期累计</span>
          <strong>{number.format(cycle.totalTokens)}</strong>
        </div>
      </header>
      <svg
        className="weekly-trend__chart"
        data-testid="weekly-trend-svg"
        viewBox="0 0 240 92"
        aria-hidden="true"
      >
        <line x1="12" y1="76" x2="228" y2="76" className="weekly-trend__axis" />
        {plottedPoints.length > 1 ? (
          <polyline
            className="weekly-trend__line"
            points={plottedPoints.map((point) => `${point.x},${point.y}`).join(" ")}
          />
        ) : null}
        {plottedPoints.map((point) => (
          <circle key={point.day.startAt} cx={point.x} cy={point.y} r="3.5" />
        ))}
        {points.map((point) => (
          <text key={`label-${point.day.startAt}`} x={point.x} y="89" textAnchor="middle">D{point.index + 1}</text>
        ))}
      </svg>
      <ol className="sr-only" aria-label="本周期每日 Token">
        {cycle.days.map((day, index) => (
          <li key={day.startAt}>
            {day.tokens === null ? `第 ${index + 1} 天：` : `第 ${index + 1} 天：${number.format(day.tokens)} Token`}
            {day.tokens === null ? <span>尚未到达</span> : null}
          </li>
        ))}
      </ol>
      <p className="weekly-trend__note">未来日期保持为空，不按 0 Token 计算。</p>
    </section>
  );
}
