import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import type { TokenHistoryState } from "../hooks/useTokenHistory";
import { TokenOverview } from "./TokenOverview";

describe("TokenOverview", () => {
  afterEach(cleanup);
  it("labels current-session and local-today totals without implying account history", () => {
    const history: TokenHistoryState = {
      status: "ready",
      refreshing: false,
      snapshot: { todayTokens: 2_468, observedAt: 10, partial: false, cycles: [] },
    };
    render(<TokenOverview sessionTokens={1_234} remainingPercent={82} history={history} />);

    expect(screen.getByText("当前会话 Token").parentElement).toHaveTextContent("1,234");
    expect(screen.getByText("今日消耗 Token").parentElement).toHaveTextContent("2,468");
    expect(screen.getByText("剩余额度").parentElement).toHaveTextContent("82%");
    expect(screen.queryByText(/账户.*总/)).not.toBeInTheDocument();
  });

  it.each([
    [{ status: "loading" } as TokenHistoryState, "今日数据加载中"],
    [{ status: "unavailable", reason: "sessionsUnavailable" } as TokenHistoryState, "今日数据不可用"],
    [{ status: "error", message: "Token 历史记录暂时无法加载，请稍后重试。" } as TokenHistoryState, "今日数据加载失败"],
  ])("shows an honest %s state instead of a zero total", (history, message) => {
    render(<TokenOverview sessionTokens={1_234} remainingPercent={null} history={history} />);
    expect(screen.getByText(message)).toBeInTheDocument();
    expect(screen.queryByText("0")).not.toBeInTheDocument();
  });

  it("marks ready-but-incomplete history as partial", () => {
    const history: TokenHistoryState = {
      status: "ready",
      refreshing: true,
      snapshot: { todayTokens: 0, observedAt: 10, partial: true, cycles: [] },
    };
    render(<TokenOverview sessionTokens={5} remainingPercent={null} history={history} />);
    expect(screen.getByText("历史数据不完整")).toHaveAttribute("role", "status");
    expect(screen.getByText("正在更新")).toBeInTheDocument();
  });
});
