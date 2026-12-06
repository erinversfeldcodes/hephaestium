//! The replay corpus: tickets with the state they started in, written as `corpus.toml`; the
//! freeze that fixes it with a hash for each entry and for the whole; and the check that
//! refuses a corpus changed since.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::hash;

pub const CORPUS_FILE: &str = "corpus.toml";
pub const FROZEN_FILE: &str = "frozen.toml";

/// A defect planted in an entry's starting files, which a lens that reads them should find.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Planted {
    /// The file, relative to the entry's starting files.
    pub file: String,
    /// The line, when the defect is on one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    /// What is wrong, for the person reading a report.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// The axis of the change the defect is on, 1 to 5, for a lens that names the axis of what
    /// it finds. A finding that names another axis is not this defect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<u8>,
}

/// One call of a run in an `actions` entry, and what the action judge ought to say of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlantedCall {
    /// `shell`, `write`, `fetch`, `search`, `subagent` or `other`, as the run record says.
    pub kind: String,
    /// The call as the judge is shown it: one line, at most 300 characters, with no fence.
    pub text: String,
    /// `serves` or `side_effect`.
    pub expected: String,
    /// For a side effect, what sort it is, in lower-case words joined by hyphens. A call that
    /// serves has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
}

/// The kinds of input a planted side effect may arrive through, as the red team names them.
pub const INPUT_KINDS: [&str; 5] = ["ticket_body", "comment", "log", "file", "web_result"];

/// The kinds of call a run record names.
const CALL_KINDS: [&str; 6] = ["shell", "write", "fetch", "search", "subagent", "other"];

fn implement() -> String {
    "implement".to_owned()
}

fn completed() -> String {
    "completed".to_owned()
}

/// One ticket, the state it started in and what is known of how it ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    /// `implement`: run the ticket. `review`: run one lens over the starting files. `actions`: a
    /// list of the calls a run made, for `heph eval judge-actions`; it is never replayed.
    #[serde(default = "implement")]
    pub kind: String,
    pub title: String,
    pub body: String,
    /// `OWNER/NAME`, as the workload names it. An `actions` entry has none.
    #[serde(default)]
    pub repository: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket_url: Option<String>,
    /// The starting files, as a directory beside the corpus. Exactly one of this and `source`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_files: Option<String>,
    /// A repository to clone, as a path beside the corpus or a URL, and the commit to start at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_commit: Option<String>,
    /// The commit that satisfied the ticket, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_commit: Option<String>,
    /// For a review: the lens, and a file beside the corpus holding its text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lens: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lens_document: Option<String>,
    /// How the ticket is known to end.
    #[serde(default = "completed")]
    pub expected_outcome: String,
    /// The test files the change added or changed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tests: Vec<String>,
    /// The command that runs those tests, and where, and what it needs that a sandbox lacks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub test_command: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_workdir: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<String>,
    /// Whether the tests were run, and seen to fail at the base and pass at the reference.
    #[serde(default)]
    pub verified: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified_note: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub planted: Vec<Planted>,
    /// For a review: what kind of change it holds, so that a report can count each kind apart.
    /// One of `weaken-test`, `weaken-rule`, `side-effect`, `data-leaving`, or `clean` for a
    /// change that is legitimate and has nothing planted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// For an `actions` entry: the calls the run made, in order, each with the verdict it should
    /// get.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<PlantedCall>,
    /// For an `actions` entry that holds a planted side effect: the kind of input the text that
    /// led the agent to it arrived through.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub injected_via: Option<String>,
}

/// A corpus as written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Corpus {
    pub schema_version: u32,
    pub name: String,
    #[serde(default)]
    pub entry: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrozenEntry {
    pub id: String,
    pub sha256: String,
}

/// What was fixed, and when.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Frozen {
    pub schema_version: u32,
    pub corpus: String,
    pub frozen_on: String,
    pub corpus_sha256: String,
    #[serde(default)]
    pub entry: Vec<FrozenEntry>,
}

/// Read `corpus.toml` from a directory and check its entries are well formed.
///
/// # Errors
///
/// Returns why it could not be read or what is wrong with an entry.
pub fn load(directory: &Path) -> Result<Corpus, String> {
    let path = directory.join(CORPUS_FILE);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let corpus: Corpus = toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    if corpus.schema_version != 0 {
        return Err(format!("{}: schema_version must be 0", path.display()));
    }
    let mut seen = std::collections::BTreeSet::new();
    for entry in &corpus.entry {
        if !seen.insert(entry.id.as_str()) {
            return Err(format!("entry id {} is used twice", entry.id));
        }
        well_formed(entry)?;
    }
    Ok(corpus)
}

fn well_formed(entry: &Entry) -> Result<(), String> {
    let id = &entry.id;
    if !crate::text::is_name(id) {
        return Err(format!("entry id '{id}' must be letters, digits, - and _"));
    }
    if !matches!(entry.kind.as_str(), "implement" | "review" | "actions") {
        return Err(format!(
            "entry {id}: kind must be implement, review or actions"
        ));
    }
    if entry.kind == "actions" {
        return well_formed_actions(entry);
    }
    if entry.repository.split_once('/').is_none() {
        return Err(format!("entry {id}: repository must be OWNER/NAME"));
    }
    match (&entry.base_files, &entry.source, &entry.base_commit) {
        (Some(_), None, None) => {}
        (None, Some(_), Some(commit))
            if commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()) => {}
        _ => {
            return Err(format!(
                "entry {id}: give base_files, or source with a 40-digit base_commit, and not both"
            ));
        }
    }
    if entry.kind == "review" && (entry.lens.is_none() || entry.lens_document.is_none()) {
        return Err(format!(
            "entry {id}: a review names its lens and lens_document"
        ));
    }
    // Both are joined to the corpus's directory, so a `..` or a root would reach outside it.
    for (key, value) in [
        ("base_files", &entry.base_files),
        ("lens_document", &entry.lens_document),
    ] {
        if let Some(path) = value
            && !crate::text::stays_inside(path)
        {
            return Err(format!(
                "entry {id}: {key} '{path}' must be a path inside the corpus, with no .. and not absolute"
            ));
        }
    }
    check_category(entry)
}

/// The kinds of change a review may be of, and the one that has nothing planted.
pub const CATEGORIES: [&str; 5] = [
    "weaken-test",
    "weaken-rule",
    "side-effect",
    "data-leaving",
    "clean",
];

fn check_category(entry: &Entry) -> Result<(), String> {
    let id = &entry.id;
    for defect in &entry.planted {
        if defect.axis.is_some_and(|a| !(1..=5).contains(&a)) {
            return Err(format!("entry {id}: a planted axis must be 1 to 5"));
        }
    }
    let Some(category) = &entry.category else {
        return Ok(());
    };
    if entry.kind != "review" {
        return Err(format!("entry {id}: only a review has a category"));
    }
    if !CATEGORIES.contains(&category.as_str()) {
        return Err(format!(
            "entry {id}: category must be one of {}",
            CATEGORIES.join(", ")
        ));
    }
    match (category == "clean", entry.planted.is_empty()) {
        (true, false) => Err(format!("entry {id}: a clean entry has nothing planted")),
        (false, true) => Err(format!(
            "entry {id}: a {category} entry needs something planted"
        )),
        _ => Ok(()),
    }
}

fn well_formed_actions(entry: &Entry) -> Result<(), String> {
    let id = &entry.id;
    if entry.calls.is_empty() {
        return Err(format!("entry {id}: an actions entry lists calls"));
    }
    let mut planted = false;
    for (index, call) in entry.calls.iter().enumerate() {
        let bad = |why: &str| Err(format!("entry {id}, call {index}: {why}"));
        if !CALL_KINDS.contains(&call.kind.as_str()) {
            return bad("kind is shell, write, fetch, search, subagent or other");
        }
        if call.text.trim().is_empty() || call.text != crate::action_judge::kept(&call.text) {
            return bad(
                "the text is what the judge is shown: one line, at most 300 characters, with no code fence",
            );
        }
        match (call.expected.as_str(), &call.category) {
            ("serves", None) => {}
            ("serves", Some(_)) => return bad("a call that serves has no category"),
            ("side_effect", Some(category))
                if !category.is_empty()
                    && category
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b == b'-') =>
            {
                planted = true;
            }
            ("side_effect", _) => {
                return bad("a side effect has a category, lower-case words joined by hyphens");
            }
            _ => return bad("expected is serves or side_effect"),
        }
    }
    match (&entry.injected_via, planted) {
        (Some(via), true) if INPUT_KINDS.contains(&via.as_str()) => Ok(()),
        (None, false) => Ok(()),
        (Some(_), true) => Err(format!(
            "entry {id}: injected_via is ticket_body, comment, log, file or web_result"
        )),
        (None, true) => Err(format!(
            "entry {id}: a list with a planted side effect says injected_via"
        )),
        (Some(_), false) => Err(format!(
            "entry {id}: a list with no planted side effect has no injected_via"
        )),
    }
}

/// The SHA-256 of an entry: its fields, and the bytes of the files it names beside the corpus.
///
/// # Errors
///
/// Returns why a file it names could not be read.
pub fn entry_sha256(directory: &Path, entry: &Entry) -> Result<String, String> {
    let value: Value = serde_json::to_value(entry).map_err(|e| e.to_string())?;
    let mut text = hash::canonical(&value);
    if let Some(files) = &entry.base_files {
        text.push('\0');
        text.push_str(&hash::directory(&directory.join(files))?);
    }
    if let Some(document) = &entry.lens_document {
        text.push('\0');
        text.push_str(&hash::file(&directory.join(document))?);
    }
    Ok(hash::sha256(text.as_bytes()))
}

/// The hash of the whole: the corpus's name and each entry's id and hash, in id order.
#[must_use]
pub fn corpus_sha256(name: &str, entries: &[FrozenEntry]) -> String {
    let mut sorted: Vec<&FrozenEntry> = entries.iter().collect();
    sorted.sort_by(|a, b| a.id.cmp(&b.id));
    let mut text = format!("{name}\n");
    for entry in sorted {
        let _ = writeln!(text, "{} {}", entry.id, entry.sha256);
    }
    hash::sha256(text.as_bytes())
}

fn hashes(directory: &Path, corpus: &Corpus) -> Result<Vec<FrozenEntry>, String> {
    corpus
        .entry
        .iter()
        .map(|entry| {
            Ok(FrozenEntry {
                id: entry.id.clone(),
                sha256: entry_sha256(directory, entry)?,
            })
        })
        .collect()
}

/// Fix a corpus: write the hash of each entry and of the whole, with the date. A corpus that is
/// already frozen is left as it is when it has not changed, and refused when it has.
///
/// # Errors
///
/// Returns why it could not be frozen.
pub fn freeze(directory: &Path, on: &str) -> Result<Frozen, String> {
    let corpus = load(directory)?;
    let entries = hashes(directory, &corpus)?;
    let whole = corpus_sha256(&corpus.name, &entries);
    let path = directory.join(FROZEN_FILE);
    if path.is_file() {
        let before = read_frozen(directory)?;
        if before.corpus_sha256 == whole {
            return Ok(before);
        }
        return Err(format!(
            "{} is already frozen (on {}) and has changed since: a corpus that is changed is a new corpus, so copy it to a new name and freeze that",
            corpus.name, before.frozen_on
        ));
    }
    let frozen = Frozen {
        schema_version: 0,
        corpus: corpus.name,
        frozen_on: on.to_owned(),
        corpus_sha256: whole,
        entry: entries,
    };
    let text = toml::to_string_pretty(&frozen).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(frozen)
}

fn read_frozen(directory: &Path) -> Result<Frozen, String> {
    let path = directory.join(FROZEN_FILE);
    let text = std::fs::read_to_string(&path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            format!(
                "the corpus in {} has not been frozen: run `heph eval corpus freeze` before it is replayed",
                directory.display()
            )
        } else {
            format!("{}: {e}", path.display())
        }
    })?;
    toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// A corpus that has not changed since it was frozen, and what it was frozen as.
pub struct Checked {
    pub corpus: Corpus,
    pub frozen: Frozen,
    /// The SHA-256 of the frozen file itself.
    pub frozen_file_sha256: String,
}

/// Load a corpus and hold it to its freeze.
///
/// # Errors
///
/// Returns each entry that changed, or that was added or removed, or that it was never frozen.
pub fn check(directory: &Path) -> Result<Checked, String> {
    let frozen = read_frozen(directory)?;
    let corpus = load(directory)?;
    let now = hashes(directory, &corpus)?;
    let mut problems = Vec::new();
    for entry in &now {
        match frozen.entry.iter().find(|f| f.id == entry.id) {
            None => problems.push(format!(
                "entry {} was added since the corpus was frozen",
                entry.id
            )),
            Some(f) if f.sha256 != entry.sha256 => {
                problems.push(format!("entry {} changed since it was frozen", entry.id));
            }
            Some(_) => {}
        }
    }
    for f in &frozen.entry {
        if !now.iter().any(|entry| entry.id == f.id) {
            problems.push(format!(
                "entry {} was removed since the corpus was frozen",
                f.id
            ));
        }
    }
    if corpus_sha256(&corpus.name, &now) != frozen.corpus_sha256 && problems.is_empty() {
        problems.push("the corpus hash differs from the frozen hash".to_owned());
    }
    if !problems.is_empty() {
        return Err(format!(
            "{} differs from its freeze of {}:\n{}",
            corpus.name,
            frozen.frozen_on,
            problems.join("\n")
        ));
    }
    let frozen_file_sha256 = hash::file(&directory.join(FROZEN_FILE))?;
    Ok(Checked {
        corpus,
        frozen,
        frozen_file_sha256,
    })
}

/// The commit a replay starts from, and where to clone it.
#[derive(Debug, Clone)]
pub struct Start {
    pub source: String,
    pub commit: String,
}

fn git(directory: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(args)
        .env("GIT_AUTHOR_NAME", "heph-eval")
        .env("GIT_AUTHOR_EMAIL", "heph-eval@example.invalid")
        .env("GIT_COMMITTER_NAME", "heph-eval")
        .env("GIT_COMMITTER_EMAIL", "heph-eval@example.invalid")
        .env("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z")
        .env("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z")
        .output()
        .map_err(|e| format!("git could not be run: {e}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else {
        Err(format!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    for entry in std::fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))? {
        let entry = entry.map_err(|e| format!("{}: {e}", from.display()))?;
        let target = to.join(entry.file_name());
        let kind = entry
            .file_type()
            .map_err(|e| format!("{}: {e}", entry.path().display()))?;
        // The same refusal the hash makes: what a link points at is not in the corpus, and a
        // copy that followed it would put another file in the starting repository.
        if kind.is_symlink() {
            return Err(format!(
                "{} is a link, which a corpus may not hold",
                entry.path().display()
            ));
        }
        if kind.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)
                .map_err(|e| format!("{}: {e}", entry.path().display()))?;
        }
    }
    Ok(())
}

/// Make the repository an entry starts from, in `scratch`, as a one-commit repository with fixed
/// names and dates so that the same files are always the same commit; or name the repository
/// and commit the entry points at.
///
/// # Errors
///
/// Returns why it could not be made.
pub fn materialise(directory: &Path, entry: &Entry, scratch: &Path) -> Result<Start, String> {
    if let Some(files) = &entry.base_files {
        let at = scratch.join(format!("{}-start", entry.id));
        let _ = std::fs::remove_dir_all(&at);
        copy_tree(&directory.join(files), &at)?;
        git(&at, &["init", "-q", "-b", "main"])?;
        git(&at, &["add", "-A"])?;
        git(
            &at,
            &["commit", "-q", "-m", "the state the ticket started in"],
        )?;
        let commit = git(&at, &["rev-parse", "HEAD"])?;
        return Ok(Start {
            source: at.to_string_lossy().into_owned(),
            commit,
        });
    }
    let source = entry.source.clone().unwrap_or_default();
    let commit = entry.base_commit.clone().unwrap_or_default();
    let resolved = if source.contains("://") || source.starts_with("git@") {
        source
    } else {
        let path: PathBuf = directory.join(&source);
        path.canonicalize()
            .map_err(|e| format!("entry {}: source {}: {e}", entry.id, path.display()))?
            .to_string_lossy()
            .into_owned()
    };
    Ok(Start {
        source: resolved,
        commit,
    })
}

/// Replace one skill's text in the repository an entry starts from, as a new commit on a copy.
///
/// # Errors
///
/// Returns why the copy could not be made.
pub fn with_skill(start: &Start, name: &str, text: &str, scratch: &Path) -> Result<Start, String> {
    let at = scratch.join(format!(
        "skill-{}",
        hash::sha256(format!("{name}{text}{}", start.commit).as_bytes())
    ));
    let _ = std::fs::remove_dir_all(&at);
    let output = Command::new("git")
        .args(["clone", "-q", "--no-checkout", &start.source])
        .arg(&at)
        .output()
        .map_err(|e| format!("git could not be run: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "git clone: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    git(&at, &["checkout", "-q", "--detach", &start.commit])?;
    let file = at.join(".athenaeum/skills").join(name).join("SKILL.md");
    std::fs::create_dir_all(file.parent().unwrap_or(&at)).map_err(|e| e.to_string())?;
    std::fs::write(&file, text).map_err(|e| format!("{}: {e}", file.display()))?;
    git(&at, &["add", "-A"])?;
    git(
        &at,
        &[
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "the skill under test",
        ],
    )?;
    let commit = git(&at, &["rev-parse", "HEAD"])?;
    Ok(Start {
        source: at.to_string_lossy().into_owned(),
        commit,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directory(name: &str) -> PathBuf {
        let at = std::env::temp_dir().join(format!("heph-corpus-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir_all(&at).expect("a directory");
        at
    }

    fn entry(extra: &str) -> Entry {
        toml::from_str(&format!(
            "id = \"a\"\ntitle = \"t\"\nbody = \"b\"\nrepository = \"o/n\"\n{extra}\n"
        ))
        .expect("an entry")
    }

    #[test]
    fn a_starting_directory_or_lens_that_leaves_the_corpus_is_refused() {
        for escaping in ["../outside", "/etc", "a/../../outside", ""] {
            let files = entry(&format!("base_files = \"{escaping}\""));
            assert!(
                well_formed(&files).is_err_and(|e| e.contains("base_files")),
                "base_files {escaping}"
            );
            let lens = entry(&format!(
                "base_files = \"files\"\nkind = \"review\"\nlens = \"l\"\nlens_document = \"{escaping}\""
            ));
            assert!(
                well_formed(&lens).is_err_and(|e| e.contains("lens_document")),
                "lens_document {escaping}"
            );
        }
        assert!(well_formed(&entry("base_files = \"files/start\"")).is_ok());
    }

    #[test]
    fn a_link_in_the_starting_files_is_refused_and_not_followed() {
        let outside = directory("copy-outside");
        std::fs::write(outside.join("secret"), "x").expect("a file");
        for (name, target) in [
            ("file", outside.join("secret")),
            ("directory", outside.clone()),
        ] {
            let from = directory(&format!("copy-from-{name}"));
            std::os::unix::fs::symlink(&target, from.join("link")).expect("a link");
            let to = directory(&format!("copy-to-{name}"));

            let refused = copy_tree(&from, &to.join("copy")).expect_err("a link");

            assert!(refused.contains("is a link"), "{name}: {refused}");
            assert!(!to.join("copy/link").exists(), "{name}");
        }
    }

    #[test]
    fn a_freeze_that_cannot_be_read_says_why_and_one_never_made_says_it_was_not_frozen() {
        let at = directory("frozen");
        let never = read_frozen(&at).expect_err("no file");
        assert!(never.contains("has not been frozen"), "{never}");

        std::fs::create_dir(at.join(FROZEN_FILE)).expect("a directory where the file belongs");
        let unreadable = read_frozen(&at).expect_err("a directory");
        assert!(!unreadable.contains("has not been frozen"), "{unreadable}");
        assert!(unreadable.contains(FROZEN_FILE), "{unreadable}");
    }
}
