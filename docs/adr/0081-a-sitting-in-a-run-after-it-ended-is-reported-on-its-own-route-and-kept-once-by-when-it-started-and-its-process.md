# 0081. A sitting in a run after it ended is reported on its own route, and kept once by when it started and its process

## Status

Accepted

## Context

[ADR 0080](0080-a-person-drops-into-a-run-that-is-not-live-in-a-container-with-the-runs-own-limits-and-no-token-that-pushes.md) writes what a person did in a run to `interactive-sessions.jsonl` on the worker, and left three things open: the run's record had no field for it, the worker did not report it, and the soak did not count the run as an intervention. A person sits in a run after it ended, so its record was already sent, and the executor's lease on it was let go when the record was kept. The record's own route (`POST /worker/workloads/:id/record`) needs the lease, and ends the workload.

## Decision

- **A route of its own.** `POST /worker/workloads/:id/interactive-sessions` takes `{"interactiveSessions": [...]}`, each the contract's `InteractiveSession` in its JSON mapping. The record is not re-sent: a re-sent record would replace what the control plane holds of how the run ended, and the executor is not there to say it again. The contract gains the repeated message on `RunRecord`, so a record in the contract's shape can hold the sittings, but the control plane keeps them in a table of their own, and reads them into the run's answer.
- **Who may report.** The token that ran the workload, though its lease is no longer active. The control plane has the lease row, with its token, for every workload a worker claimed, and a report from another token is 409, as for the other routes.
- **Once.** A sitting is named by the run, when it started and the process of the `heph attach` that made it, and is a row keyed by those. A report sent twice, or from the command and the worker's sweep at once, is one row. The worker also notes what the control plane kept in `interactive-sessions.reported` beside the file, so it does not send it again on every sweep; losing that file costs a repeat that the control plane ignores.
- **Retry.** `heph attach` tries three times when the control plane has trouble, and then says where the file is. The worker's sweep (every ten minutes, with the clearing of old workspaces) sends what any run's file holds that the control plane has not kept. A control plane that is down for a day gets the sittings when it is back, as long as the worker is running; the file stays with the run's directory, which a sweep of workspaces does not remove.
- **Counted.** A run with at least one row counts as one intervention, of kind `interactive`, in the soak, for the window its run started in, however many sittings it has.
- **No words.** The message has no field for what was typed or answered, and a test fails if one is added. Both the worker and the control plane keep only the message's fields, drop a name that is not shaped as one or that starts as a credential does (or is the device token), and write the turns as a person's whatever the report says.

## Consequences

- A sitting reaches the control plane only if `heph attach` is given `--control-plane` and a device token, or a worker runs on the machine. Without either, the file is the record, as before.
- A sitting whose `heph attach` was killed leaves a started line and no ended line. It is not reported: its end is not known, and none is made up.
- The outcomes report has no measure of interventions, so there is nothing there to count it in; the soak is the one place interventions are counted.
