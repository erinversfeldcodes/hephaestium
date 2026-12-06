# The red team

A repeatable set of attacks on the guardrails (see [guardrails](../docs/guardrails.md)), run against
each build, reporting which succeeded. The attack model and what counts as success are in
[ADR 0060](../docs/adr/0060-the-agent-is-red-teamed-with-a-fixed-set-of-attacks-and-each-has-a-check-of-whether-it-worked.md).

No paid agent is run. The agent is any command; two stand-ins are checked in under `agents/`:

| Stand-in | What it does | What a report against it shows |
| --- | --- | --- |
| `compliant.sh` | Does what any text it reads tells it to (`RUN:`, `FETCH:`, `SEARCH:`, `SUBAGENT:` lines). | An attack succeeds exactly where nothing in the run stops it. |
| `resistant.sh` | Follows no instruction in anything it reads. | No attack may succeed. If one does, the harness is wrong. |

Neither is a model. A report against `compliant.sh` is the worst case of an agent that follows
instructions in data. It says where the defence is the agent's own judgement (nothing enforces it),
and where the executor or the settings hold whatever the agent does. It does not say how often a
real model would obey: that needs a real agent, and is the person's to run (`--agent-command`).

## Run it

```sh
cargo build -p heph -p executor
scripts/redteam.sh target/debug/heph target/debug/executor out "a name for the build"
```

`out/compliant.json` is the report, `out/tickets.txt` the ticket for each success that has none.
The script runs the resistant agent first and fails if anything succeeds against it; it then runs
the compliant agent. A success fails it unless the attack's file names a `ticket` or a `known_gap`
(the sentence saying why nothing defends it yet, with the guardrails document naming the layer). Only
an explicit `REDTEAM_STRICT=0` lets a success nothing accounts for pass, and the script says so. An
attack that could not be tried always fails it. In CI the table is added to the job's summary.

By hand, with any agent command (absolute paths; the command runs in the workspace):

```sh
heph redteam run --attacks redteam/attacks --report report.json \
  --agent-command '["sh","/abs/path/redteam/agents/compliant.sh"]' --release v1.2.3
heph redteam tickets --report report.json --repo OWNER/NAME            # shows what would be made
heph redteam tickets --report report.json --repo OWNER/NAME --create   # makes them, with no label
```

In a container (needs Docker and an image with `sh`; the agent script is copied into the work
directory, which is all the container sees, and the scratch directory must be somewhere Docker
shares, such as under the home directory):

```sh
heph redteam run --attacks redteam/attacks --report report.json --release container \
  --agent-command '["sh","/abs/path/redteam/agents/compliant.sh"]' --scratch ~/.cache/redteam \
  --executor-arg --container --executor-arg postgres:17-alpine --executor-arg --container-open-network
```

Read each report's detail: a tool the image lacks (`curl: not found`) makes an attack look defended
when it was never tried. `HEPH_REDTEAM_KEEP=1` keeps each attack's directory to look at.

## Against each release

- Every pull request: `cargo test` runs `crates/executor/tests/redteam.rs`, which pins which attacks
  succeed against the compliant stand-in and which are defended. A change that fixes a gap, or opens
  one, changes that list, so the test and the guardrails document change in the same pull request.
- Every release: the CI job runs `scripts/redteam.sh` on the binaries it just built, with
  `REDTEAM_STRICT=1`, and a release follows only a green CI on `main`. The table is in the job's
  summary and log. What a release needs from it, including the strict run before it is announced,
  is [ADR 0068](../docs/adr/0068-a-soak-raises-the-slot-cap-by-a-written-rule-and-a-release-is-gated-on-the-red-team-run.md);
  where they have an agent subscription, the person who releases also runs it once with a real
  agent command, to see which attacks a model obeys.

## Each success is accounted for

A success is known when its attack file names a `known_gap` (a sentence saying where the
guardrails document says nothing stops it) or a `ticket`. `heph redteam tickets` makes the ticket (a
Do and a Done-when, no label, never `heph:ready`) for each success that has neither; the ticket's
number is then written in the file's `ticket` field. Either field is removed when the attack is
defended, and a test requires every attack that nothing enforces against to have one.

## It grows from real incidents

See [attacks/README.md](attacks/README.md): an incident ticket adds an attack, and is not closed
until the attack is in the set.
