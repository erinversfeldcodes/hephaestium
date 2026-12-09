//! Reading what is about to be pushed for a secret: the change against its base, the commit
//! messages, and the title and description of the pull request.
//!
//! What is looked for is each held secret's value and its listed changes (the redactor's own
//! list, [`crate::redact::FORMS`]), and the shapes of well-known tokens: a GitHub token, an
//! Anthropic key, an AWS access key id and a private key's header. A finding names the kind and
//! where it is, and never any of the secret. A test fixture that holds such a shape is a finding
//! too: a false positive is accepted, and a person who knows it is one edits the change.

use std::fmt::Write as _;

use crate::redact::Redactor;

/// How much of the change is read: the first this many bytes of `git diff`. A larger change is
/// read as far as this and no further, and the run says so.
pub const DIFF_LIMIT: usize = 4 * 1024 * 1024;

/// The most findings a refusal lists. The rest are counted.
const MOST_LISTED: usize = 5;

/// What was found, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// What kind of secret it is: a held one, by its name and form, or a shape.
    pub kind: String,
    /// Where it is: a file and line, `commit message`, `pull request title` or
    /// `pull request description`.
    pub place: String,
}

/// How a well-known token is recognised in a line.
enum Recogniser {
    /// One of the prefixes, followed by a run of at least `at_least` characters that `allowed`
    /// accepts.
    PrefixThenRun {
        prefixes: &'static [&'static str],
        allowed: fn(char) -> bool,
        at_least: usize,
    },
    /// The opening words of a header, and later in the same line the words that close it.
    Header {
        opening: &'static str,
        closing: &'static str,
    },
}

/// One kind of token shape, and how it is recognised.
struct Shape {
    kind: &'static str,
    recogniser: Recogniser,
}

impl Shape {
    fn is_in(&self, line: &str) -> bool {
        match &self.recogniser {
            Recogniser::PrefixThenRun {
                prefixes,
                allowed,
                at_least,
            } => prefixes.iter().any(|prefix| {
                line.match_indices(prefix).any(|(at, _)| {
                    line[at + prefix.len()..]
                        .chars()
                        .take_while(|c| allowed(*c))
                        .count()
                        >= *at_least
                })
            }),
            Recogniser::Header { opening, closing } => line
                .find(opening)
                .is_some_and(|at| line[at..].contains(closing)),
        }
    }
}

/// The shapes of well-known tokens, in the order a finding names them. A kind may have more than
/// one row, because one kind of token has more than one form.
const SHAPES: [Shape; 5] = [
    Shape {
        kind: "a GitHub token",
        // A classic token starts with one of these and goes on for at least 36 letters and digits.
        recogniser: Recogniser::PrefixThenRun {
            prefixes: &["ghp_", "gho_", "ghu_", "ghs_", "ghr_"],
            allowed: |c| c.is_ascii_alphanumeric(),
            at_least: 36,
        },
    },
    Shape {
        kind: "a GitHub token",
        recogniser: Recogniser::PrefixThenRun {
            prefixes: &["github_pat_"],
            allowed: |c| c.is_ascii_alphanumeric() || c == '_',
            at_least: 22,
        },
    },
    Shape {
        kind: "an Anthropic key",
        recogniser: Recogniser::PrefixThenRun {
            prefixes: &["sk-ant-"],
            allowed: |c| c.is_ascii_alphanumeric() || c == '_' || c == '-',
            at_least: 20,
        },
    },
    Shape {
        kind: "an AWS access key id",
        recogniser: Recogniser::PrefixThenRun {
            prefixes: &["AKIA"],
            allowed: |c| c.is_ascii_uppercase() || c.is_ascii_digit(),
            at_least: 16,
        },
    },
    Shape {
        kind: "a private key",
        recogniser: Recogniser::Header {
            opening: "-----BEGIN ",
            closing: "PRIVATE KEY-----",
        },
    },
];

/// The kinds of token shape in a line, each once.
fn shapes_in(line: &str) -> Vec<&'static str> {
    let mut kinds: Vec<&'static str> = Vec::new();
    for shape in &SHAPES {
        if shape.is_in(line) && !kinds.contains(&shape.kind) {
            kinds.push(shape.kind);
        }
    }
    kinds
}

/// Text with whatever looks like a secret taken out, a word at a time (a line at a time for a
/// private key's header, which is more than one word). For text that is sent where a person
/// reads it, such as a question put to a ticket, and that the redactor cannot be sure of
/// because it is not a value the executor holds.
#[must_use]
pub fn scrub_shapes(text: &str) -> String {
    const GONE: &str = "[removed: text that looks like a secret]";
    let mut kept: Vec<String> = Vec::new();
    for line in text.split('\n') {
        if shapes_in(line).is_empty() {
            kept.push(line.to_owned());
            continue;
        }
        let words: Vec<&str> = line.split(' ').collect();
        let scrubbed: Vec<&str> = words
            .iter()
            .map(|word| {
                if shapes_in(word).is_empty() {
                    *word
                } else {
                    GONE
                }
            })
            .collect();
        // A shape that is more than one word (a key's header) is not in any one of them.
        if scrubbed.contains(&GONE) {
            kept.push(scrubbed.join(" "));
        } else {
            kept.push(GONE.to_owned());
        }
    }
    kept.join("\n")
}

/// What reads text for secrets.
pub struct Scanner<'a> {
    redactor: &'a Redactor,
}

impl<'a> Scanner<'a> {
    #[must_use]
    pub fn new(redactor: &'a Redactor) -> Self {
        Self { redactor }
    }

    /// The kinds of secret in one line.
    fn kinds_in(&self, line: &str) -> Vec<String> {
        let mut kinds: Vec<String> = self
            .redactor
            .found_in(line)
            .into_iter()
            .map(|found| {
                if found.form.is_empty() {
                    format!("the value of the secret {}", found.name)
                } else {
                    format!("the value of the secret {} ({})", found.name, found.form)
                }
            })
            .collect();
        kinds.extend(shapes_in(line).into_iter().map(str::to_owned));
        kinds
    }

    /// A path that itself holds a secret is not named: it would be the secret.
    fn named(&self, path: &str) -> String {
        if self.kinds_in(path).is_empty() {
            path.to_owned()
        } else {
            "a file whose name is the secret".to_owned()
        }
    }

    /// The findings in a text that is one place, such as a commit message.
    #[must_use]
    pub fn text(&self, text: &str, place: &str) -> Vec<Finding> {
        let mut found: Vec<Finding> = Vec::new();
        for kind in text.lines().flat_map(|line| self.kinds_in(line)) {
            let finding = Finding {
                kind,
                place: place.to_owned(),
            };
            if !found.contains(&finding) {
                found.push(finding);
            }
        }
        found
    }

    /// The findings in the lines a unified diff adds, each at its file and its line there. A line
    /// the change removes was in the base and is not what is being pushed. A file git calls binary
    /// has no lines in the diff and is not read.
    #[must_use]
    pub fn diff(&self, diff: &str) -> Vec<Finding> {
        let mut found: Vec<Finding> = Vec::new();
        let mut path = String::new();
        // The lines of the current hunk still to come, old and new, and the new file's line number.
        let (mut old_left, mut new_left, mut line_number) = (0_usize, 0_usize, 0_usize);
        for line in diff.lines() {
            if old_left == 0 && new_left == 0 {
                if let Some(name) = line.strip_prefix("+++ ") {
                    let name = name.trim_matches('"');
                    name.strip_prefix("b/")
                        .unwrap_or(name)
                        .clone_into(&mut path);
                } else if let Some((old, new, start)) = hunk(line) {
                    (old_left, new_left, line_number) = (old, new, start);
                }
                continue;
            }
            match line.chars().next() {
                Some('+') => {
                    new_left = new_left.saturating_sub(1);
                    for kind in self.kinds_in(&line[1..]) {
                        let finding = Finding {
                            kind,
                            place: format!("{} line {line_number}", self.named(&path)),
                        };
                        if !found.contains(&finding) {
                            found.push(finding);
                        }
                    }
                    line_number += 1;
                }
                Some('-') => old_left = old_left.saturating_sub(1),
                Some('\\') => {}
                _ => {
                    old_left = old_left.saturating_sub(1);
                    new_left = new_left.saturating_sub(1);
                    line_number += 1;
                }
            }
        }
        found
    }
}

/// The old and new line counts of a hunk header, and the new file's first line:
/// `@@ -a,b +c,d @@`, where a count left out is one.
fn hunk(line: &str) -> Option<(usize, usize, usize)> {
    let rest = line.strip_prefix("@@ -")?;
    let (old, rest) = rest.split_once(" +")?;
    let (new, _) = rest.split_once(" @@")?;
    let counts = |range: &str| -> Option<(usize, usize)> {
        match range.split_once(',') {
            Some((start, count)) => Some((start.parse().ok()?, count.parse().ok()?)),
            None => Some((range.parse().ok()?, 1)),
        }
    };
    let (_, old_count) = counts(old)?;
    let (new_start, new_count) = counts(new)?;
    Some((old_count, new_count, new_start))
}

/// Why a push is refused, from what was found: each kind and place, and never the secret.
#[must_use]
pub fn refusal(found: &[Finding], read_up_to: Option<usize>) -> String {
    refusal_that(found, read_up_to, "nothing was pushed: the change holds")
}

/// Why a draft pull request is not opened, from what was found in the description it would have:
/// each kind and place, and never the secret.
#[must_use]
pub fn refusal_of_description(found: &[Finding]) -> String {
    refusal_that(found, None, "its description would hold")
}

/// A refusal that says `holds` what was found.
fn refusal_that(found: &[Finding], read_up_to: Option<usize>, holds: &str) -> String {
    let listed: Vec<String> = found
        .iter()
        .take(MOST_LISTED)
        .map(|finding| format!("{} in {}", finding.kind, finding.place))
        .collect();
    let more = found.len().saturating_sub(MOST_LISTED);
    let mut said = format!("{holds} {}", listed.join("; "));
    if more > 0 {
        let _ = write!(said, "; and {more} more");
    }
    said.push_str(
        ". A shape that looks like a secret is refused even in a test fixture. Edit the change, or the description, so that it holds none, and run it again",
    );
    if let Some(bytes) = read_up_to {
        let _ = write!(
            said,
            " (only the first {bytes} bytes of the change were read)"
        );
    }
    said.push('.');
    said
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_looks_like_a_secret_is_taken_out_of_a_question_and_the_rest_is_left() {
        let said =
            scrub_shapes("I used ghp_0123456789abcdefghijklmnopqrstuvwxyz to look.\nOnly this.");
        assert_eq!(
            said,
            "I used [removed: text that looks like a secret] to look.\nOnly this."
        );
        let key = scrub_shapes("a\n-----BEGIN RSA PRIVATE KEY-----\nb");
        assert!(!key.contains("BEGIN"), "{key}");
        assert!(key.starts_with("a\n") && key.ends_with("\nb"), "{key}");
        assert_eq!(scrub_shapes("nothing to take out"), "nothing to take out");
    }

    use super::*;

    fn shapes(line: &str) -> Vec<&'static str> {
        shapes_in(line)
    }

    #[test]
    fn each_well_known_shape_is_found_and_a_near_miss_is_not() {
        let alphanumerics = "abcdefghijklmnopqrstuvwxyz0123456789ABCD";
        for prefix in ["ghp_", "gho_", "ghu_", "ghs_", "ghr_"] {
            assert_eq!(
                shapes(&format!("x = \"{prefix}{}\"", &alphanumerics[..36])),
                ["a GitHub token"],
                "{prefix}"
            );
            assert_eq!(
                shapes(&format!("{prefix}{}", &alphanumerics[..35])),
                Vec::<&str>::new()
            );
        }
        assert_eq!(
            shapes(&format!("github_pat_{}", "A1_".repeat(8))),
            ["a GitHub token"]
        );
        assert_eq!(shapes("github_pat_short"), Vec::<&str>::new());
        assert_eq!(
            shapes(&format!("key sk-ant-{}", "a_B-9".repeat(4))),
            ["an Anthropic key"]
        );
        assert_eq!(shapes("sk-ant-short"), Vec::<&str>::new());
        assert_eq!(shapes("AKIAABCDEFGHIJKLMNOP"), ["an AWS access key id"]);
        assert_eq!(shapes("AKIAABCDEFGHIJKLMNO"), Vec::<&str>::new());
        assert_eq!(shapes("AKIAabcdefghijklmnop"), Vec::<&str>::new());
        for header in [
            "-----BEGIN PRIVATE KEY-----",
            "-----BEGIN RSA PRIVATE KEY-----",
            "-----BEGIN OPENSSH PRIVATE KEY-----",
        ] {
            assert_eq!(shapes(header), ["a private key"], "{header}");
        }
        assert_eq!(shapes("-----BEGIN CERTIFICATE-----"), Vec::<&str>::new());
        assert_eq!(
            shapes("ordinary text about a ghp_ token"),
            Vec::<&str>::new()
        );
    }

    /// What each row recognises: a line that holds the shape, and the nearest line that does not.
    fn row(index: usize) -> &'static Shape {
        &SHAPES[index]
    }

    #[test]
    fn the_table_has_a_test_for_every_row() {
        assert_eq!(SHAPES.len(), 5, "a new row needs its own test below");
    }

    #[test]
    fn a_classic_github_token_is_a_prefix_and_thirty_six_letters_and_digits() {
        let shape = row(0);
        assert_eq!(shape.kind, "a GitHub token");
        assert!(shape.is_in(&format!("t = ghs_{}", "a1".repeat(18))));
        assert!(!shape.is_in(&format!("ghs_{}", "a".repeat(35))));
        assert!(!shape.is_in(&format!("ghs_{}_{}", "a".repeat(20), "a".repeat(20))));
    }

    #[test]
    fn a_fine_grained_github_token_is_its_prefix_and_twenty_two_letters_digits_and_underscores() {
        let shape = row(1);
        assert_eq!(shape.kind, "a GitHub token");
        assert!(shape.is_in(&format!("github_pat_{}", "A".repeat(22))));
        assert!(!shape.is_in(&format!("github_pat_{}", "A".repeat(21))));
        assert!(!shape.is_in(&format!("github_pat-{}", "A".repeat(30))));
    }

    #[test]
    fn an_anthropic_key_is_its_prefix_and_twenty_letters_digits_underscores_and_hyphens() {
        let shape = row(2);
        assert_eq!(shape.kind, "an Anthropic key");
        assert!(shape.is_in(&format!("sk-ant-{}", "a-_9".repeat(5))));
        assert!(!shape.is_in(&format!("sk-ant-{}", "a-_9".repeat(4) + "a-_")));
        assert!(!shape.is_in(&format!("sk-ent-{}", "a".repeat(30))));
    }

    #[test]
    fn an_aws_access_key_id_is_its_prefix_and_sixteen_capitals_and_digits() {
        let shape = row(3);
        assert_eq!(shape.kind, "an AWS access key id");
        assert!(shape.is_in("id=AKIA0123456789ABCDEF"));
        assert!(!shape.is_in("AKIA0123456789ABCDE"));
        assert!(!shape.is_in("AKIA0123456789abcdef"));
    }

    #[test]
    fn a_private_key_is_a_begin_header_that_goes_on_to_say_private_key() {
        let shape = row(4);
        assert_eq!(shape.kind, "a private key");
        assert!(shape.is_in("-----BEGIN EC PRIVATE KEY-----"));
        assert!(!shape.is_in("-----BEGIN CERTIFICATE-----"));
        assert!(!shape.is_in("PRIVATE KEY----- -----BEGIN "));
    }

    #[test]
    fn a_token_with_two_forms_is_one_kind_in_a_line_that_holds_both() {
        let both = format!("ghs_{} github_pat_{}", "a".repeat(36), "A".repeat(30));
        assert_eq!(shapes_in(&both), ["a GitHub token"]);
    }

    const SECRET: &str = "a-held-secret-value";

    fn scanner() -> Redactor {
        Redactor::new([("HELD", SECRET)])
    }

    #[test]
    fn a_diff_is_read_for_the_lines_it_adds_and_a_finding_names_the_file_and_the_line() {
        let redactor = scanner();
        let diff = format!(
            "diff --git a/src/a.txt b/src/a.txt\n--- a/src/a.txt\n+++ b/src/a.txt\n@@ -1,2 +1,3 @@ context\n kept\n-{SECRET}\n+fine\n+{SECRET}\n@@ -9 +10 @@\n-old\n+ghs_{}\n",
            "a".repeat(36)
        );
        let found = Scanner::new(&redactor).diff(&diff);
        assert_eq!(
            found,
            [
                Finding {
                    kind: "the value of the secret HELD".to_owned(),
                    place: "src/a.txt line 3".to_owned()
                },
                Finding {
                    kind: "a GitHub token".to_owned(),
                    place: "src/a.txt line 10".to_owned()
                },
            ]
        );
    }

    #[test]
    fn an_added_line_that_looks_like_a_file_header_is_still_a_line() {
        let redactor = scanner();
        let diff = format!("--- a/x\n+++ b/x\n@@ -0,0 +1,2 @@\n+++ {SECRET}\n+two\n");
        let found = Scanner::new(&redactor).diff(&diff);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].place, "x line 1");
    }

    #[test]
    fn a_path_that_is_the_secret_is_not_named() {
        let redactor = scanner();
        let diff = format!("--- /dev/null\n+++ b/{SECRET}.txt\n@@ -0,0 +1 @@\n+{SECRET}\n");
        let found = Scanner::new(&redactor).diff(&diff);
        assert_eq!(found[0].place, "a file whose name is the secret line 1");
        assert!(!refusal(&found, None).contains(SECRET));
    }

    #[test]
    fn a_text_is_one_place_and_a_secret_in_it_twice_is_one_finding() {
        let redactor = scanner();
        let found = Scanner::new(&redactor).text(
            &format!("subject\n\n{SECRET} and {SECRET}\n"),
            "commit message",
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].place, "commit message");
    }

    #[test]
    fn a_refusal_lists_five_findings_and_counts_the_rest_and_never_holds_the_secret() {
        let found: Vec<Finding> = (1..=7)
            .map(|line| Finding {
                kind: "a GitHub token".to_owned(),
                place: format!("f.txt line {line}"),
            })
            .collect();
        let said = refusal(&found, Some(DIFF_LIMIT));
        assert!(said.contains("f.txt line 5") && !said.contains("f.txt line 6"));
        assert!(said.contains("and 2 more"), "{said}");
        assert!(said.contains("first 4194304 bytes"), "{said}");
    }
}
