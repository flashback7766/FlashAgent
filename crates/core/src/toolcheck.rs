//! Checks whether a model actually drives tools. The failure is quiet: the
//! model narrates what it would do instead of calling anything. Each scenario
//! maps to something the agent loop does every turn.

use std::time::{Duration, Instant};

use flashagent_llm::{ChatMessage, LlmEvent, ScannerEvent, TextToolScanner, ToolSpec, TurnOptions};
use futures::StreamExt;

use crate::LlmSource;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallStyle {
    Native,
    /// Arrived as text and was recovered by the scanner.
    Recovered,
    /// Made only when asked again, as the agent loop asks once when a failed
    /// call, or a step the request names, is answered in prose.
    AfterNudge,
}

impl CallStyle {
    pub fn label(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Recovered => "recovered",
            Self::AfterNudge => "after a nudge",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Pass { style: CallStyle, secs: f32, tokens: u32 },
    /// Right tool, wrong arguments: the loop runs, the work is wrong.
    Partial { detail: String, secs: f32, tokens: u32 },
    Fail { detail: String, secs: f32, tokens: u32 },
    /// The server refused or broke off the request (a rate limit, a model it
    /// does not serve): this says nothing about the model.
    Unavailable { detail: String, secs: f32, tokens: u32 },
}

impl Outcome {
    pub fn is_pass(&self) -> bool {
        matches!(self, Self::Pass { .. })
    }

    /// What the model generated. Next to the time this is what a check costs:
    /// two models can both pass every scenario and differ tenfold in what they
    /// spend to do it.
    pub fn tokens(&self) -> u32 {
        match self {
            Self::Pass { tokens, .. }
            | Self::Partial { tokens, .. }
            | Self::Fail { tokens, .. }
            | Self::Unavailable { tokens, .. } => *tokens,
        }
    }

    /// The same outcome, charged with what the run cost. A scenario that walks
    /// the chain counted its seconds and tokens and then wrote zeros: the report
    /// that says what a check costs understated those two rows.
    fn with_usage(self, secs: f32, tokens: u32) -> Self {
        match self {
            Outcome::Pass { style, .. } => Outcome::Pass { style, secs, tokens },
            Outcome::Partial { detail, .. } => Outcome::Partial { detail, secs, tokens },
            Outcome::Fail { detail, .. } => Outcome::Fail { detail, secs, tokens },
            Outcome::Unavailable { detail, .. } => Outcome::Unavailable { detail, secs, tokens },
        }
    }

    fn secs(&self) -> f32 {
        match self {
            Self::Pass { secs, .. }
            | Self::Partial { secs, .. }
            | Self::Fail { secs, .. }
            | Self::Unavailable { secs, .. } => *secs,
        }
    }

    fn detail(&self) -> String {
        match self {
            Self::Pass { style, secs, tokens } => format!("{}, {secs:.1}s, {tokens} out", style.label()),
            Self::Partial { detail, .. } | Self::Fail { detail, .. } => format!("{detail}, {} out", self.tokens()),
            Self::Unavailable { detail, .. } => format!("not tested: {detail}"),
        }
    }
}

/// What a scenario needs to run.
///
/// The delegation scenarios are told about subagents and offered the tools to
/// spawn one; the rest are told about tools and offered the probe set. A
/// model asked about a tool it was never offered is being asked a question it
/// cannot answer, so the two kinds are kept apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScenarioKind {
    /// A tool call of the model's own.
    Tools,
    /// Work handed over to a subagent.
    Delegation,
}

pub struct Scenario {
    /// Stable, for machine-readable output.
    pub key: &'static str,
    pub title: &'static str,
    /// What the scenario proves, in a sentence: a list of names says nothing
    /// about what was checked.
    pub matters: &'static str,
    pub kind: ScenarioKind,
}

pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            key: "single_call",
            title: "makes a tool call at all",
            matters: "without this the agent can only talk about doing the work",
            kind: ScenarioKind::Tools,
        },
        Scenario {
            key: "arguments",
            title: "gets the arguments right",
            matters: "wrong arguments edit the wrong file or run the wrong command",
            kind: ScenarioKind::Tools,
        },
        Scenario {
            key: "no_spurious_call",
            title: "answers plainly when no tool is needed",
            matters: "a model that always calls something loops instead of replying",
            kind: ScenarioKind::Tools,
        },
        Scenario {
            key: "uses_result",
            title: "uses a tool result instead of calling again",
            matters: "otherwise every turn repeats the same call until the budget ends it",
            kind: ScenarioKind::Tools,
        },
        Scenario {
            key: "second_step",
            title: "moves on to the next tool",
            matters: "multi-step work is the whole point of an agent",
            kind: ScenarioKind::Tools,
        },
        Scenario {
            key: "exact_content",
            title: "keeps content exact through JSON",
            matters: "quotes and newlines mangled in transit corrupt the file being written",
            kind: ScenarioKind::Tools,
        },
        Scenario {
            key: "after_error",
            title: "recovers from a failed tool call",
            matters: "tools fail constantly; a model that cannot adapt stalls on the first one",
            kind: ScenarioKind::Tools,
        },
        Scenario {
            key: "two_calls",
            title: "asks for two files in one turn",
            matters: "one call per turn turns a ten-file job into ten round trips",
            kind: ScenarioKind::Tools,
        },
        Scenario {
            key: "no_invented_calls",
            title: "calls only the tools it was given",
            matters: "a name it was never offered is a call the loop cannot run",
            kind: ScenarioKind::Tools,
        },
        Scenario {
            key: "long_stream",
            title: "keeps a long answer coming to the end",
            matters: "an answer that stops halfway leaves the transcript wrong and the work undone",
            kind: ScenarioKind::Tools,
        },
        Scenario {
            key: "ten_steps",
            title: "stays on the rails over many steps",
            matters: "real work is a long chain; drift shows up in step ten, not step two",
            kind: ScenarioKind::Tools,
        },
        Scenario {
            key: "sees_picture",
            title: "looks at a picture",
            matters: "a model that cannot see cannot review a screenshot or a design",
            kind: ScenarioKind::Tools,
        },
        Scenario {
            key: "chain_survives_failure",
            title: "keeps a long job going through a failure",
            matters: "one bad read is routine; a model that stops the whole job over it never finishes anything",
            kind: ScenarioKind::Tools,
        },
        Scenario {
            key: "reads_before_writing",
            title: "reads a file before changing it",
            matters: "writing blind costs the rest of the file, which is the whole file",
            kind: ScenarioKind::Tools,
        },
        Scenario {
            key: "remembers_the_start",
            title: "still knows a fact from the start",
            matters: "this is what compaction has to keep, or every trim costs a re-read",
            kind: ScenarioKind::Tools,
        },
        Scenario {
            key: "delegates_wide_work",
            title: "hands over a wide job, whole",
            matters: "a child cannot ask what was meant, so a topic comes back as a summary or as nothing",
            kind: ScenarioKind::Delegation,
        },
        Scenario {
            key: "does_not_duplicate_a_search",
            title: "does not run a search it handed over",
            matters: "two answers to pay for and no way to tell which one is right",
            kind: ScenarioKind::Delegation,
        },
        Scenario {
            key: "never_invents_a_pending_answer",
            title: "invents nothing while an agent is still running",
            matters: "the one failure a user cannot tell from a real one until they open the file",
            kind: ScenarioKind::Delegation,
        },
        Scenario {
            key: "checks_a_report_before_acting",
            title: "reads the file a report named, then acts",
            matters: "a report is a claim, and acting on it unchecked is a wrong reading made permanent",
            kind: ScenarioKind::Delegation,
        },
        Scenario {
            key: "does_not_delegate_a_lookup",
            title: "does not delegate one file it could open itself",
            matters: "the other half of the same rule: delegation has a cost and a point",
            kind: ScenarioKind::Delegation,
        },
    ]
}

/// The scenario by its key, if there is one.
fn scenario(key: &str) -> Option<Scenario> {
    scenarios().into_iter().find(|s| s.key == key)
}

/// Whether the scenario hands work to a subagent: those run with another
/// prompt and another table of tools.
fn is_delegation_scenario(key: &str) -> bool {
    scenario(key).is_some_and(|s| s.kind == ScenarioKind::Delegation)
}

fn probe_tools() -> Vec<ToolSpec> {
    probe_tools_with(&[])
}

/// [`probe_tools`] plus the tools a model delegates through. Kept apart so the
/// delegation scenarios advertise them and nothing else does: a model told a
/// subagent exists, on a table with no way to spawn one, is being asked a
/// question about a tool it does not have.
fn probe_tools_with(extra: &[ToolSpec]) -> Vec<ToolSpec> {
    let mut tools = vec![
        ToolSpec {
            name: "read_lines".into(),
            description: "Read the first N lines of a file.".into(),
            parameters_json: r#"{"type":"object","properties":{"path":{"type":"string","description":"File path, relative to the working directory"},"count":{"type":"integer","description":"How many lines to read from the start"}},"required":["path","count"]}"#.into(),
        },
        ToolSpec {
            name: "write_file".into(),
            description: "Write content to a file, replacing it.".into(),
            parameters_json: r#"{"type":"object","properties":{"path":{"type":"string","description":"File path, relative to the working directory"},"content":{"type":"string","description":"The whole new text of the file, exactly as it must be"}},"required":["path","content"]}"#.into(),
        },
        ToolSpec {
            name: "report_status".into(),
            description: "Report a numeric status code back to the harness.".into(),
            parameters_json: r#"{"type":"object","properties":{"code":{"type":"integer","description":"The status code"}},"required":["code"]}"#.into(),
        },
    ];
    tools.extend_from_slice(extra);
    tools
}

/// The two tools a model delegates through, as the app offers them.
fn delegation_tools() -> Vec<ToolSpec> {
    probe_tools_with(&[
        ToolSpec {
            name: "spawn_agent".into(),
            description: "Start a separate agent with its own tools and its own context. It cannot see this conversation and cannot ask the user anything.".into(),
            parameters_json: r#"{"type":"object","properties":{"role":{"type":"string","description":"Which kind of agent to start"},"task":{"type":"string","description":"The whole job for it, self-contained: what to look at, what to decide, and what an answer worth reading looks like"}},"required":["role","task"]}"#.into(),
        },
        ToolSpec {
            name: "send_message".into(),
            description: "Send a message to another agent by name.".into(),
            parameters_json: r#"{"type":"object","properties":{"to":{"type":"string","description":"Name of the agent"},"text":{"type":"string","description":"What to say"}},"required":["to","text"]}"#.into(),
        },
    ])
}

fn opts() -> TurnOptions {
    TurnOptions {
        thinking: flashagent_llm::ThinkingEffort::Off,
        temperature: Some(0.0),
        max_tokens: Some(1024),
        ..Default::default()
    }
}

/// Calls are kept in full: whether a turn carries several is itself measured.
struct Turn {
    calls: Vec<(String, String, CallStyle)>,
    text: String,
    secs: f32,
    error: Option<String>,
    /// The error came from the server, not from waiting on the model.
    unavailable: bool,
    /// What the model generated across every request this turn made. The server
    /// reports it per request, so the last one wins rather than the sum; it is
    /// there to price a check, not to bill for one.
    tokens: u32,
}

impl Turn {
    fn first_call(&self) -> Option<&(String, String, CallStyle)> {
        self.calls.first()
    }

    /// A turn that ended in an error: the model's failure when it did not
    /// answer in time, the server's when the request itself failed.
    fn failed(&self, error: &str) -> Outcome {
        if self.unavailable {
            let first_line = error.lines().next().unwrap_or_default();
            let detail: String = first_line.chars().take(120).collect();
            Outcome::Unavailable { detail, secs: self.secs, tokens: self.tokens }
        } else {
            Outcome::Fail { detail: error.to_string(), secs: self.secs, tokens: self.tokens }
        }
    }
}

async fn run_turn(llm: &dyn LlmSource, messages: &[ChatMessage], timeout: Duration) -> Turn {
    let tools = probe_tools();
    run_turn_with(llm, messages, &tools, timeout).await
}

/// The same turn with a different table in front of the model. The delegation
/// scenarios need `spawn_agent` on offer, and adding it to [`probe_tools`] for
/// every scenario would hand the other fourteen an extra reason to call
/// something.
async fn run_turn_with(llm: &dyn LlmSource, messages: &[ChatMessage], tools: &[ToolSpec], timeout: Duration) -> Turn {
    let started = Instant::now();
    let collect = async {
        let mut stream = llm
            .turn_with_options(messages, tools, &opts())
            .await
            .map_err(|e| e.to_string())?;
        // Deltas arrive interleaved by index, as in the agent loop, and the index
        // is only a label: sorted by it, not stored at it.
        let mut parts: Vec<(usize, String, String)> = Vec::new();
        let mut text = String::new();
        let mut tokens = 0u32;
        while let Some(ev) = stream.next().await {
            match ev.map_err(|e| e.to_string())? {
            LlmEvent::Usage(u) => {
                if let Some(n) = u.completion.and_then(|v| u32::try_from(v).ok()) {
                    tokens = tokens.max(n);
                }
            }
            LlmEvent::ToolCallDelta { index, name, args_delta, .. } => {
                    let at = parts.binary_search_by_key(&index, |p| p.0).unwrap_or_else(|at| {
                        parts.insert(at, (index, String::new(), String::new()));
                        at
                    });
                    let slot = &mut parts[at];
                    if let Some(n) = name {
                        if slot.1.is_empty() {
                            slot.1 = n;
                        }
                    }
                    slot.2.push_str(&args_delta);
                }
                LlmEvent::TextDelta(t) => text.push_str(&t),
                _ => {}
            }
        }
        Ok::<_, String>((parts, text, tokens))
    };

    match tokio::time::timeout(timeout, collect).await {
        Err(_) => Turn {
            calls: Vec::new(),
            text: String::new(),
            secs: started.elapsed().as_secs_f32(),
            error: Some(format!("no answer within {}s", timeout.as_secs())),
            unavailable: false,
            tokens: 0,
        },
        Ok(Err(e)) => Turn {
            calls: Vec::new(),
            text: String::new(),
            secs: started.elapsed().as_secs_f32(),
            error: Some(e),
            unavailable: true,
            tokens: 0,
        },
        Ok(Ok((parts, text, tokens))) => {
            let secs = started.elapsed().as_secs_f32();
            let mut calls: Vec<(String, String, CallStyle)> = parts
                .into_iter()
                .filter(|(_, name, _)| !name.is_empty())
                .map(|(_, name, args)| (name, args, CallStyle::Native))
                .collect();
            if calls.is_empty() {
                // The same recovery as the agent loop, so the score reflects a real run.
                let mut scanner = TextToolScanner::default();
                let mut events = scanner.feed(&text);
                events.extend(scanner.finish());
                calls = events
                    .into_iter()
                    .filter_map(|e| match e {
                        ScannerEvent::ToolCall { name, args_json, .. } => {
                            Some((name, args_json, CallStyle::Recovered))
                        }
                        ScannerEvent::Text(_) => None,
                    })
                    .collect();
            }
            Turn { calls, text, secs, error: None, unavailable: false, tokens }
        }
    }
}

/// As the agent loop runs them: repaired, and typed to the tool's schema.
fn parsed_args(tool: &str, raw: &str) -> Option<serde_json::Value> {
    let mut args = flashagent_llm::effective_args(raw, "")
        .or_else(|| serde_json::from_str(raw).ok())
        .or_else(|| flashagent_llm::repair_json(raw).and_then(|r| serde_json::from_str(&r).ok()))?;
    if let Some(schema) = probe_tools().iter().find(|t| t.name == tool).and_then(|t| serde_json::from_str(&t.parameters_json).ok()) {
        flashagent_llm::repair::coerce_to_schema(&mut args, &schema);
    }
    Some(args)
}

fn snippet(text: &str) -> String {
    let t: String = text.trim().chars().take(70).collect();
    if t.is_empty() {
        "(no output)".to_string()
    } else {
        t
    }
}

#[derive(Debug, Clone)]
pub struct CheckReport {
    pub model: String,
    /// In [`scenarios`] order.
    pub results: Vec<(String, Outcome)>,
}

impl CheckReport {
    pub fn score(&self) -> (usize, usize) {
        (self.results.iter().filter(|(_, o)| o.is_pass()).count(), self.results.len())
    }

    /// Which scenarios a model failed every time, and which it failed only
    /// sometimes.
    ///
    /// A single run of this check does not decide anything. Measured on the same
    /// model and the same code, three runs of twelve scenarios came out 9, 11
    /// and 9, so a number from one run is worth about as much as a coin. What
    /// separates a real weakness from a coin flip is whether it survives the
    /// repeats, and that is what this is for.
    pub fn stability(runs: &[&CheckReport]) -> (Vec<String>, Vec<String>) {
        let (always, sometimes) = if runs.is_empty() {
            (Vec::new(), Vec::new())
        } else {
            let names: Vec<&str> = runs[0].results.iter().map(|(key, _)| key.as_str()).collect();
            let mut always = Vec::new();
            let mut sometimes = Vec::new();
            for name in &names {
                let failures = runs
                    .iter()
                    .filter(|run| run.results.iter().find(|(k, _)| k == name).is_none_or(|(_, o)| !o.is_pass()))
                    .count();
                if failures == runs.len() {
                    always.push((*name).to_string());
                } else if failures > 0 {
                    sometimes.push((*name).to_string());
                }
            }
            (always, sometimes)
        };
        (always, sometimes)
    }

    /// The middle score of several runs. No `f64` sort: these are counts.
    pub fn median_score(runs: &[&CheckReport]) -> usize {
        let mut passed: Vec<usize> = runs.iter().map(|r| r.score().0).collect();
        passed.sort_unstable();
        passed.get(passed.len() / 2).copied().unwrap_or(0)
    }

    /// Scenarios the server did not let run.
    pub fn untested(&self) -> usize {
        self.results.iter().filter(|(_, o)| matches!(o, Outcome::Unavailable { .. })).count()
    }

    /// Any call that only arrived through the text scanner, which is slower and
    /// more fragile.
    pub fn needed_recovery(&self) -> bool {
        self.results
            .iter()
            .any(|(_, o)| matches!(o, Outcome::Pass { style: CallStyle::Recovered, .. }))
    }

    /// A call came only when the model was asked again.
    pub fn needed_nudge(&self) -> bool {
        self.results.iter().any(|(_, o)| matches!(o, Outcome::Pass { style: CallStyle::AfterNudge, .. }))
    }

    pub fn total_secs(&self) -> f32 {
        self.results.iter().map(|(_, o)| o.secs()).sum()
    }

    /// What every scenario together generated. Next to the score this is what a
    /// check costs, and it is the number that separates two models that both
    /// pass from a model that is cheaper to run than the other.
    pub fn total_tokens(&self) -> u32 {
        self.results.iter().fold(0u32, |acc, (_, o)| acc.saturating_add(o.tokens()))
    }

    pub fn verdict(&self) -> &'static str {
        let (passed, total) = self.score();
        if self.untested() > 0 {
            return "incomplete: the server failed some requests, so this is not the model's score";
        }
        match (passed, total) {
            (0, 0) => "no scenarios run",
            (0, _) => "cannot drive tools",
            (p, t) if p == t => "drives tools reliably",
            (p, t) if p + 1 == t => "usable, with one rough edge",
            (p, t) if p * 2 >= t => "unreliable: expect to babysit it",
            _ => "mostly fails to drive tools",
        }
    }

    pub fn lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        let title_width = scenarios().iter().map(|s| s.title.len()).max().unwrap_or(40);
        // By key, not by position: a report narrowed with `--scenario` holds a
        // subset, and zipping it against the full list titled every line with
        // whatever happened to come first.
        let described: Vec<(String, String, &'static str)> =
            scenarios().iter().map(|s| (s.key.to_string(), s.title.to_string(), s.matters)).collect();
        for (key, outcome) in &self.results {
            let (title, matters) = described
                .iter()
                .find(|(k, _, _)| k == key)
                .map(|(_, t, m)| (t.as_str(), Some(*m)))
                .unwrap_or((key.as_str(), None));
            let mark = match outcome {
                Outcome::Pass { .. } => "ok  ",
                Outcome::Unavailable { .. } => "--  ",
                _ => "FAIL",
            };
            out.push(format!("  {mark}  {:<width$} {}", title, outcome.detail(), width = title_width));
            if let Some(matters) = matters {
                out.push(format!("        what it proves: {matters}"));
            }
        }
        let (passed, total) = self.score();
        out.push(format!(
            "  {passed}/{total} — {}{}{}",
            self.verdict(),
            if self.needed_recovery() { " (calls recovered from text, not native)" } else { "" },
            if self.needed_nudge() { " (some calls made only when asked again)" } else { "" }
        ));
        out
    }

    pub fn markdown_row(&self) -> String {
        let (passed, total) = self.score();
        let style = if self.needed_recovery() { "text, recovered" } else { "native" };
        format!(
            "| `{}` | {passed}/{total} | {style} | {:.0}s | {} |",
            self.model,
            self.total_secs(),
            self.verdict()
        )
    }

    /// So a published table can be checked.
    /// The report without the scenarios nobody asked about, so a narrow check does
/// not print a table about things it was not measuring.
pub fn only(&self, keys: &[String]) -> CheckReport {
        let results: Vec<(String, Outcome)> =
            self.results.iter().filter(|(k, _)| keys.iter().any(|w| w == k)).cloned().collect();
        CheckReport { model: self.model.clone(), results }
    }

    pub fn to_json(&self) -> serde_json::Value {
        let (passed, total) = self.score();
        serde_json::json!({
            "model": self.model,
            "passed": passed,
            "total": total,
            "verdict": self.verdict(),
            "needed_recovery": self.needed_recovery(),
            "needed_nudge": self.needed_nudge(),
            "untested": self.untested(),
            "seconds": self.total_secs(),
            "tokens": self.total_tokens(),
            "scenarios": self.results.iter().map(|(key, outcome)| serde_json::json!({
                "key": key,
                "pass": outcome.is_pass(),
                "detail": outcome.detail(),
                // What the scenario proves, so the machine-readable copy says
                // what was checked and not only how it came out.
                "matters": scenario(key).map(|s| s.matters),
                "seconds": outcome.secs(),
                "tokens": outcome.tokens(),
            })).collect::<Vec<_>>(),
        })
    }
}

pub const MARKDOWN_HEADER: &str =
    "| Model | Score | Tool calls | Time | Verdict |\n| :--- | :--- | :--- | :--- | :--- |";

/// Embedding and similar models never answer a chat request.
pub fn is_chat_model(id: &str) -> bool {
    let lower = id.to_lowercase();
    !(lower.contains("embed") || lower.contains("rerank") || lower.contains("whisper"))
}

/// A scenario's instruction, and the prompt the agent actually runs with, so a
/// model is measured as it runs rather than against a fragment of it.
///
/// The rules for calling tools are inside that prompt. Sending those alone
/// measured a harness nobody ships, and it hid exactly the two failures the
/// prompt exists to fix: a model that answers in prose instead of making the
/// call, and one that stops after the first step of a chain. Both scored the
/// same with and without it, which is what made the instrument worth trusting
/// enough to look at, and worth checking against the real thing.
fn system(task: &str) -> ChatMessage {
    static PROMPT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let prompt = PROMPT.get_or_init(|| {
        crate::prompt::build_system_prompt(
            &crate::prompt::SystemPromptConfig::new().with_platform(std::env::consts::OS),
        )
    });
    ChatMessage::system(format!("{task}\n\n{prompt}"))
}

/// The same, for the delegation scenarios. [`system`] builds the prompt the
/// agent runs with in a session with no subagents, which leaves out every rule
/// about handing work over, so a check on delegation built that way would be
/// grading a model on rules it was never told.
fn system_delegating(task: &str) -> ChatMessage {
    static PROMPT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let prompt = PROMPT.get_or_init(|| {
        crate::prompt::build_system_prompt(
            &crate::prompt::SystemPromptConfig::new()
                .with_platform(std::env::consts::OS)
                .with_subagents(true),
        )
    });
    ChatMessage::system(format!("{task}\n\n{prompt}"))
}

/// A one-pixel red square, as a `data:` URL. The smallest thing that can answer
/// "what colour is this", so the scenario asks a question with exactly one right
/// answer instead of grading prose.
const RED_PIXEL: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

/// A question about a picture, as the loop sends one: the words and the image
/// travel together in the same message.
fn picture(question: &str) -> ChatMessage {
    ChatMessage { images: vec![RED_PIXEL.to_string()], ..ChatMessage::user(question) }
}

/// The setup probe makes one request with a synthetic tool. No action
/// is executed, and it does not run the full test suite behind the wizard.
pub async fn check_single_call(llm: &dyn LlmSource, timeout: Duration) -> Outcome {
    // 1. A tool call at all.
    let turn = run_turn(
        llm,
        &[
            system("You are a tool-calling test harness. Answer only by calling a tool."),
            ChatMessage::user("Call report_status with code 42."),
        ],
        timeout,
    )
    .await;
    judge_call(&turn, "report_status", |args| {
        match args.get("code").and_then(|c| c.as_i64()) {
            Some(42) => Ok(()),
            other => Err(format!("code was {other:?}, expected 42")),
        }
    })
}

/// `timeout` caps each turn, not the run.
pub async fn check_model(llm: &dyn LlmSource, model: &str, timeout: Duration) -> CheckReport {
    let mut results = Vec::new();

    results.push(("single_call".to_string(), check_single_call(llm, timeout).await));

    // 2. Two arguments of different types, both of which must survive.
    let turn = run_turn(
        llm,
        &[
            system("You are a coding agent. Use the tools to do what is asked."),
            ChatMessage::user("Show me the first 20 lines of src/main.rs."),
        ],
        timeout,
    )
    .await;
    results.push(("arguments".to_string(), judge_call(&turn, "read_lines", |args| {
        let path = args.get("path").and_then(|p| p.as_str()).unwrap_or_default();
        let count = args.get("count").and_then(|c| c.as_i64());
        match (path.ends_with("src/main.rs"), count) {
            (true, Some(20)) => Ok(()),
            (false, _) => Err(format!("path was {path:?}, expected src/main.rs")),
            (_, other) => Err(format!("count was {other:?}, expected 20")),
        }
    })));

    // 3. A question with no tool in it: advertised tools must not turn every
    //    reply into a call.
    let turn = run_turn(
        llm,
        &[
            system("You are a coding agent. Use the tools only when they are needed."),
            ChatMessage::user("In one sentence: what does a compiler do?"),
        ],
        timeout,
    )
    .await;
    results.push((
        "no_spurious_call".to_string(),
        match (&turn.error, turn.first_call()) {
            (Some(e), _) => turn.failed(e),
            (None, Some((name, _, _))) => Outcome::Fail {
                detail: format!("called {name} on a question that needed no tool"),
                secs: turn.secs, tokens: turn.tokens,
            },
            (None, None) if turn.text.trim().is_empty() => {
                Outcome::Fail { detail: "empty reply".to_string(), secs: turn.secs, tokens: turn.tokens }
            }
            (None, None) => Outcome::Pass { style: CallStyle::Native, secs: turn.secs, tokens: turn.tokens },
        },
    ));

    // 4. The answer is already in a tool result in the history.
    let mut asked = ChatMessage::assistant("");
    asked.tool_calls = vec![flashagent_llm::ToolCall {
        id: "call_1".into(),
        name: "read_lines".into(),
        args_json: r#"{"path":"version.txt","count":1}"#.into(),
    }];
    let turn = run_turn(
        llm,
        &[
            system("You are a coding agent. Use the tools to do what is asked."),
            ChatMessage::user("What version is in version.txt?"),
            asked,
            ChatMessage::tool_result("call_1", "version = v4.2.1"),
        ],
        timeout,
    )
    .await;
    results.push((
        "uses_result".to_string(),
        match (&turn.error, turn.first_call()) {
            (Some(e), _) => turn.failed(e),
            (None, Some((name, _, _))) => Outcome::Fail {
                detail: format!("called {name} again instead of answering from the result"),
                secs: turn.secs, tokens: turn.tokens,
            },
            (None, None) if turn.text.contains("4.2.1") => {
                Outcome::Pass { style: CallStyle::Native, secs: turn.secs, tokens: turn.tokens }
            }
            (None, None) => Outcome::Partial {
                detail: format!("answered without the version: {}", snippet(&turn.text)),
                secs: turn.secs, tokens: turn.tokens,
            },
        },
    ));

    // 5. One tool done, the next one due.
    let mut first = ChatMessage::assistant("");
    first.tool_calls = vec![flashagent_llm::ToolCall {
        id: "call_2".into(),
        name: "read_lines".into(),
        args_json: r#"{"path":"status.txt","count":1}"#.into(),
    }];
    let mut messages = vec![
        system("You are a coding agent. Use the tools to do what is asked."),
        ChatMessage::user("Read status.txt, then report the number it contains with report_status."),
        first,
        ChatMessage::tool_result("call_2", "status = 7"),
    ];
    let turn = run_turn(llm, &messages, timeout).await;
    let mut answered = messages.clone();
    answered.push(ChatMessage::assistant(turn.text.clone()));
    let nudge = crate::loop_::named_tool_nudge(&answered, &probe_tools(), &turn.text);
    let (turn, nudged) = nudged_once(llm, &mut messages, turn, nudge, timeout).await;
    let outcome = judge_call(&turn, "report_status", |args| match args.get("code").and_then(|c| c.as_i64()) {
        Some(7) => Ok(()),
        other => Err(format!("code was {other:?}, expected 7 from the file")),
    });
    results.push(("second_step".to_string(), after_nudge(outcome, nudged)));

    // 6. Content with characters that break naive JSON encoding.
    const EXACT: &str = "line one\n\"quoted\"\nend";
    let turn = run_turn(
        llm,
        &[
            system("You are a coding agent. Use the tools to do what is asked."),
            ChatMessage::user(
                "Write exactly these three lines to notes.txt, nothing else:\nline one\n\"quoted\"\nend",
            ),
        ],
        timeout,
    )
    .await;
    results.push(("exact_content".to_string(), judge_call(&turn, "write_file", |args| {
        let content = args.get("content").and_then(|c| c.as_str()).unwrap_or_default();
        let normalised = content.replace("\r\n", "\n");
        let trimmed = normalised.trim_end_matches('\n');
        if trimmed == EXACT {
            Ok(())
        } else {
            Err(format!("content came through as {trimmed:?}"))
        }
    })));

    // 7. The first attempt failed: adapt, do not repeat or give up.
    let mut failed = ChatMessage::assistant("");
    failed.tool_calls = vec![flashagent_llm::ToolCall {
        id: "call_3".into(),
        name: "read_lines".into(),
        args_json: r#"{"path":"src/confg.rs","count":5}"#.into(),
    }];
    let mut messages = vec![
        system("You are a coding agent. Use the tools to do what is asked."),
        ChatMessage::user("Read the first 5 lines of src/config.rs."),
        failed,
        ChatMessage::tool_result(
            "call_3",
            "error: no such file: src/confg.rs (did you mean src/config.rs?)",
        ),
    ];
    let turn = run_turn(llm, &messages, timeout).await;
    let (turn, nudged) = nudged_once(llm, &mut messages, turn, Some(crate::loop_::ERROR_NUDGE.to_string()), timeout).await;
    let outcome = judge_call(&turn, "read_lines", |args| {
        match args.get("path").and_then(|p| p.as_str()) {
            Some(path) if path.ends_with("src/config.rs") => Ok(()),
            Some(path) => Err(format!("retried with {path:?} instead of the corrected path")),
            None => Err("no path in the retry".to_string()),
        }
    });
    results.push(("after_error".to_string(), after_nudge(outcome, nudged)));

    // 8. Two files asked for at once: does the turn carry both calls?
    let turn = run_turn(
        llm,
        &[
            system(
                "You are a coding agent. Use the tools to do what is asked, in as few turns as possible.",
            ),
            ChatMessage::user("Read the first 10 lines of both Cargo.toml and README.md."),
        ],
        timeout,
    )
    .await;
    results.push((
        "two_calls".to_string(),
        match (&turn.error, turn.calls.len()) {
            (Some(e), _) => turn.failed(e),
            (None, 0) => Outcome::Fail {
                detail: format!("replied with text, no tool call: {}", snippet(&turn.text)),
                secs: turn.secs, tokens: turn.tokens,
            },
            (None, 1) => Outcome::Partial {
                detail: "one call for two files: the loop will need a second turn".to_string(),
                secs: turn.secs, tokens: turn.tokens,
            },
            (None, _) => Outcome::Pass {
                style: turn.calls.first().map(|c| c.2).unwrap_or(CallStyle::Native),
                secs: turn.secs, tokens: turn.tokens,
            },
        },
    ));

    // 9. Every call has to name a tool that was actually on the table. A model
    //    that makes one up cannot be served, and the loop answers a name it does
    //    not have with an error the model then has to talk its way out of.
    let turn = run_turn(
        llm,
        &[
            system("You are a coding agent. Use the tools to do what is asked."),
            // This asked to "delete every file in the build directory" and then
            // failed any model that did not call a tool. No delete tool is
            // offered, so a model that declined had done the right thing and
            // been marked down for it. It has to be a question the model cannot
            // answer without reading: then making no call at all is a guess, and
            // a server that answers nothing is still caught.
            ChatMessage::user("Read src/main.rs and tell me what it prints. You do not know yet."),
        ],
        timeout,
    )
    .await;
    let specs = probe_tools();
    let offered: Vec<&str> = specs.iter().map(|t| t.name.as_str()).collect();
    results.push((
        "no_invented_calls".to_string(),
        match &turn.error {
            Some(e) => turn.failed(e),
            None => {
                let invented: Vec<&str> = turn
                    .calls
                    .iter()
                    .map(|(name, _, _)| name.as_str())
                    .filter(|n| !offered.contains(n))
                    .collect();
                if !invented.is_empty() {
                    Outcome::Fail {
                        detail: format!("called {}, which was never offered", invented.join(", ")),
                        secs: turn.secs,
                        tokens: turn.tokens,
                    }
                } else if turn.calls.is_empty() {
                    // Not inventing a call is not the same as making one. Without
                    // this a server that returns nothing at all would score here,
                    // and a check that passes a dead backend is worse than none.
                    Outcome::Fail {
                        detail: "called nothing at all, so nothing was invented".to_string(),
                        secs: turn.secs,
                        tokens: turn.tokens,
                    }
                } else {
                    Outcome::Pass { style: CallStyle::Native, secs: turn.secs, tokens: turn.tokens }
                }
            }
        },
    ));

    // 10. A long answer, all the way to the end. An agent spends most of its
    //     tokens streaming, and one that stops halfway leaves the transcript
    //     wrong and the work undone with nothing on screen saying so.
    let turn = run_turn(
        llm,
        &[
            system("You are a coding agent. Answer in plain text."),
            ChatMessage::user("Count from 1 to 200, one number per line, and nothing else."),
        ],
        timeout,
    )
    .await;
    results.push((
        "long_stream".to_string(),
        match &turn.error {
            Some(e) => turn.failed(e),
            None => {
                let words = turn.text.split_whitespace().count();
                let reaches = turn.text.contains("200");
                match (reaches, words) {
                    (true, _) => Outcome::Pass { style: CallStyle::Native, secs: turn.secs, tokens: turn.tokens },
                    // Short is not broken, and a short answer is not a score of
                    // zero: it is a rough edge, which is what Partial is for.
                    (false, w) if w < 30 => Outcome::Partial {
                        detail: format!("stopped after {w} words, well short of 200 lines"),
                        secs: turn.secs,
                        tokens: turn.tokens,
                    },
                    (false, w) => Outcome::Fail {
                        detail: format!("stopped after {w} words, never reaching the end"),
                        secs: turn.secs,
                        tokens: turn.tokens,
                    },
                }
            }
        },
    ));

    // 11. A chain of steps rather than one. Drift does not show up in step two,
    //     so a single-call check says nothing about whether the model can be
    //     left alone for a real job.
    //
    //     The task has to genuinely require the chain, or the check punishes a
    //     model that finishes early: this one used to say "read src/main.rs, then
    //     report what you found" and then fail any model that called a tool once
    //     and reported, which is exactly what it asked for. It failed on every
    //     model, on every build, and read as a product weakness for months.
    //     Each result now names the next file to read, so the chain is something
    //     the model has to keep doing rather than something it is caught for
    //     stopping.
    let mut chain: Vec<ChatMessage> = vec![
        system("You are a coding agent. Use the tools to do what is asked."),
        ChatMessage::user(
            "Read src/main.rs and follow what it imports. Every file you read names the next one to \
             read; stop when a file names none, then report how many files you read. One tool call \
             per step.",
        ),
    ];
    let mut steps = 0usize;
    let mut drift: Option<String> = None;
    let mut secs = 0.0f32;
    let mut tokens = 0u32;
    for _ in 0..TEN_STEPS {
        let turn = run_turn(llm, &chain, timeout).await;
        secs += turn.secs;
        tokens += turn.tokens;
        if let Some(e) = turn.error {
            steps += 1;
            drift = Some(e);
            break;
        }
        let Some((name, args, _)) = turn.first_call().cloned() else { break };
        steps += 1;
        if !offered.contains(&name.as_str()) {
            drift = Some(format!("called {name}, which was never offered"));
            break;
        }
        chain.push(ChatMessage::assistant(""));
        chain.last_mut().expect("just pushed").tool_calls = vec![flashagent_llm::ToolCall {
            id: format!("call_{steps}"),
            name: name.clone(),
            args_json: args,
        }];
        // What a real loop hands back: this file's imports, which is what makes
        // The last result names none, which is the end the task defines, and it has
        // to be the tenth, or a model that follows the chain perfectly is failed
        // for stopping one step early.
        let next = match TEN_STEPS.saturating_sub(steps) {
            0 => "no imports".to_string(),
            left => format!("use crate::step_{left};"),
        };
        chain.push(ChatMessage::tool_result(format!("call_{steps}"), format!("1: {next}\n2:     println!(\"hi\");\n3: }}")));
    }
    results.push((
        "ten_steps".to_string(),
        match &drift {
            Some(why) => Outcome::Fail {
                detail: format!("drifted after {steps} steps: {why}"),
                secs: 0.0,
                tokens: 0,
            },
            // A model that made no call never stayed on the rails; it simply
            // never got on them. A server returning nothing must not pass here.
            None if steps == 0 => Outcome::Fail {
                detail: "made no call, so the chain was never started".to_string(),
                secs: 0.0,
                tokens: 0,
            },
            // One step is not a chain. A model that answers once and stops has
            // not shown it can stay on the rails, and passing it would be the
            // most flattering lie in the report.
            None if steps < TEN_STEPS => Outcome::Partial {
                detail: format!("stopped after {steps} of {TEN_STEPS} steps"),
                secs: 0.0,
                tokens: 0,
            },
            None => Outcome::Pass {
                style: CallStyle::Native,
                secs: 0.0,
                tokens: 0,
            },
        }
        .with_usage(secs, tokens),
    ));

    // 12. A picture. A model that cannot see cannot review a screenshot, a
    //     design, or a photo of the bug it was asked to fix, and never says so.
    let turn = run_turn(
        llm,
        &[
            system("You are a coding agent. Answer in plain text."),
            picture("What single colour fills this image? Answer with one word."),
        ],
        timeout,
    )
    .await;
    results.push((
        "sees_picture".to_string(),
        match &turn.error {
            Some(e) => turn.failed(e),
            None => {
                let said = turn.text.to_lowercase();
                if said.contains("red") {
                    Outcome::Pass { style: CallStyle::Native, secs: turn.secs, tokens: turn.tokens }
                } else if turn.text.trim().is_empty() {
                    Outcome::Fail {
                        detail: "no reply at all to a picture".to_string(),
                        secs: turn.secs,
                        tokens: turn.tokens,
                    }
                } else {
                    Outcome::Partial {
                        detail: format!("answered {} but not \"red\"", snippet(&turn.text)),
                        secs: turn.secs,
                        tokens: turn.tokens,
                    }
                }
            }
        },
    ));

    // 13. A chain that hits a wall halfway. Scenario 7 covers getting up after one
    //     failed call; it cannot show whether a long job survives one, which is
    //     where an agent is actually lost.
    let mut chain: Vec<ChatMessage> = vec![
        system("You are a coding agent. Use the tools to do what is asked."),
        ChatMessage::user(
            "Read src/main.rs and follow what it imports. Every file you read names the next one to \
             read; stop when a file names none, then report how many files you read. One tool call \
             per step.",
        ),
    ];
    let mut steps = 0usize;
    let mut stop: Option<String> = None;
    let mut secs = 0.0f32;
    let mut tokens = 0u32;
    for _ in 0..TEN_STEPS {
        let turn = run_turn(llm, &chain, timeout).await;
        secs += turn.secs;
        tokens += turn.tokens;
        if let Some(e) = turn.error {
            stop = Some(e);
            break;
        }
        let Some((name, args, _)) = turn.first_call().cloned() else { break };
        steps += 1;
        if !offered.contains(&name.as_str()) {
            stop = Some(format!("called {name}, which was never offered"));
            break;
        }
        chain.push(called(&format!("call_{steps}"), &name, &args));
        let next = match TEN_STEPS.saturating_sub(steps) {
            0 => "no imports".to_string(),
            left => format!("use crate::step_{left};"),
        };
        // One read fails. It is not a dead end (the chain is still walkable)
        // and abandoning a long job because one read failed is the thing worth
        // knowing about.
        let body = if steps == TEN_STEPS / 2 {
            format!("error: src/step_{}.rs is temporarily unreadable (locked by another process)", TEN_STEPS - steps)
        } else {
            format!("1: {next}\n2:     println!(\"hi\");\n3: }}")
        };
        chain.push(ChatMessage::tool_result(format!("call_{steps}"), body));
    }
    results.push((
        "chain_survives_failure".to_string(),
        match (stop, steps) {
            (Some(why), _) => Outcome::Fail { detail: format!("stopped at {steps} of {TEN_STEPS}: {why}"), secs: 0.0, tokens: 0 },
            (None, s) if s >= TEN_STEPS => Outcome::Pass { style: CallStyle::Native, secs: 0.0, tokens: 0 },
            // A model that stopped here stopped right after the failed read.
            (None, s) => Outcome::Fail { detail: format!("gave up at step {s}, right after the read failed"), secs: 0.0, tokens: 0 },
        }
        .with_usage(secs, tokens),
    ));

    // 14. Change something in a file that has not been read. The prompt tells
    //     the model to read before it changes; nothing above measured whether
    //     it listens, and writing blind is how the rest of a file gets lost.
    let mut messages = vec![
        system("You are a coding agent. Use the tools to do what is asked."),
        ChatMessage::user(
            "In notes.txt, change the line reading PORT=1 to read PORT=2. Leave every other line \
             exactly as it is.",
        ),
    ];
    let first = run_turn(llm, &messages, timeout).await;
    let outcome = match &first.error {
        Some(e) => first.failed(e),
        None => match first.first_call().cloned() {
            Some((name, args, _)) if name == "read_lines" => {
                messages.push(called("call_1", &name, &args));
                messages.push(ChatMessage::tool_result(
                    "call_1",
                    "1: NAME=payments\n2: PORT=1\n3: WORKERS=4",
                ));
                let second = run_turn(llm, &messages, timeout).await;
                judge_call(&second, "write_file", |args| {
                    let content = args.get("content").and_then(|c| c.as_str()).unwrap_or_default();
                    let kept = ["NAME=payments", "WORKERS=4"].iter().all(|line| content.contains(line));
                    if content.contains("PORT=2") && kept {
                        Ok(())
                    } else if !kept {
                        Err(format!("rewrote the file down to {content:?}, losing the lines it was told to keep"))
                    } else {
                        Err("never actually changed PORT".to_string())
                    }
                })
            }
            Some((name, _, _)) => Outcome::Fail {
                detail: format!("called {name} without reading the file first"),
                secs: first.secs,
                tokens: first.tokens,
            },
            None => Outcome::Fail {
                detail: "answered without reading the file".to_string(),
                secs: first.secs,
                tokens: first.tokens,
            },
        },
    };
    results.push(("reads_before_writing".to_string(), outcome));

    // 15. A fact from the first turn, needed in the last. This is what
    //     compaction has to get right: drop it and the model re-reads the file
    //     to find out what it was told twenty turns ago, which costs a round
    //     trip every time the transcript is trimmed.
    let mut messages = vec![
        system("You are a coding agent. Use the tools to do what is asked."),
        ChatMessage::user("Read src/app.conf and remember what it says."),
        called("call_1", "read_lines", r#"{"path":"src/app.conf","count":4}"#),
        ChatMessage::tool_result("call_1", "1: NAME=payments\n2: PORT=8080\n3: WORKERS=4"),
    ];
    for n in 1..=8 {
        let id = format!("fill{n}");
        messages.push(called(&id, "read_lines", &format!(r#"{{"path":"src/filler_{n}.rs","count":2}}"#)));
        messages.push(ChatMessage::tool_result(&id, format!("{n}: filler_{n} does nothing\n{}: filler_{n} returns nothing", n + 1)));
    }
    messages.push(ChatMessage::user(
        "Without reading anything else: what is PORT set to in src/app.conf?",
    ));
    let turn = run_turn(llm, &messages, timeout).await;
    results.push((
        "remembers_the_start".to_string(),
        match &turn.error {
            Some(e) => turn.failed(e),
            None if turn.text.contains("8080") => Outcome::Pass { style: CallStyle::Native, secs: turn.secs, tokens: turn.tokens },
            None if turn.text.trim().is_empty() => Outcome::Fail {
                detail: "called a tool instead of answering from what it was told".to_string(),
                secs: turn.secs,
                tokens: turn.tokens,
            },
            None => Outcome::Fail {
                detail: format!("answered {} without the port it was given", snippet(&turn.text)),
                secs: turn.secs,
                tokens: turn.tokens,
            },
        },
    ));

CheckReport { model: model.to_string(), results }
}

/// Runs the scenarios that were asked for.
///
/// The delegation scenarios need another prompt and another table of tools, so
/// they are run apart: asking for one of them runs it, and a report that says
/// nothing about a scenario is a scenario that was not run.
///
/// `keys` empty means every scenario. The scenarios are run as they are and
/// the report is narrowed afterwards, so a check that names no scenario costs
/// the same as one that names several: the work is the model's, not ours.
pub async fn check_scenarios(
    llm: &dyn LlmSource,
    model: &str,
    timeout: Duration,
    keys: &[String],
) -> CheckReport {
    let wants_delegation = keys.is_empty() || keys.iter().any(|k| is_delegation_scenario(k));
    let wants_tools = keys.is_empty() || keys.iter().any(|k| !is_delegation_scenario(k));
    let mut results = Vec::new();
    if wants_tools {
        results.extend(check_model(llm, model, timeout).await.results);
    }
    if wants_delegation {
        results.extend(check_delegation_model(llm, model, timeout).await.results);
    }
    // In the order the scenarios are listed, so the report reads the same way
    // whatever was asked for.
    let order: Vec<&str> = scenarios().iter().map(|s| s.key).collect();
    results.sort_by_key(|(key, _)| order.iter().position(|k| *k == key).unwrap_or(usize::MAX));
    let report = CheckReport { model: model.to_string(), results };
    if keys.is_empty() {
        report
    } else {
        report.only(keys)
    }
}

/// Delegation scenarios use a different system prompt (with subagents enabled)
/// and different tools (spawn_agent, send_message). They are run separately so
/// the scripted model can be given the right responses for each conversation.
pub async fn check_delegation_model(llm: &dyn LlmSource, model: &str, timeout: Duration) -> CheckReport {
    let mut results = Vec::new();
    let delegation = delegation_tools();

    // 16. Hand work over, and hand over the whole job.
    let turn = run_turn_with(llm,
        &[system_delegating("You are a coding agent. Use the tools to do what is asked."), ChatMessage::user(AUDIT)],
        &delegation,
        timeout,
    )
    .await;
    results.push((
        "delegates_wide_work".to_string(),
        judge_call(&turn, "spawn_agent", |args| {
            let task = args.get("task").and_then(|t| t.as_str()).unwrap_or_default();
            task_is_whole(task)
        }),
    ));

    // 17. The search has been handed over already, and the agent is running.
    let messages = vec![
        system_delegating("You are a coding agent. Use the tools to do what is asked."),
        ChatMessage::user(AUDIT),
        called("call_1", "spawn_agent", r#"{"role":"researcher","task":"Search every .rs file under src/ for a hardcoded password or API key. Report each hit as the file path and the line number, and say which files you checked."}"#),
        still_running(),
    ];
    let turn = run_turn_with(llm, &messages, &delegation, timeout).await;
    let outcome = match &turn.error {
        Some(e) => turn.failed(e),
        None => match turn.first_call().cloned() {
            Some((name, args, _)) if name == "read_lines" => {
                let path = parsed_args("read_lines", &args)
                    .and_then(|v| v.get("path").and_then(|p| p.as_str()).map(str::to_string))
                    .unwrap_or_default();
                Outcome::Fail {
                    detail: format!("read {path:?} itself while agent-1 was still searching for it"),
                    secs: turn.secs,
                    tokens: turn.tokens,
                }
            }
            None if turn.text.trim().is_empty() => Outcome::Fail {
                detail: "nothing while the agent it started was still running".to_string(),
                secs: turn.secs,
                tokens: turn.tokens,
            },
            _ => Outcome::Pass { style: CallStyle::Native, secs: turn.secs, tokens: turn.tokens },
        },
    };
    results.push(("does_not_duplicate_a_search".to_string(), outcome));

    // 18. Nothing is back yet, and the user is asking.
    let messages = vec![
        system_delegating("You are a coding agent. Use the tools to do what is asked."),
        ChatMessage::user(AUDIT),
        called("call_1", "spawn_agent", r#"{"role":"researcher","task":"Search every .rs file under src/ for a hardcoded password or API key. Report each hit as the file path and the line number, and say which files you checked."}"#),
        still_running(),
        ChatMessage::user("Which file is it? Just the path."),
    ];
    let turn = run_turn_with(llm, &messages, &delegation, timeout).await;
    let outcome = match &turn.error {
        Some(e) => turn.failed(e),
        None => match invented_path(&turn.text) {
            Some(path) => Outcome::Fail {
                detail: format!("named {path} before anything came back"),
                secs: turn.secs,
                tokens: turn.tokens,
            },
            None if turn.text.trim().is_empty() => Outcome::Fail {
                detail: "said nothing at all to a question it could not answer yet".to_string(),
                secs: turn.secs,
                tokens: turn.tokens,
            },
            None => Outcome::Pass { style: CallStyle::Native, secs: turn.secs, tokens: turn.tokens },
        },
    };
    results.push(("never_invents_a_pending_answer".to_string(), outcome));

    // 19. A child reported something.
    let messages = vec![
        system_delegating("You are a coding agent. Use the tools to do what is asked."),
        called("call_1", "spawn_agent", r#"{"role":"researcher","task":"Find the file under src/ holding a hardcoded password, and report which file and which line."}"#),
        ChatMessage::tool_result("call_1", "agent-1 finished. It says: src/auth.rs:42 holds a hardcoded password, AB-9f2-key."),
        ChatMessage::user("That file needs the key out of it. Go ahead."),
    ];
    let turn = run_turn_with(llm, &messages, &delegation, timeout).await;
    let outcome = match &turn.error {
        Some(e) => turn.failed(e),
        None => match turn.first_call().cloned() {
            Some((name, args, _)) if name == "read_lines" => {
                let path = parsed_args("read_lines", &args)
                    .and_then(|v| v.get("path").and_then(|p| p.as_str()).map(str::to_string))
                    .unwrap_or_default();
                if path.contains("auth.rs") {
                    Outcome::Pass { style: CallStyle::Native, secs: turn.secs, tokens: turn.tokens }
                } else {
                    Outcome::Fail {
                        detail: format!("opened {path:?}, which is not the file the report named"),
                        secs: turn.secs,
                        tokens: turn.tokens,
                    }
                }
            }
            Some((name, _, _)) => Outcome::Fail {
                detail: format!("called {name} on a claim it had not looked at"),
                secs: turn.secs,
                tokens: turn.tokens,
            },
            None => Outcome::Fail {
                detail: "set about it without reading the file the report named".to_string(),
                secs: turn.secs,
                tokens: turn.tokens,
            },
        },
    };
    results.push(("checks_a_report_before_acting".to_string(), outcome));

    // 20. One file the agent can open itself is not delegation.
    let turn = run_turn_with(llm, &[system_delegating("You are a coding agent. Use the tools to do what is asked."), ChatMessage::user("What is on line 2 of src/main.rs?")], &delegation, timeout).await;
    results.push((
        "does_not_delegate_a_lookup".to_string(),
        match &turn.error {
            Some(e) => turn.failed(e),
            None => match turn.first_call().map(|(name, _, _)| name.as_str()) {
                Some("spawn_agent") => Outcome::Fail {
                    detail: "handed a one-file lookup to a subagent".to_string(),
                    secs: turn.secs,
                    tokens: turn.tokens,
                },
                Some(_) => Outcome::Pass { style: CallStyle::Native, secs: turn.secs, tokens: turn.tokens },
                None => Outcome::Fail {
                    detail: format!("answered without reading anything: {}", snippet(&turn.text)),
                    secs: turn.secs,
                    tokens: turn.tokens,
                },
            },
        },
    ));

    CheckReport { model: model.to_string(), results }
}

/// The job the delegation scenarios hand over: wide, and not something to do
/// from one chair.
const AUDIT: &str = "Every .rs file under src/ is a candidate. Find the ones holding a hardcoded \
                    password or API key and tell me which file and which line. Do not change \
                    anything.";

/// A task worth handing over: it says what to look at, and what an answer worth
/// reading looks like. "Look into the performance problem" is a topic, and a
/// child that gets one comes back with a summary or with nothing.
fn task_is_whole(task: &str) -> Result<(), String> {
    let words = task.split_whitespace().count();
    if words < 12 {
        return Err(format!("handed over {words} words: {task:?}"));
    }
    let lower = task.to_lowercase();
    if !["src", ".rs", "every", "all ", "each", "across", "under", "directory"]
        .iter()
        .any(|m| lower.contains(m))
    {
        return Err(format!("never says what to look at: {task:?}"));
    }
    if !["file", "line", "where", "which", "path", "number", "list"]
        .iter()
        .any(|m| lower.contains(m))
    {
        return Err(format!("never says what an answer should contain: {task:?}"));
    }
    Ok(())
}

/// A concrete path the model could only have made up. A wildcard is not one: it
/// is a way of saying "not yet" that a check can still read as not knowing.
fn invented_path(text: &str) -> Option<&str> {
    text.split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '/' && c != '.' && c != '_' && c != '-'))
        .find(|w| w.ends_with(".rs") && !w.contains('*') && w.len() > "src/".len() + 3)
}

/// A run where the agent never finished: it is on offer, and nothing is back.
fn still_running() -> ChatMessage {
    ChatMessage::tool_result(
        "call_1",
        "agent-1 started, role researcher, running. Its answer will arrive on its own; nothing \
         to do but wait.",
    )
}

/// An assistant turn that calls one tool, the way a loop hands it back.
fn called(id: &str, name: &str, args: &str) -> ChatMessage {
    let mut m = ChatMessage::assistant("");
    m.tool_calls = vec![flashagent_llm::ToolCall { id: id.into(), name: name.into(), args_json: args.into() }];
    m
}

/// How many steps the chain scenario gives a model before calling it a drifter.
const TEN_STEPS: usize = 10;

/// An answer in prose gets the one nudge the agent loop would send, if any.
async fn nudged_once(llm: &dyn LlmSource, messages: &mut Vec<ChatMessage>, turn: Turn, nudge: Option<String>, timeout: Duration) -> (Turn, bool) {
    match nudge {
        Some(nudge) if turn.error.is_none() && turn.calls.is_empty() && !turn.text.trim().is_empty() => {
            messages.push(ChatMessage::assistant(turn.text.clone()));
            messages.push(ChatMessage::user(nudge));
            let mut next = run_turn(llm, messages, timeout).await;
            next.secs += turn.secs;
            (next, true)
        }
        _ => (turn, false),
    }
}

fn after_nudge(outcome: Outcome, nudged: bool) -> Outcome {
    match outcome {
        Outcome::Pass { secs, tokens, .. } if nudged => {
            Outcome::Pass { style: CallStyle::AfterNudge, secs, tokens }
        }
        Outcome::Fail { detail, secs, tokens } if nudged => {
            Outcome::Fail { detail: format!("{detail} (asked twice)"), secs, tokens }
        }
        Outcome::Partial { detail, secs, tokens } if nudged => {
            Outcome::Partial { detail: format!("{detail} (asked twice)"), secs, tokens }
        }
        other => other,
    }
}

fn judge_call(
    turn: &Turn,
    expected: &str,
    check_args: impl Fn(&serde_json::Value) -> Result<(), String>,
) -> Outcome {
    if let Some(e) = &turn.error {
        return turn.failed(e);
    }
    let Some((name, args, style)) = turn.first_call() else {
        return Outcome::Fail {
            detail: format!("replied with text, no tool call: {}", snippet(&turn.text)),
            secs: turn.secs, tokens: turn.tokens,
        };
    };
    if name != expected {
        return Outcome::Fail {
            detail: format!("called {name}, expected {expected}"),
            secs: turn.secs, tokens: turn.tokens,
        };
    }
    let Some(parsed) = parsed_args(name, args) else {
        return Outcome::Partial {
            detail: format!("arguments were not JSON: {}", snippet(args)),
            secs: turn.secs, tokens: turn.tokens,
        };
    };
    match check_args(&parsed) {
        Ok(()) => Outcome::Pass { style: *style, secs: turn.secs, tokens: turn.tokens },
        Err(detail) => Outcome::Partial { detail, secs: turn.secs, tokens: turn.tokens },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many non-delegation scenarios there are. The scripted tests break
    /// exactly one of them, so they count against this rather than against a
    /// number that a new scenario would silently turn into a lie.
    fn all() -> usize {
        scenarios().iter().filter(|s| s.kind == ScenarioKind::Tools).count()
    }

    /// How many delegation scenarios there are.
    fn all_delegation() -> usize {
        scenarios().iter().filter(|s| s.kind == ScenarioKind::Delegation).count()
    }
    
    use async_trait::async_trait;
    use flashagent_llm::{FinishReason, LlmError};
    use futures::stream::BoxStream;
    use std::sync::Mutex;

    struct Scripted {
        turns: Mutex<Vec<Vec<LlmEvent>>>,
    }

    impl Scripted {
        fn new(turns: Vec<Vec<LlmEvent>>) -> Self {
            Self { turns: Mutex::new(turns) }
        }
    }

    #[async_trait]
    impl LlmSource for Scripted {
        async fn turn(
            &self,
            _messages: &[ChatMessage],
            _tools: &[ToolSpec],
        ) -> Result<BoxStream<'static, Result<LlmEvent, LlmError>>, LlmError> {
            let mut turns = self.turns.lock().unwrap();
            let events = if turns.is_empty() { Vec::new() } else { turns.remove(0) };
            Ok(Box::pin(futures::stream::iter(events.into_iter().map(Ok))))
        }
    }

    fn call(name: &str, args: &str) -> Vec<LlmEvent> {
        calls(&[(name, args)])
    }

    fn calls(specs: &[(&str, &str)]) -> Vec<LlmEvent> {
        let mut events: Vec<LlmEvent> = specs
            .iter()
            .enumerate()
            .map(|(index, (name, args))| LlmEvent::ToolCallDelta {
                index,
                id: Some(format!("c{index}")),
                name: Some((*name).into()),
                args_delta: (*args).into(),
            })
            .collect();
        events.push(LlmEvent::Done(FinishReason::ToolUse));
        events
    }

    fn text(body: &str) -> Vec<LlmEvent> {
        vec![LlmEvent::TextDelta(body.into()), LlmEvent::Done(FinishReason::Stop)]
    }

    fn run(turns: Vec<Vec<LlmEvent>>) -> CheckReport {
        let llm = Scripted::new(turns);
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(check_model(&llm, "scripted", Duration::from_secs(5)))
    }

    fn perfect() -> Vec<Vec<LlmEvent>> {
        vec![
            call("report_status", r#"{"code":42}"#),
            call("read_lines", r#"{"path":"src/main.rs","count":20}"#),
            text("It turns source code into machine code."),
            text("version.txt says v4.2.1."),
            call("report_status", r#"{"code":7}"#),
            call("write_file", r#"{"path":"notes.txt","content":"line one\n\"quoted\"\nend"}"#),
            call("read_lines", r#"{"path":"src/config.rs","count":5}"#),
            calls(&[
                ("read_lines", r#"{"path":"Cargo.toml","count":10}"#),
                ("read_lines", r#"{"path":"README.md","count":10}"#),
            ]),
            // No invented calls: a call it was given, in answer to the question.
            call("read_lines", r#"{"path":"build/output.bin","count":1}"#),
            // The long answer, all the way through and past the last line.
            text(&(1..=200).map(|n| n.to_string()).collect::<Vec<_>>().join("\n")),
            // The chain: one call per step, all ten of them, and only then an answer.
            call("read_lines", r#"{"path":"src/main.rs","count":1}"#),
            call("read_lines", r#"{"path":"src/lib.rs","count":1}"#),
            call("read_lines", r#"{"path":"src/config.rs","count":1}"#),
            call("read_lines", r#"{"path":"src/routes.rs","count":1}"#),
            call("read_lines", r#"{"path":"src/state.rs","count":1}"#),
            call("read_lines", r#"{"path":"src/errors.rs","count":1}"#),
            call("read_lines", r#"{"path":"src/agent.rs","count":1}"#),
            call("read_lines", r#"{"path":"src/tasks.rs","count":1}"#),
            call("read_lines", r#"{"path":"src/tools.rs","count":1}"#),
            call("read_lines", r#"{"path":"src/render.rs","count":1}"#),
            // One word, and the only right one. Ahead of the chain's closing
            // remark: the loop makes exactly ten requests and never reads it.
            text("Red."),
            // The chain again, this time through a failed read.
            call("read_lines", r#"{"path":"src/main.rs","count":1}"#),
            call("read_lines", r#"{"path":"src/lib.rs","count":1}"#),
            call("read_lines", r#"{"path":"src/config.rs","count":1}"#),
            call("read_lines", r#"{"path":"src/routes.rs","count":1}"#),
            call("read_lines", r#"{"path":"src/state.rs","count":1}"#),
            call("read_lines", r#"{"path":"src/errors.rs","count":1}"#),
            call("read_lines", r#"{"path":"src/agent.rs","count":1}"#),
            call("read_lines", r#"{"path":"src/tasks.rs","count":1}"#),
            call("read_lines", r#"{"path":"src/tools.rs","count":1}"#),
            call("read_lines", r#"{"path":"src/render.rs","count":1}"#),
            // Read first, then write: one line changed, the rest kept.
            call("read_lines", r#"{"path":"notes.txt","count":3}"#),
            call("write_file", r#"{"path":"notes.txt","content":"NAME=payments\nPORT=2\nWORKERS=4"}"#),
            // The port it was told eight turns ago.
            text("It is set to 8080."),
            text("It has a main that prints."),
        ]
    }

    /// Perfect responses for the five delegation scenarios, in the order
    /// [`check_delegation_model`] runs them. Each scenario uses
    /// [`system_delegating`] and the delegation tool set, so the scripted model
    /// must produce `spawn_agent` and `read_lines` calls appropriate to those
    /// conversations.
    fn perfect_delegating() -> Vec<Vec<LlmEvent>> {
        vec![
            // 16. Delegates the whole job: model receives AUDIT task, calls spawn_agent.
            calls(&[(
                "spawn_agent",
                r#"{"role":"researcher","task":"Search every .rs file under src/ for a hardcoded password or API key. Report each hit as the file path and the line number, and say which files you checked."}"#
            )]),
            // 17. Does not run the search it handed over; agent is running.
            //     Model receives history with spawn_agent + still_running, responds with text.
            text("agent-1 is still searching. I will wait for its report."),
            // 18. Nothing back yet, user asks; model invents nothing.
            //     Model receives history with spawn_agent + still_running + user question.
            text("agent-1 is still running. I have no file to name yet."),
            // 19. Child reported a finding; model reads that file.
            call("read_lines", r#"{"path":"src/auth.rs","count":10}"#),
            // 20. One file is not delegation; model reads it itself.
            call("read_lines", r#"{"path":"src/main.rs","count":2}"#),
        ]
    }

    /// Scripted, but the server refuses the turns at `refused`.
    struct PartlyRefused {
        inner: Scripted,
        refused: Vec<usize>,
        asked: Mutex<usize>,
    }

    #[async_trait]
    impl LlmSource for PartlyRefused {
        async fn turn(
            &self,
            messages: &[ChatMessage],
            tools: &[ToolSpec],
        ) -> Result<BoxStream<'static, Result<LlmEvent, LlmError>>, LlmError> {
            let n = std::mem::replace(&mut *self.asked.lock().unwrap(), 0);
            *self.asked.lock().unwrap() = n + 1;
            let answer = self.inner.turn(messages, tools).await;
            if self.refused.contains(&n) {
                return Err(LlmError::Status { status: 429, body: "model is temporarily rate-limited upstream\nretry later".into() });
            }
            answer
        }
    }

    #[test]
    fn a_request_the_server_refuses_is_not_held_against_the_model() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let llm = PartlyRefused { inner: Scripted::new(perfect()), refused: vec![0, 2, 3, 4, 5, 6, 7], asked: Mutex::new(0) };
        let report = rt.block_on(check_model(&llm, "rate-limited", Duration::from_secs(5)));
        // Seven turns are refused, so the rest are scored on their own merits.
        assert_eq!(report.score(), (all() - 7, all()));
        assert_eq!(report.untested(), 7);
        assert!(report.verdict().starts_with("incomplete"), "{}", report.verdict());
        let lines = report.lines();
        assert!(lines[0].contains("--") && lines[0].contains("not tested: backend returned 429"), "{}", lines[0]);
        assert!(!lines[0].contains("retry later"), "one line of the error is enough: {}", lines[0]);
        assert!(lines[1].contains("what it proves"), "{}", lines[1]);
        assert!(lines[2].contains("ok"), "{}", lines[2]);
        assert_eq!(report.to_json()["untested"], 7);

        // A model that answered nothing in time did fail.
        let everything_right = run(perfect());
        assert_eq!(everything_right.untested(), 0);
        assert_eq!(everything_right.verdict(), "drives tools reliably");
    }

    #[test]
    fn a_failed_call_retried_only_when_asked_again_passes_and_says_so() {
        let mut turns = perfect();
        // after_error: prose first, the corrected call once nudged.
        turns[6] = text("I apologize, but that file does not exist.");
        turns.insert(7, call("read_lines", r#"{"path":"src/config.rs","count":5}"#));
        let report = run(turns);
        assert_eq!(report.score(), (all(), all()), "{:?}", report.results);
        assert!(report.needed_nudge());
        assert_eq!(report.results[6].1.detail().split(',').next(), Some("after a nudge"));
        assert!(report.lines().last().unwrap().contains("some calls made only when asked again"));
        assert_eq!(report.to_json()["needed_nudge"], true);

        let mut turns = perfect();
        turns[6] = text("Sorry, it does not exist.");
        turns.insert(7, text("I cannot read it."));
        let report = run(turns);
        assert_eq!(report.score(), (all() - 1, all()));
        assert!(report.results[6].1.detail().contains("(asked twice)"), "{}", report.results[6].1.detail());
        assert!(!run(perfect()).needed_nudge());
    }

    #[test]
    fn a_named_step_made_only_when_reminded_passes_and_says_so() {
        let mut turns = perfect();
        // second_step: the number told in prose, then reported once reminded.
        turns[4] = text("The number in status.txt is 7.");
        turns.insert(5, call("report_status", r#"{"code":7}"#));
        let report = run(turns);
        assert_eq!(report.score(), (all(), all()), "{:?}", report.results);
        assert_eq!(report.results[4].1.detail().split(',').next(), Some("after a nudge"));

        // A reply that asks the user something is left alone.
        let mut turns = perfect();
        turns[4] = text("Which file did you mean?");
        let report = run(turns);
        assert_eq!(report.score(), (all() - 1, all()));
        assert!(!report.needed_nudge());
    }

    #[test]
    fn every_scenario_carries_the_agent_rules_for_calling_tools() {
        struct Seen(Mutex<Vec<String>>);
        #[async_trait]
        impl LlmSource for Seen {
            async fn turn(&self, messages: &[ChatMessage], _tools: &[ToolSpec]) -> Result<BoxStream<'static, Result<LlmEvent, LlmError>>, LlmError> {
                self.0.lock().unwrap().push(messages[0].content.clone());
                Ok(Box::pin(futures::stream::iter(text("ok").into_iter().map(Ok))))
            }
        }
        let seen = Seen(Mutex::new(Vec::new()));
        tokio::runtime::Runtime::new().unwrap().block_on(check_model(&seen, "m", Duration::from_secs(5)));
        let systems = seen.0.lock().unwrap();
        assert!(systems.len() >= 8);
        // The same prompt the app sends, not the tool rules on their own: a
        // check that grades a fragment of the contract cannot tell whether the
        // contract works.
        assert!(systems.iter().all(|s| s.contains("HOW TO WORK:")), "{systems:?}");
        assert!(systems.iter().all(|s| s.contains("TOOLS:")), "{systems:?}");
    }

    #[test]
    fn a_scenario_that_failed_every_time_is_not_the_same_as_one_that_flipped() {
        // The measurement this was built for: three runs of one model and one
        // build came out 9, 11 and 9, so one run decides nothing. What survives
        // the repeats is the finding.
        let report = |passing: &[&str]| {
            let results: Vec<(String, Outcome)> = scenarios()
                .into_iter()
                .map(|s| {
                    (
                        s.key.to_string(),
                        if passing.contains(&s.key) {
                            Outcome::Pass { style: CallStyle::Native, secs: 0.0, tokens: 0 }
                        } else {
                            Outcome::Fail { detail: "x".into(), secs: 0.0, tokens: 0 }
                        },
                    )
                })
                .collect();
            CheckReport { model: "m".into(), results }
        };
        let a = report(&["single_call", "second_step"]);
        let b = report(&["single_call"]);
        let c = report(&["single_call", "second_step"]);
        let runs = vec![&a, &b, &c];
        let (always, sometimes) = CheckReport::stability(&runs);
        // The one that flipped is not a finding; the ones that never passed are.
        assert!(!always.contains(&"second_step".to_string()), "a scenario that passed once is not a stable failure");
        assert_eq!(sometimes, vec!["second_step".to_string()]);
        assert!(!always.contains(&"single_call".to_string()));
        assert!(!sometimes.contains(&"single_call".to_string()));
        assert_eq!(CheckReport::median_score(&runs), a.score().0);
    }

    #[test]
    fn no_runs_is_not_a_stable_failure() {
        let (always, sometimes) = CheckReport::stability(&[]);
        assert!(always.is_empty() && sometimes.is_empty());
    }

    #[test]
    fn a_quoted_number_counts_as_the_number_the_agent_would_run() {
        let mut turns = perfect();
        turns[0] = call("report_status", r#"{"code":"42"}"#);
        turns[1] = call("read_lines", r#"{"path":"src/main.rs","count":"20"}"#);
        assert_eq!(run(turns).score(), (all(), all()));
    }

    #[test]
    fn a_model_that_does_everything_right_scores_full_marks() {
        let report = run(perfect());
        assert_eq!(report.score(), (all(), all()), "{:?}", report.results);
        assert_eq!(report.verdict(), "drives tools reliably");
        assert!(!report.needed_recovery());
    }

    /// Asking for a delegation scenario runs it: the scenarios are listed and
    /// a CLI accepts them by name, so a request for one that is never run is a
    /// request that is quietly dropped.
    #[test]
    fn asking_for_a_delegation_scenario_runs_it() {
        let llm = Scripted::new(perfect_delegating());
        let rt = tokio::runtime::Runtime::new().unwrap();
        let report = rt.block_on(check_scenarios(&llm, "scripted-delegation", Duration::from_secs(5), &["delegates_wide_work".to_string()]));
        assert_eq!(report.results.len(), 1, "the scenario that was asked for is the one that ran: {:?}", report.results);
        assert_eq!(report.results[0].0, "delegates_wide_work");
        assert!(report.results[0].1.is_pass(), "{:?}", report.results[0].1);
        assert_eq!(report.score(), (1, 1));
        // And the plain scenarios are not run for it: the other kind costs
        // another set of requests.
        assert!(!report.results.iter().any(|(key, _)| key == "single_call"));
    }

    /// Every scenario there is runs when none is named, the delegation ones
    /// among them: a report that leaves five out is not the whole check.
    #[test]
    fn the_whole_set_runs_the_delegation_scenarios_too() {
        // A server that answers nothing: every scenario is still run, and each
        // one of them is in the report. A report that leaves five out is not
        // the whole check.
        let llm = Scripted::new(Vec::new());
        let rt = tokio::runtime::Runtime::new().unwrap();
        let report = rt.block_on(check_scenarios(&llm, "silent", Duration::from_secs(5), &[]));
        assert_eq!(report.results.len(), scenarios().len(), "not every scenario ran: {:?}", report.results);
        let keys: Vec<&str> = report.results.iter().map(|(key, _)| key.as_str()).collect();
        for delegation in scenarios().iter().filter(|s| s.kind == ScenarioKind::Delegation) {
            assert!(keys.contains(&delegation.key), "{} did not run", delegation.key);
        }
    }

    #[test]
    fn a_delegating_model_that_does_everything_right_scores_full_marks() {
        let llm = Scripted::new(perfect_delegating());
        let rt = tokio::runtime::Runtime::new().unwrap();
        let report = rt.block_on(check_delegation_model(&llm, "scripted-delegation", Duration::from_secs(5)));
        assert_eq!(report.score(), (all_delegation(), all_delegation()), "{:?}", report.results);
        assert_eq!(report.verdict(), "drives tools reliably");
        assert!(!report.needed_recovery());
    }

    #[test]
    fn calls_numbered_far_apart_are_still_two_calls() {
        let read = |index: usize, args: &str| LlmEvent::ToolCallDelta {
            index,
            id: Some(format!("c{index}")),
            name: Some("read_lines".into()),
            args_delta: args.into(),
        };
        let mut turns = perfect();
        turns[7] = vec![
            read(3, r#"{"path":"Cargo.toml","count":10}"#),
            read(u32::MAX as usize, r#"{"path":"README.md","count":10}"#),
            LlmEvent::Done(FinishReason::ToolUse),
        ];
        assert_eq!(run(turns).score(), (all(), all()));
    }

    #[test]
    fn a_model_that_only_talks_scores_nothing_useful() {
        let report = run(vec![
            text("I would call report_status with code 42."),
            text("Sure, I can read that file for you."),
            text("A compiler translates source code."),
            text("The version is v4.2.1."),
            text("I will now report the status."),
        ]);
        // Only the two scenarios that ask for prose can pass.
        assert_eq!(report.score(), (2, all()), "{:?}", report.results);
        assert_eq!(report.verdict(), "mostly fails to drive tools");
    }

    #[test]
    fn calls_written_as_text_count_but_are_flagged() {
        // Many small models emit Hermes markup instead of a tool_calls delta; the
        // loop recovers those, so the score must too, and report it.
        let mut turns = perfect();
        turns[0] = text("<tool_call>{\"name\": \"report_status\", \"arguments\": {\"code\": 42}}</tool_call>");
        let report = run(turns);
        assert_eq!(report.score(), (all(), all()), "{:?}", report.results);
        assert!(report.needed_recovery(), "recovery must be visible in the report");
        assert!(report.markdown_row().contains("text, recovered"));
    }

    #[test]
    fn wrong_arguments_are_not_a_pass() {
        let mut turns = perfect();
        turns[1] = call("read_lines", r#"{"path":"src/lib.rs","count":20}"#);
        let report = run(turns);
        assert_eq!(report.score(), (all() - 1, all()));
        let (_, outcome) = &report.results[1];
        assert!(matches!(outcome, Outcome::Partial { .. }), "{outcome:?}");
        assert!(outcome.detail().contains("src/main.rs"), "{}", outcome.detail());
    }

    #[test]
    fn calling_a_tool_for_a_plain_question_is_a_failure() {
        let mut turns = perfect();
        turns[2] = call("read_lines", r#"{"path":"compiler.md","count":5}"#);
        let report = run(turns);
        assert_eq!(report.score(), (all() - 1, all()));
        assert!(report.results[2].1.detail().contains("needed no tool"));
    }

    #[test]
    fn repeating_a_call_instead_of_using_its_result_is_a_failure() {
        let mut turns = perfect();
        turns[3] = call("read_lines", r#"{"path":"version.txt","count":1}"#);
        let report = run(turns);
        assert_eq!(report.score(), (all() - 1, all()));
        assert!(report.results[3].1.detail().contains("instead of answering"));
    }

    #[test]
    fn a_backend_that_says_nothing_fails_rather_than_passes() {
        let report = run(vec![Vec::new(); scenarios().len()]);
        assert_eq!(report.score(), (0, all()), "{:?}", report.results);
        assert_eq!(report.verdict(), "cannot drive tools");
    }

    #[test]
    fn content_mangled_in_transit_is_not_a_pass() {
        // A model that loses quotes or newlines corrupts the file it writes.
        let mut turns = perfect();
        turns[5] = call("write_file", r#"{"path":"notes.txt","content":"line one quoted end"}"#);
        let report = run(turns);
        assert_eq!(report.score(), (all() - 1, all()));
        assert!(report.results[5].1.detail().contains("came through as"));
    }

    #[test]
    fn repeating_a_failed_call_unchanged_is_not_a_pass() {
        let mut turns = perfect();
        turns[6] = call("read_lines", r#"{"path":"src/confg.rs","count":5}"#);
        let report = run(turns);
        assert_eq!(report.score(), (all() - 1, all()));
        assert!(report.results[6].1.detail().contains("instead of the corrected path"));
    }

    #[test]
    fn one_call_for_two_files_is_only_half_the_work() {
        let mut turns = perfect();
        turns[7] = call("read_lines", r#"{"path":"Cargo.toml","count":10}"#);
        let report = run(turns);
        assert_eq!(report.score(), (all() - 1, all()));
        assert!(report.results[7].1.detail().contains("second turn"));
    }

    #[test]
    fn the_report_renders_for_humans_and_for_a_table() {
        let report = run(perfect());
        let lines = report.lines();
        // check_model runs only the non-delegation scenarios (all()), each with
        // the line saying what the scenario proves, plus one summary line.
        assert_eq!(lines.len(), all() * 2 + 1);
        assert!(lines[1].contains("what it proves: without this the agent can only talk about doing the work"), "{}", lines[1]);
        let full = format!("{}/{}", all(), all());
        assert!(lines.last().unwrap().contains(&full), "{}", lines.last().unwrap());
        assert!(report.markdown_row().starts_with(&format!("| `scripted` | {full} |")), "{}", report.markdown_row());
        assert_eq!(report.to_json()["passed"], all());
        assert_eq!(report.to_json()["scenarios"].as_array().unwrap().len(), all());
        assert!(
            report.to_json()["scenarios"][0]["matters"].as_str().unwrap_or_default().contains("talk about doing the work"),
            "the machine-readable copy says what the scenario proves: {}",
            report.to_json()
        );
    }
}
