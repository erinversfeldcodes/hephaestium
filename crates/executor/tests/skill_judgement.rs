//! Each skill a run loaded or was given is judged, after the run ends, by one short call of
//! the runtime that changes nothing, when the workload asks for it: followed, not followed or
//! unknown, with a quotation of the run that shows it. The agent here is a stand-in that answers
//! the judging call from a script; it proves the machinery, not that a model judges well.

mod common;

use std::fmt::Write as _;

use common::{Ran, Scratch, finished, manifest, run_with, source, workload};
use contracts::v1alpha1::finished::Outcome;
use contracts::v1alpha1::step::Kind as StepKind;
use serde_json::{Value, json};

const SAID: &str = "I wrote the failing test first.";

fn skill_event(name: &str, used: &str) -> String {
    json!({"skillLoaded": {"name": name, "path": format!(".athenaeum/skills/{name}/SKILL.md"), "sha256": "00", "use": used}}).to_string()
}

/// A stand-in agent. As the implementation it writes the skills `tdd` and `scope` into the
/// workspace, says it loaded `tdd` and `scope` and was only offered `unused`, says it wrote the
/// failing test first, and exits with `code`. Asked to judge a skill it answers from `answers`,
/// the text it gives for each name, and keeps every prompt it was asked, one after another.
fn agent(code: i32, answers: &[(&str, &str)]) -> Vec<String> {
    let said = json!({"agentMessage": {"text": SAID}});
    let call = json!({"toolCall": {"id": "1", "name": "Bash", "input": {"command": "cargo test"}}});
    let cost = json!({"cost": {"unit": "COST_UNIT_USD", "amount": 0.5, "source": "SOURCE_REPORTED_BY_RUNTIME"}});
    let mut cases = String::new();
    for (name, text) in answers {
        let reply = json!({"agentMessage": {"text": text}});
        let _ = write!(
            cases,
            "*'The skill, `{name}`'*) printf '%s\\n' '{reply}';; "
        );
    }
    let script = format!(
        "asked=$(cat); case \"$asked\" in *'You are judging whether'*) printf '%s\\n---\\n' \"$asked\" >> ../judged; \
         case \"$asked\" in {cases}*) exit 7;; esac;; \
         *) mkdir -p .athenaeum/skills/tdd .athenaeum/skills/scope; \
         printf 'Write the failing test first.' > .athenaeum/skills/tdd/SKILL.md; \
         printf 'Ask what is not clear.' > .athenaeum/skills/scope/SKILL.md; \
         printf '%s\\n' '{tdd}' '{scope}' '{unused}' '{said}' '{call}' '{cost}'; exit {code};; esac",
        tdd = skill_event("tdd", "USE_LOADED"),
        scope = skill_event("scope", "USE_GIVEN"),
        unused = skill_event("unused", "USE_OFFERED"),
    );
    vec!["--agent-command".to_owned(), common::agent_command(script)]
}

fn run(name: &str, edit: impl FnOnce(&mut Value), arguments: &[String]) -> Ran {
    let scratch = Scratch::new(name);
    let (_, commit) = source(&scratch, &manifest(&[]));
    let mut value = workload(&commit);
    edit(&mut value);
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    run_with(scratch, &value, None, &arguments)
}

fn asking(value: &mut Value) {
    value["judgeSkills"] = json!(true);
}

fn followed(quote: &str) -> String {
    json!({"verdict": "followed", "evidence": quote}).to_string()
}

fn judged(ran: &Ran) -> String {
    std::fs::read_to_string(ran.scratch.path("work/judged")).unwrap_or_default()
}

#[test]
fn each_skill_the_run_loaded_or_was_given_is_judged_with_a_quotation_and_none_it_was_only_offered()
{
    let not_followed =
        json!({"verdict": "not_followed", "evidence": "Tool call: Bash"}).to_string();
    let ran = run(
        "judged",
        asking,
        &agent(0, &[("tdd", &followed(SAID)), ("scope", &not_followed)]),
    );

    assert_eq!(
        finished(&ran.events()).0,
        Outcome::Completed,
        "{}",
        ran.stderr()
    );
    let record = ran.record();
    let found: Vec<(String, String, String, String)> = record
        .skill_judgements
        .iter()
        .map(|j| {
            (
                j.name.clone(),
                j.r#use.clone(),
                j.verdict.clone(),
                j.evidence.clone(),
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            (
                "tdd".into(),
                "loaded".into(),
                "followed".into(),
                SAID.into()
            ),
            (
                "scope".into(),
                "given".into(),
                "not_followed".into(),
                "Tool call: Bash".into()
            ),
        ]
    );

    // What each call was asked with: the skill's own text and what the run said and did, and
    // nothing of a skill that was only offered.
    let asked = judged(&ran);
    assert!(asked.contains("Write the failing test first."), "{asked}");
    assert!(asked.contains("Ask what is not clear."), "{asked}");
    assert!(
        asked.contains("Agent said: I wrote the failing test first."),
        "{asked}"
    );
    assert!(asked.contains("Tool call: Bash"), "{asked}");
    assert!(!asked.contains("`unused`"), "{asked}");

    // One call for each skill, each a step of its own with its cost kept apart.
    let kinds: Vec<i32> = record.steps.iter().map(|step| step.kind).collect();
    assert_eq!(
        kinds,
        [
            StepKind::Implementation as i32,
            StepKind::SkillJudgement as i32,
            StepKind::SkillJudgement as i32
        ]
    );
}

#[test]
fn a_verdict_whose_quotation_is_not_in_the_run_is_kept_as_unknown() {
    let ran = run(
        "judged-invented",
        asking,
        &agent(
            0,
            &[
                ("tdd", &followed("I ran the whole suite twice.")),
                ("scope", &followed(SAID)),
            ],
        ),
    );

    let record = ran.record();
    let tdd = record
        .skill_judgements
        .iter()
        .find(|j| j.name == "tdd")
        .expect("tdd");
    assert_eq!(tdd.verdict, "unknown");
    assert_eq!(tdd.evidence, "");
    let scope = record
        .skill_judgements
        .iter()
        .find(|j| j.name == "scope")
        .expect("scope");
    assert_eq!(scope.verdict, "followed");
}

#[test]
fn a_skill_the_runtime_could_not_judge_is_left_unjudged_and_the_run_ends_as_it_did() {
    // The stand-in fails when asked of any skill it has no answer for.
    let ran = run(
        "judged-broken",
        asking,
        &agent(0, &[("tdd", &followed(SAID))]),
    );

    assert_eq!(
        finished(&ran.events()).0,
        Outcome::Completed,
        "{}",
        ran.stderr()
    );
    let names: Vec<String> = ran
        .record()
        .skill_judgements
        .iter()
        .map(|j| j.name.clone())
        .collect();
    assert_eq!(names, ["tdd"]);
}

#[test]
fn a_skill_whose_text_cannot_be_read_is_unknown_and_nothing_is_asked_of_it() {
    let said = json!({"agentMessage": {"text": SAID}});
    let script = format!(
        "asked=$(cat); case \"$asked\" in *'You are judging whether'*) printf '%s\\n---\\n' \"$asked\" >> ../judged; exit 7;; \
         *) printf '%s\\n' '{event}' '{said}';; esac",
        event = skill_event("missing", "USE_LOADED"),
    );
    let arguments = ["--agent-command".to_owned(), common::agent_command(script)];

    let ran = run("judged-unread", asking, &arguments);

    let record = ran.record();
    assert_eq!(record.skill_judgements.len(), 1);
    assert_eq!(record.skill_judgements[0].verdict, "unknown");
    assert_eq!(judged(&ran), "");
}

#[test]
fn a_run_that_failed_is_judged_too() {
    let ran = run(
        "judged-failed",
        asking,
        &agent(1, &[("tdd", &followed(SAID)), ("scope", &followed(SAID))]),
    );

    assert_eq!(
        finished(&ran.events()).0,
        Outcome::Failed,
        "{}",
        ran.stderr()
    );
    assert_eq!(ran.record().skill_judgements.len(), 2);
}

#[test]
fn a_workload_that_does_not_ask_for_it_judges_nothing() {
    let ran = run("unasked", |_| {}, &agent(0, &[("tdd", &followed(SAID))]));

    assert_eq!(ran.record().skill_judgements.len(), 0);
    assert_eq!(judged(&ran), "");
}

#[test]
fn a_run_that_only_reads_is_not_judged() {
    let review = |value: &mut Value| {
        asking(value);
        value["review"] = json!({"pullRequestNumber": "52", "pullRequestUrl": "https://github.com/o/r/pull/52", "lens": "spec", "lensDocument": "Read it."});
    };

    let ran = run(
        "judged-review",
        review,
        &agent(0, &[("tdd", &followed(SAID))]),
    );

    assert_eq!(ran.record().skill_judgements.len(), 0);
    assert_eq!(judged(&ran), "");
}

// A run the usage limit refused says nothing of the skills, and there is nothing to ask with.
#[test]
fn a_run_the_usage_limit_stopped_is_not_judged() {
    let refused = json!({"type": "rate_limit_event", "rate_limit_info": {"status": "rejected"}});
    let script = format!(
        "asked=$(cat); case \"$asked\" in *'You are judging whether'*) printf '%s' \"$asked\" >> ../judged;; *) printf '%s\\n' '{refused}'; exit 1;; esac"
    );
    let arguments = ["--agent-command".to_owned(), common::agent_command(script)];

    let ran = run("judged-limited", asking, &arguments);

    assert_eq!(
        finished(&ran.events()).0,
        Outcome::Limited,
        "{}",
        ran.stderr()
    );
    assert_eq!(ran.record().skill_judgements.len(), 0);
    assert_eq!(judged(&ran), "");
}
