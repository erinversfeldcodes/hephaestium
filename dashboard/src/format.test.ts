import { describe, expect, it } from "vitest";
import { ago, amount, amounts, unsnake } from "./format";

describe("amounts of spend", () => {
  it("writes dollars as money and tokens as a count, each on its own", () => {
    expect(amount("usd", 1.5)).toBe("$1.50");
    expect(amount("tokens", 12345)).toBe("12,345 tokens");
    expect(amount("credits", 3)).toBe("3 credits");
  });

  it("never adds one unit to another, and says so when nothing was spent", () => {
    expect(amounts({ usd: 1.5, tokens: 12345 })).toBe("$1.50 and 12,345 tokens");
    expect(amounts({})).toBe("nothing");
  });
});

describe("how long ago", () => {
  const now = Date.parse("2026-11-24T12:00:00Z");

  it("says it as a person does", () => {
    expect(ago(now - 20_000, now)).toBe("just now");
    expect(ago(now - 40 * 60_000, now)).toBe("40 min ago");
    expect(ago(now - 2 * 3_600_000, now)).toBe("2 h ago");
    expect(ago(now - 30 * 3_600_000, now)).toBe("yesterday");
    expect(ago(now - 3 * 86_400_000, now)).toBe("3 days ago");
  });

  it("says so when the time is not known", () => {
    expect(ago(0, now)).toBe("at an unknown time");
    expect(ago(Number.NaN, now)).toBe("at an unknown time");
  });
});

describe("a snake-case word", () => {
  it("is written as words", () => {
    expect(unsnake("cannot_judge")).toBe("cannot judge");
    expect(unsnake("not_met")).toBe("not met");
    expect(unsnake("met")).toBe("met");
  });
});
