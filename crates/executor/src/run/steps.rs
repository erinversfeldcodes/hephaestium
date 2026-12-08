//! The agents a run starts, one after another, as the run says them: when each begins and ends,
//! and what each spent.

use std::collections::BTreeMap;
use std::io::Write;

use contracts::v1alpha1::event::Kind;
use contracts::v1alpha1::step::Kind as StepKind;
use contracts::v1alpha1::{CostTotal, Step, StepFinished, StepStarted, TokenBreakdown};

use super::{Asking, Refused};
use crate::stream::{Spent, Stream};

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

/// Record a step that has ended: the agent that ran, for what, and what the run spent since
/// `marked`, which is then what the run has spent so far.
pub(super) fn note_step<W: Write>(
    asking: &Asking<'_>,
    stream: &Stream<'_, W>,
    (kind, lens, round, verdict): (StepKind, &str, i32, &str),
    marked: &mut BTreeMap<(i32, i32), Spent>,
) {
    let now = stream.costs().clone();
    asking.steps.borrow_mut().push(Step {
        kind: kind as i32,
        lens: lens.to_owned(),
        round,
        verdict: verdict.to_owned(),
        costs: spent_between(marked, &now),
        models: stream.step_models(),
    });
    *marked = now;
}
