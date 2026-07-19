import { describe, expect, it } from "vitest";

describe("test baseline", () => {
  it("runs in jsdom", () => {
    expect(document.createElement("div").tagName).toBe("DIV");
  });
});
