import { describe, expect, it } from "vitest";
import { ago, amount, amounts, oneDecimal, percent, span, unsnake, usd } from "./format";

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

describe("the figures every page writes the same way", () => {
  it("writes dollars to the cent and a figure to a decimal", () => {
    expect([usd(0), usd(1.5), usd(1234.567)]).toEqual(["$0.00", "$1.50", "$1234.57"]);
    expect([oneDecimal(1.25), oneDecimal(2)]).toEqual(["1.3", "2.0"]);
  });

  it("writes a share as a whole percent, the half going up, and with decimals when asked", () => {
    expect([0, 0.125, 0.8, 0.857, 1].map((share) => percent(share))).toEqual(["0%", "13%", "80%", "86%", "100%"]);
    expect(percent(0.2575, 1)).toBe("25.8%");
    // A budget that was overspent has a share below nothing.
    expect(percent(-0.4)).toBe("-40%");
  });

  it("writes a length of time in the unit that reads best", () => {
    expect([span(12.4), span(90), span(5400)]).toEqual(["12 s", "1.5 min", "1.5 hours"]);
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
