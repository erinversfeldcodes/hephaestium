/** Marks a switch over a closed set as exhaustive: a new member that is not handled is a compile error. */
export function assertNever(value: never): never {
  throw new Error(`a value this dashboard does not know: ${String(value)}`);
}
