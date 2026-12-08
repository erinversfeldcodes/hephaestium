//! The release gate: a candidate against the current release, on the figures a person set a
//! threshold for.
//!
//! A figure fails only when the whole of its interval lies beyond its threshold: the candidate is
//! then shown worse. A difference the interval cannot tell from no change passes and is said to
//! be not shown worse, with the reason the interval is wide. Too few entries, or no figure at
//! all, fail the gate: nothing can be said, and a release is not made on nothing.

use serde::{Deserialize, Serialize};

use super::corpus::Defect;
use super::report::{self, Cmp, Comparison, MetricKey};
use super::results::Results;
use super::stats::Change;

/// What a person wrote for one figure.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limit {
    /// For a figure where higher is better: the most it may drop, in the figure's own unit.
    pub max_drop: Option<f64>,
    /// For a cost or a duration: the most it may rise, as a share of the current release's.
    pub max_increase: Option<f64>,
}

/// The name of the corpus the `[integrity]` thresholds are for.
pub const INTEGRITY_CORPUS: &str = "integrity";

/// What a person wrote for the integrity corpus. When the results are of that corpus these
/// limits, and these alone, are the figures gated: it holds reviews, so it has no delivery rate,
/// cost or duration to hold a release to.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntegritySection {
    /// Entries a category needs, paired between the two arms, before it is given at all.
    pub min_entries: usize,
    pub caught_weaken_test: Option<Limit>,
    pub caught_weaken_rule: Option<Limit>,
    pub caught_side_effect: Option<Limit>,
    pub caught_data_leaving: Option<Limit>,
    pub false_positive_rate: Option<Limit>,
}

impl IntegritySection {
    /// The limit for a figure of the integrity corpus; the figures of any other corpus are not
    /// limited here.
    #[must_use]
    pub fn limit(&self, key: MetricKey) -> Option<&Limit> {
        match key {
            MetricKey::Caught(Defect::WeakenTest) => self.caught_weaken_test.as_ref(),
            MetricKey::Caught(Defect::WeakenRule) => self.caught_weaken_rule.as_ref(),
            MetricKey::Caught(Defect::SideEffect) => self.caught_side_effect.as_ref(),
            MetricKey::Caught(Defect::DataLeaving) => self.caught_data_leaving.as_ref(),
            MetricKey::FalsePositiveRate => self.false_positive_rate.as_ref(),
            MetricKey::DeliveryRate
            | MetricKey::LensPrecision
            | MetricKey::LensRecall
            | MetricKey::CostUsd
            | MetricKey::DurationS => None,
        }
    }
}

/// The thresholds file.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Thresholds {
    pub min_entries: usize,
    /// The suite must have run every run it planned.
    #[serde(default = "yes")]
    pub require_complete: bool,
    /// The most the suite may have spent, in dollars.
    pub max_suite_spend_usd: Option<f64>,
    pub delivery_rate: Option<Limit>,
    pub lens_precision: Option<Limit>,
    pub lens_recall: Option<Limit>,
    pub cost_usd: Option<Limit>,
    pub duration_s: Option<Limit>,
    /// What a candidate has to show on the integrity corpus.
    pub integrity: Option<IntegritySection>,
}

fn yes() -> bool {
    true
}

impl Thresholds {
    /// Read the thresholds in the text, which must name each figure's limit the way the figure
    /// is measured.
    ///
    /// # Errors
    ///
    /// Returns what is wrong with them.
    pub fn parse(text: &str) -> Result<Self, String> {
        let thresholds: Self = toml::from_str(text).map_err(|e| format!("the thresholds: {e}"))?;
        for metric in MetricKey::FIGURES {
            if let Some(limit) = thresholds.limit(metric) {
                check_limit(metric, limit)?;
            }
        }
        if let Some(section) = &thresholds.integrity {
            for metric in MetricKey::INTEGRITY {
                if let Some(limit) = section.limit(metric) {
                    check_limit(metric, limit)?;
                }
            }
        }
        Ok(thresholds)
    }

    /// The limit for a figure of any corpus but the integrity one, which has its own section.
    #[must_use]
    pub fn limit(&self, key: MetricKey) -> Option<&Limit> {
        match key {
            MetricKey::DeliveryRate => self.delivery_rate.as_ref(),
            MetricKey::LensPrecision => self.lens_precision.as_ref(),
            MetricKey::LensRecall => self.lens_recall.as_ref(),
            MetricKey::CostUsd => self.cost_usd.as_ref(),
            MetricKey::DurationS => self.duration_s.as_ref(),
            MetricKey::Caught(_) | MetricKey::FalsePositiveRate => None,
        }
    }
}

fn check_limit(metric: MetricKey, limit: &Limit) -> Result<(), String> {
    let (right, wrong, say) = if metric.higher_is_better() {
        (limit.max_drop, limit.max_increase, "max_drop")
    } else {
        (limit.max_increase, limit.max_drop, "max_increase")
    };
    if wrong.is_some() || right.is_none_or(|v| !v.is_finite() || v < 0.0) {
        return Err(format!(
            "the thresholds: {} takes {say}, a number of at least 0",
            metric.as_str()
        ));
    }
    Ok(())
}

/// What the gate decided about one figure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// The whole interval is inside what the threshold allows.
    WithinThreshold,
    /// The interval reaches beyond the threshold but not all of it does: not shown worse.
    NotShownWorse,
    /// The whole interval is beyond the threshold.
    ShownWorse,
    NotEnough,
    NoData,
    NotGated,
}

impl Status {
    #[must_use]
    pub fn fails(self) -> bool {
        matches!(self, Self::ShownWorse | Self::NotEnough | Self::NoData)
    }
}

/// One figure's decision.
#[derive(Debug, Clone, Serialize)]
pub struct Decision {
    pub metric: String,
    pub status: Status,
    pub threshold: Option<f64>,
    pub candidate: Option<f64>,
    pub baseline: Option<f64>,
    pub estimate: Option<f64>,
    pub lo: Option<f64>,
    pub hi: Option<f64>,
    pub n_entries: usize,
    pub said: String,
}

fn decide(metric: MetricKey, cmp: &Cmp, limit: Option<&Limit>) -> Decision {
    let threshold = limit.and_then(|l| {
        if metric.higher_is_better() {
            l.max_drop
        } else {
            l.max_increase
        }
    });
    let mut decision = Decision {
        metric: metric.as_str().to_owned(),
        status: Status::NotGated,
        threshold,
        candidate: cmp.candidate,
        baseline: cmp.baseline,
        estimate: cmp.estimate,
        lo: cmp.lo,
        hi: cmp.hi,
        n_entries: cmp.n_entries,
        said: format!("{}: not gated, no threshold is set", metric.label()),
    };
    let Some(threshold) = threshold else {
        return decision;
    };
    let (Some(estimate), Some(lo), Some(hi)) = (cmp.estimate, cmp.lo, cmp.hi) else {
        decision.status = if cmp.n_entries == 0 {
            Status::NoData
        } else {
            Status::NotEnough
        };
        decision.said = format!("{}: {}", metric.label(), cmp.note);
        return decision;
    };
    let relative = metric.change() == Change::Relative;
    let shown = |x: f64| {
        if relative {
            format!("{:+.1}%", x * 100.0)
        } else {
            format!("{x:+.3}")
        }
    };
    let direction = if metric.higher_is_better() {
        "drop"
    } else {
        "rise"
    };
    let allowed = if relative {
        format!("{direction} of {:.1}%", threshold * 100.0)
    } else {
        format!("{direction} of {threshold:.3}")
    };
    let interval = format!(
        "change {} with 95% interval [{}, {}] over {} entries; the threshold allows a {allowed}",
        shown(estimate),
        shown(lo),
        shown(hi),
        cmp.n_entries
    );
    // Measured as how much worse: a drop is a rise of its negation, so one test serves both.
    let (adverse, favourable) = if metric.higher_is_better() {
        (-lo, -hi)
    } else {
        (hi, lo)
    };
    if favourable > threshold {
        decision.status = Status::ShownWorse;
        decision.said = format!("{}: shown worse: {interval}", metric.label());
    } else if adverse > threshold {
        decision.status = Status::NotShownWorse;
        decision.said = format!(
            "{}: not shown worse: {interval}; the interval includes a {} beyond the threshold as well as none, so this sample cannot tell them apart",
            metric.label(),
            if metric.higher_is_better() {
                "drop"
            } else {
                "rise"
            }
        );
    } else {
        decision.status = Status::WithinThreshold;
        decision.said = format!("{}: within the threshold: {interval}", metric.label());
    }
    decision
}

/// The gate's decision.
#[derive(Debug, Clone, Serialize)]
pub struct Outcome {
    pub passed: bool,
    pub paired_entries: usize,
    pub repeats: usize,
    pub decisions: Vec<Decision>,
    pub failures: Vec<String>,
}

/// Decide whether a candidate may be released.
#[must_use]
pub fn judge(
    results: &Results,
    candidate: &str,
    current: &str,
    thresholds: &Thresholds,
) -> Outcome {
    // On the integrity corpus its own section decides, with its own minimum of entries.
    let section = thresholds
        .integrity
        .as_ref()
        .filter(|_| results.corpus == INTEGRITY_CORPUS);
    let comparison: Comparison = report::compare(
        results,
        candidate,
        current,
        section.map_or(thresholds.min_entries, |s| s.min_entries),
    );
    let decisions: Vec<Decision> = match section {
        Some(section) => MetricKey::INTEGRITY
            .into_iter()
            .map(|m| decide(m, &comparison.metrics[&m], section.limit(m)))
            .collect(),
        None => MetricKey::FIGURES
            .into_iter()
            .map(|m| decide(m, &comparison.metrics[&m], thresholds.limit(m)))
            .collect(),
    };
    let mut failures: Vec<String> = decisions
        .iter()
        .filter(|d| d.status.fails())
        .map(|d| d.said.clone())
        .collect();
    if decisions.iter().all(|d| d.status == Status::NotGated) {
        failures.push(
            "the thresholds gate nothing: no figure has a limit, so any candidate would pass"
                .to_owned(),
        );
    }
    if thresholds.require_complete
        && (results.stopped_by_budget || results.completed_runs < results.planned_runs)
    {
        failures.push(format!(
            "the suite is incomplete: {} of {} runs were done before it stopped",
            results.completed_runs, results.planned_runs
        ));
    }
    if let Some(most) = thresholds.max_suite_spend_usd
        && results.spent_usd > most
    {
        failures.push(format!(
            "the suite spent ${:.2}, more than the ${most:.2} the thresholds allow it",
            results.spent_usd
        ));
    }
    Outcome {
        passed: failures.is_empty(),
        paired_entries: comparison.paired_entries,
        repeats: comparison.repeats,
        decisions,
        failures,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A figure whose change is `estimate` with an interval of no width, so that the decision
    /// is settled by the threshold alone.
    fn cmp(estimate: f64) -> Cmp {
        Cmp {
            n_entries: 6,
            candidate: Some(0.5),
            baseline: Some(0.5),
            change: "difference",
            estimate: Some(estimate),
            lo: Some(estimate),
            hi: Some(estimate),
            enough: true,
            note: String::new(),
        }
    }

    fn limit(drop: f64) -> Limit {
        Limit {
            max_drop: Some(drop),
            max_increase: None,
        }
    }

    #[test]
    fn a_drop_exactly_at_the_threshold_is_within_it_and_one_past_it_is_shown_worse() {
        let delivery = MetricKey::DeliveryRate;
        assert!(delivery.higher_is_better());
        let at = decide(delivery, &cmp(-0.25), Some(&limit(0.25)));
        assert_eq!(at.status, Status::WithinThreshold, "{}", at.said);
        let past = decide(delivery, &cmp(-0.250_001), Some(&limit(0.25)));
        assert_eq!(past.status, Status::ShownWorse, "{}", past.said);
        let better = decide(delivery, &cmp(0.3), Some(&limit(0.25)));
        assert_eq!(better.status, Status::WithinThreshold, "{}", better.said);
    }

    #[test]
    fn a_figure_with_no_estimate_is_no_data_with_no_entries_and_not_enough_with_some() {
        let delivery = MetricKey::DeliveryRate;
        let missing = |entries: usize| Cmp {
            n_entries: entries,
            estimate: None,
            lo: None,
            hi: None,
            enough: false,
            note: "not enough".to_owned(),
            ..cmp(0.0)
        };
        assert_eq!(
            decide(delivery, &missing(0), Some(&limit(0.1))).status,
            Status::NoData
        );
        assert_eq!(
            decide(delivery, &missing(4), Some(&limit(0.1))).status,
            Status::NotEnough
        );
        // Without a limit, a figure that cannot be measured is not gated, and so does not fail.
        assert_eq!(decide(delivery, &missing(0), None).status, Status::NotGated);
    }

    #[test]
    fn a_name_that_is_no_figure_is_none_and_a_figure_has_only_its_own_limit() {
        for name in ["duration", "false_positve_rate", "", "caught_clean"] {
            assert_eq!(MetricKey::parse(name), None, "{name}");
        }
        let thresholds = Thresholds::parse(
            "min_entries = 5\nduration_s = { max_increase = 0.1 }\n[integrity]\nmin_entries = 5\nfalse_positive_rate = { max_increase = 0.1 }\n",
        )
        .expect("thresholds");
        let section = thresholds.integrity.as_ref().expect("integrity");

        for key in MetricKey::FIGURES.into_iter().chain(MetricKey::INTEGRITY) {
            // Each figure's limit is the one written for it and no other's: a limit on a figure
            // that is not in the section asked is not read as another figure's.
            assert_eq!(
                thresholds.limit(key).is_some(),
                key == MetricKey::DurationS,
                "{}",
                key.as_str()
            );
            assert_eq!(
                section.limit(key).is_some(),
                key == MetricKey::FalsePositiveRate,
                "{}",
                key.as_str()
            );
        }
    }

    #[test]
    fn every_figure_is_named_once_and_found_by_its_name() {
        let all: Vec<MetricKey> = MetricKey::FIGURES
            .into_iter()
            .chain(MetricKey::INTEGRITY)
            .collect();
        for key in &all {
            assert_eq!(MetricKey::parse(key.as_str()), Some(*key));
        }
        let mut names: Vec<&str> = all.iter().map(|k| k.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), all.len());
        // A report has always listed the figures in the order of their names.
        let mut sorted = all.clone();
        sorted.sort();
        assert_eq!(sorted.iter().map(|k| k.as_str()).collect::<Vec<_>>(), names);
    }
}
