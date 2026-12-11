//! The tickets an agent proposes for a gap it found outside its change. The agent leaves them in
//! a file; the executor reads them, bounded, and carries them in the run's record. The agent
//! creates nothing: the control plane, with its own credential, decides what becomes of each.

use std::fs;
use std::path::Path;

use contracts::v1alpha1::FollowUp;
use serde_json::Value;

use crate::scan::scrub_shapes;

/// Where the agent leaves its proposals, at the workspace root: a JSON array of objects.
pub const FILE: &str = ".heph-followups";

/// The most proposals one run may make. A run that finds more than this has found a problem with
/// the repository and not with a change, and a person is better served by five than by a flood.
pub const MAX_ENTRIES: usize = 5;

/// The longest a file may be for the executor to read it.
const MAX_FILE_BYTES: u64 = 64 * 1024;

const MAX_TITLE: usize = 200;
const MAX_REPRODUCE: usize = 2_000;
const MAX_CAUSE: usize = 1_000;
const MAX_FIX: usize = 2_000;
const MAX_LABELS: usize = 5;
const MAX_LABEL: usize = 50;

/// What was read: the proposals that may be filed, and why the file, or part of it, was not used.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Read {
    pub entries: Vec<FollowUp>,
    pub note: String,
}

/// The agent's file in `workspace`. A file that is absent says nothing. One that cannot be read,
/// or is not an array, is ignored with a note: it is never a failure of the run.
#[must_use]
pub fn read(workspace: &Path) -> Read {
    let path = workspace.join(FILE);
    let Ok(metadata) = fs::metadata(&path) else {
        return Read::default();
    };
    if metadata.len() > MAX_FILE_BYTES {
        return ignored("the file is larger than 64 KiB");
    }
    let Ok(text) = fs::read_to_string(&path) else {
        return ignored("the file is not text");
    };
    let written: Vec<Value> = match serde_json::from_str(&text) {
        Ok(Value::Array(written)) => written,
        Ok(_) => return ignored("the file is not a JSON array of entries"),
        Err(_) => return ignored("the file is not valid JSON"),
    };

    let mut notes = Vec::new();
    let mut entries = Vec::new();
    for (index, entry) in written.iter().enumerate() {
        if entries.len() == MAX_ENTRIES {
            let more = written.len() - index;
            let (noun, verb) = if more == 1 {
                ("entry", "was")
            } else {
                ("entries", "were")
            };
            notes.push(format!(
                "{more} more {noun} {verb} not taken: at most {MAX_ENTRIES} are"
            ));
            break;
        }
        match entry_of(entry) {
            Ok(taken) => entries.push(taken),
            Err(why) => notes.push(format!("entry {} was not taken: {why}", index + 1)),
        }
    }
    Read {
        entries,
        note: notes.join("; "),
    }
}

fn ignored(why: &str) -> Read {
    Read {
        entries: Vec::new(),
        note: format!("the follow-up file was ignored: {why}"),
    }
}

/// One entry: a title and how to reproduce the problem are required, the rest is optional.
fn entry_of(entry: &Value) -> Result<FollowUp, &'static str> {
    let Value::Object(fields) = entry else {
        return Err("it is not an object");
    };
    let text = |keys: &[&str], limit: usize| -> String {
        let said = keys
            .iter()
            .find_map(|key| fields.get(*key).and_then(Value::as_str))
            .unwrap_or_default();
        bounded(&scrub_shapes(said.trim()), limit)
    };
    let title = text(&["title"], MAX_TITLE).replace('\n', " ");
    if title.is_empty() {
        return Err("it has no title");
    }
    let reproduce = text(&["reproduce"], MAX_REPRODUCE);
    if reproduce.is_empty() {
        return Err("it says nothing of how to reproduce the problem");
    }
    let requested_labels = fields
        .get("labels")
        .and_then(Value::as_array)
        .map(|labels| {
            labels
                .iter()
                .filter_map(Value::as_str)
                .map(|label| bounded(label.trim(), MAX_LABEL))
                .filter(|label| !label.is_empty())
                .take(MAX_LABELS)
                .collect()
        })
        .unwrap_or_default();
    Ok(FollowUp {
        title,
        reproduce,
        cause: text(&["cause"], MAX_CAUSE),
        proposed_fix: text(&["fix", "proposed_fix"], MAX_FIX),
        requested_labels,
    })
}

/// `text` cut to at most `limit` characters.
fn bounded(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

/// What the agent is told of the file.
#[must_use]
pub fn instruction(file: &str) -> String {
    format!(
        "If you find a gap outside this change that deserves its own ticket and that you do not fix here, you may propose it: write a JSON array to `{file}`, by that absolute path, of at most {MAX_ENTRIES} objects, each with `title`, `reproduce` (how to see the problem happen), `cause` (what causes it, if you know) and `fix` (what you would do about it). You create no ticket yourself: the runtime files each as a ticket nobody has approved, and a person decides whether it is worked. Asking for a label there has no effect. A gap that blocks this ticket's own done-when is not a follow-up: fix it here, or ask.\n\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_text(label: &str, text: &str) -> Read {
        let directory =
            std::env::temp_dir().join(format!("followups-unit-{}-{label}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join(FILE), text).unwrap();
        let read = read(&directory);
        let _ = fs::remove_dir_all(&directory);
        read
    }

    #[test]
    fn an_absent_file_says_nothing() {
        let read = read(Path::new("/nonexistent-followups"));
        assert!(read.entries.is_empty() && read.note.is_empty());
    }

    #[test]
    fn a_title_and_how_to_reproduce_it_make_an_entry() {
        let read = read_text(
            "one",
            r#"[{"title":"t","reproduce":"r","cause":"c","fix":"f","labels":["heph:ready"]}]"#,
        );
        assert_eq!(read.entries.len(), 1, "{}", read.note);
        assert_eq!(read.entries[0].requested_labels, ["heph:ready"]);
        assert_eq!(read.entries[0].proposed_fix, "f");
    }

    #[test]
    fn an_entry_without_a_title_or_a_way_to_reproduce_it_is_left_out_with_a_note() {
        let read = read_text(
            "partial",
            r#"[{"reproduce":"r"},{"title":"t"},{"title":"t","reproduce":"r"},3]"#,
        );
        assert_eq!(read.entries.len(), 1);
        assert!(read.note.contains("entry 1"), "{}", read.note);
        assert!(read.note.contains("entry 2"), "{}", read.note);
        assert!(read.note.contains("entry 4"), "{}", read.note);
    }

    #[test]
    fn a_file_that_is_not_an_array_is_ignored_with_a_note() {
        for (label, text) in [
            ("text", "not json"),
            ("object", r#"{"title":"t"}"#),
            ("numbers", "[1, 2]"),
        ] {
            let read = read_text(label, text);
            assert!(read.entries.is_empty(), "{text}");
            assert!(!read.note.is_empty(), "{text}");
        }
    }

    #[test]
    fn a_field_is_cut_to_its_bound() {
        let long = "x".repeat(5_000);
        let read = read_text(
            "long",
            &format!(r#"[{{"title":"t","reproduce":"{long}"}}]"#),
        );
        assert_eq!(read.entries[0].reproduce.chars().count(), MAX_REPRODUCE);
    }
}
