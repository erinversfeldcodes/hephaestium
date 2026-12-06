import { describe, expect, it } from "vitest";
import { healthPath, parseRoute, runPath, spendPath, ticketPath } from "./route";

describe("the dashboard's routes", () => {
  it("knows each page by its address", () => {
    expect(parseRoute("/", "")).toEqual({ page: "board" });
    expect(parseRoute("/tickets/erinversfeldcodes/gazebolang/12", "")).toEqual({
      page: "ticket",
      repository: "erinversfeldcodes/gazebolang",
      number: 12,
    });
    expect(parseRoute("/board", "")).toEqual({ page: "board" });
    expect(parseRoute("/queue", "")).toEqual({ page: "queue" });
    expect(parseRoute("/runs/0d7a1c3e-6f2b", "")).toEqual({ page: "run", id: "0d7a1c3e-6f2b" });
    expect(parseRoute("/spend", "")).toEqual({ page: "spend", repository: null });
    expect(parseRoute("/spend", "?repository=erinversfeldcodes/gazebolang")).toEqual({
      page: "spend",
      repository: "erinversfeldcodes/gazebolang",
    });
  });

  it("does not take an address that is no page for one", () => {
    for (const path of ["/nope", "/board/x", "/queue/x", "/runs", "/runs/a/b", "/runs/a b", "/tickets", "/tickets/a/b", "/tickets/a/b/x", "/tickets/a/b/0", "/tickets/a/b/1/2"]) {
      expect(parseRoute(path, "")).toEqual({ page: "not-found" });
    }
  });

  it("writes the addresses it reads", () => {
    expect(ticketPath("o/r", 7)).toBe("/tickets/o/r/7");
    expect(parseRoute(ticketPath("o/r", 7), "")).toEqual({ page: "ticket", repository: "o/r", number: 7 });
    expect(runPath("w-1")).toBe("/runs/w-1");
    expect(spendPath("o/r")).toBe("/spend?repository=o%2Fr");
    expect(parseRoute("/spend", new URL(`http://x${spendPath("o/r")}`).search)).toEqual({ page: "spend", repository: "o/r" });
    expect(spendPath(null)).toBe("/spend");
  });
});

describe("the address of the health page", () => {
  it("names its window, and reads back what it names", () => {
    expect(healthPath(null)).toBe("/health");
    for (const days of [7, 14, 28, 90]) {
      const [path, search] = healthPath(days).split("?");
      expect(parseRoute(path!, `?${search}`)).toEqual({ page: "health", days });
    }
  });
});
