import { useState } from "react";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { TokenHistoryState } from "../hooks/useTokenHistory";
import type { UsageSnapshot } from "../model/usage";
import { DetailCard } from "./DetailCard";
import type { DetailView } from "./DetailCard";

const usage: UsageSnapshot = {
  windows: [
    { id: "weekly", usedPercent: 18, remainingPercent: 82, windowMinutes: 10_080, resetsAt: 1_800_000_000 },
  ],
  tokens: { inputTokens: 800, cachedInputTokens: 200, outputTokens: 180, reasoningOutputTokens: 20, totalTokens: 1_200 },
  observedAt: 1_799_999_000,
  stale: false,
};

const shortWindowOnlyUsage: UsageSnapshot = {
  ...usage,
  windows: [
    { id: "short", usedPercent: 25, remainingPercent: 75, windowMinutes: 300, resetsAt: 1_800_000_000 },
  ],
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

function ControlledDetail({ snapshot = usage, initialView = "overview" }: { snapshot?: UsageSnapshot; initialView?: DetailView }) {
  const [view, setView] = useState<DetailView>(initialView);
  return <DetailCard snapshot={snapshot} history={history} view={view} onViewChange={setView} />;
}

describe("DetailCard", () => {
  afterEach(cleanup);
  it("renders the approved tabs and overview totals side by side", () => {
    render(<ControlledDetail />);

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
    render(<ControlledDetail />);
    const overview = screen.getByRole("tab", { name: "概览" });
    overview.focus();

    fireEvent.keyDown(overview, { key: "ArrowRight" });
    expect(screen.getByRole("tab", { name: "本周趋势" })).toHaveFocus();
    expect(screen.getByRole("tab", { name: "本周趋势" })).toHaveAttribute("aria-selected", "true");

    fireEvent.keyDown(screen.getByRole("tab", { name: "本周趋势" }), { key: "End" });
    expect(screen.getByRole("tab", { name: "热力图" })).toHaveFocus();

    fireEvent.keyDown(screen.getByRole("tab", { name: "热力图" }), { key: "Home" });
    expect(overview).toHaveFocus();
  });

  it("keeps one stable panel target for every tab", () => {
    render(<ControlledDetail />);
    const tabs = screen.getAllByRole("tab");
    expect(tabs.every((tab) => tab.getAttribute("aria-controls") === "detail-panel")).toBe(true);
    expect(document.querySelectorAll("#detail-panel")).toHaveLength(1);
  });

  it("requests parent view changes without owning a second selected state", () => {
    const onViewChange = vi.fn();
    const { rerender } = render(
      <DetailCard snapshot={usage} history={history} view="overview" onViewChange={onViewChange} />,
    );

    fireEvent.click(screen.getByRole("tab", { name: "本周趋势" }));
    expect(onViewChange).toHaveBeenCalledWith("trend");
    expect(screen.getByRole("tab", { name: "概览" })).toHaveAttribute("aria-selected", "true");

    rerender(<DetailCard snapshot={usage} history={history} view="trend" onViewChange={onViewChange} />);
    expect(screen.getByRole("tabpanel", { name: "本周趋势" })).toHaveAttribute("id", "detail-panel");
  });

  it("requests a parent return to session-only overview when the weekly allowance disappears", () => {
    const onViewChange = vi.fn();
    render(
      <DetailCard
        snapshot={{ ...usage, windows: [] }}
        history={history}
        view="trend"
        onViewChange={onViewChange}
      />,
    );

    expect(onViewChange).toHaveBeenCalledWith("overview");
    expect(screen.getByRole("tab", { name: "概览" })).toHaveAttribute("aria-selected", "true");
    expect(screen.getByText("当前会话 Token")).toBeInTheDocument();
    expect(screen.queryByText("今日消耗 Token")).not.toBeInTheDocument();
    expect(screen.getByText("暂无每周额度周期，当前仅显示会话 Token。")).toBeInTheDocument();
  });

  it("hides every allowance and history value when only a short window remains", () => {
    render(<ControlledDetail snapshot={shortWindowOnlyUsage} />);

    expect(screen.queryAllByTestId("allowance-window")).toHaveLength(0);
    expect(screen.queryByText("今日消耗 Token")).not.toBeInTheDocument();
    expect(screen.getByText("当前会话 Token").parentElement).toHaveTextContent("1,200");
    expect(screen.getByText("暂无每周额度周期，当前仅显示会话 Token。")).toBeInTheDocument();
  });

  it("restores focus to overview when the keyboard-focused active tab disappears", () => {
    const { rerender } = render(<ControlledDetail snapshot={usage} initialView="trend" />);
    const trendTab = screen.getAllByRole("tab")[1];
    trendTab.focus();
    expect(trendTab).toHaveFocus();

    rerender(<ControlledDetail snapshot={shortWindowOnlyUsage} initialView="trend" />);

    expect(screen.getAllByRole("tab")).toHaveLength(1);
    expect(screen.getByRole("tab")).toHaveFocus();
  });

  it("does not steal focus when weekly loss happens outside the tablist", () => {
    const { rerender } = render(
      <>
        <button type="button">Outside target</button>
        <ControlledDetail snapshot={usage} initialView="trend" />
      </>,
    );
    const outside = screen.getByRole("button", { name: "Outside target" });
    outside.focus();

    rerender(
      <>
        <button type="button">Outside target</button>
        <ControlledDetail snapshot={shortWindowOnlyUsage} initialView="trend" />
      </>,
    );

    expect(outside).toHaveFocus();
  });
});
