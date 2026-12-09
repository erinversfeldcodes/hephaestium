import { describe, expect, it } from "vitest";
import { isActive, runWord } from "./runwords";

const runWords = ["queued", "running", "finished", "failed", "cancelled"];

describe("the words for a run", () => {
  it.each([
    ["queued", "queued"],
    ["limited", "queued"],
    ["preparing", "running"],
    ["running", "running"],
    ["gating", "running"],
    ["pushed", "running"],
    ["opening", "running"],
    ["completed", "finished"],
    ["succeeded", "finished"],
    ["done", "finished"],
    ["blocked", "finished"],
    ["failed", "failed"],
    ["timed_out", "failed"],
    ["cancelled", "cancelled"],
  ])("calls the state %s %s", (state, word) => {
    expect(runWord(state).word).toBe(word);
  });

  it("uses no word of the ticket's: a run is never waiting, stopped, done or shipped", () => {
    for (const state of ["queued", "limited", "preparing", "running", "gating", "pushed", "opening", "completed", "blocked", "failed", "timed_out", "cancelled"]) {
      expect(runWords).toContain(runWord(state).word);
    }
  });

  it("keeps what a timed-out run was in its meaning, and shows a state it does not know as it is", () => {
    expect(runWord("timed_out").meaning).toMatch(/longer than it was allowed/);
    expect(runWord("odd_state").word).toBe("odd state");
  });

  it("counts a run as going on only while an agent works", () => {
    expect(isActive("running")).toBe(true);
    expect(isActive("queued")).toBe(false);
    expect(isActive("failed")).toBe(false);
  });
});
