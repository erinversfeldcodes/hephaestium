# 0045. Nix pins the Postgres of development and CI to production's major version

## Status

Accepted

## Context

Production runs Postgres 18. The control plane's tests, its migrations and its image were checked against a `postgres:16` container, the Rust tests started servers from whichever version the runner's image held, and a developer's machine ran what had been installed there. Production was two major versions ahead of everything that tested it, and the version was written in several places, none of which could fail when another changed.

## Decision

- **A Nix flake at the root names the Postgres package**, and that line is the one place the major version is written. `flake.lock` fixes the exact build.
- **CI takes Postgres from the flake**: the control plane's tests, the migrate and image checks start their server from it, and the Rust tests start theirs from its programs. No service container is used.
- **Development takes it from `nix develop`**, which also points the runtime at those programs, so that the runs' databases are the same version.
- **The deploy fails when production's major version is not the flake's.** Nix cannot set a hosted database's version, so the deploy asks the host before it creates or changes anything.
- **Nix is used for this and nothing else for now.** Other tools keep the pins they have.

## Consequences

- Changing the version is one line and a lock update, and the deploy refuses until production matches.
- A developer who does not use `nix develop` still gets whatever their machine has; nothing detects that.
- CI installs Nix in three jobs, which adds the time of fetching it and Postgres to each.
- The hosted database's minor version is the host's choice and is not compared.
