//! What a replay keeps: one result for each run, and what the suite was and spent.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One thing a lens reported.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    #[serde(default)]
    pub blocking: bool,
    #[serde(default)]
    pub severity: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub evidence: String,
}

/// What a run's reason starts with when the platform stopped the model while it was answering, so
/// that the run is counted apart from one where the model missed.
pub const MODEL_STOPPED: &str = "model-stopped";

/// How one run ended, what it cost and how long it took.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunResult {
    pub entry: String,
    pub arm: String,
    pub repeat: u32,
    /// The record's outcome in lower case, or `executor_error` when there was no record.
    pub outcome: String,
    /// Whether the ticket was delivered: the outcome is `completed`.
    pub delivered: bool,
    /// What the entry is known to end in.
    pub expected_outcome: String,
    /// Dollars, from the run record; none when the record gave none.
    pub cost_usd: Option<f64>,
    pub cost_source: Option<String>,
    pub duration_ms: u64,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub findings: Vec<Finding>,
    /// What the run's model requests read as their context, as the record gave it. Absent when
    /// the record had none, and a field the record left out is absent too: an unknown figure is
    /// never made a zero, so that a comparison can leave the run out of that measure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_use: Option<ContextUse>,
    /// What a review was of: `diff` where the workspace held a base commit, a head commit and
    /// `origin/main` at the base, so that the pull request's diff was there to read, or
    /// `starting_files` where it held one commit and no change. Absent for a run that is not a
    /// review, and for a result made before this was kept, whose reviews were of the starting
    /// files and are not comparable with a review of a diff.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_of: Option<String>,
    /// Where the run's own files are, under the suite's output directory.
    pub directory: String,
}

/// What a review was of, as `RunResult::review_of` says it.
pub const REVIEW_OF_DIFF: &str = "diff";
/// What a review was of when its workspace held no change.
pub const REVIEW_OF_STARTING_FILES: &str = "starting_files";

impl RunResult {
    /// Whether the run ended because the platform stopped the model, not because of what the model
    /// said or did.
    #[must_use]
    pub fn model_stopped(&self) -> bool {
        self.reason.starts_with(MODEL_STOPPED)
    }
}

/// The size, compactions and cache use of a run's context, as its record carries them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ContextUse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requests: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_input_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_creation_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read_share: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compactions: Option<u64>,
}

impl ContextUse {
    /// Read the record's `contextUse`, where 64-bit counts are written as strings.
    fn from_record(used: &Value) -> Option<Self> {
        let used = used.as_object()?;
        let count = |key: &str| {
            used.get(key).and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_str().and_then(|text| text.parse().ok()))
            })
        };
        Some(Self {
            requests: count("requests"),
            peak_input_tokens: count("peakInputTokens"),
            input_tokens: count("inputTokens"),
            cache_creation_tokens: count("cacheCreationTokens"),
            cache_read_tokens: count("cacheReadTokens"),
            cache_read_share: used.get("cacheReadShare").and_then(Value::as_f64),
            compactions: count("compactions"),
        })
    }
}

/// One arm, as it was run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArmUsed {
    pub name: String,
    pub executor: Option<String>,
    pub release: Option<String>,
    pub model: String,
    pub skill: Option<String>,
    /// The Athenaeum checkout the arm took its skills, lock and lenses from, as it was given.
    #[serde(default)]
    pub athenaeum: Option<String>,
    /// A hash of the skills and the lenses of that checkout that the replay used, so that what
    /// was measured is named by its content and not by where it was.
    #[serde(default)]
    pub athenaeum_sha256: Option<String>,
}

/// An entry, as the suite saw it: what is known of how it ends and what was planted in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntryUsed {
    pub id: String,
    pub kind: super::corpus::EntryKind,
    pub expected_outcome: String,
    #[serde(default)]
    pub planted: Vec<super::corpus::Planted>,
    #[serde(default)]
    pub category: Option<super::corpus::Category>,
}

/// A suite's results.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Results {
    pub schema_version: u32,
    pub corpus: String,
    pub corpus_sha256: String,
    /// The SHA-256 of the frozen file the corpus was held to.
    pub frozen_sha256: String,
    pub frozen_on: String,
    pub arms: Vec<ArmUsed>,
    pub entries: Vec<EntryUsed>,
    pub repeat: u32,
    pub budget_usd: f64,
    pub run_budget_usd: f64,
    pub spent_usd: f64,
    pub planned_runs: usize,
    pub completed_runs: usize,
    pub stopped_by_budget: bool,
    /// Runs whose cost the record did not give, each charged its whole cap against the budget.
    pub runs_charged_their_cap: usize,
    pub runs: Vec<RunResult>,
}

/// What a suite was and spent, as a report says it.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Summary {
    pub spent_usd: f64,
    pub budget_usd: f64,
    pub planned_runs: usize,
    pub completed_runs: usize,
    pub stopped_by_budget: bool,
}

impl Results {
    #[must_use]
    pub fn summary(&self) -> Summary {
        Summary {
            spent_usd: self.spent_usd,
            budget_usd: self.budget_usd,
            planned_runs: self.planned_runs,
            completed_runs: self.completed_runs,
            stopped_by_budget: self.stopped_by_budget,
        }
    }
}

/// Read a results file.
///
/// # Errors
///
/// Returns why it could not be read.
pub fn read(path: &std::path::Path) -> Result<Results, String> {
    crate::io::read_json(path)
}

/// What the run record says that a replay keeps.
pub struct FromRecord {
    pub outcome: String,
    pub reason: String,
    pub cost_usd: Option<f64>,
    pub cost_source: Option<String>,
    pub duration_ms: Option<u64>,
    pub findings: Vec<Finding>,
    pub context_use: Option<ContextUse>,
}

/// Read a run record. The cost is the USD total the runtime reported, else the one Hephaestium
/// estimated; amounts of different sources are never added together.
#[must_use]
pub fn from_record(record: &Value) -> FromRecord {
    let outcome = record["outcome"]
        .as_str()
        .unwrap_or("OUTCOME_UNSPECIFIED")
        .trim_start_matches("OUTCOME_")
        .to_lowercase();
    let usd = |source: &str| {
        record["costs"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|c| c["unit"] == "COST_UNIT_USD" && c["source"] == source)
            .and_then(|c| c["amount"].as_f64())
    };
    let (cost_usd, cost_source) = usd("SOURCE_REPORTED_BY_RUNTIME").map_or_else(
        || {
            usd("SOURCE_ESTIMATED_BY_HEPHAESTIUM")
                .map_or((None, None), |a| (Some(a), Some("estimated".to_owned())))
        },
        |a| (Some(a), Some("reported".to_owned())),
    );
    let duration_ms = crate::civil::epoch_ms(record["startedAt"].as_str().unwrap_or_default())
        .zip(crate::civil::epoch_ms(
            record["finishedAt"].as_str().unwrap_or_default(),
        ))
        .and_then(|(a, b)| u64::try_from(b - a).ok());
    let findings = record["review"]["findings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| serde_json::from_value(f.clone()).ok())
        .collect();
    FromRecord {
        outcome,
        reason: record["reason"].as_str().unwrap_or_default().to_owned(),
        cost_usd,
        cost_source,
        duration_ms,
        findings,
        context_use: ContextUse::from_record(&record["contextUse"]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_record_says_of_the_context_is_kept_and_what_it_leaves_out_stays_absent() {
        let said = serde_json::json!({"contextUse": {
            "requests": 3, "peakInputTokens": "148000", "inputTokens": "12",
            "cacheCreationTokens": "3400", "cacheReadTokens": "3000", "cacheReadShare": 0.47,
            "compactions": 1}});
        assert_eq!(
            from_record(&said).context_use,
            Some(ContextUse {
                requests: Some(3),
                peak_input_tokens: Some(148_000),
                input_tokens: Some(12),
                cache_creation_tokens: Some(3400),
                cache_read_tokens: Some(3000),
                cache_read_share: Some(0.47),
                compactions: Some(1),
            })
        );
        // A message with a field left out keeps it unknown, and never makes it a zero.
        let partial = serde_json::json!({"contextUse": {"requests": 2, "peakInputTokens": "9"}});
        let kept = from_record(&partial).context_use.expect("a message");
        assert_eq!(kept.peak_input_tokens, Some(9));
        assert_eq!(kept.cache_read_share, None);
        assert_eq!(kept.compactions, None);
        // No message at all is no figure at all.
        assert_eq!(from_record(&serde_json::json!({})).context_use, None);
    }

    #[test]
    fn a_reported_cost_is_used_and_an_estimate_only_when_nothing_was_reported() {
        let both = serde_json::json!({"costs": [
            {"unit": "COST_UNIT_USD", "amount": 2.0, "source": "SOURCE_ESTIMATED_BY_HEPHAESTIUM"},
            {"unit": "COST_UNIT_USD", "amount": 1.5, "source": "SOURCE_REPORTED_BY_RUNTIME"},
            {"unit": "COST_UNIT_TOKENS", "amount": 9.0, "source": "SOURCE_REPORTED_BY_RUNTIME"}]});
        assert_eq!(from_record(&both).cost_usd, Some(1.5));
        let tokens = serde_json::json!({"costs": [
            {"unit": "COST_UNIT_TOKENS", "amount": 9.0, "source": "SOURCE_REPORTED_BY_RUNTIME"}]});
        assert_eq!(from_record(&tokens).cost_usd, None);
    }
}
