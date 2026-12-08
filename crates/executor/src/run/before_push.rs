//! Reading the change under its lenses before it is pushed, and handing what blocks back to the agent that made it.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::time::Duration;

use contracts::v1alpha1::event::Kind;
use contracts::v1alpha1::finished::Outcome;
use contracts::v1alpha1::step::Kind as StepKind;
use contracts::v1alpha1::{
    CostTotal, Lens, Step, StepFinished, StepStarted, TokenBreakdown, Workload,
};
use heph::manifest::Manifest;

use super::delivery::{Publishing, publish};
use super::gates::run_gates;
use super::git::{changed_files, git_output};
use super::revision::{account_for_findings, ask_for_message};
use super::{Asking, Refused, environment};
use crate::agent::{self, End};
use crate::deliver;
use crate::prepush::{self, Reading};
use crate::secrets::{self};
use crate::stream::{Spent, Stream};

/// Whether the run reads its own change under lenses before it pushes: it was given lenses and
/// rounds to read them in. A workload that is itself a read is never one that reads.
pub(super) fn reads_before_push(workload: &Workload) -> bool {
    !workload.lenses.is_empty() && workload.prepush_rounds > 0 && !workload.reads_only()
}

/// Say that the agent of a step has started: its events follow, and this is what tells one
/// agent's from another's. The kind is the run record's, whose values the event's mirror.
pub(super) fn step_started<W: Write>(
    stream: &mut Stream<'_, W>,
    kind: StepKind,
    round: i32,
    lens: &str,
) -> Result<(), Refused> {
    stream.emit(Kind::StepStarted(StepStarted {
        kind: kind as i32,
        round,
        lens: lens.to_owned(),
    }))?;
    Ok(())
}

/// Say that the agent of a step has ended, and for a reading what it ended in.
pub(super) fn step_finished<W: Write>(
    stream: &mut Stream<'_, W>,
    kind: StepKind,
    round: i32,
    lens: &str,
    verdict: &str,
) -> Result<(), Refused> {
    stream.emit(Kind::StepFinished(StepFinished {
        kind: kind as i32,
        round,
        lens: lens.to_owned(),
        verdict: verdict.to_owned(),
    }))?;
    Ok(())
}

/// What a step spent: what the run had spent after it, less what it had before. The parts of a
/// token cost are taken the same way, and a step whose runtime gave none has none.
pub(super) fn spent_between(
    before: &BTreeMap<(i32, i32), Spent>,
    after: &BTreeMap<(i32, i32), Spent>,
) -> Vec<CostTotal> {
    after
        .iter()
        .filter_map(|(&(unit, source), now)| {
            let was = before.get(&(unit, source)).cloned().unwrap_or_default();
            let amount = now.amount - was.amount;
            (amount > 0.0).then(|| CostTotal {
                unit,
                amount,
                source,
                breakdown: parts_between(was.breakdown.as_ref(), now.breakdown.as_ref()),
            })
        })
        .collect()
}

/// The parts of tokens a step spent: those after it, less those before. None when no part
/// grew, which is a step whose runtime did not say how its tokens were made up.
fn parts_between(
    before: Option<&TokenBreakdown>,
    after: Option<&TokenBreakdown>,
) -> Option<TokenBreakdown> {
    let now = after?;
    let was = before.copied().unwrap_or_default();
    let spent = TokenBreakdown {
        input: now.input - was.input,
        output: now.output - was.output,
        cache_creation: now.cache_creation - was.cache_creation,
        cache_read: now.cache_read - was.cache_read,
    };
    let grew = [
        spent.input,
        spent.output,
        spent.cache_creation,
        spent.cache_read,
    ]
    .iter()
    .any(|part| *part > 0.0);
    grew.then_some(spent)
}

/// Record a step: the agent that ran, for what, and what it spent.
pub(super) fn note_step(
    asking: &Asking<'_>,
    kind: StepKind,
    lens: &str,
    round: i32,
    verdict: &str,
    (costs, models): (Vec<CostTotal>, Vec<String>),
) {
    asking.steps.borrow_mut().push(Step {
        kind: kind as i32,
        lens: lens.to_owned(),
        round,
        verdict: verdict.to_owned(),
        costs,
        models,
    });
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

/// Read the change under every lens it needs before it is pushed, and push it only when each
/// lens that blocks has approved the commit about to be pushed. What blocks goes back to the
/// implementing agent, the gates run again on what it changed, and the commit is rewritten, in
/// as many rounds as the workload allows. A change that is still blocked when they are used
/// up is not pushed.
#[allow(
    clippy::too_many_lines,
    reason = "one loop, read top to bottom: read, decide, revise, gate, amend, push"
)]
pub(super) fn read_before_push<W: Write>(
    asking: &Asking<'_>,
    workload: &Workload,
    workspace: &Path,
    manifest: &Manifest,
    since: &str,
    stream: &mut Stream<'_, W>,
) -> Result<(Outcome, String), Refused> {
    let (options, secrets) = (asking.options, asking.secrets);
    let Some(token) = secrets.get(secrets::GITHUB_TOKEN) else {
        return Ok((Outcome::Failed, "no token to push with".to_owned()));
    };
    // Everything spent so far is the implementation's.
    let mut marked = stream.costs().clone();
    note_step(
        asking,
        StepKind::Implementation,
        "",
        0,
        "",
        (
            spent_between(&BTreeMap::new(), &marked),
            stream.step_models(),
        ),
    );

    // The gates come first, and a gate that fails is not the end of the run: the agent is
    // resumed, told what the gate printed as data, and the gates run again, for as many turns
    // as there are rounds.
    let mut fixes = 0;
    let mut deferred = loop {
        match run_gates(
            manifest,
            workspace,
            since,
            secrets,
            options.heartbeat,
            asking.deadline,
            stream,
        )? {
            Ok(deferred) => break deferred,
            Err(failed) => {
                if fixes >= workload.prepush_rounds || heph::process::cancelled() {
                    return Ok((Outcome::Failed, failed.with_output()));
                }
                fixes += 1;
                let asked = prepush::as_revision(workload, fixes, failed.checks);
                step_started(stream, StepKind::Revision, fixes, "")?;
                let ended = agent::run(
                    asking.adapter,
                    &asked,
                    workspace,
                    options.heartbeat,
                    secrets,
                    asking.spent,
                    stream,
                )?;
                step_finished(stream, StepKind::Revision, fixes, "", "")?;
                match ended {
                    End::Done => {}
                    End::Failed(reason) => return Ok((Outcome::Failed, reason)),
                    End::TimedOut(reason) => return Ok((Outcome::TimedOut, reason)),
                    End::Cancelled => return Ok((Outcome::Failed, String::new())),
                }
                let now = stream.costs().clone();
                note_step(
                    asking,
                    StepKind::Revision,
                    "",
                    fixes,
                    "",
                    (spent_between(&marked, &now), stream.step_models()),
                );
                marked = now;
            }
        }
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
    let merge_only = committed.kind == deliver::Kind::MergeOnly;
    let reading = Reading {
        adapter: asking.adapter,
        heartbeat: options.heartbeat,
        secrets,
        spent: asking.spent,
    };
    let rounds = if merge_only {
        0
    } else {
        workload.prepush_rounds
    };
    let mut round = 1;
    loop {
        if merge_only {
            break;
        }
        if heph::process::cancelled() {
            return Ok((
                Outcome::Failed,
                "cancelled while the change was being read".to_owned(),
            ));
        }
        let head = match git_output(&["rev-parse", "HEAD"], workspace) {
            Ok(head) => head.trim().to_owned(),
            Err(reason) => return Ok((Outcome::Failed, reason)),
        };
        let chosen = match lenses_needed(workload, manifest, workspace, since) {
            Ok(chosen) => chosen,
            Err(reason) => return Ok((Outcome::Failed, reason)),
        };

        // Every chosen lens reads the commit, each with a fresh agent.
        let mut unsatisfied: Vec<(String, prepush::Outcome)> = Vec::new();
        for lens in chosen {
            // A reader that could not run is tried again in this round, so an outage of the
            // API does not use up a round that is the implementing agent's chance to fix what
            // the readers find. A verdict that was given is the reader's judgement and is not.
            let mut tries = 1;
            let said = loop {
                step_started(stream, StepKind::Review, round, &lens.pack)?;
                let said = prepush::read(&reading, workload, lens, workspace, &head, stream)?;
                let now = stream.costs().clone();
                let verdict = said
                    .as_ref()
                    .ok()
                    .and_then(|value| value["verdict"].as_str())
                    .unwrap_or_default();
                step_finished(stream, StepKind::Review, round, &lens.pack, verdict)?;
                note_step(
                    asking,
                    StepKind::Review,
                    &lens.pack,
                    round,
                    verdict,
                    (spent_between(&marked, &now), stream.step_models()),
                );
                marked = now;
                let again = match &said {
                    Err(none) => {
                        tries < prepush::TRIES && none.retryable() && !heph::process::cancelled()
                    }
                    Ok(_) => false,
                };
                if !again {
                    break said;
                }
                tries += 1;
                wait_before_trying_again();
            };
            // A lens that does not block is read and reported, and never stops the push.
            let outcome = prepush::outcome(&said);
            // What a lens found is kept as it was found, and says what became of what it found
            // the round before. A reading that gave no verdict says nothing of either.
            match &outcome {
                prepush::Outcome::Approved => stream.keep_reading(&lens.pack, round, &[]),
                prepush::Outcome::Revise(found) => stream.keep_reading(&lens.pack, round, found),
                prepush::Outcome::Unread(_) => {}
            }
            if prepush::blocks(lens) && !matches!(outcome, prepush::Outcome::Approved) {
                unsatisfied.push((lens.pack.clone(), outcome));
            }
        }
        if unsatisfied.is_empty() {
            break;
        }
        if round >= rounds {
            return Ok((Outcome::Failed, not_pushed(&unsatisfied, rounds)));
        }

        // What blocks goes back to the implementing agent, as data. A lens that could not
        // review has nothing to send back, so it is read again in the next round.
        let findings: Vec<(&str, Vec<prepush::Finding>)> = unsatisfied
            .iter()
            .filter_map(|(pack, outcome)| match outcome {
                prepush::Outcome::Revise(found) => Some((pack.as_str(), found.clone())),
                _ => None,
            })
            .collect();
        if !findings.is_empty() {
            let asked = prepush::as_revision(workload, round, prepush::failures(&findings));
            step_started(stream, StepKind::Revision, round, "")?;
            let ended = agent::run(
                asking.adapter,
                &asked,
                workspace,
                options.heartbeat,
                secrets,
                asking.spent,
                stream,
            )?;
            step_finished(stream, StepKind::Revision, round, "", "")?;
            match ended {
                End::Done => {}
                End::Failed(reason) => return Ok((Outcome::Failed, reason)),
                End::TimedOut(reason) => return Ok((Outcome::TimedOut, reason)),
                End::Cancelled => return Ok((Outcome::Failed, String::new())),
            }
            let now = stream.costs().clone();
            note_step(
                asking,
                StepKind::Revision,
                "",
                round,
                "",
                (spent_between(&marked, &now), stream.step_models()),
            );
            marked = now;
            // A fix can break a gate: an unformatted file after the last edit is enough. As for
            // the first change, what the gate printed goes back to the agent instead of ending
            // the run with the work lost, once for each round, and the gates then decide.
            let mut handed_back = false;
            loop {
                let failed = match run_gates(
                    manifest,
                    workspace,
                    since,
                    secrets,
                    options.heartbeat,
                    asking.deadline,
                    stream,
                )? {
                    Ok(still_deferred) => {
                        deferred = still_deferred;
                        break;
                    }
                    Err(failed) => failed,
                };
                if handed_back || heph::process::cancelled() {
                    return Ok((Outcome::Failed, failed.with_output()));
                }
                handed_back = true;
                let asked = prepush::as_revision(workload, round, failed.checks);
                step_started(stream, StepKind::Revision, round, "")?;
                let ended = agent::run(
                    asking.adapter,
                    &asked,
                    workspace,
                    options.heartbeat,
                    secrets,
                    asking.spent,
                    stream,
                )?;
                step_finished(stream, StepKind::Revision, round, "", "")?;
                match ended {
                    End::Done => {}
                    End::Failed(reason) => return Ok((Outcome::Failed, reason)),
                    End::TimedOut(reason) => return Ok((Outcome::TimedOut, reason)),
                    End::Cancelled => return Ok((Outcome::Failed, String::new())),
                }
                let now = stream.costs().clone();
                note_step(
                    asking,
                    StepKind::Revision,
                    "",
                    round,
                    "",
                    (spent_between(&marked, &now), stream.step_models()),
                );
                marked = now;
            }
            ask_for_message(asking, workload, workspace, stream)?;
            if let Err(reason) = deliver::settle_message(workload, workspace)
                .and_then(|()| deliver::amend_locally(&committed, workspace))
            {
                return Ok((Outcome::Failed, reason));
            }
        }
        round += 1;
    }

    publish(
        &Publishing {
            options,
            workload,
            workspace,
            checked: (manifest, since),
            token,
            deferred: &deferred,
            committed: &committed,
            asking,
            secrets,
        },
        stream,
    )
}
