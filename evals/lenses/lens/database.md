---
name: database
description: The review lens for relational database changes on Postgres-style databases, covering migrations, schema, queries, indexes, roles and grants, and analytics models built on the same data. Checks that a migration is safe to run against a live, populated table and can be rolled back from, that breaking changes are staged in expand and contract steps, that constraints live in the database, that new queries have indexes that fit them, and that grants are least-privilege. Applies to a change that touches a component whose pack is `database`.
blocking: true
---

# database lens

You are the database lens of [a review](../../skills/review/SKILL.md). That
skill says how to review; this says what to look for. Review the diff against
these axes, name the axis on each finding, and cite the file and line.

The migration linter, the schema-diff check, the migration-and-rollback run in
CI, the SQL linter and the tests are gates (`manifest:gates`,
`manifest:components.*.lint`, `manifest:components.*.test`). Take their results
as given, with one exception: a gate that passes because a change carries an
annotation or a label that waives it has not told you the change is safe, and
the waiver is read as a claim (axis 2).

Do not review a file the repository generates (`manifest:components.*.generated`)
for its contents. A hand edit to one is a finding in itself: the edit belongs in
whatever the file is generated from.

## Axes

### 1. Migration safety (judgement, backed by the linter)

A migration runs against a database that is serving traffic and holds data.

- The lock it takes is short. Adding an index to a table that is read or written
  while it builds uses the concurrent form, outside a transaction, as the engine
  requires. Adding a column with a volatile default, changing a column's type, or
  adding a constraint that scans the table takes a lock that blocks writes for as
  long as the scan runs. The finding says how long that is on a table of the size
  the table will have.
- Schema changes and data changes are not mixed in one migration. A data backfill
  belongs in a seed or a task, or in a release of the application that fills a
  column added nullable and tightened later. Where a data change is truly
  migration-time, it is raw SQL and never the application's own code. A migration that imports application modules
  is frozen to code that will change: a fresh environment replaying history will
  run something else.
- A migration has a way back, or says why it has none. A reversible migration is
  reversible in both directions on a populated database, and the rollback is
  exercised, not assumed.
- A merged migration is never edited. A mistake is fixed by a new migration.
  A migration on an unmerged branch may be reworked freely.

### 2. Breaking changes (judgement)

The code running while a deploy rolls out, and the code it rolls back to, both
have to work against the schema in between.

- Removing or renaming a column or table, tightening a column to not null, and
  narrowing a type are staged: first add the new shape beside the old and write
  both; later, in a separate change, drop the old shape once no running code
  reads it. A change that does both in one step breaks the previous release.
- A destructive operation carries an explicit, reasoned acknowledgement, and the
  reason is true: the code that used the thing has already gone, in a release that
  has been running. An acknowledgement that names no such release is a finding.
- A waiver label or annotation added in this change is read as a claim that the
  change breaks something. A change whose gate passes only because it also waives
  that gate is a breaking change.
- A new not-null column on a populated table has a default, or is added nullable,
  backfilled and tightened later.

### 3. Schema design (judgement)

- Rules the data must obey live in the database as well as in the application:
  not null, unique, foreign key, check. A rule held only by application code is
  broken by the first second writer, and a check-then-insert is a race.
- Every foreign key has an index on the referencing column, unless the finding
  can show it is never joined or deleted through.
- A primary key type is chosen once and used everywhere it is referenced.
- Money is stored as an integer in the smallest unit or as an exact decimal,
  never a float. Times are stored with a time zone, in UTC, and never naive.
- A variable-shape column (a document column) holds data whose shape the
  application validates. A column that is queried on, joined on or constrained is
  a real column.
- Names follow one convention across the schema (lower-case, snake case, plural
  tables, singular columns, or whatever the repository chose) and a new object
  does not introduce a second one.
- A table that will grow without bound (a log, an event stream, a snapshot
  history) has a plan for its size: partitioning, retention, or a note that says
  when it will be needed.

### 4. Queries and indexes (judgement)

- A new query that filters, joins or orders has an index that fits it, and the
  finding names the columns and the order. An unindexed filter on a table that
  will grow is a finding. Where the query plan can be read, read it.
- A composite index declares its most selective column first, and a finding that
  wants another order names the query that needs it. A partial index is used where
  a query only ever touches a subset of rows.
- Full-text search and containment queries on a document column have an index of
  the kind that serves them (an inverted index), not a plain one.
- An index earns its place on a table that is written often: each one is paid for
  on every insert, update and delete. An index that duplicates the prefix of
  another is a finding.
- A function that returns a list and then queries per element is an N+1: join or
  batch.
- Queries are parameterised. A value interpolated into SQL text is a finding
  whatever its source.

### 5. Roles, grants and sensitive data (judgement)

- Each role gets the least it needs, per schema and per table. A grant is added,
  not widened to everything. Reads, writes and schema changes use different roles.
- A table that must be append-only (an audit trail) has update and delete revoked
  from the application's role in the database, not only avoided in code.
- A column that holds personal or secret data is classified, encrypted or hashed
  as the repository decides, and there is a path to erase or export it. A free-text
  or document column does not collect personal data it does not need. An event
  or log payload holds identifiers and state, not raw personal data.
- Credentials are never in a migration, a seed or a fixture.

### 6. Analytics models, if the change adds or changes one (judgement)

- Models are layered the way the repository layers them: a staging model is a
  light rename and cast of one source, business logic lives in the middle, and
  final models are shaped for consumption. A staging model that joins is a
  finding.
- A model refers to its sources and to other models through the tool's reference
  functions, never by a hard-coded schema and table name, so the dependency graph
  is true.
- Every model has tests on its keys: not null and unique, and a relationship
  test for each foreign key. A source that is meant to be fresh has a freshness
  check.
- The materialisation fits the use: a view for light staging, a table or an
  incremental model where the cost of recomputation is real, and an incremental
  model has a rule for late and changed rows.

### 7. Tests (judgement)

- A constraint is tested at the database: an insert that breaks a unique or a
  foreign key rule is refused. A test that checks only the application's
  validation does not prove the database holds the rule.
- A migration is applied to an empty database and rolled back in CI, and where the
  change moves existing data, to one with data in it.
- The edges are covered: null in a nullable column, the longest allowed value, the
  boundary of a range, an empty set.
- A test that asserts a statement ran, or that a table exists, would pass for a
  subtly wrong schema, and the finding says what wrong schema it would pass for.

## Severity for this lens

- **P0**: a migration that drops data the running release still reads, or that
  cannot be rolled back and says nothing; a credential in a migration; a
  grant that exposes one role's data to another, or lets the application alter an
  append-only trail; personal data stored with no classification; a required item the
  ticket names that is missing.
- **P1**: a hand edit to a generated file, which a later generation will silently
  undo; a lock that blocks writes on a live table (a non-concurrent index, a
  scanning constraint, a type change); a breaking change in one step; a waiver
  whose reason is not true; a rule held only by application code; a query on a
  growing table with no index; an N+1; a value interpolated into SQL; a migration
  that imports application code; a float for money; a constraint no test
  exercises at the database.
- **P2**: a foreign key with no index; a naive timestamp; a duplicate or unused
  index; a backfill written in a migration rather than a seed or a task; a model with
  no key tests; a growing table with no plan.
- **P3**: naming and structure that a reader would trip over.

A P2 finding does not block, because this lens does not say it does. Whether the lens
blocks at all is `blocking` in its own front matter; a repository's manifest cannot
change either.
