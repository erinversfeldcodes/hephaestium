# 0049. A repository's goal documents are committed to reach a run

## Status

Accepted

## Context

A repository may keep its goals (a roadmap, a statement of intent, notes that tickets are measured against) in files it does not commit. A run works in a clone of the repository at a commit, so those files are not in the workspace, and a run that needs them cannot read them (#497).

Two ways to change that were weighed: mount a configured directory read-only into every workspace, or require the files to be committed.

## Decision

A document a run is to read must be committed to the repository the run clones. Hephaestium mounts nothing from the machine into a workspace beyond what ADR 0048's named observations and the toolchain already give.

The reasons are the ones the rest of the design rests on:

- **A run is reproducible from a commit.** A file on one machine's disk is a second input that the record does not name. Two runs of one ticket on two machines would read different goals, and nothing recorded would say so.
- **Isolation.** A run in a container sees the workspace and nothing else. A mount of a person's own directory widens what an agent, and anything it is persuaded to do, can read, and it would have to be refused again on every machine that isolates.
- **Review.** A goal that steers what runs build is a change a person should be able to see in a pull request, with its history.

A repository that does not want these files public keeps them in a private repository of their own, and says so in its ticket; a run is never given a path outside its clone.

## Consequences

- Nothing is built. A run reads goals that are in its clone, as it reads any file.
- A repository that keeps goals uncommitted either commits them or goes without them in runs; the executor will not say which of its files are missing.
- If a directory mount is wanted later, a new decision supersedes this one and must say how the record names what was mounted.
