# 0082. A deployed app that runs out of memory under its own suite is revised for, not handed over

## Status

Accepted. Supersedes in part [0073](0073-a-failure-the-change-did-not-cause-is-handed-to-a-person-and-not-revised.md): its last decision, "A failure the job's own output attributes to the environment is not revised", for the machine that runs the deployed app.

## Context

[ADR 0073](0073-a-failure-the-change-did-not-cause-is-handed-to-a-person-and-not-revised.md) says a check whose own output says the machine ran out of memory, or rebooted, is not revised for: the ticket ends `heph:blocked` and a person confirms the explanation. That is right for a CI runner that runs out of memory while it builds or tests. It is wrong for the preview app that a suite runs against.

On gazebolang #104 (pull request #106) the end-to-end check ran its suite against the deployed preview and then printed the preview's memory report: the machine had rebooted during the run, the lowest free memory was 2.9 MB, and the app's peak resident size was about 400 MB. The failure was read as the environment and the pull request was handed to a person without a revision. The app running out of memory under its own suite is a defect in the solution, so the owner corrected it.

## Decision

- **Two machines, told apart by what the check printed and which job ran it.** The machine that runs the deployed app under test is the change's product. The machine that builds or runs the checks (a CI runner) is not. A log is the app's when it carries the preview report step's counted account of a reboot (`N uptime reset(s)`), or the kernel's out-of-memory line quoted in that report's section of the app machine's log; a bare line counts only where the log has the report's heading and the job's name says it is the preview's. A kernel kill or a reboot sentence outside any report, a runner shut down or lost, and a time limit are the runner's. A log with a runner's explanation beside an app's is the runner's: a person is asked.
- **The app's failure is revised for.** It is attributed to the change and revised for as any failing check is, bounded by the same number of revisions. The run is handed the evidence: the memory report the check printed, the base's newest figures for the same check where its log can be read (a base that cannot be read changes nothing), and the figures of the revision before it where there was one. It is told that the defect is the change's and that it should lower what the app uses under its own suite.
- **A revision that cannot lower the figure ends blocked.** When the check fails the same way again and the peak resident size is no lower than the figures of the last revision's, or when revisions are used up or may not be made and the last revision was for the app's memory, the ticket ends `heph:blocked`, not `heph:failed` and not "environment". The comment gives the figures, what was tried (how many revisions), and says the machine may be too small for what the ticket's aim needs; a person decides about a larger machine or a smaller aim.
- **A runner's failure is as 0073 says.** A runner's out of memory or shutdown is blocked with its explanation for a person to confirm, and a job that reached its time limit is re-run once and then blocked. This decision does not change them.

## Consequences

- An app that cannot hold its own suite in memory gets an investigation and a bounded set of revisions, not an immediate hand-over, and when they cannot help, a blocked ticket that says why with numbers.
- The classification reads the preview report the repository's own check prints. A repository whose check prints something else is read as before (the kernel line and reboot sentence outside a report are the runner's), which hands over, the conservative way.
- A log that merely echoes the step's script, which contains the report's wording, is not taken for a report: the counted form has digits that the script's format string does not.
- The peak resident size is the figure compared. A revision that lowers it but still gets killed is revised again, within the bound.
