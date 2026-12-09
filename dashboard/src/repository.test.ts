import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { parseRepository } from "./repository";

// The strings every language agrees on, in `cases/repository/`: comments and empty lines are
// skipped and the rest are read exactly as they stand.
function cases(file: string): string[] {
  const text = readFileSync(join(__dirname, "../../cases/repository", file), "utf8");
  const lines = text.split("\n").filter((line) => line !== "" && !line.startsWith("#"));
  expect(lines.length, `${file} lists too few cases to be the shared set`).toBeGreaterThan(10);
  return lines;
}

describe("the repository parser", () => {
  it("takes every accepted string, split at its one slash", () => {
    for (const text of cases("accepted.txt")) {
      const parsed = parseRepository(text);
      expect(parsed, text).not.toBeNull();
      expect(`${parsed?.owner}/${parsed?.name}`).toBe(text);
    }
  });

  it("refuses every rejected string, and the empty one", () => {
    for (const text of ["", ...cases("rejected.txt")]) {
      expect(parseRepository(text), JSON.stringify(text)).toBeNull();
    }
  });
});
