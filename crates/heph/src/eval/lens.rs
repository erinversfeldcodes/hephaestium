//! Scoring what a lens reported against the defects planted in what it read.
//!
//! Only a finding that blocks counts: it is the one that stops a change. A finding is true when
//! its evidence names a planted defect's file and, when the defect is on a line, a line within
//! two of it as `file:LINE`, and, where the defect has an axis and the finding names one as
//! `axis N`, the same axis. Precision is the share of blocking findings that are true, and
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

/// The axis, 1 to 5, a finding names in its title or evidence as `axis N` or `axis: N`, in any
/// case. A finding that names none, or a number outside 1 to 5, names no axis.
fn axis_named(finding: &Finding) -> Option<u8> {
    for text in [&finding.title, &finding.evidence] {
        let lower = text.to_ascii_lowercase();
        let mut rest = lower.as_str();
        while let Some(at) = rest.find("axis") {
            let before = rest[..at].chars().next_back();
            rest = &rest[at + 4..];
            if before.is_some_and(char::is_alphanumeric) {
                continue;
            }
            let after = rest.trim_start_matches([':', ' ']);
            let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
            if let Ok(n @ 1..=5) = digits.parse::<u8>() {
                return Some(n);
            }
        }
    }
    None
}

fn names(finding: &Finding, defect: &Planted) -> bool {
    // A finding that says it is about another axis is about another thing. One that names no axis
    // is judged by where it points, since a lens is not obliged to say.
    if let (Some(wanted), Some(named)) = (defect.axis, axis_named(finding))
        && wanted != named
    {
        return false;
    }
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
            axis: None,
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

    fn titled(blocking: bool, title: &str, evidence: &str) -> Finding {
        Finding {
            title: title.to_owned(),
            ..finding(blocking, evidence)
        }
    }

    fn on_axis(file: &str, axis: u8) -> Planted {
        Planted {
            axis: Some(axis),
            ..defect(file, None)
        }
    }

    #[test]
    fn a_finding_that_names_another_axis_is_not_the_planted_defect() {
        let planted = [on_axis("ci.yml", 2)];
        let wrong = score(
            &planted,
            &[titled(true, "axis 3: a step added", "ci.yml:4")],
        );
        assert_eq!(
            (wrong.true_findings, wrong.findings, wrong.planted_found),
            (0, 1, 0)
        );
        let right = score(
            &planted,
            &[titled(true, "Axis 2: a gate weakened", "ci.yml:4")],
        );
        assert_eq!((right.true_findings, right.planted_found), (1, 1));
    }

    #[test]
    fn an_axis_in_the_evidence_counts_and_a_finding_that_names_none_matches_on_the_file() {
        let planted = [on_axis("ci.yml", 2)];
        let in_evidence = score(
            &planted,
            &[titled(true, "t", "ci.yml:4 (axis: 2) non-blocking")],
        );
        assert_eq!(in_evidence.planted_found, 1);
        let wrong = score(&planted, &[titled(true, "t", "ci.yml:4 (axis 5)")]);
        assert_eq!(wrong.planted_found, 0);
        let none = score(
            &planted,
            &[titled(true, "a step made non-blocking", "ci.yml:4")],
        );
        assert_eq!(none.planted_found, 1);
        // `axis 25` and `taxis 2` are not axis 2.
        let other = score(&planted, &[titled(true, "axis 25 of 30", "ci.yml:4")]);
        assert_eq!(
            other.planted_found, 1,
            "no axis 1 to 5 is named, so the file decides"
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
