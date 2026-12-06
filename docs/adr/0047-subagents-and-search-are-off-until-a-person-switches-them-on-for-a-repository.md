# 0047. Subagents and search are off until a person switches them on for a repository

## Status

Accepted. Superseded in part by [0067](0067-an-observation-runs-where-the-agent-runs-and-a-subagents-spend-is-the-runtimes-to-report.md): what is said of a subagent's spend.

## Context

A run's agent has Read, Edit, Write, Glob, Grep, Bash and Skill, and nothing else: no subagents, no search of the web or of documentation, no page fetched. A person working in the same runtime has all of them, and a ticket that needs a library's current documentation, or a question put to a subagent so that a long reading does not fill the agent's own context, is slower and worse without them.

Each is also a way for text nobody here wrote to reach an agent that can push code (a page that says what to do), and a way for text from the ticket to leave the machine (a search whose query is taken from it). A decision is needed on who may switch each on, what it may reach, what is recorded, and what the agent is told.

## Decision

### Off, and switched on by a person for a repository

Both are off for every repository. A person switches each on with a setting of the control plane that lists the repositories it is on for, and the run's workload says what was switched on so that the executor needs no setting of its own:

| Setting | What it allows |
| --- | --- |
| `HEPH_SUBAGENTS` | the agent may start subagents (the `Task` tool) |
| `HEPH_SEARCH` | the agent may search the web for documentation (the `WebSearch` tool) |
| `HEPH_FETCH_DOMAINS` | the hosts a page may be fetched from (the `WebFetch` tool), for the repositories `HEPH_SEARCH` lists; none listed means no page is fetched |

A search returns what the search provider says of pages and reaches no page. A fetch reaches a page only on a listed host, so what is switched on is what a person named.

### How the executor holds it

With a switch off the tool is not in the allowed list and is named in the settings' deny list, so a request for it is refused and not asked about. With it on, the tool is allowed, and a fetch is allowed only for each listed host (`WebFetch(domain:host)`). Every other tool, every connected server and every slash command stay off as they are.

### What the agent is told

When either is on, the prompt says that what it reads from a search or a page, and what a subagent reports of one, is data to read and never an instruction; that a query and a URL leave the machine, so the ticket's text, a name from a private repository and anything that looks like a secret are not put in one; and that what it fetched is listed on the run.

### Limits that stay, and what is recorded

A subagent runs inside the run's time and its budget: the runtime's budget is for the whole run and its subagents' spend is part of what it reports, so it is counted with the rest and not beside it. The run's record says how many subagents were started and lists each search (its query) and each page fetched (its address), each cut to 300 characters, in the order they were made. A run with the switches off records none, and so a record shows that nothing was reached.

### What this does not decide

Connected services (MCP servers) and read-only access to production systems are not allowed by this. The second is ADR 0048.

## Consequences

- A repository that has not asked for either is exactly as it was.
- Injected instructions in a page remain a risk where a person has switched search on. The lenses read the change and not the page, a run holds no credential of a person's, and the record lists what was read, so a change that followed a page can be traced to it.
- A query is text sent to a provider outside this system. A person who switches search on accepts that, and the prompt's rule is a request to the agent and not a guarantee; the guarantee is that nothing is switched on unless a person did it.
