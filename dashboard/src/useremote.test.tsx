import { act, renderHook, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { useReloadable, useRemote } from "./useRemote";

/** A read that is answered when the test says, so that the order of answers is the test's. */
function pending<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((yes, no) => {
    resolve = yes;
    reject = no;
  });
  return { promise, resolve, reject };
}

describe("a read the page makes", () => {
  it("shows the answer to the latest question, though an earlier one is answered after it", async () => {
    const reads = new Map([
      ["a", pending<string>()],
      ["b", pending<string>()],
    ]);
    const { result, rerender } = renderHook(({ id }) => useRemote(() => reads.get(id)!.promise, [id]), { initialProps: { id: "a" } });
    rerender({ id: "b" });

    await act(async () => reads.get("b")!.resolve("answer b"));
    await waitFor(() => expect(result.current).toEqual({ kind: "loaded", value: "answer b" }));
    // The slower, earlier question is answered last and must not take the page back.
    await act(async () => reads.get("a")!.resolve("answer a"));
    expect(result.current).toEqual({ kind: "loaded", value: "answer b" });
  });

  it("shows waiting again when what it depends on changes, and keeps what it showed when it is only read again", async () => {
    const { result, rerender } = renderHook(({ id }) => useReloadable(async () => `of ${id}`, [id]), { initialProps: { id: "a" } });
    await waitFor(() => expect(result.current[0]).toEqual({ kind: "loaded", value: "of a" }));

    act(() => result.current[1]());
    expect(result.current[0]).toEqual({ kind: "loaded", value: "of a" });

    rerender({ id: "b" });
    expect(result.current[0]).toEqual({ kind: "loading" });
    await waitFor(() => expect(result.current[0]).toEqual({ kind: "loaded", value: "of b" }));
  });

  it("replaces what it showed with the failure when a read again fails, unless it is told to keep what it had", async () => {
    let fail = false;
    const load = async () => {
      if (fail) throw new Error("down");
      return "first";
    };
    const dropping = renderHook(() => useReloadable(load, []));
    const keeping = renderHook(() => useReloadable(load, [], { keepOnFailure: true }));
    await waitFor(() => expect(keeping.result.current[0]).toEqual({ kind: "loaded", value: "first" }));
    await waitFor(() => expect(dropping.result.current[0]).toEqual({ kind: "loaded", value: "first" }));

    fail = true;
    act(() => {
      dropping.result.current[1]();
      keeping.result.current[1]();
    });
    await waitFor(() => expect(dropping.result.current[0].kind).toBe("failed"));
    expect(keeping.result.current[0]).toEqual({ kind: "loaded", value: "first" });
  });

  it("shows a failure when the first read fails, even when told to keep what it had", async () => {
    const { result } = renderHook(() => useReloadable(async () => Promise.reject(new Error("down")), [], { keepOnFailure: true }));
    await waitFor(() => expect(result.current[0].kind).toBe("failed"));
  });
});
