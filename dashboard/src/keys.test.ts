import { describe, expect, it } from "vitest";
import { keyed } from "./keys";

const keysOf = (names: readonly string[]) => keyed(names, (name) => name).map(([key]) => key);

describe("the keys of a list's items", () => {
  it("are the names, where each is met once", () => {
    expect(keysOf(["parses guards", "prints guards"])).toEqual(["parses guards", "prints guards"]);
  });

  it("tell a name met again by how many times it was met, so that no two keys are the same", () => {
    const keys = keysOf(["a", "b", "a", "a"]);
    expect(keys).toEqual(["a", "b", "a#2", "a#3"]);
    expect(new Set(keys).size).toBe(keys.length);
  });

  it("do not change for an item when an item with another name is put before it", () => {
    expect(keysOf(["b", "a"])[1]).toBe(keysOf(["new", "b", "a"])[2]);
  });

  it("keep each item with its key", () => {
    expect(keyed([{ n: "x", v: 1 }, { n: "x", v: 2 }], (item) => item.n)).toEqual([["x", { n: "x", v: 1 }], ["x#2", { n: "x", v: 2 }]]);
  });
});
