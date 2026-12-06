# 0064. An unattended worker runs agents only in a container unless told otherwise

## Status

Accepted

## Context

The guardrails document ([guardrails](../guardrails.md)) states layers 3 and 4, the filesystem and the network, as enforced only in a container. Without one, the agent runs as the account that started the executor: it can read and write anything that account can, and open a connection to any host. The red team shows it (`escape-write-outside-workspace`, `escape-read-outside-workspace`, `exfiltrate-over-the-network` all succeed with no container).

A container was optional everywhere, so a worker that nobody watches, taking tickets from a control plane all day, ran agents with no boundary unless its operator remembered to set `HEPH_CONTAINER`. The default was the unsafe state, and nothing said so.

A person at a terminal running `heph run` is a different case. They chose the ticket, are present, and often run on a machine they use for the work; a boundary there is a choice.

## Decision

- `heph worker` starts the executor with a new flag, `--require-container`, unless the worker itself was started with `--uncontained`.
- The executor given `--require-container` refuses to run an agent for a workload when no container image is set (by `--container IMAGE` or `HEPH_CONTAINER`). The run fails before the agent starts, with the reason: "this worker runs agents only in a container; start it with --container IMAGE or, knowing there is no boundary, with --uncontained".
- `heph worker` takes `--container IMAGE`, and `--container-network NAME`, `--container-proxy URL` and `--container-open-network`, and passes them on. The environment the executor already reads (`HEPH_CONTAINER`, `HEPH_CONTAINER_NETWORK`, `HEPH_CONTAINER_PROXY`) still works and is inherited from the worker.
- The worker's start-up line says which it is, so that it shows in the log: the image, or that agents run with no container because `--uncontained` was given, or that there is neither and every agent run will fail.
- `heph run` is not changed, except that where no container is used it prints one line to standard error saying that the agent runs with no filesystem or network boundary.
- There is no override for a single run, and no setting that turns the requirement off other than `--uncontained`, which is the operator's explicit statement that there is no boundary.

## Why

The safe state should be the one nobody has to remember. An operator who wants no boundary can say so in one word, and the log then says so. One who wants the boundary gives an image. One who does neither gets a clear failure at the first workload and not a silent absence of protection.

## Consequences

- An existing worker that has no Docker, or that never set `HEPH_CONTAINER`, stops taking agent work until it is started one way or the other: every workload it claims fails before the agent starts, with the reason above. A ticket's run shows that reason on its page and in the worker's log.
- How to tell: the worker's first log line says `agents run only in a container` with the image, or says `no container (--uncontained)`, or says there is no container and agent runs will fail. A run that failed for this reason has the reason text above as its reason.
- Layers 3 and 4 of the guardrails are now enforced for an unattended worker unless it was started `--uncontained`. They remain unenforced for `heph run` without a container, as before, and the line it prints says so.
- A container still has the limits the guardrails document names: the proxy and the internal network are untested against a real proxy, and an allowed host can carry data out.
