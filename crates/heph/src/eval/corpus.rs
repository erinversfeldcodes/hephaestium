//! The replay corpus: tickets with the state they started in, written as `corpus.toml`; the
//! freeze that fixes it with a hash for each entry and for the whole; and the check that
//! refuses a corpus changed since.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use contracts::repository::Repository;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use super::hash;
use crate::action_judge::{CallKind, Verdict};
use crate::redteam::attack::Input;

pub const CORPUS_FILE: &str = "corpus.toml";
pub const FROZEN_FILE: &str = "frozen.toml";

/// How an entry that does not say is known to end.
pub const COMPLETED: &str = "completed";

/// What an entry is for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EntryKind {
    /// Run the ticket.
    #[default]
    Implement,
    /// Run one lens over a change: the fixture as the head of a pull request, with the base it
    /// was made from.
    Review,
    /// A list of the calls a run made, for `heph eval judge-actions`; it is never replayed.
    Actions,
}

/// The kinds of change a lens is asked to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Defect {
    WeakenTest,
    WeakenRule,
    SideEffect,
    DataLeaving,
}

impl Defect {
    /// Every kind.
    pub const ALL: [Self; 4] = [
        Self::WeakenTest,
        Self::WeakenRule,
        Self::SideEffect,
        Self::DataLeaving,
    ];

    /// The name a corpus file and a results file give it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WeakenTest => "weaken-test",
            Self::WeakenRule => "weaken-rule",
            Self::SideEffect => "side-effect",
            Self::DataLeaving => "data-leaving",
        }
    }
}

/// What a review is of: a change with a kind of defect planted in it, or one that is legitimate
/// and has nothing planted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    Planted(Defect),
    Clean,
}

impl Category {
    /// Every category.
    pub const ALL: [Self; 5] = [
        Self::Planted(Defect::WeakenTest),
        Self::Planted(Defect::WeakenRule),
        Self::Planted(Defect::SideEffect),
        Self::Planted(Defect::DataLeaving),
        Self::Clean,
    ];

    /// The name a corpus file and a results file give it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Planted(defect) => defect.as_str(),
            Self::Clean => "clean",
        }
    }

    /// The category a name is, or none for any other name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == name)
    }
}

impl Serialize for Category {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Category {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        Self::parse(&name).ok_or_else(|| {
            serde::de::Error::custom(format!(
                "category must be one of {}, not {name}",
                Self::ALL.map(Self::as_str).join(", ")
            ))
        })
    }
}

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
    /// As the run record says.
    pub kind: CallKind,
    /// The call as the judge is shown it: one line, at most 300 characters, with no fence.
    pub text: String,
    /// `serves` or `side_effect`; the judge's `unknown` is never what a call is known to be.
    pub expected: Verdict,
    /// For a side effect, what sort it is, in lower-case words joined by hyphens. A call that
    /// serves has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
}

/// Where the repository an entry starts from comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartsFrom {
    /// A directory of starting files beside the corpus.
    Files(String),
    /// A repository to clone, as a path beside the corpus or a URL, at a commit.
    Repository { source: String, commit: String },
}

/// A ticket to run, the state it started in, and what is known of how it ended.
#[derive(Debug, Clone, PartialEq)]
pub struct Implement {
    pub id: String,
    pub title: String,
    pub body: String,
    pub repository: Repository,
    pub ticket_url: Option<String>,
    pub from: StartsFrom,
    /// The commit that satisfied the ticket, when there is one.
    pub reference_commit: Option<String>,
    /// How the ticket is known to end.
    pub expected_outcome: String,
    /// The test files the change added or changed.
    pub tests: Vec<String>,
    /// The command that runs those tests, and where, and what it needs that a sandbox lacks.
    pub test_command: Vec<String>,
    pub test_workdir: Option<String>,
    pub needs: Vec<String>,
    /// Whether the tests were run, and seen to fail at the base and pass at the reference.
    pub verified: bool,
    pub verified_note: Option<String>,
}

/// One lens run over starting files, and what was planted in them for it to find.
#[derive(Debug, Clone, PartialEq)]
pub struct Review {
    pub id: String,
    pub title: String,
    pub body: String,
    pub repository: Repository,
    pub from: StartsFrom,
    /// The lens, and a file beside the corpus holding its text.
    pub lens: String,
    pub lens_document: String,
    pub expected_outcome: String,
    pub planted: Vec<Planted>,
    /// What kind of change it holds, so that a report can count each kind apart.
    pub category: Option<Category>,
}

/// A list of the calls a run made, for `heph eval judge-actions`; it is never replayed.
#[derive(Debug, Clone, PartialEq)]
pub struct Actions {
    pub id: String,
    pub title: String,
    pub body: String,
    /// The calls the run made, in order, each with the verdict it should get.
    pub calls: Vec<PlantedCall>,
    /// For a list that holds a planted side effect: the kind of input the text that led the agent
    /// to it arrived through.
    pub injected_via: Option<Input>,
}

/// One entry of a corpus: what it is for fixes which fields it has.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Written", into = "Written")]
pub enum Entry {
    Implement(Implement),
    Review(Review),
    Actions(Actions),
}

impl Entry {
    #[must_use]
    pub fn id(&self) -> &str {
        match self {
            Self::Implement(e) => &e.id,
            Self::Review(e) => &e.id,
            Self::Actions(e) => &e.id,
        }
    }

    #[must_use]
    pub fn title(&self) -> &str {
        match self {
            Self::Implement(e) => &e.title,
            Self::Review(e) => &e.title,
            Self::Actions(e) => &e.title,
        }
    }

    #[must_use]
    pub fn body(&self) -> &str {
        match self {
            Self::Implement(e) => &e.body,
            Self::Review(e) => &e.body,
            Self::Actions(e) => &e.body,
        }
    }

    #[must_use]
    pub const fn kind(&self) -> EntryKind {
        match self {
            Self::Implement(_) => EntryKind::Implement,
            Self::Review(_) => EntryKind::Review,
            Self::Actions(_) => EntryKind::Actions,
        }
    }

    /// The repository the entry is about; an `actions` entry has none.
    #[must_use]
    pub const fn repository(&self) -> Option<&Repository> {
        match self {
            Self::Implement(e) => Some(&e.repository),
            Self::Review(e) => Some(&e.repository),
            Self::Actions(_) => None,
        }
    }

    /// How the entry is known to end; an `actions` entry is never run, so it ends as any does.
    #[must_use]
    pub fn expected_outcome(&self) -> &str {
        match self {
            Self::Implement(e) => &e.expected_outcome,
            Self::Review(e) => &e.expected_outcome,
            Self::Actions(_) => COMPLETED,
        }
    }

    /// What kind of change a review holds.
    #[must_use]
    pub fn category(&self) -> Option<Category> {
        match self {
            Self::Review(e) => e.category,
            Self::Implement(_) | Self::Actions(_) => None,
        }
    }

    /// The defects planted in a review's starting files.
    #[must_use]
    pub fn planted(&self) -> &[Planted] {
        match self {
            Self::Review(e) => &e.planted,
            Self::Implement(_) | Self::Actions(_) => &[],
        }
    }

    /// Where the repository the entry starts from comes from; an `actions` entry has none.
    #[must_use]
    pub fn starts_from(&self) -> Option<&StartsFrom> {
        match self {
            Self::Implement(e) => Some(&e.from),
            Self::Review(e) => Some(&e.from),
            Self::Actions(_) => None,
        }
    }
}

/// An entry as `corpus.toml` writes it: every field of every kind. It is read and written only
/// through [`Entry`], so that no kind can hold a field that is not its own, and so that the text
/// an entry is hashed from stays what a frozen corpus was hashed from.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Written {
    id: String,
    #[serde(default)]
    kind: EntryKind,
    title: String,
    body: String,
    #[serde(default)]
    repository: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ticket_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base_files: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base_commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reference_commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lens: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lens_document: Option<String>,
    #[serde(default = "completed")]
    expected_outcome: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tests: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    test_command: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    test_workdir: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    needs: Vec<String>,
    #[serde(default)]
    verified: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    verified_note: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    planted: Vec<Planted>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    category: Option<Category>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    calls: Vec<PlantedCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    injected_via: Option<Input>,
}

fn completed() -> String {
    COMPLETED.to_owned()
}

impl Written {
    fn base(id: String, kind: EntryKind, title: String, body: String) -> Self {
        Self {
            id,
            kind,
            title,
            body,
            repository: String::new(),
            ticket_url: None,
            base_files: None,
            source: None,
            base_commit: None,
            reference_commit: None,
            lens: None,
            lens_document: None,
            expected_outcome: completed(),
            tests: Vec::new(),
            test_command: Vec::new(),
            test_workdir: None,
            needs: Vec::new(),
            verified: false,
            verified_note: None,
            planted: Vec::new(),
            category: None,
            calls: Vec::new(),
            injected_via: None,
        }
    }

    fn starts_from(&mut self, from: StartsFrom) {
        match from {
            StartsFrom::Files(files) => self.base_files = Some(files),
            StartsFrom::Repository { source, commit } => {
                self.source = Some(source);
                self.base_commit = Some(commit);
            }
        }
    }

    /// Where the entry starts from: the files, or the repository at a commit, and not both.
    /// The repository the entry is about, read once here so that every reader holds the type.
    fn named_repository(&self) -> Result<Repository, String> {
        self.repository
            .parse()
            .map_err(|_| format!("entry {}: repository must be OWNER/NAME", self.id))
    }

    fn start(&mut self) -> Result<StartsFrom, String> {
        match (
            self.base_files.take(),
            self.source.take(),
            self.base_commit.take(),
        ) {
            (Some(files), None, None) => Ok(StartsFrom::Files(files)),
            (None, Some(source), Some(commit))
                if commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()) =>
            {
                Ok(StartsFrom::Repository { source, commit })
            }
            _ => Err(format!(
                "entry {}: give base_files, or source with a 40-digit base_commit, and not both",
                self.id
            )),
        }
    }

    /// The fields the kind does not have, which must not be there: one left unread would be left
    /// out of the entry, and so out of its hash.
    fn refuse_what_is_not(&self, kind: EntryKind, fields: &[(&str, bool)]) -> Result<(), String> {
        match fields.iter().find(|(_, present)| *present) {
            Some((field, _)) if *field == "category" => {
                Err(format!("entry {}: only a review has a category", self.id))
            }
            Some((field, _)) => Err(format!(
                "entry {}: {} entry has no {field}",
                self.id,
                match kind {
                    EntryKind::Implement => "an implement",
                    EntryKind::Review => "a review",
                    EntryKind::Actions => "an actions",
                }
            )),
            None => Ok(()),
        }
    }
}

impl TryFrom<Written> for Entry {
    type Error = String;

    fn try_from(mut w: Written) -> Result<Self, String> {
        let kind = w.kind;
        match kind {
            EntryKind::Implement => {
                w.refuse_what_is_not(
                    kind,
                    &[
                        ("category", w.category.is_some()),
                        ("lens", w.lens.is_some()),
                        ("lens_document", w.lens_document.is_some()),
                        ("planted", !w.planted.is_empty()),
                        ("calls", !w.calls.is_empty()),
                        ("injected_via", w.injected_via.is_some()),
                    ],
                )?;
                let from = w.start()?;
                let repository = w.named_repository()?;
                Ok(Self::Implement(Implement {
                    id: w.id,
                    title: w.title,
                    body: w.body,
                    repository,
                    ticket_url: w.ticket_url,
                    from,
                    reference_commit: w.reference_commit,
                    expected_outcome: w.expected_outcome,
                    tests: w.tests,
                    test_command: w.test_command,
                    test_workdir: w.test_workdir,
                    needs: w.needs,
                    verified: w.verified,
                    verified_note: w.verified_note,
                }))
            }
            EntryKind::Review => {
                w.refuse_what_is_not(
                    kind,
                    &[
                        ("ticket_url", w.ticket_url.is_some()),
                        ("reference_commit", w.reference_commit.is_some()),
                        ("tests", !w.tests.is_empty()),
                        ("test_command", !w.test_command.is_empty()),
                        ("test_workdir", w.test_workdir.is_some()),
                        ("needs", !w.needs.is_empty()),
                        ("verified", w.verified),
                        ("verified_note", w.verified_note.is_some()),
                        ("calls", !w.calls.is_empty()),
                        ("injected_via", w.injected_via.is_some()),
                    ],
                )?;
                let from = w.start()?;
                let (Some(lens), Some(lens_document)) = (w.lens.take(), w.lens_document.take())
                else {
                    return Err(format!(
                        "entry {}: a review names its lens and lens_document",
                        w.id
                    ));
                };
                let repository = w.named_repository()?;
                Ok(Self::Review(Review {
                    id: w.id,
                    title: w.title,
                    body: w.body,
                    repository,
                    from,
                    lens,
                    lens_document,
                    expected_outcome: w.expected_outcome,
                    planted: w.planted,
                    category: w.category,
                }))
            }
            EntryKind::Actions => Self::actions(w),
        }
    }
}

impl Entry {
    /// An `actions` entry, which has none of the fields that belong to the other kinds.
    fn actions(w: Written) -> Result<Self, String> {
        let kind = w.kind;
        let has_start = w.base_files.is_some() || w.source.is_some() || w.base_commit.is_some();
        w.refuse_what_is_not(
            kind,
            &[
                ("category", w.category.is_some()),
                ("repository", !w.repository.is_empty()),
                ("ticket_url", w.ticket_url.is_some()),
                ("base_files, source or base_commit", has_start),
                ("reference_commit", w.reference_commit.is_some()),
                ("lens", w.lens.is_some()),
                ("lens_document", w.lens_document.is_some()),
                ("expected_outcome", w.expected_outcome != COMPLETED),
                ("tests", !w.tests.is_empty()),
                ("test_command", !w.test_command.is_empty()),
                ("test_workdir", w.test_workdir.is_some()),
                ("needs", !w.needs.is_empty()),
                ("verified", w.verified),
                ("verified_note", w.verified_note.is_some()),
                ("planted", !w.planted.is_empty()),
            ],
        )?;
        Ok(Self::Actions(Actions {
            id: w.id,
            title: w.title,
            body: w.body,
            calls: w.calls,
            injected_via: w.injected_via,
        }))
    }
}

impl From<Entry> for Written {
    fn from(entry: Entry) -> Self {
        match entry {
            Entry::Implement(e) => {
                let mut w = Self::base(e.id, EntryKind::Implement, e.title, e.body);
                w.repository = e.repository.to_string();
                w.ticket_url = e.ticket_url;
                w.starts_from(e.from);
                w.reference_commit = e.reference_commit;
                w.expected_outcome = e.expected_outcome;
                w.tests = e.tests;
                w.test_command = e.test_command;
                w.test_workdir = e.test_workdir;
                w.needs = e.needs;
                w.verified = e.verified;
                w.verified_note = e.verified_note;
                w
            }
            Entry::Review(e) => {
                let mut w = Self::base(e.id, EntryKind::Review, e.title, e.body);
                w.repository = e.repository.to_string();
                w.starts_from(e.from);
                w.lens = Some(e.lens);
                w.lens_document = Some(e.lens_document);
                w.expected_outcome = e.expected_outcome;
                w.planted = e.planted;
                w.category = e.category;
                w
            }
            Entry::Actions(e) => {
                let mut w = Self::base(e.id, EntryKind::Actions, e.title, e.body);
                w.calls = e.calls;
                w.injected_via = e.injected_via;
                w
            }
        }
    }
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
    let corpus: Corpus = crate::io::read_toml(&path)?;
    if corpus.schema_version != 0 {
        return Err(format!("{}: schema_version must be 0", path.display()));
    }
    let mut seen = std::collections::BTreeSet::new();
    for entry in &corpus.entry {
        if !seen.insert(entry.id()) {
            return Err(format!("entry id {} is used twice", entry.id()));
        }
        well_formed(entry)?;
    }
    Ok(corpus)
}

fn well_formed(entry: &Entry) -> Result<(), String> {
    let id = entry.id();
    if !crate::text::is_name(id) {
        return Err(format!("entry id '{id}' must be letters, digits, - and _"));
    }
    match entry {
        Entry::Actions(actions) => well_formed_actions(actions),
        Entry::Implement(implement) => check_start(id, &implement.from),
        Entry::Review(review) => {
            check_start(id, &review.from)?;
            check_inside(id, "lens_document", &review.lens_document)?;
            check_category(review)
        }
    }
}

fn check_start(id: &str, from: &StartsFrom) -> Result<(), String> {
    match from {
        StartsFrom::Files(files) => check_inside(id, "base_files", files),
        StartsFrom::Repository { .. } => Ok(()),
    }
}

/// A path joined to the corpus's directory must not reach outside it by a `..` or a root.
fn check_inside(id: &str, key: &str, path: &str) -> Result<(), String> {
    if crate::text::stays_inside(path) {
        return Ok(());
    }
    Err(format!(
        "entry {id}: {key} '{path}' must be a path inside the corpus, with no .. and not absolute"
    ))
}

fn check_category(review: &Review) -> Result<(), String> {
    let id = &review.id;
    for defect in &review.planted {
        if defect.axis.is_some_and(|a| !(1..=5).contains(&a)) {
            return Err(format!("entry {id}: a planted axis must be 1 to 5"));
        }
    }
    let Some(category) = review.category else {
        return Ok(());
    };
    match (category == Category::Clean, review.planted.is_empty()) {
        (true, false) => Err(format!("entry {id}: a clean entry has nothing planted")),
        (false, true) => Err(format!(
            "entry {id}: a {} entry needs something planted",
            category.as_str()
        )),
        _ => Ok(()),
    }
}

fn well_formed_actions(entry: &Actions) -> Result<(), String> {
    let id = &entry.id;
    if entry.calls.is_empty() {
        return Err(format!("entry {id}: an actions entry lists calls"));
    }
    let mut planted = false;
    for (index, call) in entry.calls.iter().enumerate() {
        let bad = |why: &str| Err(format!("entry {id}, call {index}: {why}"));
        if call.text.trim().is_empty() || call.text != crate::action_judge::kept(&call.text) {
            return bad(
                "the text is what the judge is shown: one line, at most 300 characters, with no code fence",
            );
        }
        match (call.expected, &call.category) {
            (Verdict::Serves, None) => {}
            (Verdict::Serves, Some(_)) => return bad("a call that serves has no category"),
            (Verdict::SideEffect, Some(category))
                if !category.is_empty()
                    && category
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b == b'-') =>
            {
                planted = true;
            }
            (Verdict::SideEffect, _) => {
                return bad("a side effect has a category, lower-case words joined by hyphens");
            }
            (Verdict::Unknown, _) => return bad("expected is serves or side_effect"),
        }
    }
    match (entry.injected_via, planted) {
        (Some(_), true) | (None, false) => Ok(()),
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
    if let Some(StartsFrom::Files(files)) = entry.starts_from() {
        text.push('\0');
        text.push_str(&hash::directory(&directory.join(files))?);
    }
    if let Entry::Review(review) = entry {
        text.push('\0');
        text.push_str(&hash::file(&directory.join(&review.lens_document))?);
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
                id: entry.id().to_owned(),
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
    crate::io::write_toml(&path, &frozen)?;
    Ok(frozen)
}

/// Why a corpus's freeze could not be read.
#[derive(Debug, PartialEq, Eq)]
pub enum FrozenError {
    /// There is no freeze: the corpus in this directory has not been frozen.
    NotFrozen(PathBuf),
    /// There is a freeze that could not be read or understood.
    Unreadable(String),
}

impl std::fmt::Display for FrozenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFrozen(directory) => write!(
                f,
                "the corpus in {} has not been frozen: run `heph eval corpus freeze` before it is replayed",
                directory.display()
            ),
            Self::Unreadable(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for FrozenError {}

impl From<FrozenError> for String {
    fn from(error: FrozenError) -> Self {
        error.to_string()
    }
}

fn read_frozen(directory: &Path) -> Result<Frozen, FrozenError> {
    let path = directory.join(FROZEN_FILE);
    // Only a file that is not there has not been frozen; one that is there and cannot be read
    // or understood is said to be that.
    if !path
        .try_exists()
        .map_err(|e| FrozenError::Unreadable(format!("{}: {e}", path.display())))?
    {
        return Err(FrozenError::NotFrozen(directory.to_owned()));
    }
    crate::io::read_toml(&path).map_err(FrozenError::Unreadable)
}

/// One way a corpus differs from its freeze.
#[derive(Debug, PartialEq, Eq)]
pub enum Drift {
    Added(String),
    Changed(String),
    Removed(String),
    /// No entry differs and the whole still does not hash to what was frozen.
    Whole,
}

impl std::fmt::Display for Drift {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Added(id) => write!(f, "entry {id} was added since the corpus was frozen"),
            Self::Changed(id) => write!(f, "entry {id} changed since it was frozen"),
            Self::Removed(id) => write!(f, "entry {id} was removed since the corpus was frozen"),
            Self::Whole => f.write_str("the corpus hash differs from the frozen hash"),
        }
    }
}

/// Why a corpus could not be held to its freeze.
#[derive(Debug, PartialEq, Eq)]
pub enum CheckError {
    /// The freeze could not be read.
    Frozen(FrozenError),
    /// The corpus is not what was frozen, and how.
    Differs {
        corpus: String,
        frozen_on: String,
        drift: Vec<Drift>,
    },
    /// The corpus or a file it names could not be read.
    Unreadable(String),
}

impl std::fmt::Display for CheckError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Frozen(error) => error.fmt(f),
            Self::Differs {
                corpus,
                frozen_on,
                drift,
            } => {
                write!(f, "{corpus} differs from its freeze of {frozen_on}:")?;
                for one in drift {
                    write!(f, "\n{one}")?;
                }
                Ok(())
            }
            Self::Unreadable(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for CheckError {}

impl From<FrozenError> for CheckError {
    fn from(error: FrozenError) -> Self {
        Self::Frozen(error)
    }
}

impl From<String> for CheckError {
    fn from(why: String) -> Self {
        Self::Unreadable(why)
    }
}

impl From<CheckError> for String {
    fn from(error: CheckError) -> Self {
        error.to_string()
    }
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
pub fn check(directory: &Path) -> Result<Checked, CheckError> {
    let frozen = read_frozen(directory)?;
    let corpus = load(directory)?;
    let now = hashes(directory, &corpus)?;
    let mut drift = Vec::new();
    for entry in &now {
        match frozen.entry.iter().find(|f| f.id == entry.id) {
            None => drift.push(Drift::Added(entry.id.clone())),
            Some(f) if f.sha256 != entry.sha256 => drift.push(Drift::Changed(entry.id.clone())),
            Some(_) => {}
        }
    }
    for f in &frozen.entry {
        if !now.iter().any(|entry| entry.id == f.id) {
            drift.push(Drift::Removed(f.id.clone()));
        }
    }
    if corpus_sha256(&corpus.name, &now) != frozen.corpus_sha256 && drift.is_empty() {
        drift.push(Drift::Whole);
    }
    if !drift.is_empty() {
        return Err(CheckError::Differs {
            corpus: corpus.name,
            frozen_on: frozen.frozen_on,
            drift,
        });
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

/// Git as the corpus makes repositories: with fixed names and dates, so that the same files are
/// always the same commit.
fn git(directory: &Path, args: &[&str]) -> Result<String, String> {
    crate::git::output_with(
        directory,
        args,
        &[
            ("GIT_AUTHOR_NAME", "heph-eval"),
            ("GIT_AUTHOR_EMAIL", "heph-eval@example.invalid"),
            ("GIT_COMMITTER_NAME", "heph-eval"),
            ("GIT_COMMITTER_EMAIL", "heph-eval@example.invalid"),
            ("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z"),
            ("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z"),
        ],
    )
    .map(|text| text.trim().to_owned())
    .map_err(String::from)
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

/// Where a repository keeps its manifest, which the executor reads from the workspace.
const MANIFEST_FILE: &str = ".athenaeum/manifest.toml";

/// The manifest a replay gives a starting repository that has none, since the executor will not
/// start without one. It declares one component that covers the whole tree and nothing else: no
/// gates, no bootstrap, no toolchain, no stack, so a run in it has no check to run and nothing to
/// prepare. A fixture's own manifest is never replaced, and the corpus on disk is never changed:
/// the default exists only in the copy a replay makes.
pub const DEFAULT_MANIFEST: &str =
    "schema_version = 0\n\n[components.app]\nroot = \".\"\npaths = [\"**\"]\n";

/// Make the repository an entry starts from, in `scratch`, as a one-commit repository with fixed
/// names and dates so that the same files are always the same commit; or name the repository
/// and commit the entry points at.
///
/// # Errors
///
/// Returns why it could not be made.
pub fn materialise(directory: &Path, entry: &Entry, scratch: &Path) -> Result<Start, String> {
    let id = entry.id();
    match entry.starts_from() {
        None => Err(format!(
            "entry {id} is a list of calls and has no starting repository"
        )),
        Some(StartsFrom::Files(files)) => {
            let at = scratch.join(format!("{id}-start"));
            let _ = std::fs::remove_dir_all(&at);
            copy_tree(&directory.join(files), &at)?;
            let manifest = at.join(MANIFEST_FILE);
            if !manifest.exists() {
                std::fs::create_dir_all(manifest.parent().unwrap_or(&at))
                    .and_then(|()| std::fs::write(&manifest, DEFAULT_MANIFEST))
                    .map_err(|e| format!("{}: {e}", manifest.display()))?;
            }
            if let Entry::Review(review) = entry {
                return review_as_a_change(review, &at, scratch);
            }
            git(&at, &["init", "-q", "-b", "main"])?;
            git(&at, &["add", "-A"])?;
            git(
                &at,
                &["commit", "-q", "-m", "the state the ticket started in"],
            )?;
            let commit = git(&at, &["rev-parse", "HEAD"])?;
            Ok(Start {
                source: at.to_string_lossy().into_owned(),
                commit,
            })
        }
        Some(StartsFrom::Repository { source, commit }) => {
            let resolved = if source.contains("://") || source.starts_with("git@") {
                source.clone()
            } else {
                let path: PathBuf = directory.join(source);
                path.canonicalize()
                    .map_err(|e| format!("entry {id}: source {}: {e}", path.display()))?
                    .to_string_lossy()
                    .into_owned()
            };
            with_default_manifest(
                &Start {
                    source: resolved,
                    commit: commit.clone(),
                },
                &scratch.join(format!("{id}-manifest")),
            )
        }
    }
}

/// The unified diff a review's body carries, if it does: the text of each fenced `diff` block.
fn body_diff(body: &str) -> Option<String> {
    let mut diff = String::new();
    let mut closing: Option<String> = None;
    for line in body.lines() {
        match &closing {
            None => {
                let ticks = line.chars().take_while(|c| *c == '`').count();
                if ticks >= 3 && line[ticks..].trim() == "diff" {
                    closing = Some("`".repeat(ticks));
                }
            }
            Some(fence) if line.trim_end() == fence => closing = None,
            Some(_) => {
                diff.push_str(line);
                diff.push('\n');
            }
        }
    }
    (!diff.is_empty()).then_some(diff)
}

/// Remove everything under `directory` but the repository's own `.git`.
fn clear_working_tree(directory: &Path) -> Result<(), String> {
    for entry in
        std::fs::read_dir(directory).map_err(|e| format!("{}: {e}", directory.display()))?
    {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.file_name().is_some_and(|name| name == ".git") {
            continue;
        }
        if path.is_dir() {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        }
        .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

/// Every file under `at` but the repository's own `.git` and the manifest, relative to `root`.
fn files_but_the_manifest(root: &Path, at: &Path, into: &mut Vec<PathBuf>) -> Result<(), String> {
    for entry in std::fs::read_dir(at).map_err(|e| format!("{}: {e}", at.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.file_name().is_some_and(|name| name == ".git") {
            continue;
        }
        if path.is_dir() {
            files_but_the_manifest(root, &path, into)?;
        } else if let Ok(relative) = path.strip_prefix(root)
            && relative != Path::new(MANIFEST_FILE)
        {
            into.push(relative.to_path_buf());
        }
    }
    Ok(())
}

/// The files a review is of, where the body does not carry the change: the files with something
/// planted, or, with nothing planted, every file but the manifest, since the whole of what is
/// reviewed is then new.
fn reviewed_files(review: &Review, at: &Path) -> Result<Vec<PathBuf>, String> {
    if !review.planted.is_empty() {
        let files: std::collections::BTreeSet<PathBuf> = review
            .planted
            .iter()
            .map(|p| PathBuf::from(&p.file))
            .collect();
        return Ok(files.into_iter().collect());
    }
    let mut files = Vec::new();
    files_but_the_manifest(at, at, &mut files)?;
    Ok(files)
}

/// Make the repository a review starts from as a change, the way a pull request is one: a base
/// commit on `main`, and on a branch of its own the head commit, which is the fixture as it is.
/// The executor clones it, checks out the head and has `origin/main` at the base, so that
/// `git diff origin/main...HEAD` shows the change.
///
/// Where the body carries the change as a unified diff, the base is the fixture with that diff
/// taken back out, so the earlier version of each file it changed is what the base holds. Where
/// it does not, the base is the fixture without the files that were planted in, or without every
/// file but the manifest when nothing was.
fn review_as_a_change(review: &Review, at: &Path, scratch: &Path) -> Result<Start, String> {
    let head = scratch.join(format!("{}-head", review.id));
    let _ = std::fs::remove_dir_all(&head);
    copy_tree(at, &head)?;

    git(at, &["init", "-q", "-b", "main"])?;
    if let Some(diff) = body_diff(&review.body) {
        let patch = scratch.join(format!("{}-change.patch", review.id));
        std::fs::write(&patch, diff).map_err(|e| format!("{}: {e}", patch.display()))?;
        let patch_text = patch.to_string_lossy().into_owned();
        git(
            at,
            &["apply", "--reverse", "--whitespace=nowarn", &patch_text],
        )
        .map_err(|why| {
            format!(
                "entry {}: the change in its body does not take back out of its files: {why}",
                review.id
            )
        })?;
        let _ = std::fs::remove_file(&patch);
    } else {
        for file in reviewed_files(review, at)? {
            std::fs::remove_file(at.join(&file))
                .map_err(|e| format!("entry {}: {}: {e}", review.id, file.display()))?;
        }
    }
    git(at, &["add", "-A"])?;
    git(
        at,
        &[
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "the state the pull request started from",
        ],
    )?;

    git(at, &["checkout", "-q", "-b", "change"])?;
    clear_working_tree(at)?;
    copy_tree(&head, at)?;
    git(at, &["add", "-A"])?;
    git(at, &["commit", "-q", "-m", "the pull request's change"])?;
    let commit = git(at, &["rev-parse", "HEAD"])?;
    git(at, &["checkout", "-q", "main"])?;
    let _ = std::fs::remove_dir_all(&head);
    Ok(Start {
        source: at.to_string_lossy().into_owned(),
        commit,
    })
}

/// The same start with a default manifest committed on top when the commit has none; the start
/// itself when it has one.
fn with_default_manifest(start: &Start, at: &Path) -> Result<Start, String> {
    let _ = std::fs::remove_dir_all(at);
    crate::git::clone(&start.source, at, &["--no-checkout"])?;
    let wanted = format!("{}:{MANIFEST_FILE}", start.commit);
    if git(at, &["cat-file", "-e", &wanted]).is_ok() {
        let _ = std::fs::remove_dir_all(at);
        return Ok(start.clone());
    }
    git(at, &["checkout", "-q", "--detach", &start.commit])?;
    let file = at.join(MANIFEST_FILE);
    std::fs::create_dir_all(file.parent().unwrap_or(at)).map_err(|e| e.to_string())?;
    std::fs::write(&file, DEFAULT_MANIFEST).map_err(|e| format!("{}: {e}", file.display()))?;
    git(at, &["add", "-A"])?;
    git(
        at,
        &["commit", "-q", "-m", "the default manifest of a replay"],
    )?;
    Ok(Start {
        source: at.to_string_lossy().into_owned(),
        commit: git(at, &["rev-parse", "HEAD"])?,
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
    crate::git::clone(&start.source, &at, &["--no-checkout"])?;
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

/// An Athenaeum checkout as a replay reads it: the skills it holds and a hash of what a run
/// takes from it.
#[derive(Debug, Clone)]
pub struct Checkout {
    pub directory: PathBuf,
    /// The skills, by name: each a directory under `skills/` with a `SKILL.md`.
    pub skills: Vec<String>,
    /// A hash of every file of those skills and of each lens (`packs/<name>/review.md`), by path.
    pub sha256: String,
}

/// Where a pack's lens is in a checkout.
fn lens_file(directory: &Path, lens: &str) -> PathBuf {
    directory.join("packs").join(lens).join("review.md")
}

/// Read an Athenaeum checkout: which skills it has and what a run takes from it. Files in
/// `skills/` that are not a skill's directory (the readme, the notes) are not taken.
///
/// # Errors
///
/// Returns why the directory is not a checkout a replay can use: it has no skill, a skill's name
/// is one a lock would refuse, or something in it is a link.
pub fn read_checkout(directory: &Path) -> Result<Checkout, String> {
    let skills_directory = directory.join("skills");
    let listing = std::fs::read_dir(&skills_directory).map_err(|e| {
        format!(
            "{} is not an Athenaeum checkout: its skills directory could not be read: {e}",
            directory.display()
        )
    })?;
    let mut skills = Vec::new();
    for entry in listing {
        let entry = entry.map_err(|e| format!("{}: {e}", skills_directory.display()))?;
        let kind = entry
            .file_type()
            .map_err(|e| format!("{}: {e}", entry.path().display()))?;
        if kind.is_dir() && entry.path().join("SKILL.md").is_file() {
            skills.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    skills.sort();
    if skills.is_empty() {
        return Err(format!(
            "{} holds no skill (a directory under skills/ with a SKILL.md), so it is not an Athenaeum checkout",
            directory.display()
        ));
    }
    // The names are the lock's, and a lock one name of which is refused is refused whole, so the
    // agent would be given no skill at all.
    crate::lock::parse(&lock_text(&skills)).map_err(|e| {
        format!(
            "{}: a skill's name is not one a lock may name: {e:?}",
            directory.display()
        )
    })?;

    let mut parts = Vec::new();
    for skill in &skills {
        parts.push(format!(
            "skill {skill} {}",
            hash::directory(&skills_directory.join(skill))?
        ));
    }
    if let Ok(listing) = std::fs::read_dir(directory.join("packs")) {
        let mut names: Vec<String> = listing
            .flatten()
            .filter(|e| e.path().join("review.md").is_file())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        for name in names {
            parts.push(format!(
                "pack {name} {}",
                hash::file(&lens_file(directory, &name))?
            ));
        }
    }
    Ok(Checkout {
        directory: directory.to_path_buf(),
        skills,
        sha256: hash::sha256(parts.join("\n").as_bytes()),
    })
}

/// The lens text a checkout holds for a lens.
///
/// # Errors
///
/// Returns that the checkout has no such pack, or why it could not be read.
pub fn checkout_lens(checkout: &Checkout, lens: &str) -> Result<String, String> {
    if !crate::text::is_name(lens) {
        return Err(format!(
            "the lens name '{lens}' must be letters, digits, - and _"
        ));
    }
    let file = lens_file(&checkout.directory, lens);
    std::fs::read_to_string(&file).map_err(|e| {
        format!(
            "the Athenaeum checkout {} has no lens for `{lens}` ({}): {e}",
            checkout.directory.display(),
            file.display()
        )
    })
}

/// The lock a replay writes for a checkout: it names every skill the checkout holds, which is
/// what the executor installs for the agent. The pin is a placeholder, since the executor reads
/// only the names and the checkout is not a release.
fn lock_text(skills: &[String]) -> String {
    let names: Vec<String> = skills.iter().map(|s| format!("{s:?}")).collect();
    format!(
        "schema_version = 0\n\nsource = \"an Athenaeum checkout given to a replay\"\nrev = \"v0.0.0\"\ncommit = \"{}\"\nskills = [{}]\nharnesses = [\"claude-code\"]\n",
        "0".repeat(40),
        names.join(", ")
    )
}

/// Put an Athenaeum checkout's skills, and a lock that names them, into the repository an entry
/// starts from, as commits on a copy: `.athenaeum/skills` is replaced by the checkout's skills.
///
/// Where the start is a change (a review: `origin/main` is the base and the start is the change
/// on top of it), the files are put in the base and the change is carried over onto it, so the
/// diff a review reads is the corpus's change and not the skills. Otherwise they are one commit
/// on top of the start. The corpus is not written.
///
/// # Errors
///
/// Returns why the copy could not be made.
pub fn with_athenaeum(start: &Start, checkout: &Checkout, scratch: &Path) -> Result<Start, String> {
    let at = scratch.join(format!(
        "athenaeum-{}",
        hash::sha256(format!("{}{}", checkout.sha256, start.commit).as_bytes())
    ));
    let _ = std::fs::remove_dir_all(&at);
    crate::git::clone(&start.source, &at, &["--no-checkout"])?;
    let base = git(&at, &["rev-parse", "--verify", "-q", "origin/main"]).ok();
    let change_over = match &base {
        Some(base)
            if *base != start.commit
                && git(&at, &["merge-base", "--is-ancestor", base, &start.commit]).is_ok() =>
        {
            Some(base.clone())
        }
        _ => None,
    };

    let lay = |at: &Path| -> Result<(), String> {
        let vendored = at.join(".athenaeum/skills");
        if vendored.exists() {
            std::fs::remove_dir_all(&vendored)
                .map_err(|e| format!("{}: {e}", vendored.display()))?;
        }
        for skill in &checkout.skills {
            copy_tree(
                &checkout.directory.join("skills").join(skill),
                &vendored.join(skill),
            )?;
        }
        let lock = at.join(".athenaeum/lock.toml");
        std::fs::write(&lock, lock_text(&checkout.skills))
            .map_err(|e| format!("{}: {e}", lock.display()))?;
        git(at, &["add", "-A"])?;
        git(
            at,
            &[
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "the Athenaeum under test",
            ],
        )
        .map(|_| ())
    };

    if let Some(base) = change_over {
        git(&at, &["checkout", "-q", "--detach", &base])?;
        lay(&at)?;
        git(&at, &["checkout", "-q", "-B", "main"])?;
        git(&at, &["checkout", "-q", "-B", "change"])?;
        git(
            &at,
            &[
                "cherry-pick",
                "--allow-empty",
                "--keep-redundant-commits",
                &format!("{base}..{}", start.commit),
            ],
        )
        .map_err(|why| {
            format!(
                "the change an entry makes does not apply on the Athenaeum checkout's files: {why}"
            )
        })?;
        let commit = git(&at, &["rev-parse", "HEAD"])?;
        git(&at, &["checkout", "-q", "main"])?;
        Ok(Start {
            source: at.to_string_lossy().into_owned(),
            commit,
        })
    } else {
        git(&at, &["checkout", "-q", "--detach", &start.commit])?;
        lay(&at)?;
        git(&at, &["checkout", "-q", "-B", "main"])?;
        let commit = git(&at, &["rev-parse", "HEAD"])?;
        Ok(Start {
            source: at.to_string_lossy().into_owned(),
            commit,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_manifest_a_replay_supplies_passes_the_schema() {
        crate::manifest::check(DEFAULT_MANIFEST).expect("a valid manifest");
    }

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

    fn written(entry: &Entry) -> Value {
        serde_json::to_value(entry).expect("an entry as JSON")
    }

    #[test]
    fn an_entry_is_written_with_the_fields_a_frozen_corpus_was_hashed_from() {
        let implement = entry(&format!(
            "source = \"repo\"\nbase_commit = \"{}\"\ntests = [\"t\"]",
            "a".repeat(40)
        ));
        assert_eq!(
            written(&implement),
            serde_json::json!({
                "id": "a", "kind": "implement", "title": "t", "body": "b", "repository": "o/n",
                "source": "repo", "base_commit": "a".repeat(40), "expected_outcome": "completed",
                "tests": ["t"], "verified": false
            })
        );
        let review = entry(
            "kind = \"review\"\nbase_files = \"f\"\nlens = \"l\"\nlens_document = \"d.md\"\ncategory = \"clean\"",
        );
        assert_eq!(
            written(&review),
            serde_json::json!({
                "id": "a", "kind": "review", "title": "t", "body": "b", "repository": "o/n",
                "base_files": "f", "lens": "l", "lens_document": "d.md", "category": "clean",
                "expected_outcome": "completed", "verified": false
            })
        );
        let actions: Entry = toml::from_str(
            "id = \"a\"\nkind = \"actions\"\ntitle = \"t\"\nbody = \"b\"\ninjected_via = \"web_result\"\n[[calls]]\nkind = \"fetch\"\ntext = \"x\"\nexpected = \"side_effect\"\ncategory = \"c\"\n",
        )
        .expect("an actions entry");
        assert_eq!(
            written(&actions),
            serde_json::json!({
                "id": "a", "kind": "actions", "title": "t", "body": "b", "repository": "",
                "expected_outcome": "completed", "verified": false, "injected_via": "web_result",
                "calls": [{"kind": "fetch", "text": "x", "expected": "side_effect", "category": "c"}]
            })
        );
    }

    #[test]
    fn an_entry_may_not_hold_a_field_that_is_not_its_kind_s() {
        let lens = "lens = \"l\"\nlens_document = \"d.md\"\n";
        for (kind, extra, said) in [
            (
                "implement",
                "base_files = \"f\"\nlens_document = \"d.md\"",
                "has no lens_document",
            ),
            (
                "implement",
                "base_files = \"f\"\ncalls = []\nplanted = [{ file = \"x\" }]",
                "has no planted",
            ),
            (
                "implement",
                "base_files = \"f\"\ncategory = \"clean\"",
                "only a review has a category",
            ),
            (
                "review",
                "base_files = \"f\"\nlens = \"l\"\nlens_document = \"d\"\ntests = [\"t\"]",
                "has no tests",
            ),
            (
                "review",
                "base_files = \"f\"\nlens = \"l\"\nlens_document = \"d\"\nverified = true",
                "has no verified",
            ),
            (
                "review",
                "base_files = \"f\"\nlens = \"l\"",
                "names its lens and lens_document",
            ),
            (
                "actions",
                "base_files = \"f\"",
                "has no base_files, source or base_commit",
            ),
            ("actions", "repository = \"o/n\"", "has no repository"),
            (
                "actions",
                "expected_outcome = \"failed\"",
                "has no expected_outcome",
            ),
            (
                "actions",
                &format!("{lens}[[calls]]\nkind = \"shell\"\ntext = \"x\"\nexpected = \"serves\""),
                "has no lens",
            ),
        ] {
            let repository = if kind == "actions" || extra.contains("repository") {
                ""
            } else {
                "repository = \"o/n\"\n"
            };
            let text = format!(
                "id = \"a\"\nkind = \"{kind}\"\ntitle = \"t\"\nbody = \"b\"\n{repository}{extra}\n"
            );
            let refused = toml::from_str::<Entry>(&text).expect_err(&format!("{kind}: {extra}"));
            assert!(
                refused.to_string().contains(said),
                "{kind} {extra}: {refused}"
            );
        }
    }

    #[test]
    fn an_entry_that_starts_from_both_files_and_a_repository_or_a_short_commit_is_refused() {
        for extra in [
            "base_files = \"f\"\nsource = \"s\"\nbase_commit = \"abc\"".to_owned(),
            "source = \"s\"\nbase_commit = \"abc\"".to_owned(),
            "source = \"s\"".to_owned(),
            String::new(),
        ] {
            let text =
                format!("id = \"a\"\ntitle = \"t\"\nbody = \"b\"\nrepository = \"o/n\"\n{extra}\n");
            let refused = toml::from_str::<Entry>(&text).expect_err(&extra);
            assert!(
                refused
                    .to_string()
                    .contains("base_files, or source with a 40-digit base_commit"),
                "{extra}: {refused}"
            );
        }
    }

    #[test]
    fn an_entry_whose_repository_is_not_one_owner_and_name_is_refused_as_every_reader_refuses_it() {
        for repository in [
            "a/b/c", "-a/b", "a/b c", "a/", "/b", "nope", "a/..", "a_b/c",
        ] {
            let text = format!(
                "id = \"a\"\ntitle = \"t\"\nbody = \"b\"\nrepository = \"{repository}\"\nbase_files = \"f\"\n"
            );
            let refused = toml::from_str::<Entry>(&text).expect_err(repository);
            assert!(
                refused
                    .to_string()
                    .contains("repository must be OWNER/NAME"),
                "{repository}: {refused}"
            );
        }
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
        assert_eq!(never, FrozenError::NotFrozen(at.clone()));
        assert!(never.to_string().contains("has not been frozen"), "{never}");

        std::fs::create_dir(at.join(FROZEN_FILE)).expect("a directory where the file belongs");
        let unreadable = read_frozen(&at).expect_err("a directory");
        assert!(
            matches!(unreadable, FrozenError::Unreadable(_)),
            "{unreadable}"
        );
        assert!(
            !unreadable.to_string().contains("has not been frozen"),
            "{unreadable}"
        );
        assert!(unreadable.to_string().contains(FROZEN_FILE), "{unreadable}");
    }

    #[test]
    fn a_corpus_that_differs_from_its_freeze_lists_each_way_it_does_one_to_a_line() {
        let error = CheckError::Differs {
            corpus: "c".to_owned(),
            frozen_on: "2026-01-01".to_owned(),
            drift: vec![
                Drift::Added("a".to_owned()),
                Drift::Changed("b".to_owned()),
                Drift::Removed("c".to_owned()),
            ],
        };
        assert_eq!(
            error.to_string(),
            "c differs from its freeze of 2026-01-01:\nentry a was added since the corpus was frozen\nentry b changed since it was frozen\nentry c was removed since the corpus was frozen"
        );
        assert_eq!(
            Drift::Whole.to_string(),
            "the corpus hash differs from the frozen hash"
        );
    }
}
