import { describe, expect, it } from "vitest";
import type { RunEvent } from "./stream";
import { describe as line } from "./transcript";

const event = (kind: string, body: Record<string, unknown>): RunEvent => ({ sequence: 1, time: "2026-12-01T10:00:00Z", kind, body });

describe("a line of a run's transcript", () => {
  it("names the model that answered", () => {
    expect(line(event("modelAnswered", { model: "claude-sonnet-5-5" }))).toBe("Answered by claude-sonnet-5-5");
  });

  it("says so when the model is not named", () => {
    expect(line(event("modelAnswered", {}))).toBe("Answered by a model it did not name");
  });
});
