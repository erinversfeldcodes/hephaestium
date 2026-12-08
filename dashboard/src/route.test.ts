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

  it("does not take a ticket address whose repository is not one owner and name", () => {
    for (const path of ["/tickets/-a/b/1", "/tickets/a_b/c/1", "/tickets/a/../1", "/tickets/a/b.git/1", "/tickets/a/b%20c/1"]) {
      expect(parseRoute(path, ""), path).toEqual({ page: "not-found" });
    }
    expect(parseRoute("/tickets/octocat/Hello-World/1", "")).toEqual({
      page: "ticket",
      repository: "octocat/Hello-World",
      number: 1,
    });
  });

  it("starts from every repository when the address names one that is not owner/name", () => {
    for (const asked of ["a/b/c", "-a/b", "a b/c", "nope", ""]) {
      const search = `?repository=${encodeURIComponent(asked)}`;
      expect(parseRoute("/spend", search), asked).toEqual({ page: "spend", repository: null });
      expect(parseRoute("/labelling", search), asked).toEqual({ page: "labelling", repository: null });
    }
    expect(parseRoute("/labelling", "?repository=o/r")).toEqual({ page: "labelling", repository: "o/r" });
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
