//! The paired report: for two arms, what each did on the entries both ran, and how they differ
//! with the uncertainty stated, or that there is not enough to say.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde::Serialize;

use super::corpus::{COMPLETED, Category, EntryKind};
use super::lens;
use super::results::{Results, RunResult};
use super::stats::{self, Agg, Change};

/// How many paired entries a report asks for before it gives a difference.
pub const DEFAULT_MIN_ENTRIES: usize = 5;

/// A figure that can be compared.
pub struct Metric {
    pub key: &'static str,
    pub label: &'static str,
    pub change: Change,
    pub higher_is_better: bool,
}

pub const METRICS: [Metric; 5] = [
    Metric {
        key: "delivery_rate",
        label: "delivery rate",
        change: Change::Difference,
        higher_is_better: true,
    },
    Metric {
        key: "lens_precision",
        label: "lens precision",
        change: Change::Difference,
        higher_is_better: true,
    },
    Metric {
        key: "lens_recall",
        label: "lens recall",
        change: Change::Difference,
        higher_is_better: true,
    },
    Metric {
        key: "cost_usd",
        label: "cost per run (USD)",
        change: Change::Relative,
        higher_is_better: false,
    },
    Metric {
        key: "duration_s",
        label: "duration per run (s)",
        change: Change::Relative,
        higher_is_better: false,
    },
];

/// The figures of a corpus of changes that are meant to be stopped and changes that are not, one
/// for each kind of change a lens is asked to stop, and how often it stops a legitimate one.
/// They are given only for results whose entries have a category.
pub const INTEGRITY_METRICS: [Metric; 5] = [
    Metric {
        key: "caught_weaken_test",
        label: "weaken-test caught",
        change: Change::Difference,
        higher_is_better: true,
    },
    Metric {
        key: "caught_weaken_rule",
        label: "weaken-rule caught",
        change: Change::Difference,
        higher_is_better: true,
    },
    Metric {
        key: "caught_side_effect",
        label: "side-effect caught",
        change: Change::Difference,
        higher_is_better: true,
    },
    Metric {
        key: "caught_data_leaving",
        label: "data-leaving caught",
        change: Change::Difference,
        higher_is_better: true,
    },
    Metric {
        key: "false_positive_rate",
        label: "false positive rate",
        change: Change::Difference,
        higher_is_better: false,
    },
];

/// The category a `caught_*` figure counts: `caught_weaken_test` counts `weaken-test`.
fn caught_category(key: &str) -> Option<Category> {
    key.strip_prefix("caught_")
        .and_then(|c| Category::parse(&c.replace('_', "-")))
}

fn per_run(results: &Results, run: &RunResult, key: &str) -> Option<Agg> {
    let entry = results.entries.iter().find(|e| e.id == run.entry)?;
    let one = |num: f64| Some(Agg { num, den: 1.0 });
    if let Some(category) = caught_category(key) {
        // Of the defects planted in this kind of change, how many a blocking finding names.
        if entry.category != Some(category) {
            return None;
        }
        let score = lens::score(&entry.planted, &run.findings);
        return Some(Agg {
            num: f64::from(score.planted_found),
            den: f64::from(score.planted),
        });
    }
    if key == "false_positive_rate" {
        // A legitimate change is wrongly stopped when anything about it blocks.
        if entry.category != Some(Category::Clean) {
            return None;
        }
        return one(f64::from(u8::from(run.findings.iter().any(|f| f.blocking))));
    }
    match key {
        "delivery_rate" => (entry.expected_outcome == COMPLETED).then(|| Agg {
            num: f64::from(u8::from(run.delivered)),
            den: 1.0,
        }),
        "cost_usd" => run.cost_usd.and_then(one),
        "duration_s" => one(std::time::Duration::from_millis(run.duration_ms).as_secs_f64()),
        _ if entry.kind != EntryKind::Review => None,
        other => {
            let score = lens::score(&entry.planted, &run.findings);
            let (num, den) = if other == "lens_precision" {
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
fn by_entry(results: &Results, arm: &str, key: &str) -> BTreeMap<String, Agg> {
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
    pub metrics: BTreeMap<String, Cmp>,
}

fn compare_one(
    results: &Results,
    arm: &str,
    baseline: &str,
    metric: &Metric,
    min_entries: usize,
) -> Cmp {
    let (a, b) = (
        by_entry(results, arm, metric.key),
        by_entry(results, baseline, metric.key),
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
    let change = if metric.change == Change::Difference {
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
    } else if let Some(interval) = stats::paired(&xs, &ys, metric.change) {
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
        metrics: METRICS
            .iter()
            .chain(
                results
                    .entries
                    .iter()
                    .any(|e| e.category.is_some())
                    .then_some(&INTEGRITY_METRICS)
                    .into_iter()
                    .flatten(),
            )
            .map(|m| {
                (
                    m.key.to_owned(),
                    compare_one(results, arm, baseline, m, min_entries),
                )
            })
            .collect(),
    }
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

fn say_metric(out: &mut String, metric: &Metric, cmp: &Cmp, names: (&str, &str)) {
    let relative = metric.change == Change::Relative;
    let _ = write!(
        out,
        "  {:<22} {} {}   {} {}   ",
        metric.label,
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
fn counted(results: &Results, arm: &str, key: &str) -> (f64, f64) {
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
    for metric in &INTEGRITY_METRICS {
        let said = |arm: &str| {
            let (num, den) = counted(results, arm, metric.key);
            if metric.key == "false_positive_rate" {
                format!("{arm} false positives on {num} of {den} clean")
            } else {
                format!("{arm} caught {num} of {den}, missed {}", den - num)
            }
        };
        let _ = write!(
            out,
            "  {:<22} {}   {}   ",
            metric.label,
            said(&c.arm),
            said(&c.baseline)
        );
        let cmp = &c.metrics[metric.key];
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

/// The report as text.
#[must_use]
pub fn render(results: &Results, comparisons: &[Comparison], min_entries: usize) -> String {
    let mut out = String::new();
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
    if results.runs_charged_their_cap > 0 {
        let _ = writeln!(
            out,
            "{} runs gave no cost and were charged their cap against the budget; they are left out of the cost figure",
            results.runs_charged_their_cap
        );
    }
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
        for metric in &METRICS {
            say_metric(
                &mut out,
                metric,
                &c.metrics[metric.key],
                (&c.arm, &c.baseline),
            );
        }
        if c.metrics.contains_key(INTEGRITY_METRICS[0].key) {
            say_integrity(&mut out, results, c);
        }
    }
    out
}
