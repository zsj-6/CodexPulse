import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { UsageSnapshot } from "../model/usage";
import { useUsageSnapshot } from "../hooks/useUsageSnapshot";
import App from "./App";

vi.mock("../hooks/useUsageSnapshot", () => ({ useUsageSnapshot: vi.fn() }));
const mockUseUsageSnapshot = vi.mocked(useUsageSnapshot);

const DUAL_WINDOW_SNAPSHOT: UsageSnapshot = {
  windows: [
    { id: "primary", usedPercent: 25, remainingPercent: 75, windowMinutes: 300, resetsAt: 1_900_000_000 },
    { id: "secondary", usedPercent: 80, remainingPercent: 20, windowMinutes: 10_080, resetsAt: 1_900_100_000 },
  ],
  tokens: { inputTokens: 1_200, cachedInputTokens: 400, outputTokens: 300, reasoningOutputTokens: 100, totalTokens: 2_000 },
  observedAt: 1_900_000_000,
  stale: false,
};

describe("App", () => {
  beforeEach(() => mockUseUsageSnapshot.mockReset());
  afterEach(cleanup);

  it("shows the constrained window in the capsule and all windows when expanded", async () => {
    mockUseUsageSnapshot.mockReturnValue(DUAL_WINDOW_SNAPSHOT);
    render(<App />);
    expect(screen.getByTestId("capsule-window")).toHaveTextContent("20%");
    expect(screen.getByTestId("capsule-window")).toHaveTextContent("7天");
    await userEvent.click(screen.getByRole("button", { name: "展开额度详情" }));
    expect(screen.getAllByTestId("allowance-window")).toHaveLength(2);
    expect(screen.getByText("2,000")).toBeInTheDocument();
  });

  it("breaks equally constrained windows by the earliest reset time", () => {
    mockUseUsageSnapshot.mockReturnValue({
      ...DUAL_WINDOW_SNAPSHOT,
      windows: [
        { ...DUAL_WINDOW_SNAPSHOT.windows[0], remainingPercent: 20 },
        { ...DUAL_WINDOW_SNAPSHOT.windows[1], remainingPercent: 20 },
      ],
    });
    render(<App />);
    expect(screen.getByTestId("capsule-window")).toHaveTextContent("5h");
  });

  it("labels missing data instead of showing zero", () => {
    mockUseUsageSnapshot.mockReturnValue(null);
    render(<App />);
    expect(screen.getByText("等待 Codex 用量数据")).toBeInTheDocument();
    expect(screen.queryByText("0%")).not.toBeInTheDocument();
  });
});
