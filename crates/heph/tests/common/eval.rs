//! What the evaluation tests share: a tiny fixture git repository with commits made on dates
//! the test chooses, so that a history cut by date is the same on every machine.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::Scratch;

/// Run git in `directory`, with an identity and dates that do not depend on the machine, and
/// return its standard output trimmed.
pub fn git(directory: &Path, args: &[&str], date: &str) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(args)
        .env("GIT_AUTHOR_NAME", "fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_NAME", "fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
        .env("GIT_AUTHOR_DATE", date)
        .env("GIT_COMMITTER_DATE", date)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .output()
        .expect("git to run");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// A git repository the test builds up commit by commit.
pub struct Repo {
    pub path: PathBuf,
}

impl Repo {
    pub fn new(scratch: &Scratch, name: &str) -> Self {
        let path = scratch.0.join(name);
        std::fs::create_dir_all(&path).expect("a directory");
        git(&path, &["init", "-q", "-b", "main"], "2026-01-01T00:00:00Z");
        Self { path }
    }

    /// Write the files, commit them with `message` at `date`, and return the commit.
    pub fn commit(&self, files: &[(&str, &str)], message: &str, date: &str) -> String {
        for (relative, text) in files {
            let file = self.path.join(relative);
            std::fs::create_dir_all(file.parent().expect("a parent")).expect("a directory");
            std::fs::write(&file, text).expect("a file");
        }
        git(&self.path, &["add", "-A"], date);
        git(&self.path, &["commit", "-q", "-m", message], date);
        git(&self.path, &["rev-parse", "HEAD"], date)
    }

    pub fn head(&self) -> String {
        git(&self.path, &["rev-parse", "HEAD"], "2026-01-01T00:00:00Z")
    }
}

/// A corpus of one implement entry for each title, each with one starting file, frozen.
pub fn frozen_corpus(scratch: &Scratch, directory: &str, titles: &[&str]) -> PathBuf {
    let mut text = String::from("schema_version = 0\nname = \"tiny\"\n");
    for (n, title) in titles.iter().enumerate() {
        let _ = write!(
            text,
            "\n[[entry]]\nid = \"e{n}\"\ntitle = {title:?}\nbody = \"The ticket says what to do.\"\nrepository = \"acme/widgets\"\nbase_files = \"fixtures/e{n}\"\n"
        );
        scratch.write(
            &format!("{directory}/fixtures/e{n}/README.md"),
            &format!("entry {n}\n"),
        );
    }
    scratch.write(&format!("{directory}/corpus.toml"), &text);
    let path = scratch.0.join(directory);
    freeze(scratch, &path);
    path
}

pub fn freeze(scratch: &Scratch, path: &Path) {
    let output = super::heph_in(
        &scratch.0,
        &[
            "eval",
            "corpus",
            "freeze",
            &path.to_string_lossy(),
            "--on",
            "2026-12-04",
        ],
    );
    assert!(output.status.success(), "{}", super::stderr(&output));
}

/// A stand-in executor. It records each start in `calls.log`, keeps the last workload and the
/// source it was given, and writes a run record: `explode` in the ticket's title makes it exit
/// without one, `fail` makes it end failed, and a review ends with the findings in `findings`.
/// It costs `cost` dollars and takes `seconds` according to its record.
pub fn stand_in_executor(directory: &Path, cost: f64, seconds: u32, findings: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::create_dir_all(directory).expect("a directory");
    let script = format!(
        "#!/bin/sh\n\
         d={dir}\n\
         echo \"$*\" >> $d/calls.log\n\
         prev=''\n\
         for a in \"$@\"; do case $prev in --record) rec=$a;; --workload) wl=$a;; --source) src=$a;; esac; prev=$a; done\n\
         n=$(wc -l < $d/calls.log | tr -d ' ')\n\
         cp \"$wl\" $d/workload-$n.json\n\
         echo \"$src\" > $d/source-$n.txt\n\
         [ -n \"$src\" ] && git -C \"$src\" show HEAD:.athenaeum/skills/scope/SKILL.md > $d/skill-$n.txt 2>/dev/null\n\
         title=$(grep -o '\"title\": *\"[^\"]*\"' \"$wl\" | head -1)\n\
         case \"$title\" in\n\
           *explode*) echo boom >&2; exit 1;;\n\
           *fail*) outcome=OUTCOME_FAILED;;\n\
           *) outcome=OUTCOME_COMPLETED;;\n\
         esac\n\
         review=''\n\
         grep -q '\"review\"' \"$wl\" && review=',\"review\":{{\"lens\":\"rust\",\"verdict\":\"needs_revision\",\"findings\":{findings}}}'\n\
         printf '{{\"workloadId\":\"w\",\"outcome\":\"%s\",\"startedAt\":\"2026-12-01T10:00:00Z\",\"finishedAt\":\"2026-12-01T10:00:{seconds:02}Z\",\"costs\":[{{\"unit\":\"COST_UNIT_USD\",\"amount\":{cost},\"source\":\"SOURCE_REPORTED_BY_RUNTIME\"}},{{\"unit\":\"COST_UNIT_TOKENS\",\"amount\":900,\"source\":\"SOURCE_REPORTED_BY_RUNTIME\"}}]%s}}' \"$outcome\" \"$review\" > \"$rec\"\n\
         echo '{{\"finished\":{{}}}}'\n",
        dir = directory.display()
    );
    let path = directory.join("executor");
    std::fs::write(&path, script).expect("a script");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("to chmod");
    path
}

/// How many times a stand-in executor was started.
pub fn starts(directory: &Path) -> usize {
    std::fs::read_to_string(directory.join("calls.log")).map_or(0, |text| text.lines().count())
}
