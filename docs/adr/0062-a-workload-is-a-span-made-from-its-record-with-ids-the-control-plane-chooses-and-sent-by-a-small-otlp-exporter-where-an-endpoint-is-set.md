# 0062. A workload is a span, made from its record with ids the control plane chooses, and sent by a small OTLP exporter where an endpoint is set

## Status

Accepted

## Context

What a run did and cost is in its record and its events, read on the run's page behind the login. Nothing lets a person set a run beside the rest of what they watch in a tracing tool, or ask a tool what a step of a run cost.

## Decision

- **A workload is a span; each step of its record and each gate its events show is a child.** Made when the run's record is kept (`Workloads.keep_record`), which is when the control plane knows it ended, from the row, the record's `steps` and the events. A step's start and end are those of its `stepStarted` and `stepFinished` events, paired with the record's steps in order; a step the events do not show (a run kept before they were written) is given the whole run's time and says `heph.step.time_known = false`. A gate's are its `gateStarted` and `gateFinished`. Times are never invented.
- **Cost is the unit and the amount, as parallel lists.** `heph.cost.unit`, `heph.cost.amount` and `heph.cost.source` on a step and on the run, one entry for each unit and source as the record kept them: dollars, tokens and credits are never summed or converted (ADR 0036).
- **Ids are derived, not generated.** A trace's id comes from the ticket (repository and number) and a span's from its kind and key (a workload's id; a step's or gate's place in its workload). Keeping a record twice makes the same spans, so a re-delivery adds none to a collector that holds a span by its id.
- **Off unless `HEPH_OTEL_ENDPOINT` is set** to an `http://` or `https://` address, checked at start. Unset, nothing is made and the events are not read. It goes through the deploy as `HEPH_SUBAGENTS` does, and is never on by default.
- **The exporter is written here, not taken from the OpenTelemetry packages.** The SDK's tracer chooses a span's id when the span starts, from a generator it owns, and takes its times from the clock as it runs; the spans here are made afterwards from a stored record, with ids that must be the same each time, and with times the events recorded. Using the SDK would mean replacing its id generator with one that reads a hidden value and starting each span against a recorded time, to gain an encoder and a POST of about eighty lines, at the price of three packages and a supervised application with its own processor and queue. What is needed of the protocol is its JSON mapping (hex ids, nanosecond times as strings, 64-bit integers as strings) and one `POST <endpoint>/v1/traces`. The network was reachable when this was decided, so it is a choice and not a necessity; the exporter is a behaviour, so the packages can replace it.
- **A send never delays or fails a run.** It is made in a process of its own, a failure is logged, and nothing is queued or retried: a span lost is lost, and a re-delivery of the record sends it again.

## What is not in a span

What the sources do not record is absent, not guessed: a run's wait in the queue, the setup and delivery that are in none of its steps, and the events of the agent (its messages and tool calls), which are read on the run's page and may hold what must not leave the control plane. No text an agent wrote is in a span; a failed run's span carries the reason the control plane recorded for it.

## Consequences

- A collector that is down or unset costs nothing but the spans.
- A trace holds the spans of every run of a ticket, since the trace's id is the ticket's; ADR 0063 builds on that.
- The in-house encoder is ours to keep to the protocol. It is tested against a socket that keeps the request, which shows what is sent and not that a real collector accepts it.
