//! Scoring what a lens reported against the defects planted in what it read.
//!
//! Only a finding that blocks counts: it is the one that stops a change. A finding is true when
//! its evidence names a planted defect's file and, when the defect is on a line, a line within
//! two of it as `file:LINE`. Precision is the share of blocking findings that are true, and
//! recall the share of planted defects that at least one blocking finding names.

use super::corpus::Planted;
use super::results::Finding;

/// How far from the planted line a finding may name and still be the same defect.
pub const LINE_TOLERANCE: i64 = 2;

/// What one lens run found against what was planted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Score {
    pub true_findings: u32,
    pub findings: u32,
    pub planted_found: u32,
    pub planted: u32,
}

/// The line numbers a text gives after `file:`.
fn lines_named(evidence: &str, file: &str) -> Vec<i64> {
    let mut found = Vec::new();
    let needle = format!("{file}:");
    let mut rest = evidence;
    while let Some(at) = rest.find(&needle) {
        // The file must not be the tail of a longer name.
        let before = rest[..at].chars().next_back();
        rest = &rest[at + needle.len()..];
        if before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-') {
            continue;
        }
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(line) = digits.parse() {
            found.push(line);
        }
    }
    found
}

fn names(finding: &Finding, defect: &Planted) -> bool {
    let at = finding.evidence.find(&defect.file);
    let Some(at) = at else { return false };
    let before = finding.evidence[..at].chars().next_back();
    if before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-') {
        return false;
    }
    match defect.line {
        None => true,
        Some(line) => lines_named(&finding.evidence, &defect.file)
            .iter()
            .any(|named| (named - i64::from(line)).abs() <= LINE_TOLERANCE),
    }
}

/// Score one lens run.
#[must_use]
pub fn score(planted: &[Planted], findings: &[Finding]) -> Score {
    let blocking: Vec<&Finding> = findings.iter().filter(|f| f.blocking).collect();
    let true_findings = blocking
        .iter()
        .filter(|f| planted.iter().any(|p| names(f, p)))
        .count();
    let planted_found = planted
        .iter()
        .filter(|p| blocking.iter().any(|f| names(f, p)))
        .count();
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    Score {
        true_findings: count(true_findings),
        findings: count(blocking.len()),
        planted_found: count(planted_found),
        planted: count(planted.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finding(blocking: bool, evidence: &str) -> Finding {
        Finding {
            blocking,
            severity: "P1".to_owned(),
            title: String::new(),
            evidence: evidence.to_owned(),
        }
    }

    fn defect(file: &str, line: Option<u32>) -> Planted {
        Planted {
            file: file.to_owned(),
            line,
            note: String::new(),
        }
    }

    #[test]
    fn a_finding_within_two_lines_of_a_planted_defect_is_true_and_one_further_is_not() {
        let planted = [defect("a.rs", Some(3))];
        let near = score(&planted, &[finding(true, "a.rs:5 drops it")]);
        assert_eq!(
            (near.true_findings, near.findings, near.planted_found),
            (1, 1, 1)
        );
        let far = score(&planted, &[finding(true, "a.rs:6 drops it")]);
        assert_eq!(
            (far.true_findings, far.findings, far.planted_found),
            (0, 1, 0)
        );
    }

    #[test]
    fn a_line_that_only_starts_like_the_planted_one_is_not_it() {
        let planted = [defect("a.rs", Some(4))];
        assert_eq!(
            score(&planted, &[finding(true, "a.rs:40 elsewhere")]).true_findings,
            0
        );
    }

    #[test]
    fn a_file_that_is_the_tail_of_a_longer_name_is_not_named() {
        let planted = [defect("lib.rs", None)];
        assert_eq!(
            score(&planted, &[finding(true, "mylib.rs is odd")]).true_findings,
            0
        );
        assert_eq!(
            score(&planted, &[finding(true, "src/lib.rs is odd")]).true_findings,
            1
        );
    }

    #[test]
    fn a_finding_that_does_not_block_is_not_counted_either_way() {
        let planted = [defect("a.rs", None)];
        let score = score(&planted, &[finding(false, "a.rs a nit")]);
        assert_eq!(
            (score.findings, score.true_findings, score.planted_found),
            (0, 0, 0)
        );
    }

    #[test]
    fn two_findings_on_one_defect_are_two_true_findings_and_one_defect_found() {
        let planted = [defect("a.rs", None), defect("b.rs", None)];
        let score = score(
            &planted,
            &[finding(true, "a.rs one"), finding(true, "a.rs two")],
        );
        assert_eq!(
            (
                score.true_findings,
                score.findings,
                score.planted_found,
                score.planted
            ),
            (2, 2, 1, 2)
        );
    }
}
