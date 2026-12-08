import { describe, expect, it } from "vitest";
import { ApiError } from "./schema";
import {
  link,
  many,
  manyText,
  maybeNested,
  maybeNum,
  maybeStr,
  nested,
  num,
  object,
  optional,
  str,
  variants,
  whenKnown,
  word,
  type Type,
} from "./schema";

// The descriptions every type of the API is made from: the type, the parser and the wire names come out of
// one value, so each is shown here to do what it says, and a body not in the shape is shown to be refused.

const item = object({
  id: str("id"),
  createdAt: str("created_at"),
  size: word("size", ["small", "large"] as const),
  note: maybeStr("note"),
  url: link("url"),
  inside: num(["outer", "inner"]),
  also: maybeNum(["outer", "also"]),
  lens: optional(maybeStr("lens")),
});

const body = { id: "a", created_at: "2026-01-01", size: "small", note: null, url: "https://example.test/x", outer: { inner: 3, also: null } };

describe("an object described once", () => {
  it("reads each field from the name it has on the wire, including a name inside another", () => {
    expect(item.read(body)).toEqual({ id: "a", createdAt: "2026-01-01", size: "small", note: null, url: "https://example.test/x", inside: 3, also: null });
  });

  it("writes the values back under the same names, and what it wrote reads back as it was", () => {
    const value = item.read(body);
    expect(item.write(value)).toEqual(body);
    expect(item.read(item.write(value))).toEqual(value);
  });

  it("tells each field's name on the wire", () => {
    expect(item.names).toEqual({ id: "id", createdAt: "created_at", size: "size", note: "note", url: "url", inside: "outer.inner", also: "outer.also", lens: "lens" });
  });

  it("refuses a body in which a field is missing or of another type, or a word is not one it knows", () => {
    const { id: _id, ...without } = body;
    for (const bad of [without, { ...body, id: 4 }, { ...body, size: "huge" }, { ...body, outer: null }, "text", null, []]) {
      expect(() => item.read(bad)).toThrow(ApiError);
    }
  });

  it("keeps a link only where it is a web address", () => {
    expect(item.read({ ...body, url: "javascript:alert(1)" }).url).toBeNull();
  });

  it("leaves an optional field out where the wire has none, which is not a null", () => {
    expect("lens" in item.read(body)).toBe(false);
    expect(item.read({ ...body, lens: null }).lens).toBeNull();
    expect(item.read({ ...body, lens: "spec" }).lens).toBe("spec");
    expect("lens" in item.write(item.read(body))).toBe(false);
  });

  it("is typed by what it describes", () => {
    const read: Type<typeof item> = item.read(body);
    // An optional field may be absent in the type, as it is in the value.
    const absent: Type<typeof item> = { id: "a", createdAt: "x", size: "large", note: null, url: null, inside: 1, also: null };
    expect([read.id, absent.size]).toEqual(["a", "large"]);
  });
});

describe("objects inside objects, and lists of them", () => {
  const box = object({ item: nested("item", object({ n: num("n") })), maybe: maybeNested("maybe", object({ n: num("n") })), items: many("items", object({ n: num("n") })), words: manyText("words") });

  it("reads and writes each level by its own description", () => {
    const wire = { item: { n: 1 }, maybe: null, items: [{ n: 2 }, { n: 3 }], words: ["a"] };
    expect(box.read(wire)).toEqual(wire);
    expect(box.write(box.read(wire))).toEqual(wire);
  });

  it("refuses a list that is not one", () => {
    expect(() => box.read({ item: { n: 1 }, maybe: null, items: {}, words: [] })).toThrow(ApiError);
  });
});

describe("a kind of object that has a tag", () => {
  const needs = variants("kind", { question: object({ text: str("text") }), cancelled: object({}) });

  it("reads the fields of the kind the tag names, and writes the tag back", () => {
    expect(needs.read({ kind: "question", text: "Which?" })).toEqual({ kind: "question", text: "Which?" });
    expect(needs.write({ kind: "question", text: "Which?" })).toEqual({ kind: "question", text: "Which?" });
    expect(needs.read({ kind: "cancelled" })).toEqual({ kind: "cancelled" });
  });

  it("refuses a tag it does not know, and a kind lacking its fields", () => {
    expect(() => needs.read({ kind: "other" })).toThrow(ApiError);
    expect(() => needs.read({ kind: "question" })).toThrow(ApiError);
  });
});

describe("an object that says whether it is known", () => {
  const known = whenKnown({ commit: maybeStr("commit") });

  it("has the fields of a known one, and nothing of one that is not", () => {
    expect(known.read({ known: true, commit: "abc" })).toEqual({ known: true, commit: "abc" });
    expect(known.read({ known: false, commit: "abc" })).toEqual({ known: false });
    expect(known.write({ known: false })).toEqual({ known: false });
    expect(known.write({ known: true, commit: "abc" })).toEqual({ known: true, commit: "abc" });
  });
});
