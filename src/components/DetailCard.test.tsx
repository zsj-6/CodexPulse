import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { TokenHistoryState } from "../hooks/useTokenHistory";
import type { UsageSnapshot } from "../model/usage";
import { DetailCard } from "./DetailCard";

const usage: UsageSnapshot = {
  windows: [
    { id: "weekly", usedPercent: 18, remainingPercent: 82, windowMinutes: 10_080, resetsAt: 1_800_000_000 },
  ],
  tokens: { inputTokens: 800, cachedInputTokens: 200, outputTokens: 180, reasoningOutputTokens: 20, totalTokens: 1_200 },
  observedAt: 1_799_999_000,
  stale: false,
};

const history: TokenHistoryState = {
  status: "ready",
  refreshing: false,
  snapshot: {
    todayTokens: 3_400,
    observedAt: 1_799_999_000,
    partial: false,
    cycles: Array.from({ length: 12 }, (_, cycleIndex) => {
      const endAt = 1_800_000_000 - cycleIndex * 7 * 86_400;
      const startAt = endAt - 7 * 86_400;
      return {
        startAt,
        endAt,
        totalTokens: 700 - cycleIndex,
        days: Array.from({ length: 7 }, (_, dayIndex) => ({
          startAt: startAt + dayIndex * 86_400,
          tokens: dayIndex < 4 || cycleIndex > 0 ? dayIndex * 100 : null,
        })),
      };
    }),
  },
};

describe("DetailCard", () => {
  afterEach(cleanup);
  it("renders the approved tabs and overview totals side by side", () => {
    render(<DetailCard snapshot={usage} history={history} />);

    expect(screen.getAllByRole("tab").map((tab) => tab.textContent)).toEqual([
      "概览",
      "本周趋势",
      "热力图",
    ]);
    expect(screen.getByRole("tab", { name: "概览" })).toHaveAttribute("aria-selected", "true");
    expect(screen.getByText("当前会话 Token").parentElement).toHaveTextContent("1,200");
    expect(screen.getByText("今日消耗 Token").parentElement).toHaveTextContent("3,400");
  });

  it("supports Arrow, Home, and End navigation with roving tab focus", () => {
    const onViewChange = vi.fn();
    render(<DetailCard snapshot={usage} history={history} onViewChange={onViewChange} />);
    const overview = screen.getByRole("tab", { name: "概览" });
    overview.focus();

    fireEvent.keyDown(overview, { key: "ArrowRight" });
    expect(screen.getByRole("tab", { name: "本周趋势" })).toHaveFocus();
    expect(screen.getByRole("tab", { name: "本周趋势" })).toHaveAttribute("aria-selected", "true");

    fireEvent.keyDown(screen.getByRole("tab", { name: "本周趋势" }), { key: "End" });
    expect(screen.getByRole("tab", { name: "热力图" })).toHaveFocus();

    fireEvent.keyDown(screen.getByRole("tab", { name: "热力图" }), { key: "Home" });
    expect(overview).toHaveFocus();
    expect(onViewChange).toHaveBeenCalledWith("overview");
  });

  it("returns to session-only overview when the weekly allowance disappears", () => {
    const { rerender } = render(<DetailCard snapshot={usage} history={history} />);
    fireEvent.click(screen.getByRole("tab", { name: "本周趋势" }));
    expect(screen.getByRole("tabpanel", { name: "本周趋势" })).toBeInTheDocument();

    rerender(<DetailCard snapshot={{ ...usage, windows: [] }} history={history} />);

    expect(screen.getAllByRole("tab")).toHaveLength(1);
    expect(screen.getByRole("tab", { name: "概览" })).toHaveAttribute("aria-selected", "true");
    expect(screen.getByText("当前会话 Token")).toBeInTheDocument();
    expect(screen.getByText("暂无每周额度周期，当前仅显示会话 Token。")).toBeInTheDocument();
  });
});
