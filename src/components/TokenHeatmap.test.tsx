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
    const rows = screen.getAllByRole("row");
    expect(rows).toHaveLength(7);
    expect(rows.every((row) => row.querySelectorAll("[role='gridcell']").length === 12)).toBe(true);
    const cells = screen.getAllByRole("gridcell");
    expect(cells).toHaveLength(84);
    expect(cells[0]).toHaveAttribute("aria-colindex", "1");
    expect(cells[0]).toHaveAttribute("aria-rowindex", "1");
    expect(cells[11]).toHaveAttribute("aria-colindex", "12");
    expect(cells[11]).toHaveAttribute("aria-rowindex", "1");
    expect(cells[83]).toHaveAttribute("aria-colindex", "12");
    expect(cells[83]).toHaveAttribute("aria-rowindex", "7");
    expect(cells.every((cell) => cell.tabIndex === 0)).toBe(true);
    expect(cells.every((cell) => cell.hasAttribute("data-no-drag"))).toBe(true);
  });

  it("moves focus through the two-dimensional grid with arrow, Home, and End keys", () => {
    render(<TokenHeatmap snapshot={history()} />);
    const cells = screen.getAllByRole("gridcell");
    const at = (row: number, column: number) => cells.find((candidate) => (
      candidate.getAttribute("aria-rowindex") === String(row)
      && candidate.getAttribute("aria-colindex") === String(column)
    )) as HTMLElement;

    at(4, 6).focus();
    fireEvent.keyDown(at(4, 6), { key: "ArrowRight" });
    expect(at(4, 7)).toHaveFocus();
    fireEvent.keyDown(at(4, 7), { key: "ArrowDown" });
    expect(at(5, 7)).toHaveFocus();
    fireEvent.keyDown(at(5, 7), { key: "Home" });
    expect(at(5, 1)).toHaveFocus();
    fireEvent.keyDown(at(5, 1), { key: "End" });
    expect(at(5, 12)).toHaveFocus();
    fireEvent.keyDown(at(5, 12), { key: "ArrowUp" });
    expect(at(4, 12)).toHaveFocus();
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
    const status = screen.getByTestId("heatmap-tooltip-status");
    const grid = screen.getByRole("grid", { name: "十二周期 Token 热力图" });
    expect(status).toHaveAttribute("data-layout", "reserved");
    expect(status).toHaveTextContent("聚焦或悬停方格查看详情");
    expect(status.compareDocumentPosition(grid) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    const cell = screen.getAllByRole("gridcell")[0];
    fireEvent.focus(cell);
    const focused = screen.getByRole("tooltip");
    expect(focused).toHaveTextContent("周期第 1 天");
    expect(focused).toHaveTextContent("0 Token");
    fireEvent.blur(cell);
    expect(screen.queryByRole("tooltip")).not.toBeInTheDocument();
    expect(status).toHaveTextContent("聚焦或悬停方格查看详情");
    fireEvent.mouseEnter(cell);
    expect(screen.getByRole("tooltip")).toBeInTheDocument();
  });
});
