//! Wire types shared by all backends, protocol-free.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::Tool => "tool",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// Raw JSON text, parsed by the tool layer.
    pub args_json: String,
}

#[derive(Debug, Clone)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters_json: String,
}

#[derive(Debug, Clone)]
pub struct ChatMessage {
    pub role: Role,
    pub content: String,
    pub reasoning: Option<String>,
    pub tool_call_id: Option<String>,
    pub tool_calls: Vec<ToolCall>,
    /// `data:` URLs. A model that cannot see images never receives them.
    pub images: Vec<String>,
    /// What the API wants back verbatim with this message on the next request
    /// (Anthropic's signed thinking blocks, Gemini's thought signatures). A JSON
    /// object whose `protocol` key names the protocol that wrote it; every other
    /// protocol ignores it, so a change of provider mid-session is harmless.
    pub replay: Option<serde_json::Value>,
}

impl ChatMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: Role::System,
            content: content.into(),
            reasoning: None,
            tool_call_id: None,
            tool_calls: Vec::new(),
            images: Vec::new(),
            replay: None,
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: Role::User,
            content: content.into(),
            reasoning: None,
            tool_call_id: None,
            tool_calls: Vec::new(),
            images: Vec::new(),
            replay: None,
        }
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: Role::Assistant,
            content: content.into(),
            reasoning: None,
            tool_call_id: None,
            tool_calls: Vec::new(),
            images: Vec::new(),
            replay: None,
        }
    }

    pub fn tool_result(tool_call_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            role: Role::Tool,
            content: content.into(),
            reasoning: None,
            tool_call_id: Some(tool_call_id.into()),
            tool_calls: Vec::new(),
            images: Vec::new(),
            replay: None,
        }
    }
}

/// Speculative decoding (MTP) draft stats.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MtpStats {
    pub total_draft_tokens: u64,
    pub accepted_draft_tokens: u64,
}

impl MtpStats {
    pub fn acceptance_rate(&self) -> f64 {
        if self.total_draft_tokens == 0 {
            0.0
        } else {
            (self.accepted_draft_tokens as f64 / self.total_draft_tokens as f64) * 100.0
        }
    }
}

/// Which generated text has a matching server token count for calibration.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CompletionMeasurement {
    #[default]
    Full,
    /// Visible output calibrated by the adapter before any loop/UI rewriting.
    Text(i64),
    /// The reported output includes content whose exact text is not available.
    Unavailable,
}

/// `None` when the backend did not report.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Usage {
    pub prompt: Option<i64>,
    pub completion: Option<i64>,
    /// Calibration never changes the full completion charged to the turn.
    pub completion_measurement: CompletionMeasurement,
    /// Prefix cache reuse (f_keep).
    pub cached: Option<i64>,
    /// Prompt tokens the provider wrote into its cache for this request
    /// (Anthropic's `cache_creation_input_tokens`). Most APIs report only the
    /// reads, so this stays `None` where the number does not exist.
    pub cache_written: Option<i64>,
    /// Thinking tokens inside `completion`, when the API counts them apart:
    /// OpenAI's `completion_tokens_details.reasoning_tokens`, Responses'
    /// `output_tokens_details`, Gemini's `thoughtsTokenCount`.
    pub reasoning: Option<i64>,
    pub mtp: Option<MtpStats>,
    /// What the turn cost, in the account's own currency, when the backend
    /// prices it (OpenRouter sends `usage.cost`). A local server prices nothing,
    /// so this stays `None` there rather than being guessed from token counts.
    pub cost: Option<f64>,
    /// What the provider behind the gateway charged, when it says.
    pub cost_details: Option<CostDetails>,
    /// What OpenCode's gateway counted this turn against the plan's monthly
    /// allowance, in dollars at official prices. A subscription bills no
    /// per-turn cost, so this is the figure that says what was spent.
    pub allowance: Option<f64>,
}

impl Usage {
    /// Frames within one response carry snapshots, not additional bills.
    pub fn merge_latest(&mut self, other: Self) {
        if other.prompt.is_some() { self.prompt = other.prompt; }
        if other.completion.is_some() { self.completion = other.completion; }
        if other.cached.is_some() { self.cached = other.cached; }
        if other.cache_written.is_some() { self.cache_written = other.cache_written; }
        if other.reasoning.is_some() { self.reasoning = other.reasoning; }
        if other.mtp.is_some() { self.mtp = other.mtp; }
        if other.cost.is_some() { self.cost = other.cost; }
        if other.cost_details.is_some() { self.cost_details = other.cost_details; }
        if other.allowance.is_some() { self.allowance = other.allowance; }
        self.completion_measurement = other.completion_measurement;
    }

    pub(crate) fn normalized(mut self) -> Self {
        self.prompt = self.prompt.filter(|n| *n >= 0);
        self.completion = self.completion.filter(|n| *n >= 0);
        self.cached = self.cached.filter(|n| *n >= 0).map(|n| self.prompt.map_or(n, |p| n.min(p)));
        self.cache_written = self.cache_written.filter(|n| *n >= 0).map(|n| self.prompt.map_or(n, |p| n.min(p)));
        self.reasoning = self.reasoning.filter(|n| *n >= 0);
        self.cost = self.cost.filter(|n| n.is_finite() && *n >= 0.0);
        self.allowance = self.allowance.filter(|n| n.is_finite() && *n >= 0.0);
        if let Some(details) = &mut self.cost_details {
            details.upstream_cost = details.upstream_cost.filter(|n| n.is_finite() && *n >= 0.0);
        }
        self
    }
}

pub(crate) fn allowance_in(value: &serde_json::Value) -> Option<f64> {
    value.pointer("/opencode/allowance").and_then(serde_json::Value::as_f64).filter(|n| n.is_finite() && *n >= 0.0)
}

/// What a gateway says the provider behind it charged: the turn's own price,
/// apart from what the gateway added for itself.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CostDetails {
    /// The upstream provider's own price for the turn.
    pub upstream_cost: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinishReason {
    Stop,
    ToolUse,
    Length,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LlmEvent {
    TextDelta(String),
    ReasoningDelta(String),
    /// Concatenate `args_delta` per `index`.
    ToolCallDelta {
        index: usize,
        /// The id of the call, as far as it is known: a fragment that brings
        /// one repeats it, and one that brings none keeps the earlier.
        id: Option<String>,
        /// The name of the call, as far as it is known.
        name: Option<String>,
        args_delta: String,
    },
    /// May arrive anywhere, usually at the end.
    Usage(Usage),
    /// The whole replay state for the message being streamed (see
    /// [`ChatMessage::replay`]); a later one replaces an earlier one.
    Replay(serde_json::Value),
    Done(FinishReason),
}

#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    #[error("http: {0}")]
    Http(#[from] reqwest::Error),
    #[error("backend returned {status}: {body}")]
    Status {
        status: u16,
        body: String,
    },
    #[error("stream interrupted: {0}")]
    Stream(String),
    #[error("forbidden: {0}")]
    Forbidden(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThinkingEffort {
    #[default]
    Auto,
    TgbotAuto,
    Default,
    Off,
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TurnOptions {
    pub thinking: ThinkingEffort,
    /// Explicit preset name from the API ("xhigh", "on", "low").
    pub custom_effort: Option<String>,
    pub temperature: Option<f32>,
    pub top_p: Option<f32>,
    pub top_k: Option<u32>,
    pub repeat_penalty: Option<f32>,
    pub presence_penalty: Option<f32>,
    pub min_p: Option<f32>,
    pub max_tokens: Option<u32>,
    /// The seed of the sampling: the same seed and the same request give the
    /// same answer. `None`: the server picks one.
    pub seed: Option<u64>,
}

/// Used when the backend sends no usage: ~4 chars per token for Latin text,
/// ~3.2 for Cyrillic.
pub fn estimate_tokens(text: &str) -> i64 {
    if text.is_empty() {
        return 0;
    }
    let latinish = text
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || c.is_ascii_whitespace())
        .count();
    let other = text.chars().count() - latinish;
    let tokens = (latinish as f64 / 4.0) + (other as f64 / 3.2);
    (tokens.ceil() as i64).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimate_is_monotonic_and_nonzero() {
        assert_eq!(estimate_tokens(""), 0);
        assert!(estimate_tokens("hello world") > 0);
        assert!(estimate_tokens("hello world friendship") > 0);
        assert!(estimate_tokens("a short") < estimate_tokens("a much longer sentence with words"));
    }
}
