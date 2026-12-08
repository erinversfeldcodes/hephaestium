import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { ApiError } from "./api";

export type Remote<T> =
  | { readonly kind: "loading" }
  | { readonly kind: "loaded"; readonly value: T }
  | { readonly kind: "failed"; readonly error: unknown };

const same = (a: readonly unknown[], b: readonly unknown[]) =>
  a.length === b.length && a.every((value, i) => Object.is(value, b[i]));

/** Runs a read when the page opens and again when what it depends on changes. */
export function useRemote<T>(load: () => Promise<T>, dependencies: readonly unknown[]): Remote<T> {
  return useReloadable(load, dependencies)[0];
}

/**
 * `useRemote`, and a way to read again after something was done on the page. A read again keeps
 * what was shown until the new value arrives, so a list that was acted on is not taken away and
 * brought back, which would drop the keyboard's place in it. A change of what it depends on shows
 * waiting, since what was shown then belongs to something else. A read again that fails shows
 * the failure, unless `keepOnFailure` says what was shown stays: a page that is followed live is
 * better left as it was than replaced by an error because one read missed.
 */
export function useReloadable<T>(
  load: () => Promise<T>,
  dependencies: readonly unknown[],
  options: { readonly keepOnFailure?: boolean } = {},
): readonly [Remote<T>, () => void] {
  const [state, setState] = useState<Remote<T>>({ kind: "loading" });
  const [again, setAgain] = useState(0);
  const last = useRef<readonly unknown[] | null>(null);

  useEffect(() => {
    let current = true;
    if (last.current === null || !same(last.current, dependencies)) {
      setState({ kind: "loading" });
    }
    last.current = dependencies;
    load().then(
      (value) => {
        if (current) setState({ kind: "loaded", value });
      },
      (error: unknown) => {
        if (!current) return;
        setState((shown) => (options.keepOnFailure === true && shown.kind === "loaded" ? shown : { kind: "failed", error }));
      },
    );
    return () => {
      current = false;
    };
  }, [...dependencies, again]);

  return [state, useCallback(() => setAgain((n) => n + 1), [])];
}

/** What a read looks like while it is not yet a value: waiting, failed (in `failure`'s words), or signed out. */
export function Shown<T>({
  state,
  failure = "This page could not be read from the control plane.",
  children,
}: {
  readonly state: Remote<T>;
  readonly failure?: string;
  readonly children: (value: T) => ReactNode;
}) {
  if (state.kind === "loading") return <p>Loading</p>;
  if (state.kind === "loaded") return <>{children(state.value)}</>;
  if (state.error instanceof ApiError && state.error.status === 401) {
    return (
      <p>
        Your session has ended. <a href="/auth/login">Sign in with GitHub</a>
      </p>
    );
  }
  return <p role="alert">{failure}</p>;
}
