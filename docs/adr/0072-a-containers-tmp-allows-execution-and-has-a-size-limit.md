# 0072. A container's /tmp allows execution and has a size limit

## Status

Accepted

## Context

A contained command's `/tmp` was `--tmpfs /tmp`, which Docker mounts `noexec`. Build scripts, compiler probes and `cmake` test programs write a program under `TMPDIR` and run it, and failed with Permission denied (checked: a script written to `/tmp` ran only with `:exec`). A run was blocked by it and changed nothing.

## Decision

- The container's temporary directory is `--tmpfs /tmp:exec,size=1g`, in `crates/heph/src/container.rs`, and the same for the probe that asks the image its version.
- The size is a ceiling on the memory the directory can use, not a reservation: far above what a build script or a probe writes, and low enough that three runs at once cannot take a small Docker VM's memory. Docker's own default, half the host's memory, is not a limit.
- `noexec` stays off for `/tmp` only. Nothing else about the container changes.

## Why

- `noexec` on `/tmp` adds little beside the other limits. The workspace mount is writable and executable already, so what the agent could run from `/tmp` it can run from the workspace. What bounds a program it runs is the dropped capabilities, `no-new-privileges`, the user that started the executor, the limited network and the hook that judges each command.
- A contained command is also given `TMPDIR=/tmp` whatever the host has, and a `HOME` inside the mount, so the directory the tools use exists and is writable.

## Consequences

- A program the agent writes to `/tmp` can be run. It could be run from the workspace before.
- A run that fills `/tmp` meets `No space left on device` at 1 GiB and not the VM's memory.
- Changing the size is a change of the constant `TMPFS`, which the worker-image test reads.
