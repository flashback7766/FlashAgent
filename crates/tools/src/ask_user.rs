//! `ask_user`. During `/goal` nobody may be at the keyboard, so a question
//! waits [`GOAL_QUESTION_TIMEOUT`] and then tells the model to carry on with
//! its own best choice.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use async_trait::async_trait;
use serde::Deserialize;

use crate::ToolError;

pub const GOAL_QUESTION_TIMEOUT: Duration = Duration::from_secs(120);

/// Implemented by the TUI.
#[async_trait]
pub trait QuestionGate: Send + Sync {
    /// `deadline` is when an unanswered question stops waiting, so the card can
    /// show it. Returns `(answer, is_write_in)`.
    async fn ask(
        &self,
        question: &str,
        options: Option<&[String]>,
        multi_select: bool,
        deadline: Option<std::time::Instant>,
    ) -> Result<(String, bool), String>;

    /// Open a URL or a path in the user's default application. A gate that
    /// cannot do it says so rather than pretending.
    async fn open(&self, _target: &str) -> Result<(), String> {
        Err("opening a file or URL is not available in this environment".into())
    }

    /// A one-way notice on the user's screen, with no answer to wait for.
    async fn notify(&self, _level: &str, _text: &str) -> Result<(), String> {
        Err("notices are not available in this environment".into())
    }
}

/// What a model wrote where a string belongs: `{"label": "A", "description": "…"}`
/// reads as "A — …", and any other object as its `key: value` pairs, not as JSON.
fn option_label(item: &serde_json::Value) -> String {
    let Some(map) = item.as_object() else { return item.to_string() };
    let text = |v: &serde_json::Value| match v {
        serde_json::Value::String(s) => s.trim().to_string(),
        other => other.to_string(),
    };
    let name = ["label", "title", "name", "text", "option", "value", "answer"].iter().find_map(|k| map.get(*k).map(text).filter(|t| !t.is_empty()));
    match name {
        Some(name) => match map.get("description").map(text).filter(|d| !d.is_empty()) {
            Some(desc) => format!("{name} \u{2014} {desc}"),
            None => name,
        },
        None => map.iter().map(|(k, v)| format!("{k}: {}", text(v))).collect::<Vec<_>>().join("; "),
    }
}

/// Accepts a list of strings or a comma-separated string.
fn deserialize_flexible_options<'de, D>(deserializer: D) -> Result<Option<Vec<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let opt = Option::<serde_json::Value>::deserialize(deserializer)?;
    let Some(v) = opt else { return Ok(None) };
    match v {
        serde_json::Value::Array(arr) => {
            let mut res = Vec::new();
            for item in arr {
                if let Some(s) = item.as_str() {
                    let t = s.trim();
                    if !t.is_empty() {
                        res.push(t.to_string());
                    }
                } else if !item.is_null() {
                    res.push(option_label(&item));
                }
            }
            Ok((!res.is_empty()).then_some(res))
        }
        serde_json::Value::String(s) => {
            let parts: Vec<String> = s
                .split(',')
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .collect();
            Ok((!parts.is_empty()).then_some(parts))
        }
        _ => Ok(None),
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(from = "RawQuestionItem")]
pub struct QuestionItem {
    pub question: String,
    /// Up to 10.
    pub options: Option<Vec<String>>,
    pub multi_select: Option<bool>,
}

/// Claude-style items carry a short `header` beside the question; as an alias
/// of `question` it made such an item a duplicate field and failed the call.
#[derive(Deserialize)]
struct RawQuestionItem {
    #[serde(default, alias = "prompt", alias = "title", alias = "text")]
    question: Option<String>,
    #[serde(default)]
    header: Option<String>,
    #[serde(default, deserialize_with = "deserialize_flexible_options", alias = "choices", alias = "items")]
    options: Option<Vec<String>>,
    #[serde(default, alias = "is_multi_select", alias = "multiple")]
    multi_select: Option<bool>,
}

impl From<RawQuestionItem> for QuestionItem {
    fn from(raw: RawQuestionItem) -> Self {
        Self { question: raw.question.or(raw.header).unwrap_or_default(), options: raw.options, multi_select: raw.multi_select }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum QuestionItemOrString {
    Item(QuestionItem),
    Simple(String),
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct AskUserArgs {
    /// Single-question mode.
    #[serde(default, alias = "prompt", alias = "title", alias = "text")]
    pub question: Option<String>,
    #[serde(default, deserialize_with = "deserialize_flexible_options", alias = "choices")]
    pub options: Option<Vec<String>>,
    #[serde(default, alias = "is_multi_select", alias = "multiple")]
    pub multi_select: Option<bool>,
    #[serde(default, alias = "items")]
    pub questions: Option<Vec<QuestionItemOrString>>,
}

pub async fn run_ask_user(
    gate: Option<&Arc<dyn QuestionGate>>,
    is_goal_mode: &Arc<AtomicBool>,
    args: AskUserArgs,
) -> Result<String, ToolError> {
    run_ask_user_with_deadline(gate, is_goal_mode, args, None, GOAL_QUESTION_TIMEOUT).await
}

/// With the `/goal` wait as a parameter, so tests need not wait two minutes.
#[cfg(test)]
async fn run_ask_user_within(
    gate: Option<&Arc<dyn QuestionGate>>,
    is_goal_mode: &Arc<AtomicBool>,
    args: AskUserArgs,
    goal_timeout: Duration,
) -> Result<String, ToolError> {
    run_ask_user_with_deadline(gate, is_goal_mode, args, None, goal_timeout).await
}

async fn run_ask_user_with_deadline(
    gate: Option<&Arc<dyn QuestionGate>>,
    is_goal_mode: &Arc<AtomicBool>,
    args: AskUserArgs,
    explicit_deadline: Option<std::time::Instant>,
    goal_timeout: Duration,
) -> Result<String, ToolError> {
    // One deadline for the whole call, not one per question.
    // An explicit timeout_secs applies even outside /goal; in /goal the
    // earlier of the two bounds applies so autonomous runs never hang.
    let goal_deadline = is_goal_mode
        .load(Ordering::Relaxed)
        .then(|| tokio::time::Instant::now() + goal_timeout);
    let explicit = explicit_deadline.map(tokio::time::Instant::from_std);
    let deadline = match (goal_deadline, explicit) {
        (Some(g), Some(e)) => Some(g.min(e)),
        (Some(g), None) => Some(g),
        (None, Some(e)) => Some(e),
        (None, None) => None,
    };
    // What is said when nobody answers is how long it really waited, not the
    // limit it was given.
    let started = std::time::Instant::now();

    let gate = gate.ok_or_else(|| {
        ToolError::Other("interactive question gate is not available in this environment".into())
    })?;

    let mut items: Vec<QuestionItem> = Vec::new();
    if let Some(qs) = args.questions {
        for q in qs {
            match q {
                QuestionItemOrString::Item(item) => {
                    if !item.question.trim().is_empty() {
                        items.push(item);
                    }
                }
                QuestionItemOrString::Simple(s) => {
                    if !s.trim().is_empty() {
                        items.push(QuestionItem {
                            question: s,
                            options: None,
                            multi_select: None,
                        });
                    }
                }
            }
        }
    }
    if items.is_empty() {
        if let Some(q) = args.question {
            if !q.trim().is_empty() {
                items.push(QuestionItem {
                    question: q,
                    options: args.options,
                    multi_select: args.multi_select,
                });
            }
        }
    }

    if items.is_empty() {
        return Err(ToolError::Other("`question` or `questions` cannot be empty".into()));
    }

    // 1..10 options; extra ones are cut.
    for item in &mut items {
        if let Some(ref mut opts) = item.options {
            if opts.is_empty() {
                item.options = None;
            } else if opts.len() > 10 {
                opts.truncate(10);
            }
        }
    }

    let mut answered: Vec<String> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let question = item.question.trim();
        let multi_select = item.multi_select.unwrap_or(false);
        let asked = gate.ask(question, item.options.as_deref(), multi_select, deadline.map(|d| d.into_std()));
        let reply = match deadline {
            Some(d) => match tokio::time::timeout_at(d, asked).await {
                Ok(reply) => reply,
                // Dropping the pending ask takes its card off the screen.
                Err(_) => return Ok(no_answer(&answered, started.elapsed())),
            },
            None => asked.await,
        };
        let (answer, is_write_in) = match reply {
            Ok(reply) => reply,
            // What was answered before still counts.
            Err(why) if !answered.is_empty() => return Err(ToolError::Other(format!("{why}\nAnswered before that:\n{}", answered.join("\n")))),
            Err(why) => return Err(ToolError::Other(why)),
        };

        let answer_trimmed = answer.trim();
        let final_answer = if is_write_in {
            format!("{answer_trimmed} (write-in)")
        } else {
            answer_trimmed.to_string()
        };
        answered.push(if items.len() == 1 { final_answer } else { format!("{}. {}: {}", i + 1, question, final_answer) });
    }
    Ok(answered.join("\n"))
}

fn no_answer(answered: &[String], waited: Duration) -> String {
    let waited = if waited < Duration::from_secs(1) {
        "less than a second".to_string()
    } else {
        let secs = waited.as_secs();
        if secs >= 60 && secs.is_multiple_of(60) { format!("{} minutes", secs / 60) } else { format!("{secs} seconds") }
    };
    let mut out = String::new();
    if !answered.is_empty() {
        out.push_str(&format!("Answered before the user went quiet:\n{}\n\n", answered.join("\n")));
    }
    out.push_str(&format!(
        "No answer within {waited}: the user is not at the keyboard. Choose the most reasonable \
         option yourself, carry on, and name that choice in your final summary."
    ));
    out
}


// ---------------------------------------------------------------------------
// user_interaction: one tool, several ways to reach the person.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
pub struct StepItem {
    pub title: String,
    #[serde(default)]
    pub body: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(from = "RawUserInteractionArgs")]
pub struct UserInteractionArgs {
    /// ask | steps
    pub mode: String,
    /// Why the person is being asked; shown above the card.
    pub why: Option<String>,
    pub ask: AskUserArgs,
    /// ask: alias for the question some models send.
    pub prompt: Option<String>,
    pub multiple: Option<bool>,
    /// A deadline for an ordinary turn too.
    pub timeout_secs: Option<u64>,
    /// steps: a title for the card.
    pub title: Option<String>,
    pub steps: Vec<StepItem>,
    pub allow_back: Option<bool>,
    /// ask: alias for the question some models send.
    pub text: Option<String>,
}

/// Outer fields like `prompt`, `title`, `text` and `multiple` shadow
/// `AskUserArgs`'s `#[serde(flatten)]` aliases during deserialization.
/// Decoding into this raw struct first lets `From` forward those fields into
/// `ask` whenever `mode == "ask"`.
#[derive(Deserialize)]
struct RawUserInteractionArgs {
    #[serde(default = "default_interaction_mode")]
    mode: String,
    #[serde(default)]
    why: Option<String>,
    #[serde(flatten)]
    ask: AskUserArgs,
    #[serde(default)]
    prompt: Option<String>,
    #[serde(default)]
    multiple: Option<bool>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    steps: Vec<StepItem>,
    #[serde(default)]
    allow_back: Option<bool>,
    #[serde(default)]
    text: Option<String>,
}

fn default_interaction_mode() -> String {
    "ask".to_string()
}

impl From<RawUserInteractionArgs> for UserInteractionArgs {
    fn from(raw: RawUserInteractionArgs) -> Self {
        let mut ask = raw.ask;
        if raw.mode.trim().eq_ignore_ascii_case("ask") {
            let non_empty = |opt: &Option<String>| opt.as_ref().filter(|s| !s.trim().is_empty()).cloned();
            if ask.question.as_deref().is_none_or(|q| q.trim().is_empty()) {
                ask.question = non_empty(&raw.prompt)
                    .or_else(|| non_empty(&raw.title))
                    .or_else(|| non_empty(&raw.text));
            }
            if ask.multi_select.is_none() {
                ask.multi_select = raw.multiple;
            }
        }
        Self {
            mode: raw.mode,
            why: raw.why,
            ask,
            prompt: raw.prompt,
            multiple: raw.multiple,
            // Harness owns user-interaction timeouts; ignore any model-supplied value.
            timeout_secs: None,
            title: raw.title,
            steps: raw.steps,
            allow_back: raw.allow_back,
            text: raw.text,
        }
    }
}

/// One entry point for the person at the keyboard.
pub async fn run_user_interaction(
    _cwd: &std::path::Path,
    gate: Option<&Arc<dyn QuestionGate>>,
    is_goal_mode: &Arc<AtomicBool>,
    args: UserInteractionArgs,
    goal_timeout: Duration,
) -> Result<String, ToolError> {
    let gate = gate.ok_or_else(|| {
        ToolError::Other("interactive question gate is not available in this environment".into())
    })?;
    let mode = if args.mode.trim().is_empty() {
        "ask".to_string()
    } else {
        args.mode.trim().to_ascii_lowercase()
    };
    let why = args.why.as_deref().map(str::trim).filter(|w| !w.is_empty());
    let deadline = args.timeout_secs.map(|s| std::time::Instant::now() + Duration::from_secs(s.min(3600)));

    match mode.as_str() {
        "ask" => {
            let mut ask = args.ask;
            if ask.question.as_deref().is_none_or(|q| q.trim().is_empty()) {
                ask.question = args
                    .prompt
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| args.title.filter(|s| !s.trim().is_empty()))
                    .or_else(|| args.text.filter(|s| !s.trim().is_empty()));
            }
            if ask.multi_select.is_none() {
                ask.multi_select = args.multiple;
            }
            if let Some(why) = why {
                if let Some(question) = ask.question.as_mut() {
                    *question = format!("{why}\n\n{question}");
                }
                if let Some(items) = ask.questions.as_mut() {
                    for item in items {
                        match item {
                            QuestionItemOrString::Item(q) => q.question = format!("{why}\n\n{}", q.question),
                            QuestionItemOrString::Simple(q) => *q = format!("{why}\n\n{q}"),
                        }
                    }
                }
            }
            run_ask_user_with_deadline(Some(gate), is_goal_mode, ask, deadline, goal_timeout).await
        }
        other => Err(ToolError::Other(format!(
            "user_interaction: mode '{other}' is not supported; pass questions: [...] to ask the user"
        ))),
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    struct MockGate {
        responses: parking_lot::Mutex<Vec<(String, bool)>>,
    }

    impl MockGate {
        fn single(resp: (String, bool)) -> Self {
            Self {
                responses: parking_lot::Mutex::new(vec![resp]),
            }
        }

        fn multiple(resps: Vec<(String, bool)>) -> Self {
            Self {
                responses: parking_lot::Mutex::new(resps),
            }
        }
    }

    #[async_trait]
    impl QuestionGate for MockGate {
        async fn ask(
            &self,
            _question: &str,
            _options: Option<&[String]>,
            _multi_select: bool,
            _deadline: Option<std::time::Instant>,
        ) -> Result<(String, bool), String> {
            let mut lock = self.responses.lock();
            if lock.is_empty() {
                Ok(("default".into(), false))
            } else {
                Ok(lock.remove(0))
            }
        }
    }

    /// Answers the first `answers` questions, then never again: the user who
    /// walked away mid-run. Records the deadline it was given.
    struct WalksAwayGate {
        answers: parking_lot::Mutex<usize>,
        deadline_seen: parking_lot::Mutex<Option<std::time::Instant>>,
    }

    #[async_trait]
    impl QuestionGate for WalksAwayGate {
        async fn ask(
            &self,
            _question: &str,
            _options: Option<&[String]>,
            _multi_select: bool,
            deadline: Option<std::time::Instant>,
        ) -> Result<(String, bool), String> {
            *self.deadline_seen.lock() = deadline;
            let answer_now = {
                let mut left = self.answers.lock();
                let yes = *left > 0;
                *left = left.saturating_sub(1);
                yes
            };
            if answer_now {
                return Ok(("SQLite".into(), false));
            }
            std::future::pending().await
        }
    }

    fn database_question() -> AskUserArgs {
        AskUserArgs {
            question: Some("Choose a database".into()),
            options: Some(vec!["SQLite".into(), "Postgres".into()]),
            multi_select: None,
            questions: None,
        }
    }

    fn interaction(mode: &str) -> UserInteractionArgs {
        UserInteractionArgs { mode: mode.to_string(), ..Default::default() }
    }

    fn temp_dir() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[tokio::test]
    async fn removed_modes_are_refused() {
        let gate: Arc<dyn QuestionGate> = Arc::new(MockGate::single(("Done".into(), false)));
        let cwd = temp_dir();
        for mode in ["steps", "attach", "handoff", "open", "form", "notify"] {
            let err = run_user_interaction(cwd.path(), Some(&gate), &Arc::new(AtomicBool::new(false)), interaction(mode), Duration::from_secs(1))
                .await
                .unwrap_err()
                .to_string();
            assert!(err.contains("not supported"), "{mode}: {err}");
        }
    }

    #[tokio::test]
    async fn during_a_goal_a_question_is_still_asked_and_answered() {
        let gate: Arc<dyn QuestionGate> = Arc::new(MockGate::single(("Option 1".into(), false)));
        let goal_flag = Arc::new(AtomicBool::new(true));
        let res = run_ask_user(Some(&gate), &goal_flag, database_question()).await.unwrap();
        assert_eq!(res, "Option 1");
    }

    #[tokio::test]
    async fn during_a_goal_an_unanswered_question_lets_the_run_carry_on() {
        let concrete = Arc::new(WalksAwayGate { answers: parking_lot::Mutex::new(0), deadline_seen: parking_lot::Mutex::new(None) });
        let gate: Arc<dyn QuestionGate> = concrete.clone();
        let goal_flag = Arc::new(AtomicBool::new(true));
        let started = std::time::Instant::now();
        let res = run_ask_user_within(Some(&gate), &goal_flag, database_question(), Duration::from_millis(80))
            .await
            .expect("an unanswered question is not an error: the run goes on");
        assert!(res.contains("No answer within"), "{res}");
        assert!(res.contains("Choose the most reasonable option yourself"), "{res}");
        // How long it really waited, not the limit it was given.
        assert!(res.contains("less than a second"), "{res}");
        assert!(!res.contains("2 minutes"), "{res}");
        assert!(started.elapsed() < Duration::from_secs(5), "it must stop waiting at the deadline");
        assert!(concrete.deadline_seen.lock().is_some(), "the card is told when it stops waiting");
    }

    #[tokio::test]
    async fn answers_given_before_the_user_went_quiet_are_kept() {
        let gate: Arc<dyn QuestionGate> =
            Arc::new(WalksAwayGate { answers: parking_lot::Mutex::new(1), deadline_seen: parking_lot::Mutex::new(None) });
        let goal_flag = Arc::new(AtomicBool::new(true));
        let args = AskUserArgs {
            question: None,
            options: None,
            multi_select: None,
            questions: Some(vec![
                QuestionItemOrString::Simple("Which database?".into()),
                QuestionItemOrString::Simple("Which port?".into()),
            ]),
        };
        let res = run_ask_user_within(Some(&gate), &goal_flag, args, Duration::from_millis(80)).await.unwrap();
        assert!(res.contains("1. Which database?: SQLite"), "{res}");
        assert!(res.contains("No answer within"), "{res}");
    }

    #[tokio::test]
    async fn a_question_closed_after_another_was_answered_keeps_that_answer() {
        // Answers the first question, then the user closes the card.
        struct ClosesSecond(parking_lot::Mutex<usize>);
        #[async_trait]
        impl QuestionGate for ClosesSecond {
            async fn ask(&self, _q: &str, _o: Option<&[String]>, _m: bool, _d: Option<std::time::Instant>) -> Result<(String, bool), String> {
                let mut asked = self.0.lock();
                *asked += 1;
                if *asked == 1 { Ok(("SQLite".into(), false)) } else { Err("the user closed the question without answering.".into()) }
            }
        }
        let gate: Arc<dyn QuestionGate> = Arc::new(ClosesSecond(parking_lot::Mutex::new(0)));
        let args = AskUserArgs {
            question: None,
            options: None,
            multi_select: None,
            questions: Some(vec![QuestionItemOrString::Simple("Which database?".into()), QuestionItemOrString::Simple("Which port?".into())]),
        };
        let err = run_ask_user(Some(&gate), &Arc::new(AtomicBool::new(false)), args).await.unwrap_err().to_string();
        assert!(err.contains("closed the question without answering"), "{err}");
        assert!(err.contains("1. Which database?: SQLite"), "{err}");
    }

    #[tokio::test]
    async fn outside_a_goal_a_question_waits_for_as_long_as_it_takes() {
        let concrete = Arc::new(WalksAwayGate { answers: parking_lot::Mutex::new(0), deadline_seen: parking_lot::Mutex::new(None) });
        let gate: Arc<dyn QuestionGate> = concrete.clone();
        let goal_flag = Arc::new(AtomicBool::new(false));
        let waited = tokio::time::timeout(
            Duration::from_millis(300),
            run_ask_user_within(Some(&gate), &goal_flag, database_question(), Duration::from_millis(80)),
        )
        .await;
        assert!(waited.is_err(), "the goal wait must not apply to an ordinary chat question");
        assert!(concrete.deadline_seen.lock().is_none());
    }

    #[tokio::test]
    async fn ask_user_choice_selection() {
        let gate: Arc<dyn QuestionGate> = Arc::new(MockGate::single(("SQLite".into(), false)));
        let goal_flag = Arc::new(AtomicBool::new(false));

        let res = run_ask_user(
            Some(&gate),
            &goal_flag,
            AskUserArgs {
                question: Some("Choose a database".into()),
                options: Some(vec!["SQLite".into(), "Postgres".into()]),
                multi_select: None,
                questions: None,
            },
        )
        .await
        .unwrap();

        assert_eq!(res, "SQLite");
    }

    #[tokio::test]
    async fn ask_user_write_in_appends_tag() {
        let gate: Arc<dyn QuestionGate> = Arc::new(MockGate::single(("DuckDB".into(), true)));
        let goal_flag = Arc::new(AtomicBool::new(false));

        let res = run_ask_user(
            Some(&gate),
            &goal_flag,
            AskUserArgs {
                question: Some("Choose a database".into()),
                options: Some(vec!["SQLite".into(), "Postgres".into()]),
                multi_select: None,
                questions: None,
            },
        )
        .await
        .unwrap();

        assert_eq!(res, "DuckDB (write-in)");
    }

    #[tokio::test]
    async fn ask_user_accepts_single_and_many_options_without_error() {
        let gate: Arc<dyn QuestionGate> = Arc::new(MockGate::single(("Answer".into(), false)));
        let goal_flag = Arc::new(AtomicBool::new(false));

        let res_single = run_ask_user(
            Some(&gate),
            &goal_flag,
            AskUserArgs {
                question: Some("Valid question".into()),
                options: Some(vec!["Single option".into()]),
                multi_select: None,
                questions: None,
            },
        )
        .await;
        assert!(res_single.is_ok());

        let res_many = run_ask_user(
            Some(&gate),
            &goal_flag,
            AskUserArgs {
                question: Some("Valid question".into()),
                options: Some(vec![
                    "1".into(), "2".into(), "3".into(), "4".into(),
                    "5".into(), "6".into(), "7".into(),
                ]),
                multi_select: Some(true),
                questions: None,
            },
        )
        .await;
        assert!(res_many.is_ok());
    }

    #[tokio::test]
    async fn ask_user_multi_questions_sequential() {
        let gate: Arc<dyn QuestionGate> = Arc::new(MockGate::multiple(vec![
            ("Python".into(), false),
            ("arrays".into(), false),
            ("coding challenge".into(), false),
        ]));
        let goal_flag = Arc::new(AtomicBool::new(false));

        let res = run_ask_user(
            Some(&gate),
            &goal_flag,
            AskUserArgs {
                question: None,
                options: None,
                multi_select: None,
                questions: Some(vec![
                    QuestionItemOrString::Item(QuestionItem {
                        question: "Language?".into(),
                        options: Some(vec!["Python".into(), "Rust".into(), "Go".into()]),
                        multi_select: None,
                    }),
                    QuestionItemOrString::Item(QuestionItem {
                        question: "Topic?".into(),
                        options: Some(vec!["arrays".into(), "strings".into()]),
                        multi_select: None,
                    }),
                    QuestionItemOrString::Item(QuestionItem {
                        question: "Format?".into(),
                        options: Some(vec!["coding challenge".into(), "quiz".into()]),
                        multi_select: None,
                    }),
                ]),
            },
        )
        .await
        .unwrap();

        assert!(res.contains("1. Language?: Python"));
        assert!(res.contains("2. Topic?: arrays"));
        assert!(res.contains("3. Format?: coding challenge"));
    }

    #[test]
    fn an_option_written_as_an_object_is_shown_as_words_not_json() {
        let parsed: QuestionItem = serde_json::from_str(
            r#"{"question":"Which?","options":[{"label":"Fix the test","description":"edit the expectation"},{"old_string":"a","new_string":"b"},"Skip"]}"#,
        )
        .unwrap();
        assert_eq!(
            parsed.options,
            Some(vec!["Fix the test \u{2014} edit the expectation".to_string(), "new_string: b; old_string: a".to_string(), "Skip".to_string()])
        );
    }

    #[test]
    fn ask_user_deserializes_comma_options_and_aliases() {
        let json = r#"{"prompt": "Pick a tool", "choices": "git, cargo, rustc"}"#;
        let parsed: AskUserArgs = serde_json::from_str(json).unwrap();
        assert_eq!(parsed.question.as_deref(), Some("Pick a tool"));
        let claude: AskUserArgs = serde_json::from_str(
            r#"{"questions":[{"question":"Which database?","header":"Database","options":["Postgres","SQLite"]},{"header":"Only a header"}]}"#,
        )
        .expect("a header beside the question is not a duplicate field");
        let questions: Vec<String> = claude.questions.unwrap().into_iter().map(|q| match q {
            QuestionItemOrString::Item(item) => item.question,
            QuestionItemOrString::Simple(s) => s,
        }).collect();
        assert_eq!(questions, vec!["Which database?", "Only a header"]);
        assert_eq!(
            parsed.options,
            Some(vec!["git".into(), "cargo".into(), "rustc".into()])
        );
    }

    #[test]
    fn user_interaction_ask_mode_preserves_shadowed_aliases() {
        let from_prompt: UserInteractionArgs = serde_json::from_str(
            r#"{"mode":"ask","prompt":"Pick one","multiple":true,"choices":"a, b"}"#,
        )
        .unwrap();
        assert_eq!(from_prompt.ask.question.as_deref(), Some("Pick one"));
        assert_eq!(from_prompt.ask.multi_select, Some(true));
        assert_eq!(from_prompt.ask.options, Some(vec!["a".into(), "b".into()]));

        let from_title: UserInteractionArgs =
            serde_json::from_str(r#"{"mode":"ask","title":"Title question"}"#).unwrap();
        assert_eq!(from_title.ask.question.as_deref(), Some("Title question"));

        let from_text: UserInteractionArgs =
            serde_json::from_str(r#"{"mode":"ask","text":"Text question"}"#).unwrap();
        assert_eq!(from_text.ask.question.as_deref(), Some("Text question"));
    }

    #[tokio::test]
    async fn ask_mode_honors_explicit_timeout_secs() {
        let concrete = Arc::new(WalksAwayGate {
            answers: parking_lot::Mutex::new(0),
            deadline_seen: parking_lot::Mutex::new(None),
        });
        let gate: Arc<dyn QuestionGate> = concrete.clone();
        let cwd = temp_dir();
        let mut args = interaction("ask");
        args.ask = database_question();
        args.timeout_secs = Some(0);
        let started = std::time::Instant::now();
        let res = run_user_interaction(
            cwd.path(),
            Some(&gate),
            &Arc::new(AtomicBool::new(false)),
            args,
            Duration::from_secs(120),
        )
        .await
        .unwrap();
        assert!(res.contains("No answer within"), "{res}");
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(concrete.deadline_seen.lock().is_some(), "deadline was not forwarded to gate");
    }
}
