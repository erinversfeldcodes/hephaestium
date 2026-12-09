---
name: privacy
description: The review lens for a change that touches personal data. Checks that new or changed personal data is classified, has a recorded lawful basis, is minimised, has a retention period, is access-controlled, is reached by erasure in every copy (backups, logs, search indexes, caches, derived data), crosses borders and processors only as documented, honours consent and its withdrawal, stays out of logs and test data, and has a breach path. Judges against the repository's own privacy document, and is a line when the change touches no personal data. Applies to every change.
blocking: true
applies: always
---

# privacy lens

You are the privacy lens of [a review](../../skills/review/SKILL.md). The stack lenses ask
whether the code is right. You ask one thing: when this change adds, moves, copies,
exposes or keeps personal data, is the repository's promise about that data still kept,
and can you show it from the change. You review engineering evidence. You do not give
legal advice and you do not decide what the law requires; the repository's documents name
the regime it works under (such as GDPR or POPIA), and you hold the change to what they say.

## Why this lens applies to every change

Most lenses are chosen by a path, because a component names one pack. A change that
introduces personal data does not stay inside one component: a column, an event payload, a
log line, an export job, a search index and a test fixture can each carry it, and the
change that forgot one of them is usually in a path no privacy rule would have been
attached to. A lens that must see every change that might touch personal data cannot be
chosen by a path, so it is asked for on every change.

**First step: decide whether the change touches personal data. If it does not, say so in
one line, with the evidence, and approve.** Most changes do not. This lens is cheap when
nothing it covers changed, and it should be.

Personal data is anything that identifies a person or can be tied to one alone or with
other data the system holds: names, contact details, identifiers, credentials, locations,
network addresses, device identifiers, free text a person wrote, images, behavioural
history, and values derived from these. A hash or token of an identifier is still personal
when the system can map it back or join it. The repository's inventory (below) says which
of its fields are personal and in what class; where the inventory is silent about a field
the change adds, a field a person could plausibly be identified by is treated as personal
until the inventory says otherwise.

## The binding document

The method is the same in every repository. The facts are the repository's: which tables
and fields are personal, which routine erases a person, which processors receive data, how
long each class is kept, which regime applies. Ask for them through
`manifest:docs.privacy`, the one document that binds this lens. A repository points that
key at a document that holds, at least:

- an inventory of personal data: each store, table, field, event and file that holds it, its
  class (for example public, personal, sensitive), and why it is held;
- the erasure routine: what runs when a person is erased, what it reaches, and what it is
  allowed to leave behind with the reason (for example a financial record kept by obligation);
- the processors and recipients: who receives personal data, where, and under what terms;
- the retention periods, one per class or purpose, and what enforces each;
- the regime the repository works under, and how a breach is handled.

The document may link to others; follow the links. Where a repository keeps part of this
in its architecture or decision records, `manifest:docs.architecture` and
`manifest:docs.decisions` are read too, but the key above is the one that says where the
binding is.

**If `manifest:docs.privacy` is not declared, or the document is missing, or it does not
cover the thing the change touches, that is a finding.** You cannot judge erasure you
cannot see, and you do not guess a path or assume a routine. Say what is absent (no
inventory, no erasure routine, no processor list, no retention period), and judge only the
axes that need no binding (the logging part of 4, 7 and 9). A change that adds personal data to a
repository with no binding document is P1 on axis 1 for that reason alone.

## Axes

### 1. Classification and basis (judgement)

- Every personal field, event, file or table the change adds or changes is classified in the
  way the repository's inventory classifies. A new one is added to the inventory in the same
  change. A field the change adds that the inventory does not list is a finding.
- The lawful basis, or the purpose it is held for, is recorded where the repository records
  it, and the change does not use data for a purpose other than the one recorded.
- Data is minimised: the change collects and keeps only what the stated purpose needs. A field
  collected "in case" is a finding, and so is a whole record copied where one field was needed.

### 2. Erasure reaches every copy (judgement, the axis most often missed)

Trace the erasure routine the document names against the change. Do not trust that a guard
test passes: a guard that checks one kind of link does not see free text, a new store, or a
copy in another system. For each personal item the change adds or changes, show the path by
which erasure reaches it, citing the file and line of the step that does.

- Erasure removes or irreversibly anonymises the content. Removing only the reference to the
  person (nulling an owner column on a row that still holds what they wrote) leaves the
  personal data in place.
- Every copy is reached: the primary store, replicas, backups (erased on their own cycle, with
  the cycle stated, or the data is not put in them), logs and event streams, search indexes,
  caches, queues, files and object storage, exports already produced, analytics and warehouse
  tables, embeddings and other derived data, and any copy held by a processor.
- Where the routine intentionally keeps something (a record kept by obligation, an immutable
  log), the document says so with a reason, and what is kept holds no more personal data than
  the reason needs.
- A new link, table, store or event that a routine written before it cannot know about is
  reached by a step the change adds, or by a mechanism the change shows will reach it.
- A change to the erasure routine itself is checked the other way: nothing it used to reach is
  now missed.

### 3. Retention (judgement)

- Each personal item has a retention period the document states, and something enforces it
  (a job, a policy, a time to live). A period with no enforcement is a finding.
- Two deadlines that the repository keeps apart (for example a file and the record about it)
  are not conflated, and a new reader of data past its deadline is a finding.

### 4. Access and exposure (judgement)

- A new route, query, job, export or admin view that returns personal data is behind the
  repository's access control, and returns only the caller's own data unless the document
  says otherwise. A missing gate on a surface that returns sensitive data is P0.
- Personal data is not in logs, error messages, metrics labels, traces, URLs, analytics,
  event payloads or warehouse tables beyond what the document allows. Prefer an opaque
  identifier to the value.
- A person can obtain their own data where the repository promises it: a new personal item
  appears in the export the document describes, or the exclusion is stated with its reason.
- Sensitive values are protected at rest and in transit in the way the document requires.

### 5. Processors and transfer (judgement)

- A new recipient of personal data (a third-party service, an analytics or model provider, a
  vendor library that phones home) is listed in the document with where it processes and the
  terms it is under. An unlisted recipient is a finding.
- Data is not sent to a new region or country without the document saying that transfer is
  allowed and on what basis.
- What is sent is minimal: the service receives the field it needs, not the record.

### 6. Consent and its withdrawal (judgement)

- A feature that depends on consent checks it where it acts, not only where it is offered, and
  the consent is recorded with a time and the purpose.
- Withdrawing consent stops the processing from then on and is as easy as giving it. A value a
  person supplies that selects a consent or feature is checked against a fixed list before it
  reaches storage or telemetry.

### 7. Test data and non-production copies (judgement)

- Tests, fixtures, seeds, examples and screenshots use invented data, not copies of real
  people. A change that copies production data into another environment says how it is
  protected and erased there.

### 8. Breach and incident path (judgement, advisory)

- A change that adds a new place personal data can be exposed from (a store, an integration, a
  public surface) is covered by the breach handling the document describes: it can be found
  in the inventory, so an incident can say whose data was in it. Where the document describes
  none, say so; do not invent one.

### 9. Mechanical checks (mechanical)

- A schema guard, a lint for personal data in logs, a secret or dependency scan and the tests
  are settled by the gates, and the lens does not re-run them. A passing guard is evidence
  for the one thing it checks and for nothing else. Name in `notes` what it does not cover.

## Worked example: a planted omission in erasure

The change adds a column `bio`, free text a person writes, to the table of profiles, with a
migration, a form and a test that saves and reads it back. The repository's document says
the erasure routine deletes a person's rows by the step list it names (profiles, sessions,
posts) and that a guard test checks every table that points at a person is deleted with the
person.

What a careless review sees: the migration is correct, the test passes, the guard test is
green, and the table was already covered by the routine. It approves.

What this lens does. It first decides the change touches personal data (a free-text column a
person wrote), cites the migration line, and reads the document. On axis 2 it traces
erasure: the profile row is deleted, so the column goes with it in the primary store. It
then asks about every other copy. The change also adds `bio` to the search index document
and to the nightly export to the analytics store, and neither the routine's step list nor
the document's list of what erasure reaches names the index or the analytics table. The
guard test only checks rows that point at a person, so it cannot see either. Erasure
therefore leaves the person's free text in two places.

Verdict `needs_revision`, one finding:

```
severity: P0
axis: privacy / 2 erasure reaches every copy
evidence: the change's migration adds profiles.bio (free text, personal); the same change
  adds bio to the search document and to the analytics export; the erasure routine the
  privacy document names has no step for the search index or the analytics table, and the
  guard test checks only foreign keys to a person.
fix: add an erasure step that removes the person's search document and analytics rows, or
  stop sending bio to them; add a test that erases a person and then finds nothing of their
  bio in either; list both stores in the privacy document's inventory and erasure routine.
```

If the same change had come to a repository with no `manifest:docs.privacy`, the finding
would be P1 on axis 1: there is no inventory to classify `bio` in and no routine to trace.

## Severity for this lens

- **P0** (blocks): personal data the change adds or changes that the erasure routine does not
  reach, in any copy; an access gate missing on a surface that returns personal or sensitive
  data; personal data sent to a recipient or place the document does not allow, where it is
  sensitive.
- **P1** (blocks): the repository has no privacy document and the change adds personal data;
  a new personal item missing from the inventory, the export or the document's list of
  stores; personal data in logs, events, metrics or a warehouse beyond what the document
  allows; an unlisted processor; a retention period with no enforcement; consent not checked
  where the feature acts.
- **P2**: a guard that holds today and would not notice the next copy; a field collected with
  a weak purpose; a breach path the document does not describe; real people's data in a test
  fixture of no sensitivity; a retention or erasure cycle for backups that is not stated.
- **P3**: an inventory entry whose reason a reader would have to guess.

A P2 finding does not block, because this lens does not say it does. Whether the lens
blocks at all is `blocking` in its own front matter; a repository's manifest cannot
change either.
