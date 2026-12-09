# Baseline contract: design, 2026-11-17

Status: draft for the maintainer. Nothing here is built. It is grounded in
`05-baseline-audit-gazebolang.md` and the rulesets and files already applied to
Hephaestium and Athenaeum on 2026-11-16.

Decided by the maintainer on 2026-11-17: gazebolang is source-available, as
The Stacks and Hephaestium are, and its default branch takes changes only by
pull request with the administrator able to bypass by merging one (the rule in
Hephaestium's ADR 0007). The contract is designed first, and gazebolang is
brought into line with it afterwards, as its first use.

## What the contract is

A list of items a repository must satisfy, each stated so a tool can say
"satisfied", "not satisfied" or "excepted", with evidence. It lives in
Athenaeum with a schema, an example and conformance cases, like the manifest,
the gate result and the lock. A release of Athenaeum is a version of the
baseline, and a repository's lock already says which release it uses.

## Three parts

1. **The items** (Athenaeum, `baseline/items.toml`). What every repository must have. The same
   for every repository, so it is content and not configuration.
2. **The repository's answers** (`.athenaeum/baseline.toml` in each repository).
   The few things the contract cannot decide: the licence, the contact route,
   the checks `main` requires, and any exceptions, each with a reason.
3. **The result** (no new contract). `heph baseline check` prints one gate
   result named `baseline`, with the per-item outcomes in its `report`. A gate
   result already has a `report` field and an outcome, so a baseline run is a
   gate like any other.

## An item

```toml
[[item]]
id = "community.readme"
kind = "file"                 # file | workflow | setting | ruleset
title = "A README"
severity = "required"         # required | recommended
applies = { visibility = ["public", "private"] }
check = { path_any = ["README.md", "README"] }
source = "https://docs.github.com/en/communities/setting-up-your-project-for-healthy-contributions"
apply = { template = "baseline/templates/README.md" }   # optional
```

- **`file`**: one of the listed paths exists, and optionally contains a marker
  so an empty file does not satisfy it.
- **`workflow`**: a fact about `.github/workflows/*.yml`, read from the YAML: every
  action is pinned to a commit or a tag and never a branch, every workflow has
  a `permissions:` block, every job has a timeout, a named job or action is
  present.
- **`setting`**: a repository setting read from GitHub has a value, such as
  Dependabot alerts enabled or delete-branch-on-merge on.
- **`ruleset`**: the default branch's ruleset contains named rules and a bypass
  list, compared with what the repository's answers say.

`applies` lets an item apply only to public repositories, or only where a
stack pack is named. `apply` says how a tool could satisfy the item: write a
template, or set a value. An item with no `apply` is checked and never fixed.

## The repository's answers

```toml
schema_version = 0

licence = "source-available"            # a template name, or "none" with a reason
contact = "security@example.org"        # where a vulnerability is reported
required_checks = ["fmt + clippy", "test", "E2E (local)", "harness (manifest + skills)"]
default_branch_bypass = "admin-pull-request"   # or "none"

[exceptions."ci.timeouts"]
reason = "The deploy workflow waits on an external system; a timeout would hide a stuck deploy."
```

An exception names an item id and gives a reason, and the result reports it as
`excepted` with the reason. An exception for an item that does not exist is an
error, so a renamed item cannot silently drop one.

## What gets checked first: the items from the audit

Taken from the 15 gaps in the gazebolang audit and from what Hephaestium and
Athenaeum already have. About 20 items to start.

| Group | Items |
|---|---|
| Community files | README, licence, security policy, contributing guide, code of conduct, issue forms, pull request template, code owners |
| Dependencies | `dependabot.yml` covering every ecosystem the repository uses; Dependabot alerts on; Dependabot security updates on |
| CI content | every action pinned, none to a branch; `permissions:` in every workflow; a timeout on every job; concurrency on workflows that deploy or preview |
| Security checks | secret scanning and push protection on; code scanning present; a dependency audit and licence check job present |
| Default branch | a ruleset requires a pull request, the required checks, linear history, and no force push or deletion; bypass is as the repository's answers say; delete branch on merge on |
| Release | a release workflow that tags from the commit history, where the repository publishes releases |

Stack-specific checks (cargo-deny for Rust, an npm audit for JavaScript) come from the stack
packs, so the contract does not name Rust.

## Tools

- **`heph baseline check [--settings]`**: files and workflows are read from the
  working tree and need no network. Settings and rulesets are read from GitHub
  by calling `gh api`, read-only, and only with `--settings`. Exit 0 when every
  required item is satisfied or excepted, 1 when one is not, 3 when it could not run.
- **`heph baseline apply`**: writes the missing files from templates into the
  working tree for a pull request, and with `--settings` prints the changes to
  GitHub settings it would make and makes them only when told to with `--yes`.
  Settings are not in git, so they are never changed as a side effect.
- **Transport**: `gh` for the first version. A GitHub client of its own, and a
  token supplied by an App, come with the runtime.

## Delivery, each its own ticket and pull request

1. Athenaeum: the baseline contract, schema, example and cases, with about 10 items that need only files and workflows.
2. Athenaeum: the remaining items (settings, ruleset), and the repository-answers schema.
3. Athenaeum: the baseline pack, meaning the template files.
4. Hephaestium: `heph baseline check` for files and workflows.
5. Hephaestium: `heph baseline check --settings`, read-only.
6. Hephaestium: `heph baseline apply`.
7. Athenaeum: the skills `bootstrap-repository` and `baseline-audit`.
8. Bring gazebolang into line, then Hephaestium and Athenaeum themselves.

## Decisions this needs, with recommendations

- **Where a repository's answers live.** Recommended: `.athenaeum/baseline.toml`,
  separate from the manifest, since the manifest is what skills read about the
  code and this is what a checker reads about the repository.
- **`gh` as the transport.** Recommended for now; recorded as an ADR.
- **Required versus recommended.** Recommended: only `required` items fail the check;
  `recommended` ones are reported and never fail it.
- **Whether code scanning is required.** CodeQL covers Rust, JavaScript and Actions, but
  its Rust support is newer. Recommended: `recommended` until it has been run on
  gazebolang and Hephaestium.
- **The licence.** `source-available` is a template named in the answers.
  The text is taken from Hephaestium's `LICENSE`, with the holder as its only variable.

## What this does not decide

- Reusable workflows in place of copies (the plan's fourth bullet): a separate
  piece of work after the checks exist, because it needs the checks to know
  which copies are the same.
- Anything specific to a stack beyond what each stack pack says.
