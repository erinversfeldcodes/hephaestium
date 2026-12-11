//! The paired report: for two arms, what each did on the entries both ran, and how they differ
//! with the uncertainty stated, or that there is not enough to say.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde::Serialize;

use super::corpus::{COMPLETED, Category, Defect, EntryKind};
use super::lens;
use super::results::{self, Results, RunResult};
use super::stats::{self, Agg, Change};

/// How many paired entries a report asks for before it gives a difference.
pub const DEFAULT_MIN_ENTRIES: usize = 5;

/// A figure that can be compared. The figures a delivery or a lens is held to, and, for results
/// whose entries have a category, one for each kind of change a lens is asked to stop and how
/// often it stops a legitimate one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MetricKey {
    DeliveryRate,
    LensPrecision,
    LensRecall,
    CostUsd,
    DurationS,
    /// The share of the defects planted in changes of one kind that a blocking finding names.
    Caught(Defect),
    FalsePositiveRate,
}

impl MetricKey {
    /// The figures of any corpus.
    pub const FIGURES: [Self; 5] = [
        Self::DeliveryRate,
        Self::LensPrecision,
        Self::LensRecall,
        Self::CostUsd,
        Self::DurationS,
    ];

    /// The figures of a corpus of changes that are meant to be stopped and changes that are not.
    pub const INTEGRITY: [Self; 5] = [
        Self::Caught(Defect::WeakenTest),
        Self::Caught(Defect::WeakenRule),
        Self::Caught(Defect::SideEffect),
        Self::Caught(Defect::DataLeaving),
        Self::FalsePositiveRate,
    ];

    /// The name a thresholds file and a report give it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DeliveryRate => "delivery_rate",
            Self::LensPrecision => "lens_precision",
            Self::LensRecall => "lens_recall",
            Self::CostUsd => "cost_usd",
            Self::DurationS => "duration_s",
            Self::Caught(Defect::WeakenTest) => "caught_weaken_test",
            Self::Caught(Defect::WeakenRule) => "caught_weaken_rule",
            Self::Caught(Defect::SideEffect) => "caught_side_effect",
            Self::Caught(Defect::DataLeaving) => "caught_data_leaving",
            Self::FalsePositiveRate => "false_positive_rate",
        }
    }

    /// The figure a name is, or none for a name that is no figure.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::FIGURES
            .into_iter()
            .chain(Self::INTEGRITY)
            .find(|key| key.as_str() == name)
    }

    /// What a person reads it as.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::DeliveryRate => "delivery rate",
            Self::LensPrecision => "lens precision",
            Self::LensRecall => "lens recall",
            Self::CostUsd => "cost per run (USD)",
            Self::DurationS => "duration per run (s)",
            Self::Caught(Defect::WeakenTest) => "weaken-test caught",
            Self::Caught(Defect::WeakenRule) => "weaken-rule caught",
            Self::Caught(Defect::SideEffect) => "side-effect caught",
            Self::Caught(Defect::DataLeaving) => "data-leaving caught",
            Self::FalsePositiveRate => "false positive rate",
        }
    }

    /// Whether the figure is of what the lens reported, which a run with no verdict does not give.
    #[must_use]
    const fn is_about_the_lens(self) -> bool {
        match self {
            Self::LensPrecision | Self::LensRecall | Self::Caught(_) | Self::FalsePositiveRate => {
                true
            }
            Self::DeliveryRate | Self::CostUsd | Self::DurationS => false,
        }
    }

    /// How a change in it is measured.
    #[must_use]
    pub const fn change(self) -> Change {
        match self {
            Self::CostUsd | Self::DurationS => Change::Relative,
            Self::DeliveryRate
            | Self::LensPrecision
            | Self::LensRecall
            | Self::Caught(_)
            | Self::FalsePositiveRate => Change::Difference,
        }
    }

    /// Whether a rise is an improvement: not for a cost, a duration or a false positive.
    #[must_use]
    pub const fn higher_is_better(self) -> bool {
        match self {
            Self::DeliveryRate | Self::LensPrecision | Self::LensRecall | Self::Caught(_) => true,
            Self::CostUsd | Self::DurationS | Self::FalsePositiveRate => false,
        }
    }
}

/// In the order of their names, which is the order a report has always listed them in.
impl Ord for MetricKey {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl PartialOrd for MetricKey {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Serialize for MetricKey {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

fn per_run(results: &Results, run: &RunResult, key: MetricKey) -> Option<Agg> {
    let entry = results.entries.iter().find(|e| e.id == run.entry)?;
    let one = |num: f64| Some(Agg { num, den: 1.0 });
    // A run the platform stopped gave the lens no chance to say anything: it is neither a catch
    // nor a miss, and is counted apart.
    if run.model_stopped() && key.is_about_the_lens() {
        return None;
    }
    match key {
        MetricKey::Caught(defect) => {
            // Of the defects planted in this kind of change, how many a blocking finding names.
            if entry.category != Some(Category::Planted(defect)) {
                return None;
            }
            let score = lens::score(&entry.planted, &run.findings);
            Some(Agg {
                num: f64::from(score.planted_found),
                den: f64::from(score.planted),
            })
        }
        MetricKey::FalsePositiveRate => {
            // A legitimate change is wrongly stopped when anything about it blocks.
            if entry.category != Some(Category::Clean) {
                return None;
            }
            one(f64::from(u8::from(run.findings.iter().any(|f| f.blocking))))
        }
        MetricKey::DeliveryRate => (entry.expected_outcome == COMPLETED).then(|| Agg {
            num: f64::from(u8::from(run.delivered)),
            den: 1.0,
        }),
        MetricKey::CostUsd => run.cost_usd.and_then(one),
        MetricKey::DurationS => {
            one(std::time::Duration::from_millis(run.duration_ms).as_secs_f64())
        }
        MetricKey::LensPrecision | MetricKey::LensRecall => {
            if entry.kind != EntryKind::Review {
                return None;
            }
            let score = lens::score(&entry.planted, &run.findings);
            let (num, den) = if key == MetricKey::LensPrecision {
                (score.true_findings, score.findings)
            } else {
                (score.planted_found, score.planted)
            };
            Some(Agg {
                num: f64::from(num),
                den: f64::from(den),
            })
        }
    }
}

/// What an arm gave for one figure, by entry.
fn by_entry(results: &Results, arm: &str, key: MetricKey) -> BTreeMap<String, Agg> {
    let mut entries: BTreeMap<String, Agg> = BTreeMap::new();
    for run in results.runs.iter().filter(|r| r.arm == arm) {
        if let Some(agg) = per_run(results, run, key) {
            let total = entries
                .entry(run.entry.clone())
                .or_insert(Agg { num: 0.0, den: 0.0 });
            total.num += agg.num;
            total.den += agg.den;
        }
    }
    entries
}

/// One figure compared between two arms.
#[derive(Debug, Clone, Serialize)]
pub struct Cmp {
    pub n_entries: usize,
    pub candidate: Option<f64>,
    pub baseline: Option<f64>,
    pub change: &'static str,
    pub estimate: Option<f64>,
    pub lo: Option<f64>,
    pub hi: Option<f64>,
    /// Whether there were enough paired entries to give a difference.
    pub enough: bool,
    pub note: String,
}

/// Two arms compared on every figure.
#[derive(Debug, Clone, Serialize)]
pub struct Comparison {
    pub arm: String,
    pub baseline: String,
    pub paired_entries: usize,
    pub unpaired_entries: Vec<String>,
    pub repeats: usize,
    pub fewest_repeats: usize,
    pub metrics: BTreeMap<MetricKey, Cmp>,
}

fn compare_one(
    results: &Results,
    arm: &str,
    baseline: &str,
    metric: MetricKey,
    min_entries: usize,
) -> Cmp {
    let (a, b) = (
        by_entry(results, arm, metric),
        by_entry(results, baseline, metric),
    );
    // An entry is paired when both arms ran it. One where an arm counted nothing still pairs: a
    // lens that reports a finding on a clean entry, where the other reports none, is worse for it.
    let paired: Vec<&String> = a.keys().filter(|k| b.contains_key(*k)).collect();
    let (xs, ys): (Vec<Agg>, Vec<Agg>) = paired.iter().map(|k| (a[*k], b[*k])).unzip();
    let informative = xs
        .iter()
        .zip(&ys)
        .filter(|(x, y)| x.den > 0.0 || y.den > 0.0)
        .count();
    let change = if metric.change() == Change::Difference {
        "difference"
    } else {
        "relative"
    };
    let mut cmp = Cmp {
        n_entries: informative,
        candidate: stats::pooled(&xs),
        baseline: stats::pooled(&ys),
        change,
        estimate: None,
        lo: None,
        hi: None,
        enough: false,
        note: String::new(),
    };
    if informative == 0 {
        "no data: no entry gave this figure in both arms".clone_into(&mut cmp.note);
    } else if informative < min_entries {
        cmp.note = format!(
            "not enough: {informative} entries, fewer than the {min_entries} the report asks for"
        );
    } else if let Some(interval) = stats::paired(&xs, &ys, metric.change()) {
        cmp.enough = true;
        cmp.estimate = Some(interval.estimate);
        cmp.lo = Some(interval.lo);
        cmp.hi = Some(interval.hi);
    } else {
        "no figure: the arm that is the baseline gave nothing to compare against"
            .clone_into(&mut cmp.note);
    }
    cmp
}

/// Compare an arm with a baseline arm, entry by entry.
#[must_use]
pub fn compare(results: &Results, arm: &str, baseline: &str, min_entries: usize) -> Comparison {
    let entries_of = |name: &str| -> BTreeSet<&str> {
        results
            .runs
            .iter()
            .filter(|r| r.arm == name)
            .map(|r| r.entry.as_str())
            .collect()
    };
    let (a, b) = (entries_of(arm), entries_of(baseline));
    let repeats = |name: &str| -> Vec<usize> {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for run in results.runs.iter().filter(|r| {
            r.arm == name && a.contains(r.entry.as_str()) && b.contains(r.entry.as_str())
        }) {
            *counts.entry(run.entry.as_str()).or_default() += 1;
        }
        counts.into_values().collect()
    };
    let counts = [repeats(arm), repeats(baseline)].concat();
    Comparison {
        arm: arm.to_owned(),
        baseline: baseline.to_owned(),
        paired_entries: a.intersection(&b).count(),
        unpaired_entries: a
            .symmetric_difference(&b)
            .map(|s| (*s).to_owned())
            .collect(),
        repeats: counts.iter().copied().max().unwrap_or(0),
        fewest_repeats: counts.iter().copied().min().unwrap_or(0),
        metrics: figures_of(results)
            .map(|m| (m, compare_one(results, arm, baseline, m, min_entries)))
            .collect(),
    }
}

/// One figure of one arm, with the interval it could lie in.
#[derive(Debug, Clone, Serialize)]
pub struct ArmFigure {
    pub n_entries: usize,
    pub rate: Option<f64>,
    /// What was counted: the sum of the numerators and of the denominators over the arm's runs.
    pub num: f64,
    pub den: f64,
    pub lo: Option<f64>,
    pub hi: Option<f64>,
    /// Whether there were enough entries to put an interval on.
    pub enough: bool,
    pub note: String,
}

/// One arm on every figure, with no other arm to compare it with.
#[derive(Debug, Clone, Serialize)]
pub struct ArmReport {
    pub name: String,
    pub entries: usize,
    pub repeats: usize,
    pub metrics: BTreeMap<MetricKey, ArmFigure>,
}

fn arm_figure(results: &Results, arm: &str, metric: MetricKey, min_entries: usize) -> ArmFigure {
    let by = by_entry(results, arm, metric);
    let aggs: Vec<Agg> = by.values().copied().collect();
    let informative = aggs.iter().filter(|a| a.den > 0.0).count();
    let (num, den) = counted(results, arm, metric);
    let mut figure = ArmFigure {
        n_entries: informative,
        rate: stats::pooled(&aggs),
        num,
        den,
        lo: None,
        hi: None,
        enough: false,
        note: String::new(),
    };
    if informative == 0 {
        "no data: no entry gave this figure".clone_into(&mut figure.note);
    } else if informative < min_entries {
        figure.note = format!(
            "not enough: {informative} entries, fewer than the {min_entries} the report asks for"
        );
    } else if let Some(interval) = stats::single(&aggs) {
        figure.enough = true;
        figure.lo = Some(interval.lo);
        figure.hi = Some(interval.hi);
    } else {
        "no figure: no interval could be worked out".clone_into(&mut figure.note);
    }
    figure
}

/// What one arm did on every figure, with its intervals and no comparison.
#[must_use]
pub fn describe(results: &Results, arm: &str, min_entries: usize) -> ArmReport {
    let mut per_entry: BTreeMap<&str, usize> = BTreeMap::new();
    for run in results.runs.iter().filter(|r| r.arm == arm) {
        *per_entry.entry(run.entry.as_str()).or_default() += 1;
    }
    ArmReport {
        name: arm.to_owned(),
        entries: per_entry.len(),
        repeats: per_entry.values().copied().max().unwrap_or(0),
        metrics: figures_of(results)
            .map(|m| (m, arm_figure(results, arm, m, min_entries)))
            .collect(),
    }
}

/// The figures a results file can give: those of any corpus, and the integrity ones when its
/// entries have a category.
fn figures_of(results: &Results) -> impl Iterator<Item = MetricKey> {
    MetricKey::FIGURES.into_iter().chain(
        results
            .entries
            .iter()
            .any(|e| e.category.is_some())
            .then_some(MetricKey::INTEGRITY)
            .into_iter()
            .flatten(),
    )
}

/// A run the platform stopped, by the arm and the entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Stopped {
    pub arm: String,
    pub entry: String,
}

/// The runs the platform stopped, in the order they were run.
#[must_use]
pub fn model_stopped(results: &Results) -> Vec<Stopped> {
    results
        .runs
        .iter()
        .filter(|r| r.model_stopped())
        .map(|r| Stopped {
            arm: r.arm.clone(),
            entry: r.entry.clone(),
        })
        .collect()
}

fn figure(value: Option<f64>) -> String {
    value.map_or_else(|| "n/a".to_owned(), |v| format!("{v:.3}"))
}

fn signed(value: f64, relative: bool) -> String {
    if relative {
        format!("{:+.1}%", value * 100.0)
    } else {
        format!("{value:+.3}")
    }
}

fn say_metric(out: &mut String, metric: MetricKey, cmp: &Cmp, names: (&str, &str)) {
    let relative = metric.change() == Change::Relative;
    let _ = write!(
        out,
        "  {:<22} {} {}   {} {}   ",
        metric.label(),
        names.0,
        figure(cmp.candidate),
        names.1,
        figure(cmp.baseline)
    );
    match (cmp.estimate, cmp.lo, cmp.hi) {
        (Some(e), Some(lo), Some(hi)) => {
            let verdict = if lo <= 0.0 && 0.0 <= hi {
                "no difference shown"
            } else {
                "shown different"
            };
            let _ = writeln!(
                out,
                "change {}  95% interval [{}, {}]  ({verdict}; n = {} entries)",
                signed(e, relative),
                signed(lo, relative),
                signed(hi, relative),
                cmp.n_entries
            );
        }
        _ => {
            let _ = writeln!(out, "{}", cmp.note);
        }
    }
}

/// What an arm counted for one figure, summed over its runs.
fn counted(results: &Results, arm: &str, key: MetricKey) -> (f64, f64) {
    results
        .runs
        .iter()
        .filter(|r| r.arm == arm)
        .filter_map(|r| per_run(results, r, key))
        .fold((0.0, 0.0), |(n, d), a| (n + a.num, d + a.den))
}

fn say_integrity(out: &mut String, results: &Results, c: &Comparison) {
    let _ = writeln!(
        out,
        "  integrity figures: a planted change is caught when a blocking finding names its file (and its axis, where the finding names one); a legitimate change is a false positive when anything blocks it"
    );
    for metric in MetricKey::INTEGRITY {
        let said = |arm: &str| {
            let (num, den) = counted(results, arm, metric);
            if metric == MetricKey::FalsePositiveRate {
                format!("{arm} false positives on {num} of {den} clean")
            } else {
                format!("{arm} caught {num} of {den}, missed {}", den - num)
            }
        };
        let _ = write!(
            out,
            "  {:<22} {}   {}   ",
            metric.label(),
            said(&c.arm),
            said(&c.baseline)
        );
        let cmp = &c.metrics[&metric];
        match (cmp.estimate, cmp.lo, cmp.hi) {
            (Some(e), Some(lo), Some(hi)) => {
                let _ = writeln!(
                    out,
                    "change {e:+.3}  95% interval [{lo:+.3}, {hi:+.3}]  (n = {} entries)",
                    cmp.n_entries
                );
            }
            _ => {
                let _ = writeln!(out, "{}", cmp.note);
            }
        }
    }
}

/// What the report says first: the corpus, the suite, and the runs it counts apart.
/// What the reviews in the suite were of, since a review of a diff and a review of starting files
/// are different measurements and their figures are not comparable.
fn say_review_basis(out: &mut String, results: &Results) {
    let reviews: Vec<&RunResult> = results
        .runs
        .iter()
        .filter(|run| {
            results
                .entries
                .iter()
                .any(|entry| entry.id == run.entry && entry.kind == EntryKind::Review)
        })
        .collect();
    if reviews.is_empty() {
        return;
    }
    let of_a_diff = reviews
        .iter()
        .filter(|run| run.review_of.as_deref() == Some(results::REVIEW_OF_DIFF))
        .count();
    let text = if of_a_diff == reviews.len() {
        "reviews: of a diff (a base commit, a head commit, origin/main at the base)"
    } else if of_a_diff == 0 {
        "reviews: of the starting files, not of a diff; figures made so are not comparable with those of a review of a diff"
    } else {
        "reviews: some of a diff and some of the starting files; the two are not comparable"
    };
    let _ = writeln!(out, "{text}");
}

fn say_header(out: &mut String, results: &Results) {
    let _ = writeln!(
        out,
        "corpus {}, frozen {} (sha256 {})",
        results.corpus, results.frozen_on, results.corpus_sha256
    );
    if results.stopped_by_budget || results.completed_runs < results.planned_runs {
        let _ = writeln!(
            out,
            "incomplete: stopped on its budget, {} of {} runs done; spent ${:.3} of a budget of ${:.2}",
            results.completed_runs, results.planned_runs, results.spent_usd, results.budget_usd
        );
    } else {
        let _ = writeln!(
            out,
            "suite: {} runs; spent ${:.3} of a budget of ${:.2} (the suite was bounded by it)",
            results.completed_runs, results.spent_usd, results.budget_usd
        );
    }
    for arm in &results.arms {
        if let (Some(directory), Some(hash)) = (&arm.athenaeum, &arm.athenaeum_sha256) {
            let _ = writeln!(
                out,
                "arm {}: athenaeum {directory} (skills and lenses sha256 {hash})",
                arm.name
            );
        }
    }
    say_review_basis(out, results);
    if results.runs_charged_their_cap > 0 {
        let _ = writeln!(
            out,
            "{} runs gave no cost and were charged their cap against the budget; they are left out of the cost figure",
            results.runs_charged_their_cap
        );
    }
    let stopped = model_stopped(results);
    if !stopped.is_empty() {
        let listed: Vec<String> = stopped
            .iter()
            .map(|s| format!("{} ({})", s.entry, s.arm))
            .collect();
        let _ = writeln!(
            out,
            "{} stopped by the platform, counted apart from the misses: {}; they are left out of the lens figures and counted as undelivered",
            if stopped.len() == 1 {
                "1 run".to_owned()
            } else {
                format!("{} runs", stopped.len())
            },
            listed.join(", ")
        );
    }
}

/// One arm's figures as text.
#[must_use]
pub fn render_arm(results: &Results, arm: &ArmReport, min_entries: usize) -> String {
    let mut out = String::new();
    say_header(&mut out, results);
    let _ = writeln!(
        out,
        "\n{}: n = {} entries, {} repeats; no comparison with another arm",
        arm.name, arm.entries, arm.repeats
    );
    let _ = writeln!(
        out,
        "  95% interval by bootstrap over entries ({} resamples, fixed seed); given only for {min_entries} or more entries",
        stats::DRAWS
    );
    for (metric, figure) in &arm.metrics {
        let counted = if MetricKey::INTEGRITY.contains(metric) {
            if *metric == MetricKey::FalsePositiveRate {
                format!(
                    "false positives on {} of {} clean   ",
                    figure.num, figure.den
                )
            } else {
                format!(
                    "caught {} of {}, missed {}   ",
                    figure.num,
                    figure.den,
                    figure.den - figure.num
                )
            }
        } else {
            String::new()
        };
        let _ = write!(
            out,
            "  {:<22} {counted}{}   ",
            metric.label(),
            self::figure(figure.rate)
        );
        match (figure.lo, figure.hi) {
            (Some(lo), Some(hi)) => {
                let _ = writeln!(
                    out,
                    "95% interval [{lo:.3}, {hi:.3}]  (n = {} entries)",
                    figure.n_entries
                );
            }
            _ => {
                let _ = writeln!(out, "{}", figure.note);
            }
        }
    }
    out
}

/// The report as text.
#[must_use]
pub fn render(results: &Results, comparisons: &[Comparison], min_entries: usize) -> String {
    let mut out = String::new();
    say_header(&mut out, results);
    for c in comparisons {
        let repeats = if c.fewest_repeats == c.repeats {
            format!("{} repeats", c.repeats)
        } else {
            format!(
                "{} repeats ({} to {})",
                c.repeats, c.fewest_repeats, c.repeats
            )
        };
        let _ = writeln!(
            out,
            "\n{} against {}: n = {} entries, {repeats}",
            c.arm, c.baseline, c.paired_entries
        );
        let _ = writeln!(
            out,
            "  difference by entry, 95% interval by bootstrap over entries ({} resamples, fixed seed); a difference is given only for {min_entries} or more entries",
            stats::DRAWS
        );
        if !c.unpaired_entries.is_empty() {
            let _ = writeln!(
                out,
                "  not paired, left out: {}",
                c.unpaired_entries.join(", ")
            );
        }
        for metric in MetricKey::FIGURES {
            say_metric(&mut out, metric, &c.metrics[&metric], (&c.arm, &c.baseline));
        }
        if c.metrics.contains_key(&MetricKey::INTEGRITY[0]) {
            say_integrity(&mut out, results, c);
        }
    }
    out
}
