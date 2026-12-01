# 0043. A worker runs its own Postgres for the databases runs are given

## Status

Accepted

## Context

A run that changes code is given a database to test against. It was made on a Postgres server the person named, with that server's role. On a developer's machine that role is usually a superuser, so an agent, or a test it wrote, could read, change or drop any database there. On 2026-11-27 a run planted a broken ownership check, ran it, and dropped two databases that had no backup.

A role with fewer rights on the person's server is not enough by itself: other databases there allow `PUBLIC` to connect unless each is revoked, and a server that trusts local connections lets any process of the person's connect as anyone.

## Decision

- **The runtime starts and keeps a Postgres cluster of its own**, in heph's state directory, listening on `127.0.0.1` on a port of its own, with password authentication for every connection. It holds only databases made for runs. No run is given any other server, and the setting that named one is gone.
- **Each run is given a role of its own** that is not a superuser and cannot create roles, and a database that role owns, from which `PUBLIC` is revoked. The role may create databases, because a project's tests make their own beside the one they are given, and may drop only what it owns.
- **The runtime makes and drops them**, not the executor: the role and every database it owns are dropped when the run ends, and those of runs that are no longer going are dropped when the worker starts.
- **A role that could drop what it did not make is refused**, and the run does not start.
- The server binaries are the machine's own (`HEPH_POSTGRES_BIN`, else `PATH`, else the usual places). Without them a run is given no database and is told so.

## Consequences

- A mistake in a run's code or tests cannot reach the person's databases through the connection the run is given.
- This is not a sandbox. A run is a process of the person's: it can still connect to any server that trusts them, and can read the cluster's password file. Closing that needs the run to be contained, which is a separate decision.
- A database a run made for itself, beside the one it was given, can be connected to by another run's role, which cannot drop it.
- A machine that runs workloads with databases needs the Postgres server installed, not only its client.
