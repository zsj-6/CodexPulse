import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import type { TokenCycle } from "../model/history";
import { WeeklyTokenTrend } from "./WeeklyTokenTrend";

const startAt = new Date(2026, 6, 13).getTime() / 1_000;
const cycle: TokenCycle = {
  startAt,
  endAt: startAt + 7 * 86_400,
  totalTokens: 6_000,
  days: [1_000, 2_000, 3_000, 0, null, null, null].map((tokens, index) => ({
    startAt: startAt + index * 86_400,
    tokens,
  })),
};

describe("WeeklyTokenTrend", () => {
  afterEach(cleanup);
  it("renders exactly seven active-cycle points with an accessible text equivalent", () => {
    render(<WeeklyTokenTrend cycle={cycle} />);
    const list = screen.getByRole("list", { name: "本周期每日 Token" });
    expect(within(list).getAllByRole("listitem")).toHaveLength(7);
    expect(screen.getByText("周期累计").parentElement).toHaveTextContent("6,000");
    expect(screen.getByTestId("weekly-trend-svg")).toHaveAttribute("aria-hidden", "true");
  });

  it("keeps future days empty instead of presenting them as zero", () => {
    render(<WeeklyTokenTrend cycle={cycle} />);
    expect(screen.getAllByText("尚未到达")).toHaveLength(3);
    expect(screen.getByText("第 4 天：0 Token")).toBeInTheDocument();
    expect(screen.queryByText("第 5 天：0 Token")).not.toBeInTheDocument();
    expect(screen.getByTestId("weekly-trend-svg").querySelectorAll("circle")).toHaveLength(4);
  });
});
