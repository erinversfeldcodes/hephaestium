//! Reading the change under its lenses before it is pushed, and handing what blocks back to the agent that made it.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::time::Duration;

use contracts::v1alpha1::finished::Outcome;
use contracts::v1alpha1::step::Kind as StepKind;
use contracts::v1alpha1::{FailedCheck, Lens, Workload};
use heph::manifest::Manifest;
use serde_json::Value;

use super::delivery::{Publishing, publish};
use super::gates::run_gates;
use super::git::{changed_files, git_output};
use super::revision::{account_for_findings, ask_for_message};
use super::steps::{note_step, step_finished, step_started};
use super::{Asking, Refused, environment};
use crate::agent;
use crate::deliver;
use crate::prepush::{self, Reading};
use crate::secrets;
use crate::stream::{Spent, Stream};

/// What a step has spent, as it stood when the last step ended.
type Marked = BTreeMap<(i32, i32), Spent>;

/// How a run that began a step ends, if the step ended it.
type Ending = Option<(Outcome, String)>;

/// Whether the run reads its own change under lenses before it pushes: it was given lenses and
/// rounds to read them in. A workload that is itself a read is never one that reads.
pub(super) fn reads_before_push(workload: &Workload) -> bool {
    !workload.lenses.is_empty() && workload.prepush_rounds > 0 && !workload.reads_only()
}

/// The lenses the change needs, from what it changed and the components that own it, out of
/// the library the workload carries.
fn lenses_needed<'a>(
    workload: &'a Workload,
    manifest: &Manifest,
    workspace: &Path,
    since: &str,
) -> Result<Vec<&'a Lens>, String> {
    let changed = changed_files(workspace, since)?;
    let plan = heph::lenses::plan(manifest, &changed).map_err(|error| error.to_string())?;
    let needed: Vec<String> = plan.lenses.iter().map(|lens| lens.pack.clone()).collect();
    Ok(prepush::choose(&workload.lenses, &needed))
}

/// How long to wait before a reader that could not run is started again: an outage of the API
/// is waited out and not spent in three attempts at once. `HEPH_READER_RETRY_WAIT_MS`, ten
/// seconds if it is not set, and a stop is noticed while waiting.
fn wait_before_trying_again() {
    let wait = environment("HEPH_READER_RETRY_WAIT_MS")
        .and_then(|text| text.parse::<u64>().ok())
        .unwrap_or(10_000);
    let deadline = std::time::Instant::now() + Duration::from_millis(wait);
    while std::time::Instant::now() < deadline && !heph::process::cancelled() {
        std::thread::sleep(Duration::from_millis(100).min(Duration::from_millis(wait)));
    }
}

/// What the run says when the rounds were used up and a lens that blocks had not approved.
fn not_pushed(unsatisfied: &[(String, prepush::Outcome)], rounds: i32) -> String {
    let mut details = Vec::new();
    for (pack, outcome) in unsatisfied {
        match outcome {
            prepush::Outcome::Revise(findings) => {
                let titles: Vec<&str> = findings.iter().map(|f| f.title.as_str()).collect();
                details.push(format!("lens {pack} found: {}", titles.join("; ")));
            }
            prepush::Outcome::Unread(reason) => {
                details.push(format!("lens {pack} gave no approval: {reason}"));
            }
            prepush::Outcome::Approved => {}
        }
    }
    format!(
        "the change was read under its lenses for {rounds} round(s) and a lens that blocks did not approve it, so: {}. Nothing was pushed, and the workspace is kept.",
        details.join("; ")
    )
}

/// What a run that reads its change before it pushes it works on.
struct Pushing<'a> {
    asking: &'a Asking<'a>,
    workload: &'a Workload,
    workspace: &'a Path,
    manifest: &'a Manifest,
    /// The commit the work is measured from.
    since: &'a str,
}

/// Read the change under every lens it needs before it is pushed, and push it only when each
/// lens that blocks has approved the commit about to be pushed. What blocks goes back to the
/// implementing agent, the gates run again on what it changed, and the commit is rewritten, in
/// as many rounds as the workload allows. A change that is still blocked when they are used
/// up is not pushed.
pub(super) fn read_before_push<W: Write>(
    asking: &Asking<'_>,
    workload: &Workload,
    workspace: &Path,
    manifest: &Manifest,
    since: &str,
    stream: &mut Stream<'_, W>,
) -> Result<(Outcome, String), Refused> {
    let Some(token) = asking.secrets.get(secrets::GITHUB_TOKEN) else {
        return Ok((Outcome::Failed, "no token to push with".to_owned()));
    };
    let pushing = Pushing {
        asking,
        workload,
        workspace,
        manifest,
        since,
    };
    // Everything spent so far is the implementation's.
    let mut marked = Marked::new();
    note_step(
        asking,
        stream,
        (StepKind::Implementation, "", 0, ""),
        &mut marked,
    );

    // The gates come first, and a gate that fails is not the end of the run: the agent is
    // resumed, told what the gate printed as data, and the gates run again, for as many turns
    // as there are rounds.
    let mut deferred =
        match pushing.fix_gates(workload.prepush_rounds, |fixes| fixes, &mut marked, stream)? {
            Ok(deferred) => deferred,
            Err(ended) => return Ok(ended),
        };

    ask_for_message(asking, workload, workspace, stream)?;
    if let Err(ended) = account_for_findings(asking, workload, workspace, stream)? {
        return Ok(ended);
    }
    let committed = match deliver::commit_locally(workload, workspace) {
        Ok(committed) => committed,
        Err(reason) => return Ok((Outcome::Failed, reason)),
    };

    if committed.kind == deliver::Kind::NothingToBringIn {
        return Ok((
            Outcome::Completed,
            "nothing to bring in: the branch already holds the base branch".to_owned(),
        ));
    }
    // A merge of the base alone has no change of the agent's to read.
    if committed.kind != deliver::Kind::MergeOnly
        && let Some(ended) = pushing.read_rounds(&committed, &mut deferred, &mut marked, stream)?
    {
        return Ok(ended);
    }

    publish(
        &Publishing {
            options: asking.options,
            workload,
            workspace,
            checked: (manifest, since),
            token,
            deferred: &deferred,
            committed: &committed,
            asking,
            secrets: asking.secrets,
        },
        stream,
    )
}

impl Pushing<'_> {
    /// Run the gates, and hand a failure of them back to the implementing agent to fix, up to
    /// `allowed` times. The revision is of the round `round_of` names for the fix it is, counting
    /// from one. The inner error is how the run ends instead of going on.
    fn fix_gates<W: Write>(
        &self,
        allowed: i32,
        round_of: impl Fn(i32) -> i32,
        marked: &mut Marked,
        stream: &mut Stream<'_, W>,
    ) -> Result<Result<Vec<deliver::Deferred>, (Outcome, String)>, Refused> {
        let mut fixes = 0;
        loop {
            let failed = match run_gates(
                self.manifest,
                self.workspace,
                self.since,
                self.asking.secrets,
                self.asking.options.heartbeat,
                self.asking.deadline,
                stream,
            )? {
                Ok(deferred) => return Ok(Ok(deferred)),
                Err(failed) => failed,
            };
            if fixes >= allowed || heph::process::cancelled() {
                return Ok(Err((Outcome::Failed, failed.with_output())));
            }
            fixes += 1;
            if let Some(ended) = self.revise(round_of(fixes), failed.checks, marked, stream)? {
                return Ok(Err(ended));
            }
        }
    }

    /// Hand `checks` to the implementing agent as a revision of `round`, and note the step. The
    /// agent that does not finish ends the run, which is what is returned.
    fn revise<W: Write>(
        &self,
        round: i32,
        checks: Vec<FailedCheck>,
        marked: &mut Marked,
        stream: &mut Stream<'_, W>,
    ) -> Result<Ending, Refused> {
        let asked = prepush::as_revision(self.workload, round, checks);
        step_started(stream, StepKind::Revision, round, "")?;
        let ended = agent::run(
            self.asking.adapter,
            &asked,
            self.workspace,
            self.asking.options.heartbeat,
            self.asking.secrets,
            self.asking.spent,
            stream,
        )?;
        step_finished(stream, StepKind::Revision, round, "", "")?;
        if let Some(ended) = ended.stops_the_run() {
            return Ok(Some(ended));
        }
        note_step(
            self.asking,
            stream,
            (StepKind::Revision, "", round, ""),
            marked,
        );
        Ok(None)
    }

    /// Read the commit round after round until each lens that blocks has approved it, handing
    /// what blocks back in between. The commit is amended as it is revised. `Some` is how the run
    /// ends instead of pushing.
    fn read_rounds<W: Write>(
        &self,
        committed: &deliver::Committed,
        deferred: &mut Vec<deliver::Deferred>,
        marked: &mut Marked,
        stream: &mut Stream<'_, W>,
    ) -> Result<Ending, Refused> {
        let rounds = self.workload.prepush_rounds;
        let reading = Reading {
            adapter: self.asking.adapter,
            heartbeat: self.asking.options.heartbeat,
            secrets: self.asking.secrets,
            spent: self.asking.spent,
        };
        let mut round = 1;
        loop {
            if heph::process::cancelled() {
                return Ok(Some((
                    Outcome::Failed,
                    "cancelled while the change was being read".to_owned(),
                )));
            }
            let head = match git_output(&["rev-parse", "HEAD"], self.workspace) {
                Ok(head) => head.trim().to_owned(),
                Err(reason) => return Ok(Some((Outcome::Failed, reason))),
            };
            let chosen =
                match lenses_needed(self.workload, self.manifest, self.workspace, self.since) {
                    Ok(chosen) => chosen,
                    Err(reason) => return Ok(Some((Outcome::Failed, reason))),
                };
            let mut unsatisfied = Vec::new();
            for lens in chosen {
                if let Some(blocking) =
                    self.read_lens(&reading, lens, round, &head, marked, stream)?
                {
                    unsatisfied.push(blocking);
                }
            }
            if unsatisfied.is_empty() {
                return Ok(None);
            }
            if round >= rounds {
                return Ok(Some((Outcome::Failed, not_pushed(&unsatisfied, rounds))));
            }
            if let Some(ended) =
                self.revise_round(round, &unsatisfied, committed, deferred, marked, stream)?
            {
                return Ok(Some(ended));
            }
            round += 1;
        }
    }

    /// Read the commit under one lens, and keep what the lens found. The lens and what it came
    /// to, when it is one that blocks and did not approve.
    fn read_lens<W: Write>(
        &self,
        reading: &Reading<'_>,
        lens: &Lens,
        round: i32,
        head: &str,
        marked: &mut Marked,
        stream: &mut Stream<'_, W>,
    ) -> Result<Option<(String, prepush::Outcome)>, Refused> {
        let said = self.read_with_tries(reading, lens, round, head, marked, stream)?;
        // A lens that does not block is read and reported, and never stops the push.
        let outcome = prepush::outcome(&said);
        // What a lens found is kept as it was found, and says what became of what it found
        // the round before. A reading that gave no verdict says nothing of either.
        match &outcome {
            prepush::Outcome::Approved => stream.keep_reading(&lens.pack, round, &[]),
            prepush::Outcome::Revise(found) => stream.keep_reading(&lens.pack, round, found),
            prepush::Outcome::Unread(_) => {}
        }
        Ok(
            (prepush::blocks(lens) && !matches!(outcome, prepush::Outcome::Approved))
                .then(|| (lens.pack.clone(), outcome)),
        )
    }

    /// Start a fresh reader for the lens, and another while the one before could not run. A
    /// reader that could not run is tried again in this round, so an outage of the API does not
    /// use up a round that is the implementing agent's chance to fix what the readers find. A
    /// verdict that was given is the reader's judgement and is not.
    fn read_with_tries<W: Write>(
        &self,
        reading: &Reading<'_>,
        lens: &Lens,
        round: i32,
        head: &str,
        marked: &mut Marked,
        stream: &mut Stream<'_, W>,
    ) -> Result<Result<Value, prepush::NoVerdict>, Refused> {
        let mut tries = 1;
        loop {
            step_started(stream, StepKind::Review, round, &lens.pack)?;
            let said = prepush::read(reading, self.workload, lens, self.workspace, head, stream)?;
            let verdict = said
                .as_ref()
                .ok()
                .and_then(|value| value["verdict"].as_str())
                .unwrap_or_default();
            step_finished(stream, StepKind::Review, round, &lens.pack, verdict)?;
            note_step(
                self.asking,
                stream,
                (StepKind::Review, &lens.pack, round, verdict),
                marked,
            );
            let again = match &said {
                Err(none) => {
                    tries < prepush::TRIES && none.retryable() && !heph::process::cancelled()
                }
                Ok(_) => false,
            };
            if !again {
                return Ok(said);
            }
            tries += 1;
            wait_before_trying_again();
        }
    }

    /// What blocks goes back to the implementing agent, as data. A lens that could not review has
    /// nothing to send back, so it is read again in the next round. What the agent changes is
    /// run through the gates, and the commit is rewritten with it.
    fn revise_round<W: Write>(
        &self,
        round: i32,
        unsatisfied: &[(String, prepush::Outcome)],
        committed: &deliver::Committed,
        deferred: &mut Vec<deliver::Deferred>,
        marked: &mut Marked,
        stream: &mut Stream<'_, W>,
    ) -> Result<Ending, Refused> {
        let findings: Vec<(&str, Vec<prepush::Finding>)> = unsatisfied
            .iter()
            .filter_map(|(pack, outcome)| match outcome {
                prepush::Outcome::Revise(found) => Some((pack.as_str(), found.clone())),
                _ => None,
            })
            .collect();
        if findings.is_empty() {
            return Ok(None);
        }
        if let Some(ended) = self.revise(round, prepush::failures(&findings), marked, stream)? {
            return Ok(Some(ended));
        }
        // A fix can break a gate: an unformatted file after the last edit is enough. As for
        // the first change, what the gate printed goes back to the agent instead of ending
        // the run with the work lost, once for each round, and the gates then decide.
        match self.fix_gates(1, |_| round, marked, stream)? {
            Ok(still_deferred) => *deferred = still_deferred,
            Err(ended) => return Ok(Some(ended)),
        }
        ask_for_message(self.asking, self.workload, self.workspace, stream)?;
        if let Err(reason) = deliver::settle_message(self.workload, self.workspace)
            .and_then(|()| deliver::amend_locally(committed, self.workspace))
        {
            return Ok(Some((Outcome::Failed, reason)));
        }
        Ok(None)
    }
}
