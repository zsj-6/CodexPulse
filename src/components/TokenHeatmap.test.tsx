import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import type { TokenHistorySnapshot } from "../model/history";
import { TokenHeatmap } from "./TokenHeatmap";

function history(): TokenHistorySnapshot {
  const newestEndAt = new Date(2026, 6, 20).getTime() / 1_000;
  return {
    todayTokens: 99,
    observedAt: newestEndAt - 1,
    partial: false,
    cycles: Array.from({ length: 12 }, (_, cycleIndex) => {
      const endAt = newestEndAt - cycleIndex * 7 * 86_400;
      const startAt = endAt - 7 * 86_400;
      return {
        startAt,
        endAt,
        totalTokens: cycleIndex + 1,
        days: Array.from({ length: 7 }, (_, dayIndex) => ({
          startAt: startAt + dayIndex * 86_400,
          tokens: cycleIndex === 0 && dayIndex > 2 ? null : cycleIndex === 11 && dayIndex === 0 ? 0 : (cycleIndex + 1) * (dayIndex + 1),
        })),
      };
    }),
  };
}

describe("TokenHeatmap", () => {
  afterEach(cleanup);
  it("renders a fixed 12-column by 7-row grid from oldest to newest", () => {
    render(<TokenHeatmap snapshot={history()} />);
    const grid = screen.getByRole("grid", { name: "十二周期 Token 热力图" });
    expect(grid).toHaveAttribute("aria-colcount", "12");
    expect(grid).toHaveAttribute("aria-rowcount", "7");
    const cells = screen.getAllByRole("gridcell");
    expect(cells).toHaveLength(84);
    expect(cells[0]).toHaveAttribute("aria-colindex", "1");
    expect(cells[83]).toHaveAttribute("aria-colindex", "12");
    expect(cells.every((cell) => cell.hasAttribute("data-no-drag"))).toBe(true);
  });

  it("identifies the active cycle with text and treats future null differently from past zero", () => {
    render(<TokenHeatmap snapshot={history()} />);
    expect(screen.getByText("当前周期", { selector: ".heatmap__current-label" })).toBeInTheDocument();
    expect(screen.getAllByRole("gridcell").filter((cell) => cell.getAttribute("aria-current") === "true")).toHaveLength(7);
    expect(screen.getByRole("gridcell", { name: /，0 Token$/ })).toHaveAttribute("data-level", "0");
    expect(screen.getAllByRole("gridcell", { name: /未来，暂无数据/ })).toHaveLength(4);
  });

  it("shows the local date, cycle day, and total in hover and focus tooltips", () => {
    render(<TokenHeatmap snapshot={history()} />);
    const cell = screen.getAllByRole("gridcell")[0];
    fireEvent.focus(cell);
    const focused = screen.getByRole("tooltip");
    expect(focused).toHaveTextContent("周期第 1 天");
    expect(focused).toHaveTextContent("0 Token");
    fireEvent.blur(cell);
    expect(screen.queryByRole("tooltip")).not.toBeInTheDocument();
    fireEvent.mouseEnter(cell);
    expect(screen.getByRole("tooltip")).toBeInTheDocument();
  });
});
