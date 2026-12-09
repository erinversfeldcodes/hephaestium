# Pull request not opened

A branch was pushed and its pull request has not been opened for more than 30 minutes. Evaluated
by `ControlPlane.Alerts` from workloads in the `pushed` or `opening` state whose run ended longer
ago than that.

## What it means

The change is on the code host as a branch and nowhere else: nothing is checked, reviewed or
merged until the pull request exists. A pass tries every few minutes and keeps the workload
waiting when the code host refuses, so a refusal that repeats looks like nothing from outside.
This covers a ticket's change and the delivery of an epic from its integration branch to the
default branch, where one pull request carries the whole epic and the epic is not judged until it
has merged.

## How to confirm

1. The alert's text names each repository and ticket.
2. The control plane's log says "could not open the pull request of ..." with the code host's
   reason, once for each pass.
3. On the code host, whether the branch is there and whether the base branch it names exists.

## What to do

- A refusal the log names: an expired or missing installation token, a branch name the host
  rejects, a base branch that was renamed or deleted. Correct that; the next pass opens it.
- A branch that is gone from the code host: push it again, or fail the workload so the ticket is
  run again.
- A pull request that exists but was never recorded: open the workload's ticket on the
  dashboard; the next pass takes a pull request already open for the branch instead of making a
  second.

## How to know it is fixed

The workload leaves `pushed` and `GET /api/alerts` no longer lists `pull_request_not_opened`
(it is evaluated on every read, so there is no memory to wait out).
