//! The paths a ticket may change: the list a ticket names under a fixed heading, what makes one
//! pattern of it acceptable, and whether a file is inside it.
//!
//! The list is read from the ticket's text once, when the workload is made, and is carried in the
//! workload from then on. A ticket that has no such heading has no list, and nothing about it is
//! limited. The control plane compares two lists with its own function; the rule it holds them to
//! is in `cases/paths/overlap.txt`, which both read.

/// The heading the list is under, as a line of the ticket's text. Any level of heading is read,
/// in any case, with or without a colon after it.
pub const HEADING: &str = "Paths it may change";

/// The most patterns a list may hold.
pub const MOST_PATTERNS: usize = 100;

/// The longest a pattern may be, in bytes.
pub const LONGEST_PATTERN: usize = 256;

/// The list a ticket's text names, if it names one.
///
/// # Errors
///
/// Says what is wrong with a list that is there but cannot be used: the heading twice, a line
/// that is not a bullet, an empty list, too many patterns, or a pattern that is refused. A list
/// that cannot be used is never taken for no list.
pub fn from_ticket(text: &str) -> Result<Option<Vec<String>>, String> {
    let mut fence: Option<char> = None;
    let mut under = false;
    let mut found = false;
    let mut patterns: Vec<String> = Vec::new();
    for line in text.lines() {
        if let Some(mark) = fence_of(line) {
            match fence {
                None => fence = Some(mark),
                Some(open) if open == mark => fence = None,
                Some(_) => {}
            }
            if under {
                return Err(not_a_bullet(line));
            }
            continue;
        }
        if fence.is_some() {
            continue;
        }
        if let Some(heading) = heading_of(line) {
            if is_the_heading(heading) {
                if found {
                    return Err(format!(
                        "the heading \"{HEADING}\" is there more than once, so it is not clear which list to use"
                    ));
                }
                found = true;
                under = true;
            } else {
                under = false;
            }
            continue;
        }
        if !under || line.trim().is_empty() {
            continue;
        }
        patterns.push(bullet_of(line)?);
    }
    if !found {
        return Ok(None);
    }
    if patterns.is_empty() {
        return Err(format!(
            "the list under \"{HEADING}\" is empty: name the paths as bullets, or take the heading out"
        ));
    }
    if patterns.len() > MOST_PATTERNS {
        return Err(format!(
            "the list names {} paths, more than the {MOST_PATTERNS} a list may hold",
            patterns.len()
        ));
    }
    for pattern in &patterns {
        check_pattern(pattern).map_err(|why| format!("{pattern:?} in the list: {why}"))?;
    }
    Ok(Some(patterns))
}

/// The character of a code fence's line, if the line opens or closes one.
fn fence_of(line: &str) -> Option<char> {
    let trimmed = line.trim_start_matches(' ');
    if line.len() - trimmed.len() > 3 {
        return None;
    }
    ['`', '~']
        .into_iter()
        .find(|mark| trimmed.starts_with(&mark.to_string().repeat(3)))
}

/// The words of a heading's line, without its marks, if the line is a heading.
fn heading_of(line: &str) -> Option<&str> {
    let trimmed = line.trim_start_matches(' ');
    if line.len() - trimmed.len() > 3 {
        return None;
    }
    let marks = trimmed.chars().take_while(|c| *c == '#').count();
    if !(1..=6).contains(&marks) {
        return None;
    }
    let rest = &trimmed[marks..];
    (rest.is_empty() || rest.starts_with(' ')).then(|| rest.trim().trim_end_matches('#').trim())
}

fn is_the_heading(words: &str) -> bool {
    words
        .trim_end_matches(':')
        .trim()
        .eq_ignore_ascii_case(HEADING)
}

fn not_a_bullet(line: &str) -> String {
    format!(
        "under \"{HEADING}\" each line must be a bullet that names one path, and this is not: {:?}",
        line.trim()
    )
}

/// The pattern a bullet names, with the backticks a ticket may put round it taken off.
fn bullet_of(line: &str) -> Result<String, String> {
    let trimmed = line.trim();
    let rest = match trimmed.chars().next() {
        Some('-' | '*' | '+') if trimmed.len() == 1 => "",
        Some('-' | '*' | '+') if trimmed[1..].starts_with(' ') => trimmed[1..].trim(),
        _ => return Err(not_a_bullet(line)),
    };
    if rest.is_empty() {
        return Err("a bullet in the list is empty".to_owned());
    }
    Ok(rest
        .strip_prefix('`')
        .and_then(|inner| inner.strip_suffix('`'))
        .unwrap_or(rest)
        .to_owned())
}

/// Whether a pattern is acceptable, or why it is not.
///
/// # Errors
///
/// Says which rule the pattern breaks.
pub fn check_pattern(pattern: &str) -> Result<(), String> {
    if pattern.is_empty() {
        return Err("it is empty".to_owned());
    }
    if pattern.len() > LONGEST_PATTERN {
        return Err(format!("it is longer than {LONGEST_PATTERN} bytes"));
    }
    if pattern.chars().any(char::is_control) {
        return Err("it has a control character".to_owned());
    }
    if pattern != pattern.trim() {
        return Err("it begins or ends with a space".to_owned());
    }
    for (found, why) in [
        ('\\', "it has a backslash: use / between parts"),
        (':', "it has a colon, which a drive letter would use"),
        (
            '[',
            "it has a character class, which is not supported: use * or ?",
        ),
        (
            ']',
            "it has a character class, which is not supported: use * or ?",
        ),
        (
            '{',
            "it has braces, which are not supported: name each path",
        ),
        (
            '}',
            "it has braces, which are not supported: name each path",
        ),
    ] {
        if pattern.contains(found) {
            return Err(why.to_owned());
        }
    }
    if pattern.starts_with('/') || pattern.starts_with('~') {
        return Err("it is not relative to the repository: it is an absolute path".to_owned());
    }
    if pattern.starts_with('!') {
        return Err("it is a negation, which is not supported".to_owned());
    }
    if pattern.ends_with('/') {
        return Err("it ends with /: name a directory as directory/**".to_owned());
    }
    for part in pattern.split('/') {
        match part {
            "" => return Err("it has an empty part".to_owned()),
            "." => return Err("it has a part that is .".to_owned()),
            ".." => return Err("it has a part that is .., which leaves the repository".to_owned()),
            "**" => {}
            other if other.contains("**") => {
                return Err("a ** must be a whole part, as in src/**".to_owned());
            }
            _ => {}
        }
    }
    Ok(())
}

/// Whether a file, given as a path relative to the repository root with `/` between its parts, is
/// matched by the pattern. Case matters: a file whose name differs in case is another file.
#[must_use]
pub fn matches(pattern: &str, path: &str) -> bool {
    let pattern: Vec<&str> = pattern.split('/').collect();
    let path: Vec<&str> = path.split('/').collect();
    parts_match(&pattern, &path)
}

fn parts_match(pattern: &[&str], path: &[&str]) -> bool {
    match pattern.split_first() {
        None => path.is_empty(),
        // As the last part `**` is the directory's contents: at least one part.
        Some((&"**", [])) => !path.is_empty(),
        Some((&"**", rest)) => (0..=path.len()).any(|skipped| parts_match(rest, &path[skipped..])),
        Some((part, rest)) => path
            .split_first()
            .is_some_and(|(name, below)| part_matches(part, name) && parts_match(rest, below)),
    }
}

/// One part against one name: `*` is any run of characters and `?` is one, and neither is `/`.
fn part_matches(part: &str, name: &str) -> bool {
    let part: Vec<char> = part.chars().collect();
    let name: Vec<char> = name.chars().collect();
    let (mut p, mut n) = (0, 0);
    let mut resume: Option<(usize, usize)> = None;
    while n < name.len() {
        if p < part.len() && part[p] == '*' {
            resume = Some((p, n));
            p += 1;
        } else if p < part.len() && (part[p] == '?' || part[p] == name[n]) {
            p += 1;
            n += 1;
        } else if let Some((star, at)) = resume {
            p = star + 1;
            n = at + 1;
            resume = Some((star, at + 1));
        } else {
            return false;
        }
    }
    part[p..].iter().all(|c| *c == '*')
}

/// The files that no pattern of the list matches, in the order given.
#[must_use]
pub fn outside<'a>(patterns: &[String], files: &[&'a str]) -> Vec<&'a str> {
    files
        .iter()
        .copied()
        .filter(|file| !patterns.iter().any(|pattern| matches(pattern, file)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::path::Path;

    fn lines(name: &str) -> Vec<String> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../cases/paths")
            .join(name);
        std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn every_accepted_pattern_of_the_shared_cases_is_accepted() {
        let accepted = lines("patterns-accepted.txt");
        assert!(accepted.len() > 10);
        for pattern in accepted {
            assert_eq!(check_pattern(&pattern), Ok(()), "{pattern:?}");
        }
    }

    #[test]
    fn every_rejected_pattern_of_the_shared_cases_is_rejected() {
        let rejected = lines("patterns-rejected.txt");
        assert!(rejected.len() > 10);
        for line in rejected {
            let (pattern, why) = line.split_once('\t').expect("a pattern, a tab, and why");
            assert!(
                check_pattern(pattern).is_err(),
                "{pattern:?} ({why}) was accepted"
            );
        }
    }

    #[test]
    fn a_control_character_or_an_empty_or_a_too_long_pattern_is_rejected() {
        for pattern in [
            "src/a\u{1}b",
            "src/a\0b",
            "src/a\tb",
            "src/a\nb",
            "src/a\u{7f}b",
            "",
        ] {
            assert!(check_pattern(pattern).is_err(), "{pattern:?}");
        }
        assert!(check_pattern(&"a".repeat(LONGEST_PATTERN)).is_ok());
        assert!(check_pattern(&"a".repeat(LONGEST_PATTERN + 1)).is_err());
    }

    fn list(text: &str) -> Result<Option<Vec<String>>, String> {
        from_ticket(text)
    }

    #[test]
    fn a_ticket_with_no_heading_has_no_list() {
        assert_eq!(list("Fix the thing.\n\n## Notes\n- src/**\n"), Ok(None));
        assert_eq!(list(""), Ok(None));
    }

    #[test]
    fn a_list_under_the_heading_is_read_in_order() {
        let text = "Fix the thing.\n\n## Paths it may change\n\n- src/auth/**\n* `docs/a b.md`\n+ README.md\n\n## Other\n- not/a/path/**\n";
        assert_eq!(
            list(text),
            Ok(Some(vec![
                "src/auth/**".to_owned(),
                "docs/a b.md".to_owned(),
                "README.md".to_owned()
            ]))
        );
    }

    #[test]
    fn the_heading_is_read_at_any_level_in_any_case_with_or_without_a_colon() {
        for heading in [
            "# Paths it may change",
            "### paths IT may change:",
            "## Paths it may change ##",
            "   ## Paths it may change",
        ] {
            assert_eq!(
                list(&format!("{heading}\n- a.md\n")),
                Ok(Some(vec!["a.md".to_owned()])),
                "{heading:?}"
            );
        }
        // Not the heading: more words, or indented as code.
        for heading in ["## Paths it may change later", "    ## Paths it may change"] {
            assert_eq!(
                list(&format!("{heading}\n- a.md\n")),
                Ok(None),
                "{heading:?}"
            );
        }
    }

    #[test]
    fn the_heading_inside_a_code_fence_is_quoted_and_not_read() {
        let text = "To limit a ticket write:\n\n```\n## Paths it may change\n- src/**\n```\n";
        assert_eq!(list(text), Ok(None));
        let tilde = "~~~markdown\n## Paths it may change\n- src/**\n~~~\n";
        assert_eq!(list(tilde), Ok(None));
    }

    #[test]
    fn a_list_that_cannot_be_used_is_an_error_and_never_no_list() {
        for (text, mentions) in [
            ("## Paths it may change\n", "empty"),
            ("## Paths it may change\n\n## Next\n- a\n", "empty"),
            ("## Paths it may change\nsrc/**\n", "bullet"),
            (
                "## Paths it may change\n- src/**\nand more words\n",
                "bullet",
            ),
            ("## Paths it may change\n- /etc/passwd\n", "absolute"),
            ("## Paths it may change\n- ../a\n", ".."),
            ("## Paths it may change\n- \n", "empty"),
            (
                "## Paths it may change\n- a.md\n## Paths it may change\n- b.md\n",
                "more than once",
            ),
            ("## Paths it may change\n```\n- a.md\n```\n", "bullet"),
        ] {
            let error = list(text).expect_err(text);
            assert!(error.contains(mentions), "{text:?}: {error}");
        }
    }

    #[test]
    fn more_than_the_most_patterns_is_an_error() {
        let bullets = |count: usize| "- f.md\n".repeat(count);
        let many = bullets(MOST_PATTERNS + 1);
        let error = list(&format!("## Paths it may change\n{many}")).expect_err("too many");
        assert!(error.contains("more than"), "{error}");
        let ok = bullets(MOST_PATTERNS);
        assert_eq!(
            list(&format!("## Paths it may change\n{ok}"))
                .expect("the most")
                .map(|l| l.len()),
            Some(MOST_PATTERNS)
        );
    }

    #[test]
    fn a_pattern_matches_the_files_it_says() {
        let table: &[(&str, &str, bool)] = &[
            ("README.md", "README.md", true),
            ("README.md", "readme.md", false),
            ("README.md", "docs/README.md", false),
            ("src/**", "src/a.rs", true),
            ("src/**", "src/a/b/c.rs", true),
            ("src/**", "src", false),
            ("src/**", "srcs/a.rs", false),
            ("src/**", "other/src/a.rs", false),
            ("**", "a", true),
            ("**", "a/b/c", true),
            ("**/*.md", "a.md", true),
            ("**/*.md", "docs/deep/a.md", true),
            ("**/*.md", "a.rs", false),
            ("docs/**/index.md", "docs/index.md", true),
            ("docs/**/index.md", "docs/a/b/index.md", true),
            ("docs/**/index.md", "docs/a/b/other.md", false),
            ("src/*.rs", "src/a.rs", true),
            ("src/*.rs", "src/a/b.rs", false),
            ("src/*.rs", "src/.rs", true),
            ("src/a*", "src/auth", true),
            ("src/a*", "src/auth/x.rs", false),
            ("src/lib?.rs", "src/lib1.rs", true),
            ("src/lib?.rs", "src/lib.rs", false),
            ("src/lib?.rs", "src/lib12.rs", false),
            ("src/auth/**", "src/authz/a.rs", false),
            ("src/Auth/**", "src/auth/a.rs", false),
            ("a b/c d.txt", "a b/c d.txt", true),
        ];
        for (pattern, path, expected) in table {
            assert_eq!(
                matches(pattern, path),
                *expected,
                "{pattern} against {path}"
            );
        }
    }

    #[test]
    fn what_is_outside_the_list_is_every_file_no_pattern_matches_in_order() {
        let list = vec!["src/**".to_owned(), "README.md".to_owned()];
        let files = [
            "src/a.rs",
            "docs/b.md",
            "README.md",
            "Cargo.toml",
            "src/z/y.rs",
        ];
        assert_eq!(outside(&list, &files), vec!["docs/b.md", "Cargo.toml"]);
        assert_eq!(outside(&list, &[]), Vec::<&str>::new());
    }
}
