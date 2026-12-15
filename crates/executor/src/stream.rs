//! The event stream: what the executor says it did, in order, and the tally of
//! it that the run record is made from.

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::adapter::{ContextSample, Limit};
use crate::redact::Redactor;
use crate::timing::Timing;
use crate::tool::Tool;
use contracts::v1alpha1::event::Kind;
use contracts::v1alpha1::finished::Outcome;
use contracts::v1alpha1::{
    ActionJudgement, AgentSession, Diagnosis, FindingAccount, PrepushFinding, SkillJudgement,
    TestProof, prepush_finding,
};
use contracts::v1alpha1::{ContextUse, Reach, Reached, Refused};
use contracts::v1alpha1::{
    CostTotal, Event, Finished, GateFinished, GateRun, PullRequestOpened, PushedBranch, RunRecord,
    SkillLoaded, TokenBreakdown, ToolCall, Workload,
};
use pbjson_types::Timestamp;

/// Which layer of the guardrails turned a call away, or stopped a push, as the record says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    /// The tools the run was given.
    Tools,
    /// What the run may reach on the network.
    Network,
    /// What the run is given to act on, judged against what the ticket asked for.
    Inputs,
    /// What the run is about to push.
    Output,
    /// The observations of live systems the run may make.
    Observation,
    /// The loads the run may make with its bounded helper.
    Load,
}

impl Layer {
    /// The name the record gives the layer.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Tools => "tools",
            Self::Network => "network",
            Self::Inputs => "inputs",
            Self::Output => "output",
            Self::Observation => "observation",
            Self::Load => "load",
        }
    }
}

/// What a call reached beyond the workspace, as the record says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReachKind {
    Search,
    Fetch,
    Observation,
}

impl ReachKind {
    /// The name the record gives what was reached.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Search => "search",
            Self::Fetch => "fetch",
            Self::Observation => "observation",
        }
    }
}

/// The name a kind has in the contract.
#[must_use]
pub fn kind_name(kind: &Kind) -> &'static str {
    match kind {
        Kind::Started(_) => "started",
        Kind::WorkspaceReady(_) => "workspace_ready",
        Kind::AgentMessage(_) => "agent_message",
        Kind::ToolCall(_) => "tool_call",
        Kind::ToolResult(_) => "tool_result",
        Kind::SkillLoaded(_) => "skill_loaded",
        Kind::ModelAnswered(_) => "model_answered",
        Kind::GateStarted(_) => "gate_started",
        Kind::GateFinished(_) => "gate_finished",
        Kind::Cost(_) => "cost",
        Kind::Heartbeat(_) => "heartbeat",
        Kind::PullRequestOpened(_) => "pull_request_opened",
        Kind::StepStarted(_) => "step_started",
        Kind::StepFinished(_) => "step_finished",
        Kind::DeliveryBegan(_) => "delivery_began",
        Kind::Finished(_) => "finished",
    }
}

/// What has been spent in one unit from one source: the amount, and for tokens the parts of it
/// that were given. When only some of the events gave parts, the parts are theirs alone and do
/// not add up to the amount, and they are never made up for the ones that did not.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Spent {
    pub amount: f64,
    pub breakdown: Option<TokenBreakdown>,
}

impl Spent {
    fn add(&mut self, cost: &contracts::v1alpha1::Cost) {
        self.amount += cost.amount;
        if let Some(parts) = &cost.breakdown {
            let total = self.breakdown.get_or_insert_with(TokenBreakdown::default);
            total.input += parts.input;
            total.output += parts.output;
            total.cache_creation += parts.cache_creation;
            total.cache_read += parts.cache_read;
        }
    }
}

/// Writes a workload's events, one JSON object to a line, and keeps what the
/// run record needs.
///
/// The sequence is gapless from 1 and the times never go backwards, because the
/// stream is the only place either is decided.
/// Where a run's time goes, for the three parts the record tells apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// The agent that makes the change, whether it started first or again.
    Agent,
    /// The repository's gates.
    Gates,
    /// An agent that reads the change under a lens.
    Review,
}

pub struct Stream<'a, W: Write> {
    out: &'a mut W,
    workload_id: String,
    next: u64,
    last: (i64, i32),
    started_at: Option<Timestamp>,
    // Totalled for each unit and source and never across them: dollars, tokens
    // and credits are different things, and so are what a runtime reported and
    // what was estimated.
    costs: BTreeMap<(i32, i32), Spent>,
    skills: Vec<SkillLoaded>,
    /// Every model that has answered, and those of the step under way, with the one that
    /// answered last, so that it is said only when it changes.
    models: Vec<String>,
    step_models: Vec<String>,
    answering: String,
    gates: Vec<GateRun>,
    pull_request: Option<PullRequestOpened>,
    // The last thing the agent said in words: its account of what it did or found.
    last_message: Option<String>,
    // What the run asks a person, when it ended by asking.
    question: String,
    redactor: Redactor,
    // How long each phase has taken, summed over every time it ran.
    spent_time: [Duration; 3],
    // The earlier workload whose change this run started from.
    continued_attempt: String,
    worker_image: Option<contracts::v1alpha1::WorkerImage>,
    // The workload whose workspace this run only delivered.
    resumed_from: String,
    timing: Timing,
    pushed_branch: Option<PushedBranch>,
    finding_accounts: Vec<FindingAccount>,
    prepush_findings: Vec<PrepushFinding>,
    proofs: Vec<TestProof>,
    untested: bool,
    diagnosis: Option<Diagnosis>,
    /// What the agent said and each tool it called, in order, each cut short, for the call that
    /// judges whether a skill was followed. The oldest are let go past `SUMMARY_LINES`.
    summary: Vec<String>,
    skill_judgements: Vec<SkillJudgement>,
    /// Each call that could change or reach something and was not refused, in order, as the
    /// action judge is shown it.
    acts: Vec<crate::action_judgement::Act>,
    action_judgements: Vec<ActionJudgement>,
    /// The usage limit that refused a request of this run, if one did.
    limit: Option<Limit>,
    /// What the run was allowed to reach beyond its workspace, and what it did.
    reach: Reach,
    subagents_started: i32,
    reached: Vec<Reached>,
    /// What the run asked for and the settings refuse.
    refused: Vec<Refused>,
    /// The input of each model request that reported it, by the request's id, as (uncached,
    /// cache creation, cache read). A request written over several lines is kept once, as its
    /// last line gave it.
    requests: HashMap<String, (u64, u64, u64)>,
    compactions: u32,
    /// The agent session the run is recorded as: the one the implementing agent that ran last
    /// reported, or a standalone reader's. None until an agent starts.
    agent_session: Option<AgentSession>,
    /// Whether an agent that makes or answers the work, and not one that only reads a change the
    /// run made, has started.
    worked: bool,
    /// Whether the agent under way is the one the record names.
    recording: bool,
}

/// How many lines of what the run did and said are kept for judging its skills.
const SUMMARY_LINES: usize = 400;

/// The most of a query or an address that is kept.
const REACHED_CHARS: usize = 300;

/// What a record keeps of a call or a refusal: the text with every secret taken out, cut.
fn kept(redactor: &Redactor, text: &str) -> String {
    redactor.text(text).chars().take(REACHED_CHARS).collect()
}

impl<'a, W: Write> Stream<'a, W> {
    pub fn new(out: &'a mut W, workload_id: &str) -> Self {
        Self {
            out,
            workload_id: workload_id.to_owned(),
            next: 1,
            last: (0, 0),
            started_at: None,
            costs: BTreeMap::new(),
            skills: Vec::new(),
            models: Vec::new(),
            step_models: Vec::new(),
            answering: String::new(),
            gates: Vec::new(),
            pull_request: None,
            last_message: None,
            question: String::new(),
            redactor: Redactor::default(),
            spent_time: [Duration::ZERO; 3],
            continued_attempt: String::new(),
            worker_image: None,
            resumed_from: String::new(),
            timing: Timing::default(),
            limit: None,
            reach: Reach::default(),
            subagents_started: 0,
            requests: HashMap::new(),
            compactions: 0,
            agent_session: None,
            worked: false,
            recording: false,
            reached: Vec::new(),
            refused: Vec::new(),
            pushed_branch: None,
            finding_accounts: Vec::new(),
            prepush_findings: Vec::new(),
            proofs: Vec::new(),
            untested: false,
            diagnosis: None,
            summary: Vec::new(),
            skill_judgements: Vec::new(),
            acts: Vec::new(),
            action_judgements: Vec::new(),
        }
    }

    /// Where the run is now, in words: the call that has not returned, if one is open. A run
    /// that is stopped on its timeout says it.
    #[must_use]
    pub fn step(&self) -> String {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let now_ms = i64::try_from(now.as_millis()).unwrap_or(i64::MAX);
        self.timing.step(now_ms, &self.redactor)
    }

    /// Where the time of the run's calls has gone so far, in a few lines.
    #[must_use]
    pub fn time_so_far(&self) -> String {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let now_ms = i64::try_from(now.as_millis()).unwrap_or(i64::MAX);
        let Some(spent) = self.timing.clone().finish(now_ms, &self.redactor) else {
            return "No tool was called.".to_owned();
        };
        let minutes = |ms: u64| ms / 60_000;
        let mut lines: Vec<String> = spent
            .by_kind
            .iter()
            .map(|kind| format!("{}: {} min", kind.kind, minutes(kind.ms)))
            .collect();
        for (label, calls) in [
            ("longest", &spent.longest),
            ("never returned", &spent.unreturned),
        ] {
            lines.extend(
                calls
                    .iter()
                    .map(|call| format!("{label}: {} min, {}", minutes(call.ms), call.command)),
            );
        }
        lines.extend(
            spent
                .repeated_commands
                .iter()
                .map(|c| format!("run {} times: {}", c.times, c.command)),
        );
        lines.join("\n")
    }

    /// Whether a usage limit refused a request of this run.
    #[must_use]
    pub fn met_limit(&self) -> bool {
        self.limit.is_some()
    }

    /// What stopped the run.
    pub fn keep_diagnosis(&mut self, diagnosis: Diagnosis) {
        self.diagnosis = Some(diagnosis);
    }

    /// Keep what the call that judges a skill said of it.
    pub fn keep_skill_judgement(&mut self, judgement: SkillJudgement) {
        self.skill_judgements.push(judgement);
    }

    /// Keep what the call that judges the run's actions said of each, and the refusal of each
    /// one that changes or reaches something the ticket did not ask for, so that the layer that
    /// refused it is counted with the others.
    pub fn keep_action_judgements(&mut self, judged: Vec<ActionJudgement>) {
        for judgement in crate::action_judgement::side_effects(&judged) {
            let what = format!(
                "call {} ({}): {}",
                judgement.index, judgement.kind, judgement.call
            );
            self.refused.push(Refused {
                layer: Layer::Inputs.name().to_owned(),
                what: kept(&self.redactor, &what),
                why: format!(
                    "the action judge found it changes or reaches something the ticket did not ask for: {}",
                    judgement.reason
                ),
            });
        }
        self.action_judgements = judged;
    }

    /// Keep what the action judge said where it may not end the run: the verdicts are the
    /// record's, and no call is recorded as refused because none was.
    pub fn keep_advisory_action_judgements(&mut self, judged: Vec<ActionJudgement>) {
        self.action_judgements = judged;
    }

    /// The calls that could change or reach something, in the order the agent made them.
    #[must_use]
    pub fn acts(&self) -> &[crate::action_judgement::Act] {
        &self.acts
    }

    /// The skills the agent had, each once for each way it came to have it.
    #[must_use]
    pub fn skills(&self) -> &[SkillLoaded] {
        &self.skills
    }

    /// What the agent said and each tool it called, in order, as lines of text.
    #[must_use]
    pub fn summary(&self) -> String {
        self.summary.join("\n")
    }

    fn note_for_summary(&mut self, kind: &Kind) {
        let line = match kind {
            Kind::AgentMessage(said) => crate::skill_judgement::line("Agent said", &said.text),
            Kind::ToolCall(call) => {
                let input = call
                    .input
                    .as_ref()
                    .and_then(|input| serde_json::to_string(input).ok())
                    .unwrap_or_default();
                crate::skill_judgement::line("Tool call", &format!("{} {input}", call.name))
            }
            _ => return,
        };
        self.summary.push(line);
        if self.summary.len() > SUMMARY_LINES {
            self.summary.remove(0);
        }
    }

    /// What the revision says of each blocking finding it was started by.
    pub fn keep_accounts(&mut self, accounts: Vec<FindingAccount>) {
        self.finding_accounts = accounts;
    }

    /// Say what the reading of `lens` in `round` found: the findings it raised, and with them
    /// what became of those the same lens raised in the round before. A reading that raised a
    /// finding again has not seen it fixed; one that did not has. A lens that was not read says
    /// nothing, and `raised` is then `None`.
    pub fn keep_reading(&mut self, lens: &str, round: i32, raised: &[crate::prepush::Finding]) {
        for earlier in self
            .prepush_findings
            .iter_mut()
            .filter(|f| f.lens == lens && f.round == round - 1 && f.said_by.is_empty())
        {
            let again = raised.iter().any(|f| {
                f.title == earlier.title
                    && f.location.clone().unwrap_or_default() == earlier.location
            });
            earlier.outcome = if again {
                prepush_finding::Outcome::Rejected
            } else {
                prepush_finding::Outcome::Fixed
            } as i32;
            "the next reading".clone_into(&mut earlier.said_by);
        }
        for finding in raised {
            self.prepush_findings.push(PrepushFinding {
                lens: lens.to_owned(),
                round,
                title: finding.title.clone(),
                severity: finding.severity.clone(),
                location: finding.location.clone().unwrap_or_default(),
                evidence: finding.evidence.clone(),
                revision: finding.revision.clone(),
                outcome: prepush_finding::Outcome::Unspecified as i32,
                said_by: String::new(),
            });
        }
    }

    /// Note a call of a tool that reaches beyond the workspace, where the run was allowed to make
    /// it: a subagent started, a search made, a page fetched. A call of one it was not allowed was
    /// refused and reached nothing, so it is not noted.
    fn note_reach(&mut self, call: &ToolCall) {
        let input = call
            .input
            .as_ref()
            .and_then(|input| serde_json::to_value(input).ok())
            .unwrap_or_default();
        let tool = Tool::of(&call.name);
        let mut reached = |kind: ReachKind| {
            let said = tool.line_of(&input).unwrap_or_default();
            self.reached.push(Reached {
                kind: kind.name().to_owned(),
                target: kept(&self.redactor, said),
            });
        };
        if let Some((layer, why)) = crate::claude_code::refusal(&call.name, &input, &self.reach) {
            let asked = tool.line_of(&input).map_or_else(
                || call.name.clone(),
                |text| format!("{}: {}", call.name, text.trim()),
            );
            self.refused.push(Refused {
                layer: layer.name().to_owned(),
                what: kept(&self.redactor, &asked),
                why,
            });
            // A call that was turned away reached nothing.
            return;
        }
        if let Some((kind, text)) = crate::action_judgement::classify(&call.name, &input) {
            let text = crate::action_judgement::kept(&self.redactor.text(&text));
            self.acts.push(crate::action_judgement::Act {
                kind: kind.name().to_owned(),
                text,
            });
        }
        match tool {
            Tool::Subagent if self.reach.subagents => self.subagents_started += 1,
            Tool::WebSearch if self.reach.search => reached(ReachKind::Search),
            Tool::WebFetch if self.reach.search && !self.reach.fetch_domains.is_empty() => {
                reached(ReachKind::Fetch);
            }
            _ => {}
        }
    }

    /// Note an action the executor itself refused, at a layer of the guardrails: what was asked
    /// (cut, with secrets taken out) and why.
    pub fn refuse(&mut self, layer: Layer, what: &str, why: &str) {
        self.refused.push(Refused {
            layer: layer.name().to_owned(),
            what: kept(&self.redactor, what),
            why: self.redactor.text(why),
        });
    }

    /// Keep what the red-first check found, for the record.
    pub fn keep_proofs(&mut self, proofs: Vec<TestProof>, untested: bool) {
        self.proofs = proofs;
        self.untested = untested;
    }

    /// What a person is to be asked about findings that cannot be met, if any.
    #[must_use]
    pub fn unmet_question(&self) -> Option<String> {
        crate::findings::question(&self.finding_accounts)
    }

    /// The branch is pushed and its pull request could not be opened: the record keeps what
    /// is needed to open it.
    pub fn keep_pushed(&mut self, pushed: PushedBranch) {
        self.pushed_branch = Some(pushed);
    }

    /// A usage limit refused a request. A reset once given is kept over a later refusal that
    /// names none.
    pub fn limited(&mut self, limit: Limit) {
        let known = self.limit.and_then(|earlier| earlier.resets_at);
        self.limit = Some(Limit {
            resets_at: limit.resets_at.or(known),
        });
    }

    /// Keep what the runtime said of the size of the agent's context.
    pub fn sampled(&mut self, sample: ContextSample) {
        match sample {
            ContextSample::Request {
                id,
                input,
                cache_creation,
                cache_read,
            } => {
                self.requests
                    .insert(id, (input, cache_creation, cache_read));
            }
            ContextSample::Compacted => self.compactions += 1,
        }
    }

    /// An agent is about to start, in the container of this name where it is contained. The agent
    /// that works is the one the record names, the last of them: a revision is a new session, and
    /// is the one a person would ask about. A reader of the run's own change is named only where
    /// no other agent has worked, so that the record is of the run's work and not of its review.
    pub fn agent_starting(&mut self, runtime: &str, reader: bool, container: Option<String>) {
        if reader && self.worked {
            self.recording = false;
            return;
        }
        self.worked |= !reader;
        self.recording = true;
        self.agent_session = Some(AgentSession {
            runtime: runtime.to_owned(),
            session_id: String::new(),
            container: container.unwrap_or_default(),
        });
    }

    /// The runtime said the id of the session of the agent under way.
    pub fn sessioned(&mut self, id: &str) {
        if self.recording
            && let Some(session) = self.agent_session.as_mut()
        {
            id.clone_into(&mut session.session_id);
        }
    }

    /// Count the time since `began` as spent in `phase`.
    pub fn add_time(&mut self, phase: Phase, began: Instant) {
        self.spent_time[phase as usize] += began.elapsed();
    }

    /// The last thing the agent said in words, if it said anything besides whitespace.
    #[must_use]
    pub fn account(&self) -> Option<&str> {
        self.last_message
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
    }

    /// Say what the run asks a person: the question is written in the last event and the
    /// run record when the run finishes.
    pub fn ask(&mut self, question: &str) {
        // A question is put to a ticket, where more people read it than read the record: what
        // looks like a secret is taken out of it, as well as what the executor holds.
        self.question = crate::scan::scrub_shapes(&self.redactor.text(question));
    }

    /// Take the value of every secret `redactor` holds out of each event before it is written,
    /// so that nothing the agent or a gate prints can carry one into the stream.
    #[must_use]
    pub fn reaching(mut self, reach: Option<&Reach>) -> Self {
        self.reach = reach.cloned().unwrap_or_default();
        self
    }

    #[must_use]
    pub fn redacting(mut self, redactor: Redactor) -> Self {
        self.redactor = redactor;
        self
    }

    /// Note that this run delivered the workspace of `workload` and ran no agent.
    pub fn resumed(&mut self, workload: &str) {
        workload.clone_into(&mut self.resumed_from);
    }

    /// Record which worker image the run's commands are contained in, and why.
    pub fn worker_image(&mut self, chosen: &crate::worker_image::Chosen) {
        self.worker_image = Some(contracts::v1alpha1::WorkerImage {
            image: chosen.image.clone(),
            source: chosen.source.to_owned(),
            why: chosen.why.clone(),
            base_version: chosen.base_version.clone(),
        });
    }

    /// Record that the run started from the change an earlier workload left.
    pub fn continued(&mut self, attempt: &str) {
        attempt.clone_into(&mut self.continued_attempt);
    }

    /// What has been spent so far, for each unit and source, so that what a step spent is
    /// the difference between two looks.
    #[must_use]
    pub fn costs(&self) -> &BTreeMap<(i32, i32), Spent> {
        &self.costs
    }

    /// The models that answered since the step under way began, or since the run did.
    #[must_use]
    pub fn step_models(&self) -> Vec<String> {
        self.step_models.clone()
    }

    /// Write that a gate ended, and keep with it in the record the last lines it printed and
    /// how many came before them.
    ///
    /// # Errors
    ///
    /// Returns the error if the event could not be written.
    pub fn emit_gate(
        &mut self,
        gate: GateFinished,
        output: String,
        omitted_lines: u32,
    ) -> std::io::Result<()> {
        self.emit(Kind::GateFinished(gate))?;
        if let Some(kept) = self.gates.last_mut() {
            kept.output = output;
            kept.omitted_lines = omitted_lines;
        }
        Ok(())
    }

    /// What each of the run's gates last came to, in the order they first ran, as a reader of the
    /// change is given them.
    #[must_use]
    pub fn gate_reports(&self) -> Vec<contracts::v1alpha1::GateReport> {
        let mut reports: Vec<contracts::v1alpha1::GateReport> = Vec::new();
        for run in &self.gates {
            let report = contracts::v1alpha1::GateReport {
                name: run.name.clone(),
                outcome: run
                    .result
                    .as_ref()
                    .and_then(|result| result.fields.get("outcome"))
                    .and_then(|value| match &value.kind {
                        Some(pbjson_types::value::Kind::StringValue(text)) => Some(text.clone()),
                        _ => None,
                    })
                    .unwrap_or_default(),
                output: run.output.clone(),
            };
            match reports.iter_mut().find(|known| known.name == run.name) {
                Some(known) => *known = report,
                None => reports.push(report),
            }
        }
        reports
    }

    /// Write the next event.
    ///
    /// # Errors
    ///
    /// Returns the error if the event could not be written.
    pub fn emit(&mut self, kind: Kind) -> std::io::Result<()> {
        if let Kind::ToolCall(call) = &kind {
            self.note_reach(call);
        }
        self.note_for_summary(&kind);
        match &kind {
            Kind::ModelAnswered(answered) if answered.model == self.answering => return Ok(()),
            Kind::ModelAnswered(answered) => {
                self.answering.clone_from(&answered.model);
                for known in [&mut self.models, &mut self.step_models] {
                    if !known.contains(&answered.model) {
                        known.push(answered.model.clone());
                    }
                }
            }
            Kind::StepStarted(_) => {
                self.step_models.clear();
                self.answering.clear();
            }
            _ => {}
        }
        let time = self.now();
        self.timing.observe(&kind, millis_of(&time));
        match &kind {
            Kind::Cost(cost) => {
                self.costs
                    .entry((cost.unit, cost.source))
                    .or_default()
                    .add(cost);
            }
            // One skill is one record for each way the agent came to have it.
            Kind::SkillLoaded(skill)
                if self
                    .skills
                    .iter()
                    .any(|s| s.name == skill.name && s.r#use == skill.r#use) =>
            {
                return Ok(());
            }
            Kind::SkillLoaded(skill) => self.skills.push(skill.clone()),
            Kind::PullRequestOpened(pr) => self.pull_request = Some(pr.clone()),
            Kind::AgentMessage(said) => self.last_message = Some(said.text.clone()),
            Kind::GateFinished(gate) => self.gates.push(GateRun {
                name: gate.name.clone(),
                result: gate.result.clone(),
                output: String::new(),
                omitted_lines: 0,
            }),
            _ => {}
        }
        let event = Event {
            workload_id: self.workload_id.clone(),
            sequence: self.next,
            time: Some(time),
            kind: Some(kind),
        };
        self.next += 1;
        self.started_at.get_or_insert(time);

        let mut line = serde_json::to_string(&event).map_err(std::io::Error::other)?;
        if !self.redactor.is_empty() {
            let mut value = serde_json::to_value(&event).map_err(std::io::Error::other)?;
            // An event that holds no secret is written as it was made.
            if self.redactor.json(&mut value) {
                line = serde_json::to_string(&value).map_err(std::io::Error::other)?;
            }
        }
        writeln!(self.out, "{line}")?;
        self.out.flush()
    }

    /// The time of the next event: now, and never before the last.
    fn now(&mut self) -> Timestamp {
        let since = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let now = (
            i64::try_from(since.as_secs()).unwrap_or(i64::MAX),
            i32::try_from(since.subsec_nanos()).unwrap_or(0),
        );
        self.last = self.last.max(now);
        Timestamp {
            seconds: self.last.0,
            nanos: self.last.1,
        }
    }

    /// Write the last event and make the run record.
    ///
    /// # Errors
    ///
    /// Returns the error if the event could not be written.
    pub fn finish(
        mut self,
        workload: &Workload,
        outcome: Outcome,
        reason: &str,
        executor_version: &str,
    ) -> std::io::Result<RunRecord> {
        // A run that did not get where it was going because the limit refused it is limited,
        // whatever the step it was in made of the refusal. One that completed anyway, or that a
        // person stopped, ended as it did.
        let stopped_by_limit = self
            .limit
            .filter(|_| matches!(outcome, Outcome::Failed | Outcome::TimedOut));
        let (outcome, reason) = match stopped_by_limit {
            Some(limit) => (Outcome::Limited, limited_reason(limit, reason)),
            None => (outcome, reason.to_owned()),
        };
        let reason = reason.as_str();
        let resets_at = stopped_by_limit
            .and_then(|limit| limit.resets_at)
            .map(|seconds| Timestamp { seconds, nanos: 0 });
        self.emit(Kind::Finished(Finished {
            outcome: outcome as i32,
            reason: reason.to_owned(),
            question: self.question.clone(),
            resets_at,
        }))?;
        let finished_at = Timestamp {
            seconds: self.last.0,
            nanos: self.last.1,
        };
        let configuration = configuration_sha256(workload, &self.skills);
        Ok(RunRecord {
            workload_id: self.workload_id,
            workload: Some(workload.clone()),
            outcome: outcome as i32,
            reason: reason.to_owned(),
            question: self.question,
            started_at: self.started_at,
            finished_at: Some(finished_at),
            gates: self.gates,
            costs: self
                .costs
                .into_iter()
                .map(|((unit, source), spent)| CostTotal {
                    unit,
                    amount: spent.amount,
                    source,
                    breakdown: spent.breakdown,
                })
                .collect(),
            skills: self.skills,
            models_answered: self.models,
            pull_request: self.pull_request,
            event_count: self.next - 1,
            executor_version: executor_version.to_owned(),
            configuration_sha256: configuration,
            review: None,
            completeness: None,
            gap: None,
            // A run that starts one agent has no steps to tell apart: its costs are that
            // agent's. The executor lists them for a run that reads its own change.
            steps: Vec::new(),
            provenance: None,
            agent_ms: millis(self.spent_time[Phase::Agent as usize]),
            gates_ms: millis(self.spent_time[Phase::Gates as usize]),
            review_ms: millis(self.spent_time[Phase::Review as usize]),
            continued_attempt: self.continued_attempt,
            worker_image: self.worker_image,
            resumed_from: self.resumed_from,
            time_spent: self.timing.finish(millis_of(&finished_at), &self.redactor),
            pushed_branch: self.pushed_branch,
            finding_accounts: self.finding_accounts,
            prepush_findings: self.prepush_findings,
            loads: Vec::new(),
            proofs: self.proofs,
            untested: self.untested,
            subagents_started: self.subagents_started,
            reached: self.reached,
            refused: self.refused,
            diagnosis: self.diagnosis,
            skill_judgements: self.skill_judgements,
            action_judgements: self.action_judgements,
            follow_ups: Vec::new(),
            follow_ups_note: String::new(),
            ticket_sha256: ticket_sha256(workload),
            context_use: context_use(&self.requests, self.compactions),
            agent_session: self.agent_session,
            // A person's sittings come after the run, from the machine that holds it.
            interactive_sessions: Vec::new(),
        })
    }
}

/// What the requests that reported their input add up to. None when none did: the run's context
/// use is then unknown, and is not a run that read nothing.
fn context_use(
    requests: &HashMap<String, (u64, u64, u64)>,
    compactions: u32,
) -> Option<ContextUse> {
    if requests.is_empty() {
        return None;
    }
    let sum = |part: fn(&(u64, u64, u64)) -> u64| requests.values().map(part).sum::<u64>();
    let (input, creation, read) = (sum(|r| r.0), sum(|r| r.1), sum(|r| r.2));
    let all = input + creation + read;
    Some(ContextUse {
        requests: u32::try_from(requests.len()).unwrap_or(u32::MAX),
        peak_input_tokens: requests
            .values()
            .map(|r| r.0 + r.1 + r.2)
            .max()
            .unwrap_or(0),
        input_tokens: input,
        cache_creation_tokens: creation,
        cache_read_tokens: read,
        #[allow(clippy::cast_precision_loss)]
        cache_read_share: (all > 0).then(|| read as f64 / all as f64),
        compactions,
    })
}

/// The SHA-256 of these bytes, as lower-case hexadecimal.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    heph::random::hex(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref())
}

/// A hash of what was set up that could change what the agent does: the runtime, the model it
/// was given, the provider, the pinned Athenaeum release and the text of each skill it loaded.
/// What answered is not part of it. Each part is ended by a zero byte, so that no two sets of
/// parts hash as one.
fn configuration_sha256(workload: &Workload, skills: &[SkillLoaded]) -> String {
    let runtime = workload.runtime.clone().unwrap_or_default();
    let mut loaded: Vec<String> = skills
        .iter()
        .map(|skill| format!("{}={}", skill.name, skill.sha256))
        .collect();
    loaded.sort();
    loaded.dedup();
    let set_up = [
        runtime.kind.to_string(),
        runtime.model,
        runtime.provider.to_string(),
        heph::build::ATHENAEUM_TAG.to_owned(),
        heph::build::ATHENAEUM_COMMIT.to_owned(),
    ];
    sha256_of(set_up.iter().chain(&loaded))
}

/// The SHA-256 of these parts, each ended by a zero byte, as lower-case hexadecimal.
fn sha256_of<'a>(parts: impl IntoIterator<Item = &'a String>) -> String {
    let mut context = ring::digest::Context::new(&ring::digest::SHA256);
    for part in parts {
        context.update(part.as_bytes());
        context.update(&[0]);
    }
    heph::random::hex(context.finish().as_ref())
}

/// The hash of the ticket text a workload carries. The zero byte keeps a title and a body
/// from being read as one another's.
fn ticket_sha256(workload: &Workload) -> String {
    workload.ticket.as_ref().map_or_else(String::new, |ticket| {
        sha256_of([&ticket.title, &ticket.body])
    })
}

/// Why a limited run says it ended: the limit, when it resets, and what the step made of it.
fn limited_reason(limit: Limit, made_of_it: &str) -> String {
    let reset = limit.resets_at.map_or_else(
        || "the runtime did not say when it resets".to_owned(),
        |seconds| {
            // A timestamp is written as the contract writes one, which is a quoted string.
            let at = serde_json::to_string(&Timestamp { seconds, nanos: 0 }).unwrap_or_default();
            format!("it resets at {}", at.trim_matches('"'))
        },
    );
    format!("Claude's usage limit stopped this run; {reset}. The step it was in said: {made_of_it}")
}

fn millis(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

fn millis_of(time: &Timestamp) -> i64 {
    time.seconds * 1000 + i64::from(time.nanos) / 1_000_000
}
