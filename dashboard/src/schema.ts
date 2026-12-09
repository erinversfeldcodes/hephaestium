// What the control plane sends is described once, as a value: for each field its name on the wire and how
// it is read. The type a page uses, the parser that checks what arrives, and the wire names the browser
// tests write the same answers under, are all taken from that value, so a field cannot be added to one
// and forgotten in another. A body that is not the shape described is an error, never a half-built value.

export class ApiError extends Error {
  readonly status: number;

  constructor(status: number, message: string) {
    super(message);
    this.name = "ApiError";
    this.status = status;
  }
}

export function shapeError(): ApiError {
  return new ApiError(200, "an answer is not in the shape the API promises");
}

export type Fields = Readonly<Record<string, unknown>>;

export function fields(value: unknown): Fields {
  if (typeof value === "object" && value !== null && !Array.isArray(value)) {
    return value as Fields;
  }
  throw shapeError();
}

export function list(value: unknown): readonly unknown[] {
  if (Array.isArray(value)) return value as readonly unknown[];
  throw shapeError();
}

export function text(value: unknown): string {
  if (typeof value === "string") return value;
  throw shapeError();
}

export function count(value: unknown): number {
  if (typeof value === "number" && Number.isFinite(value)) return value;
  throw shapeError();
}

export function flag(value: unknown): boolean {
  if (typeof value === "boolean") return value;
  throw shapeError();
}

/**
 * A web address the page may link to, or null. A string is not enough: a `javascript:` or `data:`
 * address in an `href` runs when it is followed, so only an http or https one is kept.
 */
export function webUrl(value: unknown): string | null {
  if (typeof value !== "string") return null;
  try {
    const { protocol } = new URL(value);
    return protocol === "http:" || protocol === "https:" ? value : null;
  } catch {
    return null;
  }
}

export function maybeText(value: unknown): string | null {
  return value === null || value === undefined ? null : text(value);
}

export function maybeNumber(value: unknown): number | null {
  return value === null || value === undefined ? null : count(value);
}

export function oneOf<T extends string>(value: unknown, allowed: readonly T[]): T {
  const word = text(value);
  const found = allowed.find((known) => known === word);
  if (found === undefined) throw shapeError();
  return found;
}

export function maybeOneOf<T extends string>(value: unknown, allowed: readonly T[]): T | null {
  return value === null || value === undefined ? null : oneOf(value, allowed);
}

export function maybeFields(value: unknown): Fields | null {
  return value === null || value === undefined ? null : fields(value);
}

/** What was spent, each unit on its own: dollars and tokens are never added to each other. */
export type Totals = Readonly<Record<string, number>>;

export function totals(value: unknown): Totals {
  const entries = Object.entries(fields(value)).map(([unit, amount]) => [unit, count(amount)] as const);
  return Object.fromEntries(entries);
}

export function totalsByName(value: unknown): Readonly<Record<string, Totals>> {
  return Object.fromEntries(Object.entries(fields(value)).map(([name, spent]) => [name, totals(spent)] as const));
}

/** The `error` an answer carries as text, or null where it carries none or is not an object. */
export function errorOf(body: unknown): string | null {
  const error = typeof body === "object" && body !== null ? (body as Fields)["error"] : undefined;
  return typeof error === "string" ? error : null;
}

/** A value read from the wire, and the same value written back as the wire has it. */
export interface Schema<T> {
  readonly read: (value: unknown) => T;
  readonly write: (value: T) => unknown;
}

/** The type a schema reads. */
// eslint-disable-next-line @typescript-eslint/no-explicit-any
export type Type<S extends Schema<any>> = ReturnType<S["read"]>;

/**
 * One field of an object: the name it has on the wire (a path of names where it lies inside another
 * object), how it is read from the object that holds it, and how it is written back. An `optional`
 * field is left out of what is read when the wire has no such name, which is not the same as null.
 */
export interface Field<T, Optional extends boolean = false> {
  readonly path: readonly string[];
  readonly optional: Optional;
  readonly read: (row: Fields) => T;
  readonly write: (value: T) => unknown;
}

// A field's value is read as the field says, so the shape of a field is its value; `any` is how a set of
// fields of different values is one set, and what comes out of it is typed again by `Infer`.
// eslint-disable-next-line @typescript-eslint/no-explicit-any
type AnyField = Field<any, boolean>;
export type Shape = Readonly<Record<string, AnyField>>;

type ValueOf<F> = F extends Field<infer T, boolean> ? T : never;
type Flatten<T> = { readonly [K in keyof T]: T[K] };

/** The type an object schema describes: each field's value, an optional field optional. */
export type Infer<S extends Shape> = Flatten<
  { readonly [K in keyof S as S[K] extends { readonly optional: true } ? never : K]: ValueOf<S[K]> } & {
    readonly [K in keyof S as S[K] extends { readonly optional: true } ? K : never]?: ValueOf<S[K]>;
  }
>;

export interface ObjectSchema<S extends Shape> extends Schema<Infer<S>> {
  /** An object is written as an object. */
  readonly write: (value: Infer<S>) => Record<string, unknown>;
  readonly shape: S;
  /** Each field's name on the wire (`a.b` where it lies inside `a`), which the browser tests write the answers under. */
  readonly names: { readonly [K in keyof S]: string };
}

function digFrom(row: Fields, path: readonly string[]): unknown {
  let at: unknown = row;
  for (const step of path) at = fields(at)[step];
  return at;
}

/**
 * Puts a value at a path. Two fields may share the start of a path, so an object already there is added
 * to and not replaced; where one of them is null and the other is not, what is not null is kept.
 */
function putAt(target: Record<string, unknown>, path: readonly string[], value: unknown): void {
  let at = target;
  for (const step of path.slice(0, -1)) {
    const next = at[step];
    at = typeof next === "object" && next !== null ? (next as Record<string, unknown>) : ((at[step] = {}) as Record<string, unknown>);
  }
  const last = path[path.length - 1]!;
  const there = at[last];
  if (typeof there === "object" && there !== null && typeof value === "object" && value !== null) Object.assign(there, value);
  else if (there === undefined || value !== null) at[last] = value;
}

/** An object of these fields. */
export function object<S extends Shape>(shape: S): ObjectSchema<S> {
  const entries = Object.entries(shape);
  return {
    shape,
    names: Object.fromEntries(entries.map(([key, field]) => [key, field.path.join(".")])) as { readonly [K in keyof S]: string },
    read(value) {
      const row = fields(value);
      const read: Record<string, unknown> = {};
      for (const [key, field] of entries) {
        if (field.optional && digFrom(row, field.path) === undefined) continue;
        read[key] = field.read(row);
      }
      return read as Infer<S>;
    },
    write(value) {
      const own = value as Record<string, unknown>;
      const written: Record<string, unknown> = {};
      for (const [key, field] of entries) {
        if (own[key] === undefined && field.optional) continue;
        putAt(written, field.path, field.write(own[key]));
      }
      return written;
    },
  };
}

const same = <T>(value: T): unknown => value;
const at = (wire: string | readonly string[]): readonly string[] => (typeof wire === "string" ? [wire] : wire);

/** A field read by `read` from what the wire has under `wire`, and written back by `write`. */
export function field<T>(wire: string | readonly string[], read: (value: unknown) => T, write: (value: T) => unknown = same): Field<T> {
  const path = at(wire);
  return { path, optional: false, read: (row) => read(digFrom(row, path)), write };
}

/** A field that is there only where the wire has it. */
export function optional<T>(inner: Field<T>): Field<T, true> {
  return { ...inner, optional: true };
}

export const str = (wire: string | readonly string[]): Field<string> => field(wire, text);
export const num = (wire: string | readonly string[]): Field<number> => field(wire, count);
export const maybeStr = (wire: string | readonly string[]): Field<string | null> => field(wire, maybeText);
export const maybeNum = (wire: string | readonly string[]): Field<number | null> => field(wire, maybeNumber);
/** A flag that must be a boolean. */
export const bool = (wire: string | readonly string[]): Field<boolean> => field(wire, flag);
/** A flag that is true only where the wire says true, and false for anything else. */
export const isTrue = (wire: string | readonly string[]): Field<boolean> => field(wire, (value) => value === true);
export const word = <T extends string>(wire: string | readonly string[], words: readonly T[]): Field<T> => field(wire, (value) => oneOf(value, words));
export const maybeWord = <T extends string>(wire: string | readonly string[], words: readonly T[]): Field<T | null> =>
  field(wire, (value) => maybeOneOf(value, words));
/** A web address that may be missing, kept only where it is an http or https one. */
export const link = (wire: string | readonly string[]): Field<string | null> => field(wire, (value) => webUrl(maybeText(value)));
/** A web address that must be there, kept only where it is an http or https one. */
export const requiredLink = (wire: string | readonly string[]): Field<string | null> => field(wire, (value) => webUrl(text(value)));
export const nested = <T>(wire: string | readonly string[], schema: Schema<T>): Field<T> => field(wire, schema.read, schema.write);
export const maybeNested = <T>(wire: string | readonly string[], schema: Schema<T>): Field<T | null> =>
  field(
    wire,
    (value) => (value === null || value === undefined ? null : schema.read(value)),
    (value) => (value === null ? null : schema.write(value)),
  );
export const many = <T>(wire: string | readonly string[], schema: Schema<T>): Field<readonly T[]> =>
  field<readonly T[]>(
    wire,
    (value) => list(value).map(schema.read),
    (value) => value.map(schema.write),
  );
export const manyText = (wire: string | readonly string[]): Field<readonly string[]> => field<readonly string[]>(wire, (value) => list(value).map(text));
export const manyNum = (wire: string | readonly string[]): Field<readonly number[]> => field<readonly number[]>(wire, (value) => list(value).map(count));
export const spent = (wire: string | readonly string[]): Field<Totals> => field(wire, totals);
export const spentBy = (wire: string | readonly string[]): Field<Readonly<Record<string, Totals>>> => field(wire, totalsByName);

/** What `variants` needs of an object: its fields, and how it is read and written. */
interface Described {
  readonly shape: Shape;
  readonly read: (value: unknown) => unknown;
  readonly write: (value: never) => unknown;
}

/** A tagged kind of object: each tag has the fields of its own, and the tag is kept under `wire` on the wire. */
export function variants<V extends Readonly<Record<string, Described>>>(
  wire: string,
  byTag: V,
): Schema<{ readonly [K in keyof V & string]: Flatten<{ readonly kind: K } & Infer<V[K]["shape"]>> }[keyof V & string]> {
  const tags = Object.keys(byTag);
  type Out = { readonly [K in keyof V & string]: Flatten<{ readonly kind: K } & Infer<V[K]["shape"]>> }[keyof V & string];
  const of = (tag: string): Described => byTag[tag]!;
  return {
    read(value) {
      const row = fields(value);
      const tag = oneOf(row[wire], tags);
      return { kind: tag, ...(of(tag).read(row) as object) } as Out;
    },
    write(value) {
      const { kind, ...rest } = value as unknown as { kind: string } & Record<string, unknown>;
      return { [wire]: kind, ...(of(kind).write(rest as never) as object) };
    },
  };
}

/**
 * An object that says whether it is known: `{known: false}` alone where it is not, and `known: true` with
 * these fields where it is. What was not recorded is never filled in from what is set today.
 */
export function whenKnown<S extends Shape>(shape: S): Schema<{ readonly known: false } | Flatten<{ readonly known: true } & Infer<S>>> {
  const inner = object(shape);
  type Out = { readonly known: false } | Flatten<{ readonly known: true } & Infer<S>>;
  return {
    read(value) {
      const row = fields(value);
      return (row["known"] === true ? { known: true, ...(inner.read(row) as object) } : { known: false }) as Out;
    },
    write(value) {
      const { known, ...rest } = value as { known: boolean } & Record<string, unknown>;
      return known ? { known: true, ...(inner.write(rest as Infer<S>) as object) } : { known: false };
    },
  };
}
