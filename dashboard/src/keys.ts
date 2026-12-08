/**
 * Each of a list's items with a key made from what the item is and not from where it stands: the same
 * name met again is told by how many times it was met before, so that two requirements with the same
 * words still have keys of their own. A list that gains or loses an item at its start then keeps the
 * state (an opened `details`, a focus) of the items it still has.
 */
export function keyed<T>(items: readonly T[], nameOf: (item: T) => string): readonly (readonly [string, T])[] {
  const met = new Map<string, number>();
  return items.map((item) => {
    const name = nameOf(item);
    const before = met.get(name) ?? 0;
    met.set(name, before + 1);
    return [before === 0 ? name : `${name}#${before + 1}`, item] as const;
  });
}
