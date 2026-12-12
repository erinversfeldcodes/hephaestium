# 0085. A spend ledger row written before the approver column is given its workload's approver at read time

## Status

Accepted

## Context

[ADR 0036](0036-spend-is-kept-as-an-append-only-ledger-by-step-ticket-epic-and-branch.md) keeps spend as an append-only ledger: the database refuses an update or a delete of a row. The approver was added as a nullable column, so every row written before it has none, and a sum of spend by approver over the column alone leaves them out. The sum over approvers and the unattributed must be the ledger's total.

## Decision

- **Read, never rewrite.** A view, `spend_ledger`, has every column of `spend_entries` and an `approver` that is, in order: the approver the row carries; else the login on the approval of the row's workload, in lower case; else, for a review, an evaluation, a gap or a revision, the approver of the ticket's implementing workload as it stood when the workload was made (the rule the ledger applies to a row it writes); else nothing. No row is changed, nothing is backfilled, and the append-only triggers are untouched.
- **One place.** `ControlPlane.SpendLedger` reads the view. A roll-up, an API or a dashboard of spend by approver reads through it and does not apply the rule again. The view names its columns, so a column added to the table is added to the view in a migration of its own; a test fails until it is.
- **Nothing is guessed.** A workload that carries no approval, and a row whose workload is gone, have an explicit nil, which a reader counts as the unattributed.

## Consequences

The sum over approvers plus the unattributed equals the ledger's total, unit by unit, and dollars and tokens are never added together.

The known limit: an old row has its approver only as long as its workload exists. If workloads are ever pruned, their old rows lose the approver and show as unattributed. A row written since the column keeps its own and is not affected. If workloads are to be pruned, the approvers of the old rows must first be kept somewhere, which would be a decision of its own.

The join is by workload id and, for the kinds that carry none, a lookup of the ticket's implementing workload; both are indexed on the workloads table's existing keys. If the read proves slow, a table of `workload_id` and approver is the alternative, and the view is where it would be swapped in.
