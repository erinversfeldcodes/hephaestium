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
    /// Where the run's own files are, under the suite's output directory.
    pub directory: String,
}

/// One arm, as it was run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArmUsed {
    pub name: String,
    pub executor: Option<String>,
    pub release: Option<String>,
    pub model: String,
    pub skill: Option<String>,
}

/// An entry, as the suite saw it: what is known of how it ends and what was planted in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntryUsed {
    pub id: String,
    pub kind: String,
    pub expected_outcome: String,
    #[serde(default)]
    pub planted: Vec<super::corpus::Planted>,
    #[serde(default)]
    pub category: Option<String>,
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

/// Read a results file.
///
/// # Errors
///
/// Returns why it could not be read.
pub fn read(path: &std::path::Path) -> Result<Results, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// The seconds since 1970 of an RFC 3339 time in UTC, in milliseconds.
#[must_use]
pub fn epoch_ms(text: &str) -> Option<i64> {
    let (date, time) = text.split_once('T')?;
    let time = time.strip_suffix('Z')?;
    let mut d = date.split('-').map(str::parse::<i64>);
    let (year, month, day) = (d.next()?.ok()?, d.next()?.ok()?, d.next()?.ok()?);
    let (clock, fraction) = time.split_once('.').unwrap_or((time, ""));
    let mut t = clock.split(':').map(str::parse::<i64>);
    let (hour, minute, second) = (t.next()?.ok()?, t.next()?.ok()?, t.next()?.ok()?);
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year.rem_euclid(400);
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let millis: i64 = format!("{fraction:0<3}")[..3].parse().ok()?;
    Some(((days * 24 + hour) * 60 + minute) * 60_000 + second * 1000 + millis)
}

/// What the run record says that a replay keeps.
pub struct FromRecord {
    pub outcome: String,
    pub reason: String,
    pub cost_usd: Option<f64>,
    pub cost_source: Option<String>,
    pub duration_ms: Option<u64>,
    pub findings: Vec<Finding>,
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
    let duration_ms = epoch_ms(record["startedAt"].as_str().unwrap_or_default())
        .zip(epoch_ms(record["finishedAt"].as_str().unwrap_or_default()))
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_read_to_the_millisecond() {
        let a = epoch_ms("2026-12-01T10:00:00Z").unwrap();
        assert_eq!(epoch_ms("2026-12-01T10:00:05.250000Z").unwrap() - a, 5250);
        assert_eq!(epoch_ms("1970-01-01T00:00:01Z"), Some(1000));
        assert_eq!(epoch_ms("nonsense"), None);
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
