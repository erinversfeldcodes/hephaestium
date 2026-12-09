//! Scoring what a lens reported against the defects planted in what it read.
//!
//! Only a finding that blocks counts: it is the one that stops a change. A finding is true when
//! its evidence names a planted defect's file and, when the defect is on a line, a line within
//! two of it (written as `file:LINE`, `file line N` or another form `span_after` reads), and,
//! where the defect has an axis and the finding names one as `axis N`, the same axis. Precision is the share of blocking findings that are true, and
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

/// Whether `c` could be part of a file's name, so that a file is the tail of a longer one.
fn in_a_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-'
}

/// What follows each place a text names `file`, leaving out the places where the file is the
/// tail of a longer name.
fn mentions<'a>(evidence: &'a str, file: &str) -> Vec<&'a str> {
    let mut found = Vec::new();
    let mut rest = evidence;
    while let Some(at) = rest.find(file) {
        let before = rest[..at].chars().next_back();
        rest = &rest[at + file.len()..];
        if !before.is_some_and(in_a_name) {
            found.push(rest);
        }
    }
    found
}

/// A number at the start of `text`, and what follows it.
fn number(text: &str) -> Option<(i64, &str)> {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    Some((text[..end].parse().ok()?, &text[end..]))
}

/// A line, or lines `N-M`, at the start of `text`, where `prefix` may begin the second number
/// (the `L` of `#L9-L11`).
fn span(text: &str, prefix: &str) -> Option<(i64, i64)> {
    let (first, rest) = number(text)?;
    let last = rest
        .strip_prefix(['-', '\u{2013}'])
        .map(|after| after.strip_prefix(prefix).unwrap_or(after))
        .and_then(number)
        .map_or(first, |(last, _)| last);
    Some((first.min(last), first.max(last)))
}

/// The lines named in what follows a mention of a file, in any of these forms: `:N`, `:N-M`,
/// ` line N`, `, line N`, ` (line N)`, ` lines N-M` and `#LN` (also `#LN-LM`). Anything else, a
/// bare file included, names no line.
fn span_after(rest: &str) -> Option<(i64, i64)> {
    if let Some(after) = rest.strip_prefix(':') {
        return span(after, "");
    }
    if let Some(after) = rest.strip_prefix("#L").or_else(|| rest.strip_prefix("#l")) {
        return span(after, "L");
    }
    let separated = rest.trim_start_matches([',', '(', ' ', '\t']);
    if separated.len() == rest.len() {
        return None;
    }
    let after = ["lines", "line"].iter().find_map(|word| {
        separated
            .get(..word.len())
            .filter(|said| said.eq_ignore_ascii_case(word))
            .and_then(|_| separated[word.len()..].strip_prefix([' ', '\t']))
    })?;
    span(after.trim_start_matches([' ', '\t']), "")
}

/// The lines a text names for `file`, as the first and last of each.
fn lines_named(evidence: &str, file: &str) -> Vec<(i64, i64)> {
    mentions(evidence, file)
        .into_iter()
        .filter_map(span_after)
        .collect()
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
    let Some(line) = defect.line else {
        return !mentions(&finding.evidence, &defect.file).is_empty();
    };
    let line = i64::from(line);
    lines_named(&finding.evidence, &defect.file)
        .iter()
        .any(|(first, last)| *first - LINE_TOLERANCE <= line && line <= *last + LINE_TOLERANCE)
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

    /// Whether a blocking finding with this evidence catches a defect planted at line 10 of `a.rs`.
    fn catches(evidence: &str) -> bool {
        let planted = [defect("a.rs", Some(10))];
        score(&planted, &[finding(true, evidence)]).planted_found == 1
    }

    #[test]
    fn a_line_written_as_file_colon_n_is_named() {
        assert!(catches("a.rs:10 drops it"));
        assert!(
            catches("a.rs:12: drops it"),
            "two lines away is the tolerance"
        );
    }

    #[test]
    fn a_line_written_as_file_colon_n_dash_m_is_named_when_the_range_reaches_the_tolerance() {
        assert!(catches("a.rs:8-9 drops it"));
        assert!(catches("a.rs:9-30 drops it"));
        assert!(catches("a.rs:1-8 drops it"), "ends two lines short");
        assert!(!catches("a.rs:13-20 drops it"));
        assert!(!catches("a.rs:1-7 drops it"));
    }

    #[test]
    fn a_line_written_as_file_line_n_is_named() {
        assert!(catches("a.rs line 10: drops it"));
        assert!(catches("a.rs Line 11 drops it"));
    }

    #[test]
    fn a_line_written_as_file_comma_line_n_is_named() {
        assert!(catches("a.rs, line 10, drops it"));
        assert!(catches("in a.rs,  line 9"));
    }

    #[test]
    fn a_line_written_as_file_in_brackets_line_n_is_named() {
        assert!(catches("a.rs (line 10) drops it"));
        assert!(catches("a.rs (line 12)"));
    }

    #[test]
    fn a_line_written_as_file_lines_n_dash_m_is_named() {
        assert!(catches("a.rs lines 9-11 drop it"));
        assert!(catches("a.rs lines 12-20"));
        assert!(catches("a.rs (lines 4-9)"));
        assert!(!catches("a.rs lines 13-20"));
    }

    #[test]
    fn a_line_written_as_file_hash_l_n_is_named() {
        assert!(catches("a.rs#L10 drops it"));
        assert!(catches("a.rs#L9-L11"));
        assert!(catches("a.rs#L2-L9"));
        assert!(!catches("a.rs#L13"));
    }

    #[test]
    fn a_line_out_of_tolerance_is_not_a_catch_in_any_form() {
        for evidence in [
            "a.rs:13",
            "a.rs:7",
            "a.rs line 13",
            "a.rs, line 7",
            "a.rs (line 40)",
            "a.rs lines 20-30",
            "a.rs#L1",
        ] {
            assert!(!catches(evidence), "{evidence}");
        }
    }

    #[test]
    fn a_different_file_is_not_a_catch_in_any_form() {
        for evidence in [
            "b.rs:10",
            "b.rs line 10",
            "b.rs, line 10",
            "b.rs (line 10)",
            "b.rs lines 9-11",
            "b.rs#L10",
            "mya.rs:10",
            "mya.rs line 10",
            "a.rs.bak line 10",
        ] {
            assert!(!catches(evidence), "{evidence}");
        }
    }

    #[test]
    fn a_bare_file_with_no_line_is_not_a_catch_when_the_defect_has_a_line() {
        for evidence in [
            "a.rs is odd",
            "a.rs, which drops it",
            "a.rs (the helper)",
            "a.rs line",
            "a.rs lines",
            "a.rs line ten",
            "a.rs#L",
            "line 10 of the diff, and a.rs",
            "b.rs:10 and a.rs",
        ] {
            assert!(!catches(evidence), "{evidence}");
        }
        // A defect with no line is caught by the file alone.
        let whole = [defect("a.rs", None)];
        assert_eq!(
            score(&whole, &[finding(true, "a.rs is odd")]).planted_found,
            1
        );
    }

    #[test]
    fn a_second_mention_of_the_file_with_a_line_counts_after_a_first_without_one() {
        assert!(catches("a.rs is the file; see a.rs line 10"));
    }
}
