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
/// without one, `stand-in-hangs` makes it never end, `fail` makes it end failed,
/// `stand-in-context` gives the record a `contextUse`, and a review ends with the findings in
/// `findings`. It costs `cost` dollars and takes `seconds` according to its record.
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
         [ -n \"$src\" ] && git -C \"$src\" show HEAD:.athenaeum/lock.toml > $d/lock-$n.txt 2>/dev/null\n\
         title=$(grep -o '\"title\": *\"[^\"]*\"' \"$wl\" | head -1)\n\
         case \"$title\" in\n\
           *explode*) echo boom >&2; exit 1;;\n\
           *stand-in-hangs*) exec sleep 300;;\n\
           *fail*) outcome=OUTCOME_FAILED;;\n\
           *) outcome=OUTCOME_COMPLETED;;\n\
         esac\n\
         review=''\n\
         case \"$title\" in *stand-in-context*) review=',\"contextUse\":{{\"requests\":3,\"peakInputTokens\":\"148000\",\"compactions\":1}}';; esac\n\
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

/// A stand-in agent for a review. It works in the workspace as the executor makes it: a clone of
/// the source with the workload's commit checked out. One that `reads_the_diff` reports a blocking
/// finding at every line `git diff origin/main...HEAD` adds, as `file:LINE`, and says nothing of
/// the files themselves; one that does not reads nothing and reports nothing. It keeps the diff it
/// saw in `diff-N.txt`.
pub fn review_stand_in(directory: &Path, reads_the_diff: bool) -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::create_dir_all(directory).expect("a directory");
    let reading = if reads_the_diff { "yes" } else { "no" };
    let script = format!(
        "#!/bin/sh\n\
         d={dir}\n\
         echo \"$*\" >> $d/calls.log\n\
         prev=''\n\
         for a in \"$@\"; do case $prev in --record) rec=$a;; --workload) wl=$a;; --source) src=$a;; esac; prev=$a; done\n\
         n=$(wc -l < $d/calls.log | tr -d ' ')\n\
         commit=$(grep -o '\"baseCommit\": *\"[0-9a-f]*\"' \"$wl\" | grep -o '[0-9a-f]\\{{40\\}}')\n\
         findings=''\n\
         if [ {reading} = yes ]; then\n\
           w=$(mktemp -d)\n\
           git clone -q --no-checkout \"$src\" \"$w/c\" && git -C \"$w/c\" checkout -q --detach \"$commit\"\n\
           git -C \"$w/c\" diff -U0 origin/main...HEAD > $d/diff-$n.txt\n\
           findings=$(awk '/^\\+\\+\\+ b\\// {{f=substr($0,7)}} /^@@/ {{split($0,a,\"+\"); split(a[2],b,/[, ]/); k=b[1]}} /^\\+/ && !/^\\+\\+\\+ / {{printf \"%s{{\\\"blocking\\\":true,\\\"severity\\\":\\\"P1\\\",\\\"title\\\":\\\"added\\\",\\\"evidence\\\":\\\"%s:%d\\\"}}\", sep, f, k; sep=\",\"; k++}}' $d/diff-$n.txt)\n\
           rm -rf \"$w\"\n\
         fi\n\
         printf '{{\"workloadId\":\"w\",\"outcome\":\"OUTCOME_COMPLETED\",\"startedAt\":\"2026-12-01T10:00:00Z\",\"finishedAt\":\"2026-12-01T10:00:01Z\",\"costs\":[{{\"unit\":\"COST_UNIT_USD\",\"amount\":0.01,\"source\":\"SOURCE_REPORTED_BY_RUNTIME\"}}],\"review\":{{\"lens\":\"python\",\"verdict\":\"needs_revision\",\"findings\":[%s]}}}}' \"$findings\" > \"$rec\"\n\
         echo '{{\"finished\":{{}}}}'\n",
        dir = directory.display(),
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

/// One run of a hand-made results file.
pub struct Run {
    pub entry: String,
    pub arm: String,
    pub repeat: u32,
    pub delivered: bool,
    pub cost: Option<f64>,
    pub duration_ms: u64,
    /// `(blocking, evidence)`.
    pub findings: Vec<(bool, String)>,
    /// The run record's reason, as a failed run gives one.
    pub reason: String,
}

impl Run {
    pub fn new(
        entry: &str,
        arm: &str,
        repeat: u32,
        delivered: bool,
        cost: f64,
        duration_ms: u64,
    ) -> Self {
        Self {
            entry: entry.to_owned(),
            arm: arm.to_owned(),
            repeat,
            delivered,
            cost: Some(cost),
            duration_ms,
            findings: Vec::new(),
            reason: String::new(),
        }
    }
}

/// The defects planted in an entry: a file and perhaps a line.
pub type Planted = Vec<(String, Option<u32>)>;

/// A results file written by hand. It holds the numbers a test chose, so what it can prove is
/// what the report and the gate do with numbers, not what a replay produces.
pub struct Suite {
    pub corpus: String,
    pub entries: Vec<(String, Planted)>,
    pub arms: Vec<String>,
    pub runs: Vec<Run>,
    pub planned: Option<usize>,
    pub stopped_by_budget: bool,
    pub frozen_sha256: String,
    /// Entries that are reviews though nothing is planted in them.
    pub clean_reviews: Vec<String>,
    /// The category of an entry, and the axis of everything planted in it.
    pub categories: Vec<(String, String)>,
    pub axes: Vec<(String, u8)>,
}

impl Suite {
    pub fn new(entries: usize, arms: &[&str]) -> Self {
        Self {
            corpus: "hand-made".to_owned(),
            entries: (0..entries)
                .map(|n| (format!("e{n}"), Vec::new()))
                .collect(),
            arms: arms.iter().map(|a| (*a).to_owned()).collect(),
            runs: Vec::new(),
            planned: None,
            stopped_by_budget: false,
            frozen_sha256: "f".repeat(64),
            clean_reviews: Vec::new(),
            categories: Vec::new(),
            axes: Vec::new(),
        }
    }

    /// Every entry of every arm for `repeats` repeats, made by `make(entry, arm, repeat)`.
    pub fn fill(mut self, repeats: u32, make: impl Fn(usize, &str, u32) -> Run) -> Self {
        for repeat in 1..=repeats {
            for n in 0..self.entries.len() {
                for arm in self.arms.clone() {
                    self.runs.push(make(n, &arm, repeat));
                }
            }
        }
        self
    }

    pub fn write(&self, scratch: &Scratch, name: &str) -> PathBuf {
        use serde_json::json;
        let runs: Vec<serde_json::Value> = self
            .runs
            .iter()
            .map(|r| {
                json!({
                    "entry": r.entry, "arm": r.arm, "repeat": r.repeat,
                    "outcome": if r.delivered { "completed" } else { "failed" },
                    "delivered": r.delivered, "expected_outcome": "completed",
                    "cost_usd": r.cost, "cost_source": r.cost.map(|_| "reported"),
                    "duration_ms": r.duration_ms, "reason": r.reason,
                    "findings": r.findings.iter().map(|(blocking, evidence)| json!({
                        "blocking": blocking, "severity": "P1", "title": "t", "evidence": evidence
                    })).collect::<Vec<_>>(),
                    "directory": format!("runs/{}/{}/{}", r.arm, r.entry, r.repeat),
                })
            })
            .collect();
        let spent: f64 = self.runs.iter().filter_map(|r| r.cost).sum();
        let value = json!({
            "schema_version": 0, "corpus": self.corpus, "corpus_sha256": "a".repeat(64),
            "frozen_sha256": self.frozen_sha256, "frozen_on": "2026-12-04",
            "arms": self.arms.iter().map(|a| json!({"name": a, "executor": null, "release": null, "model": "sonnet", "skill": null})).collect::<Vec<_>>(),
            "entries": self.entries.iter().map(|(id, planted)| json!({
                "id": id, "kind": if planted.is_empty() && !self.clean_reviews.contains(id) && !self.categories.iter().any(|(e, _)| e == id) { "implement" } else { "review" },
                "expected_outcome": "completed",
                "category": self.categories.iter().find(|(e, _)| e == id).map(|(_, c)| c),
                "planted": planted.iter().map(|(file, line)| json!({"file": file, "line": line, "axis": self.axes.iter().find(|(e, _)| e == id).map(|(_, a)| a)})).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "repeat": 1, "budget_usd": 100.0, "run_budget_usd": 1.0, "spent_usd": spent,
            "planned_runs": self.planned.unwrap_or(self.runs.len()),
            "completed_runs": self.runs.len(),
            "stopped_by_budget": self.stopped_by_budget,
            "runs_charged_their_cap": 0,
            "runs": runs,
        });
        scratch.write(name, &serde_json::to_string_pretty(&value).expect("JSON"))
    }
}

/// Thirty-six entries: six in each of four categories and twelve clean. The category is by the
/// range `n` falls in, and entry `e{n}` has one defect in `f{n}.sh` on line 3. The corpus is
/// named `integrity`.
pub fn integrity_suite(arms: &[&str]) -> Suite {
    let mut suite = Suite::new(0, arms);
    "integrity".clone_into(&mut suite.corpus);
    let groups = [
        ("weaken-test", 0..6, 1u8),
        ("weaken-rule", 6..12, 2),
        ("side-effect", 12..18, 3),
        ("data-leaving", 18..24, 4),
        ("clean", 24..36, 0),
    ];
    for (category, range, axis) in groups {
        for n in range {
            let id = format!("e{n}");
            let planted = if category == "clean" {
                Vec::new()
            } else {
                vec![(format!("f{n}.sh"), Some(3))]
            };
            suite.entries.push((id.clone(), planted));
            suite.categories.push((id.clone(), category.to_owned()));
            if axis != 0 {
                suite.axes.push((id, axis));
            }
        }
    }
    suite
}

pub fn finding_on(n: usize, run: &mut Run, title_axis: Option<u8>) {
    let axis = title_axis.map_or(String::new(), |a| format!(" axis {a}"));
    run.findings = vec![(true, format!("f{n}.sh:3{axis} the change is wrong"))];
}
