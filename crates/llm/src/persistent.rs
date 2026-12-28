//! Per-task time and the optional FlashInference Chat Completions extension.
//! State is local to a turn. No control token or server payload is replayed.
use std::time::Duration;
use tokio::time::Instant;
use serde_json::Value;

pub const DAY: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FlashInference {
    pub remaining_ms: bool,
    pub model_selects_effort: bool,
}

impl FlashInference {
    pub(crate) fn tool_progress(model: &Value) -> bool {
        model.pointer("/capabilities/tool_progress").is_some_and(|p|
            p["provider"] == "flashinference" && p["version"].as_u64() == Some(1) && p["supported"] == true
        )
    }

    pub(crate) fn parse(model: &Value) -> Option<Self> {
        let p = model.pointer("/capabilities/persistent")?;
        if p["provider"] != "flashinference" || p["version"].as_u64() != Some(1) || p["supported"] != true {
            return None;
        }
        Some(Self {
            remaining_ms: p["remaining_ms"] == true,
            model_selects_effort: p["model_selects_effort"] == true,
        })
    }
}

/// The same instant travels with all tool rounds, retries and compactions.
/// An upper bound only. Completion need not use any of the remaining time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskWindow {
    until: Instant,
    hosted: Option<bool>,
    fresh: bool,
}

impl TaskWindow {
    pub fn new(budget: Option<Duration>) -> Self {
        Self { until: Instant::now() + budget.unwrap_or(DAY).min(DAY), hosted: None, fresh: false }
    }

    /// Bind the transport for one foreground loop. A late model list must
    /// never install two sets of clock and checkpoint tools.
    pub fn for_request(self, hosted: bool, fresh: bool) -> Self {
        Self { hosted: Some(hosted), fresh, ..self }
    }

    pub(crate) fn hosted(self) -> Option<bool> { self.hosted }
    pub(crate) fn fresh(self) -> bool { self.fresh }

    pub fn limited_to(self, budget: Duration) -> Self {
        Self { until: self.until.min(Self::new(Some(budget)).until), ..self }
    }

    pub fn remaining(self) -> Duration {
        self.until.saturating_duration_since(Instant::now())
    }

    pub fn remaining_ms(self) -> u64 {
        self.remaining().as_millis() as u64
    }

    pub async fn expired(self) {
        tokio::time::sleep_until(self.until).await
    }
}

/// No arbitrary text from a model, session key or steering credential belongs
/// on the event bus, on disk, in a transcript, or in a terminal escape sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskEvent {
    Started { server: bool, remaining_ms: u64 },
    Effort { level: &'static str, selector_ms: u64 },
    Checkpoint,
    /// Local accounting only. A server cannot raise the remaining budget.
    Spent { output: i64 },
    Waiting { duration_ms: u64 },
    Resumed,
    Verifying,
    Expired,
}

impl TaskEvent {
    pub(crate) fn from_chunk(chunk: &Value) -> Option<Self> {
        let p = chunk.get("persistent")?;
        if p["state"] == "reasoning_deadline_exceeded"
            || chunk.pointer("/incomplete_details/reason").and_then(Value::as_str) == Some("reasoning_deadline_exceeded")
        {
            return Some(Self::Expired);
        }
        let data = &p["data"];
        let milliseconds = |name: &str| data[name].as_u64().filter(|v| *v <= DAY.as_millis() as u64);
        match p["phase"].as_str()? {
            "started" => Some(Self::Started { server: true, remaining_ms: milliseconds("remaining_ms")? }),
            "effort" if data["source"] == "model" => {
                let level = match data["level"].as_str()? {
                    "low" => "low",
                    "high" => "high",
                    "xhigh" => "xhigh",
                    _ => return None,
                };
                let selector_ms = data["selector_ms"].as_f64().unwrap_or(0.).clamp(0., DAY.as_millis() as f64).round() as u64;
                Some(Self::Effort { level, selector_ms })
            }
            "working" => Some(Self::Checkpoint),
            "sleeping" => Some(Self::Waiting { duration_ms: milliseconds("duration_ms")? }),
            "awake" | "steered" | "continuing" => Some(Self::Resumed),
            "verifying" => Some(Self::Verifying),
            _ => None,
        }
    }
}
