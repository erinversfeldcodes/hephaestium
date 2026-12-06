Closes #8

## Goal

Add `heph gate run`, which runs a gate the manifest declares and reports what happened as a gate result. It is the seed of the executor: the same code will run gates inside a workload.

## Approach

- `heph gate run NAME [--manifest PATH] [--changed PATH]...` runs the named gate from the current directory, with the manifest's toolchain wrapper in front unless `inside_env` says the caller is already inside the toolchain.
- It prints one line of JSON that follows Athenaeum's gate result schema on stdout, and nothing else is on stdout. What the gate prints goes to stderr.
- The gate runs in a process group of its own, with no input. When it ends, or is stopped for running past `timeout_seconds`, everything it started is stopped too.
- A gate that names `when_paths` is skipped, with a reason and without running, when none of the files given with `--changed` match. Without `--changed`, every gate applies. `*` does not cross a directory and `**` does.
- A missing program fails the gate with 127 and one that cannot be executed with 126, so a missing tool fails a gate and still yields a valid result. A command killed by a signal fails with 128 plus the signal.
- A gate with `result = "json"` has its stdout read as a JSON object and returned as `report`.
- Exit 0 for passed or skipped, 1 for failed or timed out, 2 for a command line that cannot be understood, 3 when the gate could not be run: manifest missing or invalid, gate not declared, or a passing gate whose report is not a JSON object. No result is printed for a 3.
- The manifest is now also read into a typed model (`manifest::parse`), which `lint` and `sync` will reuse. Athenaeum is pinned at `v0.6.0` for the gate result schema.
- Decisions recorded as ADR-0011.

## Verification

- Red first: against the binary with no such command, 22 of 23 tests failed on their assertions. The 23rd, the usage-error test, passed because every `gate` command was a usage error. The tests are their own commit, ahead of the implementation.
- Green: `cargo test` passes 24 gate tests, 6 and 4 manifest tests, and 4 version tests. Format and pedantic lints are clean.
- Every result produced in the gate tests is validated against the pinned `v0.6.0` gate result schema.
- Mutation probes, each breaking one behaviour and restoring the source: removing the process group, removing the kill after a normal exit, inheriting stdin, letting `*` cross directories, always applying the wrapper, sending the gate's stdout to stdout, reporting a signal as exit 0, and reporting not-found as 126. All eight made a test fail.
- Two tests were strengthened because of what the probes showed. The first version of the leftover-process test passed with the kill removed, because the harness waits for the pipe the background process inherited and so only checked after the process had finished. The background process's output is now detached. The stdin test originally ran with the harness's own null stdin and could not fail; it now holds an open pipe.
- By hand: a passing gate, a skipped gate and an unknown gate print what the tests say, with exit codes 0, 0 and 3.
- The macOS release build with the new dependencies passes. The binary is 5.3 MB. The dependency tree has no native-code crates.
- Not run: the musl build for Linux with `globset`, `rustix` and `serde`, which first runs in this pull request's `artifacts` job.

## Out of scope

- `heph lint` and `heph sync`.
- Working out the changed files from git: the caller says which files changed.
- Windows. The crate refuses to compile there, with a message saying why.
