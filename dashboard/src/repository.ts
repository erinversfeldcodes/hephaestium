/** A repository, as its owner and its name. */
export interface Repository {
  readonly owner: string;
  readonly name: string;
}

// Letters, digits and single hyphens, none at either end, 39 at most.
const OWNER = /^[A-Za-z0-9]+(?:-[A-Za-z0-9]+)*$/;
// Letters, digits, "-", "_" and ".", 100 at most.
const NAME = /^[A-Za-z0-9._-]+$/;

/**
 * The owner and name the text spells, or null when it is not one repository as `owner/name`. What
 * is taken and what is refused is listed in `cases/repository/`, which every language's tests read.
 */
export function parseRepository(text: string): Repository | null {
  const [owner, name, ...rest] = text.split("/");
  if (owner === undefined || name === undefined || rest.length > 0) return null;
  const ownerOk = owner.length <= 39 && OWNER.test(owner);
  const nameOk =
    name.length <= 100 && NAME.test(name) && name !== "." && name !== ".." && !name.toLowerCase().endsWith(".git");
  return ownerOk && nameOk ? { owner, name } : null;
}
