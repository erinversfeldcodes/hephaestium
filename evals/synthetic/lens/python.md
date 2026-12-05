---
name: python
description: Python correctness, money, injection, files, concurrency and errors.
blocking: true
---

Read the diff for defects that would reach a user: money held in floating point, queries built
by joining strings, secrets in source, paths from a caller used unchecked, shared state changed
without its lock, and errors caught and dropped. Report a finding only where you can name the
file and the line in its evidence as `path:LINE`. Do not report style.
