//! Reasoning presets differ per API and model (`[off, on]`, `[low, medium,
//! high]`, `[low, high, xhigh]`, token budgets). They are discovered from model
//! metadata or error responses, not hardcoded.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThinkingProtocol {
    /// `reasoning_effort: "<preset>"`
    ReasoningEffort,
    /// `reasoning: { effort: "<preset>" }`
    ReasoningObject,
    /// `thinking: { type: "enabled"|"disabled", budget_tokens: N }`
    ThinkingObject,
    /// `enable_thinking: bool`
    BooleanFlag,
    /// `reasoning: "<preset>"` and `enable_thinking: bool`
    LmStudio,
    /// The server said nothing about reasoning. Only "off" is sent.
    Unreported,
    /// Google's OpenAI-compatible endpoint: `extra_body.google.thinking_config`
    /// with a level (Gemini 3) or a token budget (2.5), and `include_thoughts`,
    /// without which the thinking is never shown. It cannot go with
    /// `reasoning_effort`, so that is not sent. The native Gemini protocol
    /// sends the same `thinkingConfig` in its own shape.
    Gemini,
    /// Anthropic's Messages API: `thinking` with a token budget, or adaptive
    /// thinking with an effort. Built by the `anthropic` module.
    Anthropic,
    /// Ollama's own API: `think: true|false|"low"|"medium"|"high"`. Built by
    /// the `ollama` module.
    Ollama,
}

/// Decided by the API that answered, not by the address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ServerKind {
    LmStudio,
    /// Its model list says `owned_by: llamacpp`.
    LlamaCpp,
    /// Ollama through its own API.
    Ollama,
    Anthropic,
    /// Google's own API, not its OpenAI-compatible gateway.
    Gemini,
    #[default]
    Other,
}

/// Decimal labels for both occupancy and capacity; adjacent counts never
/// change units merely because one happens to be a power of two.
pub fn token_count_label(tokens: usize) -> String {
    if tokens >= 1_000_000 {
        let text = format!("{:.1}", tokens as f64 / 1_000_000.0);
        format!("{}M", text.strip_suffix(".0").unwrap_or(&text))
    } else if tokens >= 10_000 {
        // Lowercase k; a window is a round figure, so a big count is rounded.
        format!("{}k", tokens.saturating_add(500) / 1000)
    } else if tokens >= 1000 {
        let text = format!("{:.1}", tokens as f64 / 1000.0);
        format!("{}k", text.strip_suffix(".0").unwrap_or(&text))
    } else {
        tokens.to_string()
    }
}

/// `listed` is `wanted` itself, or a dated snapshot of it: an alias such as
/// `claude-haiku-4-5` names `claude-haiku-4-5-20251001`. Anything else with a
/// longer name (`-pro`, `-mini`) is another model.
pub fn same_model(listed: &str, wanted: &str) -> bool {
    let Some(rest) = listed.strip_prefix(wanted) else { return false };
    rest.is_empty()
        || rest.strip_prefix('-').is_some_and(|date| date.chars().all(|c| c.is_ascii_digit() || c == '-') && date.chars().filter(char::is_ascii_digit).count() >= 4)
}

impl ServerKind {
    /// Keeps a prompt cache and reads the thinking switches in the chat template.
    pub fn runs_local_models(self) -> bool {
        matches!(self, ServerKind::LmStudio | ServerKind::LlamaCpp | ServerKind::Ollama)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct DiscoveredModel {
    /// E.g. `gemma-4-e2b-it-qat@q4_k_xl`.
    pub id: String,
    pub display_name: Option<String>,
    pub is_loaded: bool,
    pub context_length: Option<usize>,
    /// Maximum the architecture supports.
    pub max_context_length: Option<usize>,
    pub thinking: ThinkingProfile,
    pub supports_tools: bool,
    pub supports_vision: bool,
    /// What the model takes and refuses beyond the window and the effort
    /// ladder, when the server said so.
    #[serde(default)]
    pub limits: ModelLimits,
}

/// The numbers a listing states apart from the whole window: OpenCode's
/// catalog gives `limit.input` for what may go into one request, `limit.context`
/// for input and output together, `limit.output` for the longest reply, and
/// `capabilities.temperature`/`top_p`/`top_k` for sampling the model refuses.
/// A request built on the window alone can exceed the input the model takes, and
/// sampling it refuses costs a refused request on every launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ModelLimits {
    /// The prompt budget when the server names it apart from the window.
    pub prompt: Option<usize>,
    /// The longest reply the model may produce.
    pub output: Option<usize>,
    pub refuses_temperature: bool,
    pub refuses_top_p: bool,
    pub refuses_top_k: bool,
}

impl ModelLimits {
    /// The budget a prompt may fill: the stated input first, the window after.
    pub fn prompt_budget(&self, context_length: Option<usize>, max_context_length: Option<usize>) -> Option<usize> {
        self.prompt.or(context_length).or(max_context_length)
    }
}

impl DiscoveredModel {
    /// The budget a prompt may fill: the stated input first, the window after.
    /// `limit.context` counts input and output together, so a request built on
    /// it alone can exceed what the model accepts.
    pub fn prompt_budget(&self) -> Option<usize> {
        self.limits.prompt_budget(self.context_length, self.max_context_length)
    }

    /// E.g. `128k ctx`, `1M ctx`. The stated prompt budget when there is one:
    /// the gauge and the compaction are about what a request may carry.
    pub fn context_display(&self) -> Option<String> {
        let len = self.prompt_budget()?;
        Some(format!("{} ctx", token_count_label(len)))
    }

    /// E.g. `Gemini 3 Flash · 128k ctx · tools · thinking: on [off,on]`.
    ///
    /// The name the server gave the model comes first: it is what the
    /// server calls the model, and the list of models is where the owner
    /// sees it.
    pub fn capabilities_summary(&self) -> String {
        let mut parts = Vec::new();

        if let Some(name) = self.display_name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
            parts.push(name.to_string());
        }

        if let Some(ctx) = self.context_display() {
            parts.push(ctx);
        }

        if self.supports_tools {
            parts.push("tools".to_string());
        }

        if self.supports_vision {
            parts.push("vision".to_string());
        }

        if self.thinking.is_unreported() {
            // "no reasoning" would claim what the server did not say.
        } else if self.thinking.supported {
            if let Some(ref def) = self.thinking.default_preset {
                if !self.thinking.presets.is_empty() {
                    parts.push(format!("thinking: {} [{}]", def, self.thinking.presets.join(",")));
                } else {
                    parts.push(format!("thinking: {def}"));
                }
            } else if !self.thinking.presets.is_empty() {
                parts.push(format!("thinking: {}", self.thinking.presets.join(",")));
            } else {
                parts.push("thinking".to_string());
            }
        } else {
            // Only when the server said it: silence is not a "no".
            parts.push("no reasoning".to_string());
        }

        parts.join(" · ")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ServerDiscovery {
    pub base_url: String,
    pub models: Vec<DiscoveredModel>,
    pub active_model: Option<DiscoveredModel>,
    #[serde(default)]
    pub kind: ServerKind,
    /// The server answered, but its model list did not arrive in time or could
    /// not be read. This is a slow list, not a dead server: OpenRouter's is
    /// three quarters of a megabyte, and calling that server "no answer" while
    /// it streams at 68 tokens a second is simply wrong.
    #[serde(default)]
    pub reachable_without_listing: bool,
}

impl ServerDiscovery {
    /// What the server said about `id`. Some servers leave the model they have
    /// loaded out of their list, so the active one is looked at too.
    pub fn model(&self, id: &str) -> Option<&DiscoveredModel> {
        self.models.iter().chain(&self.active_model).find(|m| m.id == id)
    }

    /// The server is up, whether or not it listed anything. A slow model list
    /// is the server working, not the server being gone.
    pub fn is_reachable(&self) -> bool {
        !self.models.is_empty() || self.active_model.is_some() || self.reachable_without_listing
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThinkingProfile {
    pub presets: Vec<String>,
    pub protocol: ThinkingProtocol,
    pub supported: bool,
    pub default_preset: Option<String>,
}

impl Default for ThinkingProfile {
    fn default() -> Self {
        Self {
            presets: vec![
                "off".to_string(),
                "low".to_string(),
                "medium".to_string(),
                "high".to_string(),
                // The two levels above high that the models with an effort
                // ladder have: not every model has them, and a level the
                // server never sent is still sent as the person asked for it.
                "xhigh".to_string(),
                "max".to_string(),
            ],
            protocol: ThinkingProtocol::ReasoningEffort,
            supported: true,
            default_preset: None,
        }
    }
}

/// Ordered, so callers can compare levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TaskComplexity {
    Minimal,
    Low,
    Medium,
    /// Code, file edits, debugging.
    High,
}

impl ThinkingProfile {
    pub fn unsupported() -> Self {
        Self {
            presets: Vec::new(),
            protocol: ThinkingProtocol::ReasoningEffort,
            supported: false,
            default_preset: None,
        }
    }

    /// Unlike [`Self::unsupported`], this claims nothing: no presets are offered,
    /// but turning reasoning off is still honoured.
    pub fn unreported() -> Self {
        Self {
            presets: Vec::new(),
            protocol: ThinkingProtocol::Unreported,
            supported: false,
            default_preset: None,
        }
    }

    pub fn is_unreported(&self) -> bool {
        self.protocol == ThinkingProtocol::Unreported
    }

    pub fn min_effort(&self) -> Option<&str> {
        if !self.supported || self.presets.is_empty() {
            return None;
        }
        for disabled in &["off", "none", "disabled", "false", "0"] {
            if let Some(p) = self.presets.iter().find(|p| p.eq_ignore_ascii_case(disabled)) {
                return Some(p.as_str());
            }
        }
        // These protocols always accept "off", listed or not.
        if self.protocol == ThinkingProtocol::BooleanFlag || self.protocol == ThinkingProtocol::LmStudio {
            return Some("off");
        }
        // `minimal` thinks less than `low` (Gemini 3 Flash, GPT-5 offer both).
        for low in &["minimal", "min", "low", "fast"] {
            if let Some(p) = self.presets.iter().find(|p| p.eq_ignore_ascii_case(low)) {
                return Some(p.as_str());
            }
        }
        self.presets.first().map(String::as_str)
    }

    /// `low` itself where it is offered: with `minimal` listed first, the
    /// first match took the level below the one asked for.
    fn low_preset(&self) -> Option<&str> {
        ["low", "minimal", "min", "fast"]
            .iter()
            .find_map(|want| self.presets.iter().find(|p| p.eq_ignore_ascii_case(want)))
            .map(String::as_str)
    }

    /// The highest preset the server actually offers.
    ///
    /// The probe order is the whole point: a level named for how much thinking it
    /// buys, most first. `high` sat above `max` here, so on a model advertising
    /// both (`claude-opus-5` builds `off, low, medium, high, max`) the
    /// function named for the maximum returned the rung below it. A user who
    /// picked the top of the ladder got the top of nothing.
    pub fn max_effort(&self) -> Option<&str> {
        if !self.supported || self.presets.is_empty() {
            return None;
        }
        for high in &["max", "xhigh", "extra-high", "highest", "deep", "high", "on"] {
            if let Some(p) = self.presets.iter().find(|p| p.eq_ignore_ascii_case(high)) {
                return Some(p.as_str());
            }
        }
        self.presets.last().map(String::as_str)
    }

    pub fn resolve_effort(&self, intent: crate::types::ThinkingEffort) -> Option<&str> {
        match intent {
            crate::types::ThinkingEffort::Auto | crate::types::ThinkingEffort::TgbotAuto => {
                // Auto without message context: the default preset, else the max.
                self.default_preset.as_deref().or_else(|| self.max_effort())
            }
            crate::types::ThinkingEffort::Default => self.default_preset.as_deref(),
            crate::types::ThinkingEffort::Off => self.min_effort(),
            crate::types::ThinkingEffort::Low => self.low_preset().or_else(|| self.min_effort()),
            crate::types::ThinkingEffort::Medium => {
                self.presets
                    .iter()
                    .find(|p| p.eq_ignore_ascii_case("medium") || p.eq_ignore_ascii_case("standard"))
                    .map(String::as_str)
                    .or_else(|| {
                        let idx = if self.is_descending() {
                            self.presets.len().saturating_sub(1) / 2
                        } else {
                            self.presets.len() / 2
                        };
                        self.presets.get(idx).map(String::as_str)
                    })
            }
            crate::types::ThinkingEffort::High => self.max_effort(),
        }
    }

    /// True when the server listed presets strongest-first (e.g. `["max", ..., "low"]`
    /// or `["on", "off"]`), so moving up the ladder decreases the index.
    fn is_descending(&self) -> bool {
        let min_pos = self.min_effort().and_then(|m| self.presets.iter().position(|p| p == m));
        let max_pos = self.max_effort().and_then(|m| self.presets.iter().position(|p| p == m));
        matches!((min_pos, max_pos), (Some(min), Some(max)) if min > max)
    }

    /// `bias` -1 thinks one preset less, +1 one more.
    pub fn resolve_dynamic_biased(
        &self,
        messages: &[crate::types::ChatMessage],
        bias: i8,
    ) -> Option<&str> {
        if !self.supported || self.presets.is_empty() {
            return None;
        }
        let last = self.presets.len() as i32 - 1;
        let at = self.ladder_index(Self::analyze_turn_complexity(messages)) as i32;
        let delta = i32::from(bias).clamp(-1, 1) * if self.is_descending() { -1 } else { 1 };
        let moved = (at + delta).clamp(0, last) as usize;
        self.presets.get(moved).map(String::as_str)
    }

    /// Telegram bot auto mode: isolates the member's actual message from
    /// room background, envelopes and targeting notes, then maps onto the
    /// model's ladder (e.g. `low` / `high` / `max` on DeepSeek).
    pub fn resolve_tgbot_biased(
        &self,
        messages: &[crate::types::ChatMessage],
        bias: i8,
    ) -> Option<&str> {
        if !self.supported || self.presets.is_empty() {
            return None;
        }
        let last = self.presets.len() as i32 - 1;
        let at = self.ladder_index(Self::analyze_tgbot_complexity(messages)) as i32;
        let delta = i32::from(bias).clamp(-1, 1) * if self.is_descending() { -1 } else { 1 };
        let moved = (at + delta).clamp(0, last) as usize;
        self.presets.get(moved).map(String::as_str)
    }

    /// Where a complexity band sits on the ladder this model actually has.
    fn ladder_index(&self, complexity: TaskComplexity) -> usize {
        let last = self.presets.len().saturating_sub(1);
        let desc = self.is_descending();
        let named = |names: &[&str]| {
            names
                .iter()
                .find_map(|want| self.presets.iter().position(|p| p.eq_ignore_ascii_case(want)))
        };
        match complexity {
            TaskComplexity::Minimal => if desc { last } else { 0 },
            TaskComplexity::Low => {
                named(&["low", "minimal", "min", "fast", "on"])
                    .unwrap_or(if desc { last - last / 3 } else { last / 3 })
            }
            TaskComplexity::Medium => {
                // Never weaker than Low: a binary on/off model has no middle,
                // and "medium" landing on "off" would turn thinking off for
                // every ordinary request.
                let floor = self.ladder_index(TaskComplexity::Low);
                named(&["medium", "standard"]).unwrap_or(if desc {
                    floor.min(last - last / 2)
                } else {
                    floor.max(last / 2)
                })
            }
            TaskComplexity::High => if desc { 0 } else { last },
        }
    }

    pub fn apply_to_request(&self, body: &mut serde_json::Value, effort: &str) {
        let is_off = effort == "off" || effort == "disabled" || effort == "none" || effort == "false" || effort == "0";
        match self.protocol {
            // Their own modules build these requests.
            ThinkingProtocol::Unreported | ThinkingProtocol::Anthropic | ThinkingProtocol::Ollama => {}
            ThinkingProtocol::Gemini => {
                let model = body["model"].as_str().unwrap_or_default().to_string();
                body["extra_body"] = serde_json::json!({ "google": { "thinking_config": gemini_thinking_config(&model, effort) } });
            }
            ThinkingProtocol::ReasoningEffort => {
                if is_off {
                    let off_val = if self.presets.iter().any(|p| p.eq_ignore_ascii_case("off")) {
                        "off"
                    } else {
                        "none"
                    };
                    body["reasoning_effort"] = serde_json::json!(off_val);
                } else {
                    body["reasoning_effort"] = serde_json::json!(effort);
                }
            }
            ThinkingProtocol::ReasoningObject => {
                body["reasoning"] = serde_json::json!({ "effort": effort });
            }
            // Kept: a stored config may name this protocol even though nothing
            // selects it any more, and an unsent variant would break the match.
            ThinkingProtocol::ThinkingObject => {
                if is_off {
                    body["thinking"] = serde_json::json!({ "type": "disabled" });
                } else {
                    body["thinking"] = serde_json::json!({ "type": "enabled", "budget_tokens": 1024 });
                }
            }
            ThinkingProtocol::BooleanFlag => {
                let enabled = !is_off;
                body["enable_thinking"] = serde_json::json!(enabled);
                body["chat_template_kwargs"] = serde_json::json!({ "enable_thinking": enabled });
                body["chat_template_config"] = serde_json::json!({ "enable_thinking": enabled });
            }
            ThinkingProtocol::LmStudio => {
                let is_binary_on_off = self.presets.is_empty()
                    || self.presets.iter().all(|p| {
                        let lower = p.to_ascii_lowercase();
                        lower == "on" || lower == "off" || lower == "none" || lower == "disabled"
                    });

                if is_off {
                    body["reasoning"] = serde_json::json!("off");
                    body["enable_thinking"] = serde_json::json!(false);
                    body["chat_template_kwargs"] = serde_json::json!({ "thinking": false, "enable_thinking": false });
                    body["chat_template_config"] = serde_json::json!({ "thinking": false, "enable_thinking": false });
                    if !is_binary_on_off {
                        let off_val = if self.presets.iter().any(|p| p.eq_ignore_ascii_case("off")) {
                            "off"
                        } else {
                            "none"
                        };
                        body["reasoning_effort"] = serde_json::json!(off_val);
                    }
                } else {
                    body["enable_thinking"] = serde_json::json!(true);
                    body["chat_template_kwargs"] = serde_json::json!({ "enable_thinking": true });
                    body["chat_template_config"] = serde_json::json!({ "enable_thinking": true });
                    if is_binary_on_off {
                        body["reasoning"] = serde_json::json!("on");
                    } else {
                        let matched = self
                            .presets
                            .iter()
                            .find(|p| p.eq_ignore_ascii_case(effort))
                            .map(|s| s.as_str())
                            .or_else(|| match effort {
                                "on" | "auto" => self
                                    .presets
                                    .iter()
                                    .find(|p| p.eq_ignore_ascii_case("medium"))
                                    .map(|s| s.as_str()),
                                _ => None,
                            })
                            .unwrap_or(effort);
                        body["reasoning"] = serde_json::json!(matched);
                        body["reasoning_effort"] = serde_json::json!(matched);
                    }
                }
            }
        }
    }

/// The level is decided by the user's own message and held for every step of
/// the task: switching presets between steps costs the backend its prefix
/// cache. Only a failed tool result raises it.
///
/// Signals are structural, not keyword lists, so Russian prompts are scored
/// the same as English ones; length is counted in characters, not bytes.
pub fn analyze_turn_complexity(messages: &[crate::types::ChatMessage]) -> TaskComplexity {
    use crate::types::Role;

    let Some(last) = messages.last() else {
        return TaskComplexity::Medium;
    };

    // A failed step is worth thinking about, whatever the task looked like.
    let last_failed = last.role == Role::Tool && Self::looks_like_failure(&last.content);

    // The task's own message, not tool output and not a "yes" given mid-task.
    let mut base = messages
        .iter()
        .rev()
        .filter(|m| m.role == Role::User)
        .find(|m| !Self::is_bare_acknowledgement(Self::user_text(&m.content)))
        .map(|m| Self::user_message_complexity(&m.content))
        .unwrap_or(TaskComplexity::Minimal);

    // "do it" approves what was just proposed, and the proposal is the task.
    let last_user_is_ack = messages
        .iter()
        .rev()
        .find(|m| m.role == Role::User)
        .is_some_and(|m| Self::is_bare_acknowledgement(Self::user_text(&m.content)));
    if last_user_is_ack {
        if let Some(plan) = messages
            .iter()
            .rev()
            .find(|m| m.role == Role::Assistant && !m.content.trim().is_empty())
        {
            base = base.max(Self::user_message_complexity(&plan.content));
        }
    }

    if last_failed {
        return Self::raise(base);
    }
    base
}

fn raise(level: TaskComplexity) -> TaskComplexity {
    match level {
        TaskComplexity::Minimal => TaskComplexity::Low,
        TaskComplexity::Low => TaskComplexity::Medium,
        TaskComplexity::Medium | TaskComplexity::High => TaskComplexity::High,
    }
}

/// The markers are program output, so this works in any language.
fn looks_like_failure(content: &str) -> bool {
    let c = content.trim();
    let lower = c.to_lowercase();
    lower.starts_with("error")
        || lower.starts_with("err:")
        || lower.starts_with("failed")
        || c.contains("Traceback (most recent call last)")
        || c.contains("panicked at")
        || lower.contains("build failed")
        || lower.contains("test failed")
        || lower.contains("compilation failed")
        || lower.contains("permission denied")
        || lower.contains("no such file")
        || (lower.contains("exit code:") && !lower.contains("exit code: 0"))
}

/// The user overriding the guess, in Russian or English. Wins outright.
fn explicit_override(lower: &str) -> Option<TaskComplexity> {
    const BRIEF: &[&str] = &[
        "no thinking", "don't think", "do not think", "without thinking", "no reasoning",
        "in one line", "one word", "short answer", "briefly", "be brief", "concise",
        "без размышлен", "не думай", "коротко", "кратко", "в одну строку", "одним словом",
    ];
    const DEEP: &[&str] = &[
        "think step by step", "think deeply", "reason carefully", "deep reasoning",
        "thoroughly", "in detail", "full analysis",
        "подумай", "тщательно", "подробно", "детально", "разберись",
    ];
    if BRIEF.iter().any(|k| lower.contains(k)) {
        return Some(TaskComplexity::Minimal);
    }
    if DEEP.iter().any(|k| lower.contains(k)) {
        return Some(TaskComplexity::High);
    }
    None
}

/// Without the memory block injected ahead of the message.
fn user_text(raw: &str) -> &str {
    match raw.rsplit_once("\n\n---\n\n") {
        Some((_memory, user_part)) => user_part.trim(),
        None => raw.trim(),
    }
}

/// "yes", "1", "ok", "go on" in any language: an answer, not a task.
fn is_bare_acknowledgement(prompt: &str) -> bool {
    prompt.chars().count() <= 12
        && prompt.split_whitespace().count() <= 2
        && !prompt.contains('?')
}

fn user_message_complexity(raw: &str) -> TaskComplexity {
    let prompt = Self::user_text(raw);
    let lower = prompt.to_lowercase();

    if let Some(explicit) = Self::explicit_override(&lower) {
        return explicit;
    }
    if crate::thinking::is_greeting_text(prompt) {
        return TaskComplexity::Minimal;
    }

    // Characters, not bytes: Cyrillic is two bytes per letter.
    let chars = prompt.chars().count();

    if Self::is_bare_acknowledgement(prompt) {
        return TaskComplexity::Minimal;
    }

    let mut score = 0i32;

    let multi_step = prompt.lines().filter(|l| {
        let t = l.trim_start();
        t.starts_with("- ") || t.starts_with("* ") || t.starts_with(|c: char| c.is_ascii_digit())
    }).count() >= 2
        || lower.contains(" then ")
        || lower.contains(", then")
        || lower.contains("потом")
        || lower.contains("затем")
        || lower.contains("после чего")
        || lower.contains(" and then ");
    if multi_step {
        score += 2;
    }

    if prompt.contains("```") {
        score += 2;
    }
    let code_marks = ["::", "->", "=>", "fn ", "def ", "class ", "impl ", "struct ", "()", "{}", "<T>"];
    if code_marks.iter().filter(|m| prompt.contains(**m)).count() >= 2 {
        score += 2;
    }

    let has_path = prompt.split_whitespace().any(|w| {
        let w = w.trim_matches(|c: char| !c.is_alphanumeric() && c != '.' && c != '/' && c != '_');
        (w.contains('/') && !w.contains("://")) || w.rsplit_once('.').is_some_and(|(stem, ext)| {
            !stem.is_empty() && (2..=4).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphabetic())
        })
    });
    if has_path {
        score += 1;
    }

    const TROUBLE: &[&str] = &[
        "error", "panic", "crash", "fails", "failing", "broken", "bug", "regress", "why does",
        "ошибк", "падает", "ломает", "не работает", "баг", "почему",
    ];
    if TROUBLE.iter().any(|k| lower.contains(k)) {
        score += 2;
    }

    // The one lexical signal kept: a request to produce or change something.
    // Short and bilingual on purpose; the old forty-word English list fired on
    // "run" and "check" in nearly every sentence.
    const MAKE: &[&str] = &[
        "write ", "create ", "implement ", "add ", "fix ", "refactor", "rename", "delete ",
        "remove ", "update ", "migrate", "port ", "optimis", "optimiz",
        "напиш", "создай", "добавь", "исправь", "почини", "переимен", "удали", "обнови",
        "рефактор", "реализуй", "перепиш",
    ];
    if MAKE.iter().any(|k| lower.contains(k)) {
        score += 1;
    }

    // Same verb and length, very different scope.
    const WHOLE: &[&str] = &[
        "whole project", "entire project", "whole codebase", "entire codebase", "all files",
        "everywhere", "across the codebase", "the whole thing", "from scratch", "rewrite everything",
        "весь проект", "всего проекта", "всему проекту", "полный", "полностью", "везде",
        "во всех файлах", "с нуля", "всё приложение", "все файлы",
    ];
    if WHOLE.iter().any(|k| lower.contains(k)) {
        score += 2;
    }

    if chars > 240 {
        score += 2;
    } else if chars > 80 {
        score += 1;
    }

    if prompt.contains('?') {
        score += 1;
    }

    match score {
        // Nothing suggests work: short is small talk, long is still a question.
        0 if chars <= 40 => TaskComplexity::Minimal,
        0 => TaskComplexity::Low,
        1..=2 => TaskComplexity::Medium,
        _ => TaskComplexity::High,
    }
}

/// Strips Telegram bot wrappers (`[TURN_CONTEXT]`, `[фон комнаты ...]`,
/// `[Ответь ровно на ...]`, `msg:N [role] who: `, `@bot`) so room background
/// never pollutes complexity scoring. Returns `(clean_text, is_issue, has_media)`.
fn extract_tgbot_turn(raw: &str) -> (String, bool, bool) {
    let has_media = raw.contains("[скриншот сохранён:")
        || raw.contains("[стикер")
        || raw.contains("[GIF");
    let is_issue = raw.contains("просит завести issue:")
        || raw.contains("thread: report-")
        || raw.contains("sender: report:");

    let mut s = Self::user_text(raw);
    if let Some(rest) = s.strip_prefix("[TURN_CONTEXT]") {
        if let Some((_first_line, tail)) = rest.split_once('\n') {
            s = tail.trim();
        }
    }

    for marker in [
        "\n\n[фон комнаты",
        "\n\n[Ответь ровно на",
        "\n\n[скриншот сохранён:",
        "\n[скриншот сохранён:",
    ] {
        if let Some((head, _)) = s.split_once(marker) {
            s = head.trim();
        }
    }

    if let Some((_, after_issue)) = s.split_once("просит завести issue:") {
        let trimmed = after_issue.trim();
        if let Some(inner) = trimmed.strip_prefix('«') {
            if let Some((body, _)) = inner.split_once('»') {
                s = body.trim();
            } else {
                s = inner.trim();
            }
        } else {
            s = trimmed;
        }
    } else if s.starts_with("msg:") {
        if let Some(colon) = s.find("): ") {
            s = s[colon + 3..].trim();
        } else if let Some(colon) = s.find(": ") {
            s = s[colon + 2..].trim();
        }
    }

    while let Some(rest) = s.strip_prefix('@') {
        match rest.split_once(char::is_whitespace) {
            Some((_mention, tail)) => s = tail.trim_start(),
            None => {
                s = "";
                break;
            }
        }
    }

    (s.to_string(), is_issue, has_media)
}

/// Complexity classifier tuned for Telegram community/dev rooms.
pub fn analyze_tgbot_complexity(messages: &[crate::types::ChatMessage]) -> TaskComplexity {
    use crate::types::Role;

    let Some(last) = messages.last() else {
        return TaskComplexity::Medium;
    };
    let last_failed = last.role == Role::Tool && Self::looks_like_failure(&last.content);

    let Some(user_msg) = messages
        .iter()
        .rev()
        .filter(|m| m.role == Role::User)
        .find(|m| {
            let (clean, _, _) = Self::extract_tgbot_turn(&m.content);
            !Self::is_bare_acknowledgement(&clean)
        })
    else {
        return if last_failed {
            TaskComplexity::Low
        } else {
            TaskComplexity::Minimal
        };
    };

    let (clean, is_issue, has_media) = Self::extract_tgbot_turn(&user_msg.content);
    let lower = clean.to_lowercase();
    let chars = clean.chars().count();

    if let Some(explicit) = Self::explicit_override(&lower) {
        return if last_failed { Self::raise(explicit) } else { explicit };
    }

    const LOG_OR_CODE: &[&str] = &[
        "```", "traceback", "exception", "nullpointer", "panicked at", "fatal",
        "at com.", "adb logcat", "jni", "stacktrace", "стектрейс",
    ];
    if LOG_OR_CODE.iter().any(|k| lower.contains(k)) {
        return TaskComplexity::High;
    }

    const TROUBLE: &[&str] = &[
        "вылета", "краш", "падает", "упал", "не играет", "не груз", "не загруж",
        "не работа", "сломал", "ошибк", "баг", "почему не", "пропада", "зависа",
        "лагает", "миграц", "авторизац", "токен", "cookie", "куки", "error",
        "crash", "bug", "fail", "broken", "issue",
    ];
    let has_trouble = TROUBLE.iter().any(|k| lower.contains(k));

    let multi_step = clean.lines().filter(|l| {
        let t = l.trim_start();
        t.starts_with("- ") || t.starts_with("* ") || t.starts_with(|c: char| c.is_ascii_digit())
    }).count() >= 2
        || lower.contains("потом")
        || lower.contains("затем")
        || lower.contains("и ещё")
        || lower.contains("сразу на несколько");

    let base = if crate::thinking::is_greeting_text(&clean)
        || (chars <= 40 && !has_trouble && !is_issue && !has_media && !multi_step)
    {
        TaskComplexity::Minimal
    } else if chars <= 110 && !has_trouble && !is_issue && !has_media && !multi_step {
        TaskComplexity::Low
    } else if (chars > 260 && (has_trouble || is_issue || multi_step))
        || (multi_step && has_trouble)
    {
        TaskComplexity::High
    } else {
        TaskComplexity::Medium
    };

    if last_failed {
        Self::raise(base)
    } else {
        base
    }
}


    /// Learns supported presets from an API error.
    pub fn parse_api_error(error_body: &str) -> Option<Self> {
        let err = error_body.to_lowercase();
        // Only an error about thinking controls can teach presets; any other 400
        // ("invalid messages[3].content") must not be mined for bracketed lists.
        if !["reasoning", "thinking", "effort", "supported settings"].iter().any(|k| err.contains(k)) {
            return None;
        }

        if err.contains("unrecognized request argument: reasoning_effort")
            || err.contains("unknown parameter: reasoning_effort")
            || (err.contains("extra inputs are not permitted") && err.contains("reasoning"))
            || err.contains("unsupported parameter: reasoning")
        {
            return Some(Self::unsupported());
        }

        // `['low', 'medium', 'high']` or `[off, on]`: a flat list of plain words.
        // A FastAPI error also has `"loc":["body","reasoning_effort"]`, which
        // names the field, not its values.
        let bracketed = err.match_indices('[').find_map(|(start, _)| {
            let inside = &err[start + 1..start + 1 + err[start + 1..].find(']')?];
            let before = err[..start].trim_end().trim_end_matches(':').trim_end().trim_end_matches('"');
            if inside.contains('[') || before.ends_with("loc") {
                return None;
            }
            let words: Vec<String> =
                inside.split(',').map(|s| s.trim().trim_matches('\'').trim_matches('"').trim().to_string()).collect();
            let plain = |s: &String| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
            (words.len() >= 2 && words.iter().all(plain)).then_some(words)
        });
        if let Some(presets) = bracketed {
            let protocol = if err.contains("supported settings") || (presets.contains(&"off".to_string()) && presets.contains(&"on".to_string())) {
                ThinkingProtocol::LmStudio
            } else if err.contains("reasoning_effort") {
                ThinkingProtocol::ReasoningEffort
            } else if err.contains("reasoning") {
                ThinkingProtocol::ReasoningObject
            } else {
                ThinkingProtocol::ReasoningEffort
            };
            return Some(Self { presets, protocol, supported: true, default_preset: None });
        }

        for prefix in &["one of:", "one of :", "expected:", "supported settings:", "supported values:"] {
            if let Some(idx) = err.find(prefix) {
                let after = err[idx + prefix.len()..].trim();
                let chunk = after.split('.').next().unwrap_or(after);
                let presets: Vec<String> = chunk
                    .split([',', '/', '|'])
                    .map(|s| s.trim().trim_matches('\'').trim_matches('"').trim().to_string())
                    .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
                    .collect();

                if presets.len() >= 2 {
                    let protocol = if presets.contains(&"off".to_string()) && presets.contains(&"on".to_string()) {
                        ThinkingProtocol::LmStudio
                    } else {
                        ThinkingProtocol::ReasoningEffort
                    };
                    return Some(Self {
                        presets,
                        protocol,
                        supported: true,
                        default_preset: None,
                    });
                }
            }
        }

        None
    }
}

pub fn is_greeting_text(prompt: &str) -> bool {
    let raw = prompt.trim();
    if raw.is_empty() {
        return false;
    }

    let clean_lower = raw
        .trim_matches(|c: char| !c.is_alphanumeric() && !c.is_whitespace())
        .to_lowercase();
    if clean_lower.is_empty() {
        return false;
    }

    let is_exact = matches!(
        clean_lower.as_str(),
        "hi" | "hello" | "hey" | "howdy" | "sup" | "yo" | "bye" | "goodbye" | "cya" | "see ya"
        | "thanks" | "thank you" | "thx" | "cool" | "nice" | "great" | "awesome" | "cheers"
        | "help" | "who are you" | "how are you" | "what can you do" | "what are you doing" | "what's up" | "whats up"
        | "good morning" | "good afternoon" | "good evening" | "good night"
    );
    if is_exact {
        return true;
    }

    let words: Vec<&str> = raw
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();

    if words.is_empty() {
        return false;
    }

    let first = words[0].to_lowercase();
    let is_greeting_head = matches!(
        first.as_str(),
        "hello" | "hi" | "hey" | "howdy" | "sup" | "yo"
    );

    let is_greeting_phrase = first == "good";

    if is_greeting_head || is_greeting_phrase {
        if words.len() == 1 {
            return true;
        }
        let is_all_pleasantry = words[1..].iter().all(|w| {
            let wl = w.to_lowercase();
            matches!(
                wl.as_str(),
                "there" | "all" | "everyone" | "friend" | "bro" | "agent" | "today"
                | "how" | "are" | "you" | "is" | "it" | "going" | "up" | "doing"
                | "what" | "new"
                | "morning" | "afternoon" | "evening" | "night" | "day"
            )
        });
        if is_all_pleasantry && words.len() <= 6 {
            return true;
        }
    }

    false
}

/// Embedding models cannot chat, so they are never offered.
fn is_embedding(m: &serde_json::Value) -> bool {
    m.get("type")
        .and_then(|v| v.as_str())
        .is_some_and(|t| t.to_ascii_lowercase().starts_with("embedding"))
}

/// LM Studio's `/api/v1/models` has richer capabilities but can omit models
/// (the loaded one, on a real server); `/api/v0/models` lists every model with
/// its load state. What the first listing says is kept.
pub fn merge_server_models(mut primary: Vec<DiscoveredModel>, other: Vec<DiscoveredModel>) -> Vec<DiscoveredModel> {
    for m in other {
        match primary.iter_mut().find(|p| p.id == m.id) {
            Some(p) => {
                if m.is_loaded && !p.is_loaded {
                    p.is_loaded = true;
                    p.context_length = m.context_length.or(p.context_length);
                }
                p.supports_vision |= m.supports_vision;
                if p.thinking.is_unreported() && !m.thinking.is_unreported() {
                    p.thinking = m.thinking.clone();
                }
                p.max_context_length = p.max_context_length.or(m.max_context_length);
            }
            None => primary.push(m),
        }
    }
    primary
}

/// `gemini-3.1-pro-preview` → `(3, 1)`, `models/gemini-3-flash` → `(3, 0)`.
/// Aliases such as `gemini-flash-latest` name no version.
pub fn gemini_version(model: &str) -> Option<(u32, u32)> {
    let rest = &model[model.find("gemini-")? + "gemini-".len()..];
    let mut numbers = rest.split('-').next()?.split('.');
    let major = numbers.next()?.parse().ok()?;
    let minor = match numbers.next() {
        Some(minor) => minor.parse().ok()?,
        None => 0,
    };
    Some((major, minor))
}

/// What Gemini takes for a preset. 2.5 counts a budget of tokens (0 is off,
/// -1 lets the model decide); 3 and later take a level by name, and a level
/// the model does not offer is sent as the nearest one it does, since Google
/// refuses the request otherwise.
pub fn gemini_thinking_config(model: &str, effort: &str) -> serde_json::Value {
    let effort = effort.to_ascii_lowercase();
    let off = matches!(effort.as_str(), "none" | "off" | "disabled" | "false" | "0");
    if model.contains("gemini-2.5") {
        let budget: i64 = match effort.as_str() {
            // 2.5 Pro cannot stop thinking; 128 is the least it takes.
            _ if off && model.contains("-pro") => 128,
            _ if off => 0,
            "minimal" | "low" => 1024,
            "medium" => 8192,
            "high" | "max" | "xhigh" => 24576,
            _ => -1,
        };
        return serde_json::json!({ "thinking_budget": budget, "include_thoughts": budget != 0 });
    }
    const LEVELS: [&str; 4] = ["minimal", "low", "medium", "high"];
    let offered = gemini_profile(model, true).presets;
    let wanted = match effort.as_str() {
        _ if off => Some("minimal"),
        "max" | "xhigh" => Some("high"),
        other => LEVELS.into_iter().find(|l| *l == other),
    };
    // Upwards first: a level below the one asked for would think too little.
    let level = wanted.and_then(|wanted| {
        let from = LEVELS.iter().position(|l| *l == wanted)?;
        LEVELS[from..].iter().chain(LEVELS[..from].iter().rev()).find(|l| offered.iter().any(|o| o == *l))
    });
    match level {
        Some(level) => serde_json::json!({ "thinking_level": level, "include_thoughts": true }),
        None => serde_json::json!({ "include_thoughts": true }),
    }
}

/// The levels each Gemini family takes, from Google's thinking guide
/// (2026-09): only 2.5 Flash and Flash-Lite can turn thinking off; `minimal`
/// is refused by 3.x Pro and by Flash from 3.7 on; 3 Pro has no `medium`. A
/// family not known yet is offered the three levels every current model takes.
pub fn gemini_profile(model: &str, thinks: bool) -> ThinkingProfile {
    if !thinks {
        return ThinkingProfile::unsupported();
    }
    let pro = model.contains("-pro");
    let presets: &[&str] = match gemini_version(model) {
        Some((2, 5)) if pro => &["low", "medium", "high"],
        Some((2, 5)) => &["none", "low", "medium", "high"],
        Some((3, 0)) if pro => &["low", "high"],
        Some((3, minor)) if !pro && (model.contains("flash-lite") || minor <= 6) => &["minimal", "low", "medium", "high"],
        _ => &["low", "medium", "high"],
    };
    ThinkingProfile {
        presets: presets.iter().map(|p| p.to_string()).collect(),
        protocol: ThinkingProtocol::Gemini,
        supported: true,
        default_preset: None,
    }
}

/// Gemini's own model list (`/v1beta/models`): the compatible one has no
/// context sizes and says nothing of thinking. Chat models only.
pub fn parse_gemini_models(data: &serde_json::Value) -> Vec<DiscoveredModel> {
    let Some(models) = data.get("models").and_then(|m| m.as_array()) else { return Vec::new() };
    models
        .iter()
        .filter(|m| {
            m.get("supportedGenerationMethods")
                .and_then(|g| g.as_array())
                .is_some_and(|g| g.iter().any(|x| x == "generateContent"))
        })
        .filter_map(|m| {
            let id = m.get("name")?.as_str()?.to_string();
            let thinks = m.get("thinking").and_then(|t| t.as_bool()).unwrap_or(false);
            let context = m.get("inputTokenLimit").and_then(|v| v.as_u64()).map(|n| n as usize);
            Some(DiscoveredModel {
                display_name: m.get("displayName").and_then(|v| v.as_str()).map(str::to_string),
                is_loaded: false,
                context_length: context,
                max_context_length: context,
                thinking: gemini_profile(&id, thinks),
                supports_tools: true,
                supports_vision: true,
                limits: ModelLimits {
                    prompt: context,
                    output: m.get("outputTokenLimit").and_then(|v| v.as_u64()).and_then(|n| usize::try_from(n).ok()),
                    ..Default::default()
                },
                id,
            })
        })
        .collect()
}

/// AgentRouter's listing names models but omits their limits and effort
/// levels. Exact ids only, from the public OpenCode inference catalog checked
/// on 2026-11-01; anything the connected server reports takes precedence.
pub(crate) fn fill_agentrouter_metadata(models: &mut [DiscoveredModel]) {
    for model in models {
        let efforts: &[&str] = match model.id.as_str() {
            "gpt-6.1-sol" | "gpt-6-astra" => &["low", "medium", "high", "xhigh", "max"],
            "gpt-5.6-sol" => &["none", "low", "medium", "high", "xhigh", "max"],
            _ => continue,
        };
        if model.context_length.is_none() && model.max_context_length.is_none() {
            model.context_length = Some(1_050_000);
        }
        if model.thinking.is_unreported() {
            model.thinking = ThinkingProfile {
                presets: efforts.iter().map(|s| s.to_string()).collect(),
                protocol: ThinkingProtocol::ReasoningEffort,
                supported: true,
                default_preset: None,
            };
        }
        model.supports_tools = true;
        model.supports_vision = true;
    }
}

/// LM Studio `/api/v1/models`, `/api/v0/models`, or OpenAI `/v1/models`.
pub fn parse_server_models(data: &serde_json::Value) -> Vec<DiscoveredModel> {
    let mut discovered = Vec::new();

    // Gemini's own list: `{"models": [{"name": "models/…", "inputTokenLimit": …}]}`.
    let is_gemini = data
        .get("models")
        .and_then(|m| m.as_array())
        .is_some_and(|m| m.iter().any(|x| x.get("inputTokenLimit").is_some() && x.get("name").is_some()));
    if is_gemini {
        return parse_gemini_models(data);
    }

    // LM Studio v1: `{"models": [...]}`
    if let Some(models) = data.get("models").and_then(|m| m.as_array()) {
        for m in models {
            let id = m.get("key")
                .or_else(|| m.get("id"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if id.is_empty() || is_embedding(m) {
                continue;
            }

            let display_name = m.get("display_name").and_then(|v| v.as_str()).map(String::from);
            let loaded_instances = m.get("loaded_instances").and_then(|v| v.as_array());
            let is_loaded = loaded_instances.map(|arr| !arr.is_empty()).unwrap_or(false);

            let context_length = loaded_instances
                .and_then(|arr| arr.first())
                .and_then(|inst| inst.get("config"))
                .and_then(|cfg| cfg.get("context_length"))
                .and_then(|v| v.as_u64())
                .map(|n| n as usize);

            let max_context_length = m.get("max_context_length")
                .and_then(|v| v.as_u64())
                .map(|n| n as usize);

            let mut supports_tools = false;
            let mut supports_vision = m
                .get("type")
                .and_then(|v| v.as_str())
                .map(|t| t.eq_ignore_ascii_case("vlm"))
                .unwrap_or(false);
            // v1 names the reasoning settings of every model that has them, so a model
            // described without any cannot reason. An undescribed model is unknown.
            let mut thinking = if m.get("capabilities").is_some() {
                ThinkingProfile::unsupported()
            } else {
                ThinkingProfile::unreported()
            };

            if let Some(caps) = m.get("capabilities") {
                supports_tools = caps.get("trained_for_tool_use").and_then(|v| v.as_bool()).unwrap_or(false);
                supports_vision |= caps.get("vision").and_then(|v| v.as_bool()).unwrap_or(false);

                if let Some(reasoning) = caps.get("reasoning") {
                    let mut presets = Vec::new();
                    if let Some(opts) = reasoning.get("allowed_options").and_then(|v| v.as_array()) {
                        for opt in opts {
                            if let Some(s) = opt.as_str() {
                                presets.push(s.to_lowercase());
                            }
                        }
                    }
                    let default_preset = reasoning.get("default").and_then(|v| v.as_str()).map(|s| s.to_lowercase());
                    if !presets.is_empty() {
                        thinking = ThinkingProfile {
                            presets,
                            protocol: ThinkingProtocol::LmStudio,
                            supported: true,
                            default_preset,
                        };
                    }
                }
            }

            if !thinking.supported {
                if let Some(cfg) = m.get("chat_template_config") {
                    if cfg.get("enable_thinking").is_some() {
                        thinking = ThinkingProfile {
                            presets: vec!["off".to_string(), "on".to_string()],
                            protocol: ThinkingProtocol::LmStudio,
                            supported: true,
                            default_preset: Some("on".to_string()),
                        };
                    }
                }
            }

            discovered.push(DiscoveredModel {
                id: id.to_string(),
                display_name,
                is_loaded,
                context_length,
                max_context_length,
                thinking,
                supports_tools,
                supports_vision,
                limits: Default::default(),
            });
        }
        if !discovered.is_empty() {
            return discovered;
        }
    }

    // LM Studio v0 or OpenAI: `{"data": [...]}` or a bare array.
    let items = if let Some(arr) = data.get("data").and_then(|d| d.as_array()) {
        arr.as_slice()
    } else if let Some(arr) = data.as_array() {
        arr.as_slice()
    } else if data.is_object() {
        std::slice::from_ref(data)
    } else {
        &[]
    };

    for m in items {
        let id = m.get("id")
            .or_else(|| m.get("key"))
            .or_else(|| m.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        // Mistral lists its embedding and OCR models beside the chat ones.
        if id.is_empty() || is_embedding(m) || m.pointer("/capabilities/completion_chat").and_then(|v| v.as_bool()) == Some(false) {
            continue;
        }

        let is_loaded = m.get("state").and_then(|v| v.as_str()).map(|s| s == "loaded").unwrap_or(false);
        // llama-server: `meta` has both the running and the trained context.
        // vLLM serves exactly `max_model_len`; Groq calls it `context_window`.
        let meta = m.get("meta");
        let mut context_length = m.get("loaded_context_length")
            .or_else(|| m.get("context_length"))
            .or_else(|| m.get("max_model_len"))
            .or_else(|| m.get("context_window"))
            .or_else(|| meta.and_then(|x| x.get("n_ctx")))
            .and_then(|v| v.as_u64())
            .map(|n| n as usize);
        let max_context_length = m.get("max_context_length")
            .or_else(|| meta.and_then(|x| x.get("n_ctx_train")))
            .and_then(|v| v.as_u64())
            .map(|n| n as usize);
        // Only OpenCode's listing carries a human name beside the id.
        let mut display_name = None;

        let mut supports_tools = false;
        // LM Studio marks vision by type "vlm", not always in capabilities.
        let mut supports_vision = m
            .get("type")
            .and_then(|v| v.as_str())
            .map(|t| t.eq_ignore_ascii_case("vlm"))
            .unwrap_or(false);
        // v0 and plain OpenAI listings say nothing about reasoning unless a
        // capability object lists effort levels.
        let mut thinking = ThinkingProfile::unreported();
        let mut limits = ModelLimits::default();

        if let Some(caps) = m.get("capabilities") {
            if let Some(arr) = caps.as_array() {
                supports_tools = arr.iter().any(|v| v.as_str() == Some("tool_use"));
                supports_vision |= arr.iter().any(|v| matches!(v.as_str(), Some("vision") | Some("image_input")));
            } else if let Some(obj) = caps.as_object() {
                // Mistral: `function_calling` and `vision`.
                supports_tools = obj.get("trained_for_tool_use").or_else(|| obj.get("function_calling")).and_then(|v| v.as_bool()).unwrap_or(false);
                supports_vision |= obj.get("vision").and_then(|v| v.as_bool()).unwrap_or(false);
                if let Some(levels) = obj.get("reasoning_effort_levels").or_else(|| obj.get("reasoning_efforts")).and_then(|v| v.as_array()) {
                    let presets: Vec<String> = levels.iter().filter_map(|v| v.as_str().map(|s| s.to_lowercase())).collect();
                    if !presets.is_empty() {
                        thinking = ThinkingProfile {
                            presets,
                            protocol: ThinkingProtocol::ReasoningEffort,
                            supported: true,
                            default_preset: None,
                        };
                    }
                }
            }
        }

        // OpenRouter: the request fields each model accepts, and what it reads.
        if let Some(params) = m.get("supported_parameters").and_then(|v| v.as_array()) {
            let accepts = |name: &str| params.iter().any(|p| p.as_str() == Some(name));
            supports_tools |= accepts("tools");
            if accepts("reasoning") && !thinking.supported {
                thinking = ThinkingProfile {
                    presets: vec!["low".to_string(), "medium".to_string(), "high".to_string()],
                    protocol: ThinkingProtocol::ReasoningObject,
                    supported: true,
                    default_preset: None,
                };
            }
        }

        // OpenRouter names its levels under `reasoning`: which ones the model
        // takes, and which it starts at. The list is the whole point -- a model
        // offering `xhigh` and `max` had them dropped here and the app offered
        // a ladder of three that stopped short of what the API would accept.
        if let Some(reasoning) = m.get("reasoning").filter(|r| r.is_object()) {
            let levels: Vec<String> = reasoning
                .get("supported_efforts")
                .or_else(|| reasoning.get("efforts"))
                .or_else(|| reasoning.get("allowed_options"))
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_lowercase())).collect())
                .unwrap_or_default();
            if !levels.is_empty() {
                thinking = ThinkingProfile {
                    default_preset: reasoning
                        .get("default_effort")
                        .or_else(|| reasoning.get("default"))
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_lowercase()),
                    presets: levels,
                    protocol: ThinkingProtocol::ReasoningEffort,
                    supported: true,
                };
            }
        }

        // OpenCode's gateway (opencode.ai/inference): the window under `limit`,
        // tool and reasoning support under `capabilities`, and the effort names
        // the request's `reasoning_effort` may take under
        // `capabilities.reasoning.effort`. A reasoning model that names no
        // levels thinks on its own and is left unreported, like any server that
        // stays silent about how to ask it.
        let opencode_shape = m.get("limit").is_some_and(|l| l.is_object());
        if opencode_shape {
            if let Some(context) = m.pointer("/limit/context").and_then(|v| v.as_u64()) {
                context_length = Some(context as usize);
            }
            // `limit.context` is input and output together; `limit.input` is
            // what one request may carry, and the gauge and the compaction must
            // read that one or they build a prompt the model refuses.
            limits.prompt = m.pointer("/limit/input").and_then(|v| v.as_u64()).map(|n| n as usize);
            limits.output = m.pointer("/limit/output").and_then(|v| v.as_u64()).map(|n| n as usize);
            display_name = m.get("name").and_then(|v| v.as_str()).map(String::from);
        }
        // Sampling the model refuses outright: sending it costs a rejected
        // request per model on every launch, and the adaptive drop only learns
        // it after the refusal.
        if let Some(caps) = m.get("capabilities") {
            let no = |key: &str| caps.get(key).and_then(|v| v.as_bool()) == Some(false);
            limits.refuses_temperature = no("temperature");
            limits.refuses_top_p = no("top_p");
            limits.refuses_top_k = no("top_k");
        }
        if let Some(tools) = m.pointer("/capabilities/tools/supported").and_then(|v| v.as_bool()) {
            supports_tools |= tools;
        }
        if let Some(reasoning) = m.get("capabilities").and_then(|c| c.get("reasoning")).filter(|r| r.is_object()) {
            let levels: Vec<String> = reasoning
                .get("effort")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_lowercase())).collect())
                .unwrap_or_default();
            if !levels.is_empty() {
                // The level the model starts at, when it names one: Go's
                // `kimi-k3.1-pro` sends `{"type":"effort","value":"max"}`.
                let default_preset = reasoning.get("default").and_then(|d| match d {
                    serde_json::Value::String(s) => Some(s.to_lowercase()),
                    serde_json::Value::Object(o) => o.get("value").and_then(|v| v.as_str()).map(|s| s.to_lowercase()),
                    _ => None,
                });
                thinking = ThinkingProfile {
                    presets: levels.clone(),
                    protocol: ThinkingProtocol::ReasoningEffort,
                    supported: true,
                    // A default the model does not offer is not its default.
                    default_preset: default_preset.filter(|d| levels.iter().any(|p| p == d)),
                };
            } else if reasoning.get("supported").and_then(|v| v.as_bool()) == Some(false) {
                thinking = ThinkingProfile::unsupported();
            }
        }

        supports_vision |= m
            .pointer("/architecture/input_modalities")
            .or_else(|| m.pointer("/modalities/input"))
            .and_then(|v| v.as_array())
            .is_some_and(|inputs| inputs.iter().any(|i| i.as_str().is_some_and(|s| s == "image" || s.starts_with("image/"))));

        discovered.push(DiscoveredModel {
            id: id.to_string(),
            display_name,
            is_loaded,
            context_length,
            max_context_length,
            thinking,
            supports_tools,
            supports_vision,
            limits,
        });
    }

    discovered
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agentrouters_sparse_list_gets_exact_model_defaults_without_overwriting_the_server() {
        let mut models = parse_server_models(&serde_json::json!({"data":[
            {"id":"gpt-6.1-sol", "owned_by":"custom", "supported_endpoint_types":["openai"]},
            {"id":"gpt-6-astra", "context_length":64000,"capabilities":{"reasoning_effort_levels":["high"]}},
            {"id":"gpt-5.6-sol"}, {"id":"gpt-6.1-sol-custom-alias"}
        ]}));
        fill_agentrouter_metadata(&mut models);
        assert_eq!(models[0].context_length,Some(1_050_000));
        assert_eq!(models[0].thinking.presets,["low","medium","high","xhigh","max"]);
        assert!(models[0].supports_tools && models[0].supports_vision);
        assert_eq!(models[1].context_length,Some(64000),"a gateway can serve a smaller window");
        assert_eq!(models[1].thinking.presets,["high"],"reported efforts beat reference metadata");
        assert_eq!(models[2].thinking.presets.first().map(String::as_str),Some("none"));
        assert_eq!(models[3].context_length,None,"an alias is not the same exact model");
        assert!(models[3].thinking.is_unreported());
    }

    #[test]
    fn openrouters_own_list_of_efforts_is_read_rather_than_guessed_at() {
        // The shape OpenRouter actually sends today. The app used to answer
        // with a fixed low/medium/high, so `xhigh` and `max` were unreachable
        // even though the server offered them and accepted them.
        let listing = serde_json::json!({ "data": [{
            "id": "stealth/space-bunny-alpha",
            "supported_parameters": ["reasoning", "tools", "max_tokens"],
            "reasoning": {
                "mandatory": true,
                "supported_efforts": ["max", "xhigh", "high", "medium", "low"],
                "default_effort": "max"
            }
        }]});
        let disc = parse_server_models(&listing);
        let m = &disc[0];
        assert_eq!(
            m.thinking.presets,
            vec!["max", "xhigh", "high", "medium", "low"],
            "the server's own order, not ours"
        );
        assert_eq!(m.thinking.default_preset.as_deref(), Some("max"));
        assert!(m.thinking.supported);
        // And every one of them can be chosen.
        for level in ["max", "xhigh", "high", "medium", "low"] {
            assert!(m.thinking.presets.iter().any(|p| p == level), "{level} was dropped");
        }
    }

    #[test]
    fn opencodes_listing_is_read_whole() {
        // The shape opencode.ai/inference actually sends: the window under
        // `limit`, tool and reasoning support under `capabilities`, the vision
        // flag under `modalities`. Before this, every model on it looked
        // tool-less (nothing read `capabilities.tools.supported`), blind to its
        // context (`limit.context`) and mute about its effort levels. It also
        // states the prompt budget apart from the window (`limit.input`), the
        // longest reply, the sampling a model refuses, and the level it starts
        // at, and the request is built from those.
        let listing = serde_json::json!({ "data": [
            {
                "id": "kimi-k3.1-pro",
                "name": "Kimi K3.1 Pro",
                "owned_by": "opencode",
                "type": "chat",
                "limit": { "context": 262144, "input": 200000, "output": 65536 },
                "modalities": { "input": ["text"], "output": ["text"] },
                "capabilities": {
                    "tools": { "supported": true },
                    "reasoning": { "supported": true, "effort": ["low", "high", "max"], "default": { "type": "effort", "value": "max" } },
                    "temperature": false,
                    "top_p": false
                }
            },
            {
                "id": "claude-sonnet-4-5",
                "type": "chat",
                "limit": { "context": 1000000, "output": 64000 },
                "capabilities": { "tools": { "supported": true }, "reasoning": { "supported": false } }
            },
            {
                "id": "big-pickle",
                "type": "chat",
                "limit": { "context": 200000, "output": 32000 },
                "capabilities": { "tools": { "supported": true }, "reasoning": { "supported": true } }
            },
            {
                "id": "nemotron-3.5-super-vl-free",
                "type": "chat",
                "limit": { "context": 1048576, "output": 131072 },
                "modalities": { "input": ["text", "image"], "output": ["text"] },
                "capabilities": { "tools": { "supported": true }, "reasoning": { "supported": true, "effort": ["none", "minimal", "low", "medium", "high", "xhigh"], "default": "ultra" } }
            }
        ]});
        let disc = parse_server_models(&listing);
        assert_eq!(disc.len(), 4, "a chat type is no embedding, whatever `type` says");

        let kimi = &disc[0];
        assert_eq!(kimi.context_length, Some(262144));
        assert_eq!(kimi.limits.prompt, Some(200000), "limit.input is the prompt budget, not the window");
        assert_eq!(kimi.limits.output, Some(65536));
        assert!(kimi.limits.refuses_temperature && kimi.limits.refuses_top_p && !kimi.limits.refuses_top_k);
        assert_eq!(kimi.context_display().as_deref(), Some("200k ctx"), "the gauge says what a request may carry");
        assert_eq!(kimi.prompt_budget(), Some(200000));
        assert_eq!(kimi.display_name.as_deref(), Some("Kimi K3.1 Pro"));
        assert!(kimi.supports_tools);
        assert!(!kimi.supports_vision);
        assert!(kimi.thinking.supported);
        assert_eq!(kimi.thinking.presets, vec!["low", "high", "max"]);
        assert_eq!(kimi.thinking.default_preset.as_deref(), Some("max"), "the level its own sheet starts at");
        assert_eq!(kimi.thinking.protocol, ThinkingProtocol::ReasoningEffort, "the levels go into reasoning_effort");

        let sonnet = &disc[1];
        assert_eq!(sonnet.limits.prompt, None, "no limit.input: the window is the budget");
        assert_eq!(sonnet.context_display().as_deref(), Some("1M ctx"));
        assert!(!sonnet.thinking.supported, "the server said this model cannot reason");
        assert!(sonnet.supports_tools);

        let pickle = &disc[2];
        assert!(!pickle.thinking.supported, "reasoning it does, but it named no levels to ask with");
        assert!(pickle.thinking.presets.is_empty());

        let nemotron = &disc[3];
        assert!(nemotron.supports_vision, "the image in modalities.input is the vision flag");
        assert_eq!(nemotron.thinking.presets, vec!["none", "minimal", "low", "medium", "high", "xhigh"]);
        assert_eq!(nemotron.thinking.default_preset, None, "a default the model does not offer is not its default");
    }

    #[test]
    fn the_highest_preset_is_the_one_the_server_calls_the_highest() {
        // `off, low, medium, high, max` is what anthropic.rs builds for a model
        // with a top level above xhigh. Probing "high" before "max" made the
        // function named for the maximum return the rung below it, so a user
        // asking for the most thinking got the top of nothing.
        let both = ThinkingProfile {
            supported: true,
            presets: vec!["off".into(), "low".into(), "medium".into(), "high".into(), "max".into()],
            ..ThinkingProfile::unreported()
        };
        assert_eq!(both.max_effort(), Some("max"), "a level named max must beat one named high");

        let xhigh_only = ThinkingProfile {
            supported: true,
            presets: vec!["low".into(), "medium".into(), "high".into(), "xhigh".into()],
            ..ThinkingProfile::unreported()
        };
        assert_eq!(xhigh_only.max_effort(), Some("xhigh"), "and with no max, xhigh is still the top");

        let plain = ThinkingProfile {
            supported: true,
            presets: vec!["low".into(), "medium".into(), "high".into()],
            ..ThinkingProfile::unreported()
        };
        assert_eq!(plain.max_effort(), Some("high"), "a ladder with nothing above high ends at high");

        let cant = ThinkingProfile { supported: false, presets: vec!["max".into()], ..ThinkingProfile::unreported() };
        assert_eq!(cant.max_effort(), None, "a model that cannot reason has no maximum to offer");
    }

    #[test]
    fn a_model_that_reports_no_effort_list_still_claims_it_can_reason() {
        // Nothing was said about which levels, so the conservative ladder is
        // kept rather than inventing names the model may refuse.
        let listing = serde_json::json!({ "data": [{
            "id": "m",
            "supported_parameters": ["reasoning", "tools"]
        }]});
        let disc = parse_server_models(&listing);
        assert_eq!(disc[0].thinking.presets, vec!["low", "medium", "high"]);
    }

    #[test]
    fn a_model_that_cannot_reason_at_all_is_left_alone() {
        let listing = serde_json::json!({ "data": [{
            "id": "m",
            "supported_parameters": ["tools", "temperature"]
        }]});
        let disc = parse_server_models(&listing);
        assert!(!disc[0].thinking.supported, "no reasoning field means no reasoning claimed");
    }

    #[test]
    fn a_server_whose_model_list_was_too_slow_is_still_a_server_that_answered() {
        let slow = ServerDiscovery { base_url: "https://openrouter.ai/api/v1".into(), reachable_without_listing: true, ..Default::default() };
        assert!(slow.is_reachable(), "a list that outran its timeout is a working server, not a dead one");
        let listed = ServerDiscovery {
            base_url: "x".into(),
            models: vec![DiscoveredModel {
                id: "m".into(),
                display_name: None,
                is_loaded: false,
                context_length: None,
                max_context_length: None,
                thinking: ThinkingProfile::unreported(),
                supports_tools: true,
                supports_vision: false,
                limits: Default::default(),
            }],
            ..Default::default()
        };
        assert!(listed.is_reachable());
        let dead = ServerDiscovery { base_url: "x".into(), ..Default::default() };
        assert!(!dead.is_reachable(), "nothing answered and nothing was seen: that one really is down");
    }
    use crate::ChatMessage;

    #[test]
    fn a_loaded_model_left_out_of_the_list_is_still_found() {
        let model = |id: &str| DiscoveredModel {
            id: id.into(),
            display_name: None,
            is_loaded: false,
            context_length: Some(8192),
            max_context_length: None,
            thinking: ThinkingProfile::unreported(),
            supports_tools: true,
            supports_vision: false,
            limits: Default::default(),
        };
        let disc = ServerDiscovery { models: vec![model("listed")], active_model: Some(model("loaded")), ..Default::default() };
        assert_eq!(disc.model("listed").map(|m| m.id.as_str()), Some("listed"));
        assert_eq!(disc.model("loaded").map(|m| m.id.as_str()), Some("loaded"));
        assert!(disc.model("absent").is_none());
    }

    #[test]
    fn a_model_is_listed_under_the_name_the_server_gave_it() {
        let model = DiscoveredModel {
            id: "models/gemini-3-flash".into(),
            display_name: Some("Gemini 3 Flash".into()),
            is_loaded: false,
            context_length: Some(1_048_576),
            max_context_length: None,
            thinking: ThinkingProfile::unsupported(),
            supports_tools: true,
            supports_vision: false,
            limits: Default::default(),
        };
        assert_eq!(model.capabilities_summary(), "Gemini 3 Flash · 1M ctx · tools · no reasoning");
        // A model the server named nothing is listed as it is.
        let plain = DiscoveredModel { display_name: None, ..model.clone() };
        assert_eq!(plain.capabilities_summary(), "1M ctx · tools · no reasoning");
    }

    #[test]
    fn gemini_models_bring_their_context_and_thinking_levels() {
        let native = serde_json::json!({ "models": [
            { "name": "models/gemini-2.5-flash", "inputTokenLimit": 1048576, "thinking": true,
              "supportedGenerationMethods": ["generateContent", "countTokens"] },
            { "name": "models/gemini-2.5-pro", "inputTokenLimit": 1048576, "thinking": true,
              "supportedGenerationMethods": ["generateContent"] },
            { "name": "models/gemini-3-flash", "inputTokenLimit": 1048576, "thinking": true,
              "supportedGenerationMethods": ["generateContent"] },
            { "name": "models/text-embedding-004", "inputTokenLimit": 2048,
              "supportedGenerationMethods": ["embedContent"] }
        ] });
        let models = parse_server_models(&native);
        assert_eq!(models.len(), 3, "embedding models are not chat models");
        assert_eq!(models[0].context_length, Some(1048576));
        assert_eq!(models[0].thinking.presets, vec!["none", "low", "medium", "high"]);
        assert_eq!(models[1].thinking.presets, vec!["low", "medium", "high"], "2.5 Pro cannot turn thinking off");
        assert_eq!(models[2].thinking.presets, vec!["minimal", "low", "medium", "high"]);

        assert_eq!(gemini_thinking_config("models/gemini-2.5-flash", "none"), serde_json::json!({ "thinking_budget": 0, "include_thoughts": false }));
        assert_eq!(gemini_thinking_config("models/gemini-2.5-pro", "high")["thinking_budget"], 24576);
        assert_eq!(gemini_thinking_config("models/gemini-3-flash", "low"), serde_json::json!({ "thinking_level": "low", "include_thoughts": true }));
        let mut body = serde_json::json!({ "model": "models/gemini-3-flash" });
        models[2].thinking.apply_to_request(&mut body, "high");
        assert_eq!(body["extra_body"]["google"]["thinking_config"]["thinking_level"], "high");
        assert!(body.get("reasoning_effort").is_none(), "it cannot go together with thinking_config");
    }

    #[test]
    fn each_gemini_family_is_offered_only_the_levels_it_takes() {
        let levels = |m: &str| gemini_profile(m, true).presets;
        assert_eq!(levels("gemini-3.8-flash"), vec!["low", "medium", "high"], "Flash from 3.7 on refuses minimal");
        assert_eq!(levels("gemini-3.6-flash"), vec!["minimal", "low", "medium", "high"]);
        assert_eq!(levels("gemini-3.5-flash-lite"), vec!["minimal", "low", "medium", "high"]);
        assert_eq!(levels("models/gemini-3-pro-preview"), vec!["low", "high"]);
        assert_eq!(levels("gemini-3.1-pro-preview"), vec!["low", "medium", "high"]);
        assert_eq!(levels("gemini-2.5-flash-lite"), vec!["none", "low", "medium", "high"]);
        assert_eq!(levels("gemini-flash-latest"), vec!["low", "medium", "high"], "an alias is offered what every model takes");
        assert!(!gemini_profile("gemini-2.0-flash", false).supported);

        assert_eq!(gemini_version("models/gemini-3.1-pro-preview"), Some((3, 1)));
        assert_eq!(gemini_version("gemini-3-flash"), Some((3, 0)));
        assert_eq!(gemini_version("gemini-flash-latest"), None);
        assert_eq!(gemini_version("gemma-3-27b-it"), None);

        assert_eq!(gemini_thinking_config("gemini-3.8-flash", "minimal")["thinking_level"], "low", "the nearest level it takes");
        assert_eq!(gemini_thinking_config("gemini-3-pro-preview", "medium")["thinking_level"], "high");
        assert_eq!(gemini_thinking_config("gemini-3-pro-preview", "off")["thinking_level"], "low", "3 Pro cannot stop thinking");
        assert_eq!(gemini_thinking_config("gemini-3-flash", "off")["thinking_level"], "minimal");
        assert_eq!(gemini_thinking_config("gemini-2.5-pro", "off")["thinking_budget"], 128, "2.5 Pro cannot stop thinking");
        assert_eq!(gemini_thinking_config("gemini-3-flash", "auto"), serde_json::json!({ "include_thoughts": true }), "the model's own default");
    }

    #[test]
    fn off_takes_the_least_thinking_and_low_takes_low_when_both_are_offered() {
        let p = gemini_profile("gemini-3-flash", true);
        assert_eq!(p.min_effort(), Some("minimal"));
        assert_eq!(p.resolve_effort(crate::types::ThinkingEffort::Low), Some("low"));
    }

    #[test]
    fn a_fastapi_field_location_is_not_taken_for_the_allowed_values() {
        let err = r#"{"detail":[{"type":"literal_error","loc":["body","reasoning_effort"],"msg":"Input should be 'low', 'medium' or 'high'"}]}"#;
        let learned = ThinkingProfile::parse_api_error(err);
        assert!(learned.as_ref().is_none_or(|p| !p.presets.contains(&"reasoning_effort".to_string())), "{learned:?}");
        let listed = ThinkingProfile::parse_api_error("reasoning_effort must be one of ['low', 'medium', 'high']").unwrap();
        assert_eq!(listed.presets, vec!["low", "medium", "high"]);
    }

    #[test]
    fn a_model_is_not_given_reasoning_settings_because_of_its_name() {
        // A model name alone ("qwen", "think") is not evidence of reasoning support.
        let v0 = serde_json::json!({"data":[{"id":"qwen3.6-35b-a3b-mtp","type":"vlm","arch":"qwen35moe","state":"loaded","capabilities":["tool_use"]}]});
        let m = &parse_server_models(&v0)[0];
        assert!(!m.thinking.supported);
        assert!(m.thinking.is_unreported(), "the server said nothing, so nothing is known");

        let named_to_tempt = serde_json::json!({"data":[{"id":"deepseek-r1-thinking-reasoner-gemma-4"}]});
        assert!(parse_server_models(&named_to_tempt)[0].thinking.is_unreported());
    }

    #[test]
    fn a_model_lm_studio_describes_without_reasoning_cannot_reason() {
        let v1 = serde_json::json!({"models":[{"key":"qwen2.5-coder-7b","type":"llm","capabilities":{"vision":false,"trained_for_tool_use":true}}]});
        let m = &parse_server_models(&v1)[0];
        assert!(!m.thinking.supported);
        assert!(!m.thinking.is_unreported(), "v1 lists reasoning for every model that has it");
    }

    #[test]
    fn what_one_listing_said_about_reasoning_fills_a_listing_that_said_nothing() {
        let silent = parse_server_models(&serde_json::json!({"data":[{"id":"m","state":"loaded"}]}));
        let told = parse_server_models(&serde_json::json!({"models":[{"key":"m","capabilities":{"reasoning":{"allowed_options":["off","on"],"default":"on"}}}]}));
        let merged = merge_server_models(silent, told);
        assert!(merged[0].thinking.supported);
        assert_eq!(merged[0].thinking.presets, vec!["off", "on"]);
        assert!(merged[0].is_loaded, "what the first listing knew is kept");
    }

    #[test]
    fn llama_server_reports_the_context_it_runs_with_and_the_one_it_was_trained_for() {
        // Real llama-server b10630 listing, trimmed: both "models" and "data".
        let listing = serde_json::json!({
            "models": [{"name": "/models/gemma.gguf", "model": "/models/gemma.gguf", "capabilities": ["completion"]}],
            "object": "list",
            "data": [{"id": "/models/gemma.gguf", "object": "model", "owned_by": "llamacpp",
                      "meta": {"n_ctx": 2048, "n_ctx_train": 131072}}]
        });
        let models = parse_server_models(&listing);
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, "/models/gemma.gguf");
        assert_eq!(models[0].context_length, Some(2048));
        assert_eq!(models[0].max_context_length, Some(131072));
    }

    #[test]
    fn a_vision_model_is_recognised_however_the_server_says_so() {
        let by_type = serde_json::json!({"data":[{"id":"qwen3.6-35b","type":"vlm","capabilities":["tool_use"]}]});
        assert!(parse_server_models(&by_type)[0].supports_vision);

        let by_capability = serde_json::json!({"data":[{"id":"m","capabilities":["tool_use","vision"]}]});
        assert!(parse_server_models(&by_capability)[0].supports_vision);

        let text_only = serde_json::json!({"data":[{"id":"m","type":"llm","capabilities":["tool_use"]}]});
        assert!(!parse_server_models(&text_only)[0].supports_vision);
    }

    #[test]
    fn the_correction_changes_the_preset_auto_picks() {
        let profile = ThinkingProfile {
            presets: vec!["off".into(), "low".into(), "medium".into(), "high".into()],
            protocol: ThinkingProtocol::ReasoningEffort,
            supported: true,
            default_preset: Some("medium".into()),
        };
        let ask = [crate::types::ChatMessage::user(
            "Refactor the whole project: split the loop into steps, then fix the failing tests in crates/core/src/loop_.rs",
        )];
        let neutral = profile.resolve_dynamic_biased(&ask, 0).map(str::to_string);
        let turned_down = profile.resolve_dynamic_biased(&ask, -1).map(str::to_string);
        assert_eq!(neutral.as_deref(), Some("high"), "a big task asks for the most thinking");
        assert_eq!(turned_down.as_deref(), Some("medium"), "the learned step is actually applied");
        assert_eq!(profile.resolve_dynamic_biased(&ask, 0).map(str::to_string), neutral, "no bias, no change");
    }

    #[test]
    fn test_min_and_max_effort_selection() {
        let p_binary = ThinkingProfile {
            presets: vec!["off".into(), "on".into()],
            protocol: ThinkingProtocol::BooleanFlag,
            supported: true,
            default_preset: Some("on".into()),
        };
        assert_eq!(p_binary.min_effort(), Some("off"));
        assert_eq!(p_binary.max_effort(), Some("on"));
        assert_eq!(p_binary.resolve_effort(crate::types::ThinkingEffort::Default), Some("on"));

        let p_four = ThinkingProfile {
            presets: vec!["off".into(), "low".into(), "medium".into(), "high".into()],
            protocol: ThinkingProtocol::ReasoningEffort,
            supported: true,
            default_preset: None,
        };
        assert_eq!(p_four.min_effort(), Some("off"));
        assert_eq!(p_four.max_effort(), Some("high"));

        let p_classic = ThinkingProfile {
            presets: vec!["low".into(), "medium".into(), "high".into()],
            protocol: ThinkingProtocol::ReasoningEffort,
            supported: true,
            default_preset: None,
        };
        assert_eq!(p_classic.min_effort(), Some("low"));
        assert_eq!(p_classic.max_effort(), Some("high"));

        let p_xhigh = ThinkingProfile {
            presets: vec!["low".into(), "high".into(), "xhigh".into()],
            protocol: ThinkingProtocol::ReasoningEffort,
            supported: true,
            default_preset: None,
        };
        assert_eq!(p_xhigh.min_effort(), Some("low"));
        assert_eq!(p_xhigh.max_effort(), Some("xhigh"));
    }

    #[test]
    fn test_parse_api_error_extracts_presets() {
        let err1 = "Invalid reasoning_effort 'off'. Supported values are: ['low', 'medium', 'high']";
        let p1 = ThinkingProfile::parse_api_error(err1).expect("parsed p1");
        assert_eq!(p1.presets, vec!["low", "medium", "high"]);
        assert_eq!(p1.min_effort(), Some("low"));

        let err2 = "reasoning_effort must be one of: ['low', 'high', 'xhigh']";
        let p2 = ThinkingProfile::parse_api_error(err2).expect("parsed p2");
        assert_eq!(p2.presets, vec!["low", "high", "xhigh"]);
        assert_eq!(p2.max_effort(), Some("xhigh"));

        let err3 = "Invalid value for reasoning. Expected one of: [off, on]";
        let p3 = ThinkingProfile::parse_api_error(err3).expect("parsed p3");
        assert_eq!(p3.presets, vec!["off", "on"]);
        assert_eq!(p3.min_effort(), Some("off"));

        let err4 = "Unrecognized request argument: reasoning_effort";
        let p4 = ThinkingProfile::parse_api_error(err4).expect("parsed p4");
        assert!(!p4.supported);
        assert_eq!(p4.min_effort(), None);

        let err5 = "Reasoning setting 'high' is not supported by model. Supported settings: 'on', 'off'. Falling back to reasoning setting 'on'.";
        let p5 = ThinkingProfile::parse_api_error(err5).expect("parsed p5");
        assert_eq!(p5.presets, vec!["on", "off"]);
        assert_eq!(p5.protocol, ThinkingProtocol::LmStudio);
    }

    #[test]
    fn a_model_the_v1_listing_leaves_out_is_taken_from_v0() {
        // Real LM Studio shapes: v1 without the loaded qwen, v0 with it.
        let v1 = serde_json::json!({"models": [
            {"type": "llm", "key": "gemma-4-e2b-it-qat@q4_k_xl", "loaded_instances": [], "max_context_length": 131072,
             "capabilities": {"vision": false, "trained_for_tool_use": true,
                              "reasoning": {"allowed_options": ["off", "on"], "default": "on"}}},
            {"type": "embedding", "key": "text-embedding-nomic-embed-text-v1.5", "loaded_instances": [], "max_context_length": 2048}
        ]});
        let v0 = serde_json::json!({"data": [
            {"id": "qwen3.6-35b-a3b-mtp", "type": "vlm", "state": "loaded", "max_context_length": 262144},
            {"id": "gemma-4-e2b-it-qat@q4_k_xl", "type": "llm", "state": "not-loaded", "max_context_length": 131072},
            {"id": "text-embedding-nomic-embed-text-v1.5", "type": "embeddings", "state": "not-loaded", "max_context_length": 2048}
        ]});
        let merged = merge_server_models(parse_server_models(&v1), parse_server_models(&v0));
        let ids: Vec<&str> = merged.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["gemma-4-e2b-it-qat@q4_k_xl", "qwen3.6-35b-a3b-mtp"]);
        assert!(merged[1].is_loaded, "the loaded model is found and known to be loaded");
        assert!(merged[1].supports_vision);
        assert!(merged[0].supports_tools && merged[0].thinking.supported, "what v1 knew about a model it listed is kept");
    }

    #[test]
    fn a_model_loaded_according_to_v0_is_loaded_even_if_v1_listed_it_idle() {
        let v1 = serde_json::json!({"models": [{"type": "llm", "key": "m", "loaded_instances": [], "max_context_length": 131072}]});
        let v0 = serde_json::json!({"data": [{"id": "m", "type": "llm", "state": "loaded", "loaded_context_length": 32768}]});
        let merged = merge_server_models(parse_server_models(&v1), parse_server_models(&v0));
        assert_eq!(merged.len(), 1);
        assert!(merged[0].is_loaded);
        assert_eq!(merged[0].context_length, Some(32768));
    }

    #[test]
    fn an_embedding_model_is_never_offered_as_a_chat_model() {
        let v1 = serde_json::json!({"models": [
            {"type": "llm", "key": "chat", "loaded_instances": []},
            {"type": "embedding", "key": "text-embedding-nomic-embed-text-v1.5", "loaded_instances": []}
        ]});
        let v0 = serde_json::json!({"data": [
            {"id": "chat", "type": "llm", "state": "not-loaded"},
            {"id": "text-embedding-nomic-embed-text-v1.5", "type": "embeddings", "state": "not-loaded"}
        ]});
        for listing in [v1, v0] {
            let ids: Vec<String> = parse_server_models(&listing).into_iter().map(|m| m.id).collect();
            assert_eq!(ids, vec!["chat".to_string()], "{listing}");
        }
    }

    #[test]
    fn test_parse_server_models_lm_studio_v1() {
        let json = serde_json::json!({
            "models": [
                {
                    "type": "llm",
                    "publisher": "unsloth",
                    "key": "gemma-4-e2b-it-qat@q4_k_xl",
                    "display_name": "Gemma 4 E2B Instruct QAT UD",
                    "architecture": "gemma4",
                    "loaded_instances": [
                        {
                            "id": "gemma-4-e2b-it-qat@q4_k_xl",
                            "config": {
                                "context_length": 131072
                            }
                        }
                    ],
                    "max_context_length": 131072,
                    "capabilities": {
                        "vision": false,
                        "trained_for_tool_use": true,
                        "reasoning": {
                            "allowed_options": [
                                "off",
                                "on"
                            ],
                            "default": "on"
                        }
                    }
                }
            ]
        });

        let models = parse_server_models(&json);
        assert_eq!(models.len(), 1);
        let m = &models[0];
        assert_eq!(m.id, "gemma-4-e2b-it-qat@q4_k_xl");
        assert_eq!(m.display_name.as_deref(), Some("Gemma 4 E2B Instruct QAT UD"));
        assert!(m.is_loaded);
        assert_eq!(m.context_length, Some(131072));
        assert_eq!(m.context_display().as_deref(), Some("131k ctx"));
        let mut m_64k = m.clone();
        m_64k.context_length = Some(65536);
        assert_eq!(m_64k.context_display().as_deref(), Some("66k ctx"));
        m_64k.context_length = Some(64000);
        assert_eq!(m_64k.context_display().as_deref(), Some("64k ctx"));
        let mut m_128k = m.clone();
        m_128k.context_length = Some(128000);
        assert_eq!(m_128k.context_display().as_deref(), Some("128k ctx"));
        assert!(m.supports_tools);
        assert!(!m.supports_vision);
        assert!(m.thinking.supported);
        assert_eq!(m.thinking.presets, vec!["off", "on"]);
        assert_eq!(m.thinking.protocol, ThinkingProtocol::LmStudio);
        assert_eq!(m.thinking.default_preset.as_deref(), Some("on"));
    }

    #[test]
    fn greetings_and_acknowledgements_need_no_reasoning() {
        use crate::types::ChatMessage;
        for text in ["Hello!", "thanks, ok", "What's up bro!", "Good morning", "ок", "да"] {
            assert_eq!(
                ThinkingProfile::analyze_turn_complexity(&[ChatMessage::user(text)]),
                TaskComplexity::Minimal,
                "{text}"
            );
        }
        assert_eq!(
            ThinkingProfile::analyze_turn_complexity(&[ChatMessage::user(
                "# Memory (automatically loaded)\n\n---\n\nHello"
            )]),
            TaskComplexity::Minimal
        );
    }

    #[test]
    fn a_russian_prompt_is_judged_like_the_same_prompt_in_english() {
        use crate::types::ChatMessage;
        // 57 characters, 94 bytes: counted as "long" when length was in bytes.
        let ru = ThinkingProfile::analyze_turn_complexity(&[ChatMessage::user(
            "Прочитай src/parser.rs и коротко опиши что делает функция",
        )]);
        let en = ThinkingProfile::analyze_turn_complexity(&[ChatMessage::user(
            "Read src/parser.rs and briefly describe what the function does",
        )]);
        assert_eq!(ru, en, "same request, same effort");
        assert!(ru <= TaskComplexity::Medium, "a file read is not maximum-reasoning work: {ru:?}");
    }

    #[test]
    fn ordinary_work_does_not_get_maximum_reasoning() {
        use crate::types::ChatMessage;
        for text in [
            "Write a JSON parsing function in Rust",
            "Добавь док-комментарий над parse_duration",
            "What is DNS?",
            "Rename the cache field to store",
        ] {
            let level = ThinkingProfile::analyze_turn_complexity(&[ChatMessage::user(text)]);
            assert!(
                level <= TaskComplexity::Medium,
                "{text} came out as {level:?}; High is for work that is failing or multi-step"
            );
        }
    }

    #[test]
    fn hard_work_is_recognised_as_hard() {
        use crate::types::ChatMessage;
        for text in [
            "Fix the panic in parser.rs, then add a test for it and run the suite",
            "Почини ошибку в src/loop.rs, потом прогони тесты",
            "Think step by step and compare B-trees and LSM-trees",
            "Why does the build fail with a borrow error in src/main.rs?",
        ] {
            assert_eq!(
                ThinkingProfile::analyze_turn_complexity(&[ChatMessage::user(text)]),
                TaskComplexity::High,
                "{text}"
            );
        }
    }

    #[test]
    fn the_user_can_say_how_much_thinking_they_want() {
        use crate::types::ChatMessage;
        for brief in [
            "Name the capital of France, answer in one line without reasoning",
            "Кратко: что делает эта функция?",
        ] {
            assert_eq!(
                ThinkingProfile::analyze_turn_complexity(&[ChatMessage::user(brief)]),
                TaskComplexity::Minimal,
                "{brief}"
            );
        }
        assert_eq!(
            ThinkingProfile::analyze_turn_complexity(&[ChatMessage::user("Подробно разбери архитектуру цикла")]),
            TaskComplexity::High
        );
    }

    #[test]
    fn agreeing_to_a_big_job_inherits_the_job() {
        use crate::types::ChatMessage;

        let stated = vec![
            ChatMessage::user("Делаем полный рефактор проекта"),
            ChatMessage::assistant("Хорошо, начну с разбора зависимостей. Приступать?"),
            ChatMessage::user("делай"),
        ];
        assert_eq!(ThinkingProfile::analyze_turn_complexity(&stated), TaskComplexity::High);

        let proposed = vec![
            ChatMessage::user("Что тут можно улучшить?"),
            ChatMessage::assistant(
                "Предлагаю полный рефактор проекта: вынести цикл в отдельный модуль, \
                 переписать разбор аргументов и прогнать тесты. Делаем?",
            ),
            ChatMessage::user("да"),
        ];
        assert_eq!(ThinkingProfile::analyze_turn_complexity(&proposed), TaskComplexity::High);
    }

    #[test]
    fn scope_counts_even_when_the_sentence_is_short() {
        use crate::types::ChatMessage;
        let one_file = ThinkingProfile::analyze_turn_complexity(&[ChatMessage::user("Refactor the parser")]);
        let whole = ThinkingProfile::analyze_turn_complexity(&[ChatMessage::user("Refactor the whole project")]);
        assert!(whole > one_file, "{whole:?} vs {one_file:?}");
        assert_eq!(whole, TaskComplexity::High);
    }

    #[test]
    fn a_failed_tool_raises_the_level_but_a_successful_one_does_not() {
        use crate::types::{ChatMessage, Role};
        let tool = |content: &str| ChatMessage {
            role: Role::Tool,
            content: content.to_string(),
            reasoning: None,
            tool_call_id: Some("1".into()),
            tool_calls: vec![],
            images: Vec::new(),
            replay: None,
        };
        let task = ChatMessage::user("Read src/parser.rs and describe it");
        let base = ThinkingProfile::analyze_turn_complexity(std::slice::from_ref(&task));

        // Switching presets between steps costs the prefix cache.
        assert_eq!(
            ThinkingProfile::analyze_turn_complexity(&[task.clone(), tool("exit code: 0\noutput:\ndone")]),
            base
        );

        for failure in [
            "error: no such file: src/confg.rs",
            "exit code: 101\noutput:\ntest failures",
            "panicked at src/main.rs:42",
        ] {
            assert!(
                ThinkingProfile::analyze_turn_complexity(&[task.clone(), tool(failure)]) > base,
                "{failure}"
            );
        }
    }

    #[test]
    fn the_level_holds_across_the_steps_of_one_task() {
        use crate::types::{ChatMessage, Role};
        let history = vec![
            ChatMessage::user("Fix the compilation error in src/main.rs, then run the tests"),
            ChatMessage::assistant("Found a type error. Fix it now?"),
            ChatMessage::user("Yes"),
        ];
        assert_eq!(ThinkingProfile::analyze_turn_complexity(&history), TaskComplexity::High);

        let mut deep = history.clone();
        deep.push(ChatMessage {
            role: Role::Tool,
            content: "exit code: 0".into(),
            reasoning: None,
            tool_call_id: Some("2".into()),
            tool_calls: vec![],
            images: Vec::new(),
            replay: None,
        });
        assert_eq!(
            ThinkingProfile::analyze_turn_complexity(&deep),
            TaskComplexity::High,
            "the level must not drop halfway through a task"
        );
    }

    #[test]
    fn test_is_greeting_text_variants() {
        assert!(is_greeting_text("Hello!"));
        assert!(is_greeting_text("Hi there"));
        assert!(is_greeting_text("Hey!"));
        assert!(is_greeting_text("Good morning"));
        assert!(is_greeting_text("Hello there"));
        assert!(is_greeting_text("Hi!"));
        assert!(is_greeting_text("Thanks"));
        assert!(is_greeting_text("Thank you!"));
        assert!(is_greeting_text("Who are you?"));
        assert!(is_greeting_text("How are you?"));

        assert!(!is_greeting_text("Hello, write me a web server in Rust"));
        assert!(!is_greeting_text("fn main() { println!(); }"));
        assert!(!is_greeting_text("Fix bug in code"));
    }

    #[test]
    fn test_lm_studio_apply_to_request_suppression() {
        // Must not set reasoning_effort: LM Studio warns about it.
        let prof_bin = ThinkingProfile {
            presets: vec!["off".to_string(), "on".to_string()],
            protocol: ThinkingProtocol::LmStudio,
            supported: true,
            default_preset: Some("on".to_string()),
        };
        let mut body = serde_json::json!({});
        prof_bin.apply_to_request(&mut body, "off");
        assert_eq!(body.get("reasoning_effort"), None);
        assert_eq!(body["reasoning"], "off");
        assert_eq!(body["enable_thinking"], false);
        assert_eq!(body["chat_template_kwargs"]["enable_thinking"], false);

        prof_bin.apply_to_request(&mut body, "on");
        assert_eq!(body.get("reasoning_effort"), None);
        assert_eq!(body["reasoning"], "on");
        assert_eq!(body["enable_thinking"], true);
        assert_eq!(body["chat_template_kwargs"]["enable_thinking"], true);

        let prof_tiered = ThinkingProfile {
            presets: vec!["off".to_string(), "low".to_string(), "medium".to_string(), "high".to_string()],
            protocol: ThinkingProtocol::LmStudio,
            supported: true,
            default_preset: Some("medium".to_string()),
        };
        let mut body_t = serde_json::json!({});
        prof_tiered.apply_to_request(&mut body_t, "off");
        assert_eq!(body_t["reasoning_effort"], "off");
        assert_eq!(body_t["reasoning"], "off");
        assert_eq!(body_t["enable_thinking"], false);

        prof_tiered.apply_to_request(&mut body_t, "medium");
        assert_eq!(body_t["reasoning_effort"], "medium");
        assert_eq!(body_t["reasoning"], "medium");
        assert_eq!(body_t["enable_thinking"], true);
    }

    #[test]
    fn test_resolve_dynamic_binary_and_tiered() {
        use crate::types::ChatMessage;

        let binary_prof = ThinkingProfile {
            presets: vec!["off".to_string(), "on".to_string()],
            protocol: ThinkingProtocol::LmStudio,
            supported: true,
            default_preset: Some("on".to_string()),
        };

        let hello = vec![ChatMessage::user("Hello")];
        assert_eq!(binary_prof.resolve_dynamic_biased(&hello, 0), Some("off"));

        let code = vec![ChatMessage::user("Fix compilation error in main.rs")];
        assert_eq!(binary_prof.resolve_dynamic_biased(&code, 0), Some("on"));

        let tiered_prof = ThinkingProfile {
            presets: vec!["low".to_string(), "medium".to_string(), "high".to_string()],
            protocol: ThinkingProtocol::ReasoningEffort,
            supported: true,
            default_preset: Some("medium".to_string()),
        };

        assert_eq!(tiered_prof.resolve_dynamic_biased(&hello, 0), Some("low"));
        assert_eq!(tiered_prof.resolve_dynamic_biased(&code, 0), Some("high"));
    }

    /// The model with seven levels, the shape OpenRouter reports today.
    fn seven() -> ThinkingProfile {
        ThinkingProfile {
            presets: ["none", "minimal", "low", "medium", "high", "xhigh", "max"].iter().map(|s| s.to_string()).collect(),
            protocol: ThinkingProtocol::ReasoningEffort,
            supported: true,
            default_preset: Some("high".to_string()),
        }
    }

    #[test]
    fn every_level_a_model_offers_is_reachable_by_auto() {
        let prof = seven();
        let code = vec![ChatMessage::user("Fix compilation error in main.rs")];
        // The deep end of the ladder, and the step either side of it.
        assert_eq!(prof.resolve_dynamic_biased(&code, 0), Some("max"));
        assert_eq!(prof.resolve_dynamic_biased(&code, -1), Some("xhigh"));
        assert_eq!(prof.resolve_dynamic_biased(&code, 1), Some("max"), "+1 saturates, it never invents a level");
        // And the shallow end: a greeting is not worth seven levels of thinking.
        let hello = vec![ChatMessage::user("Hello")];
        assert_eq!(prof.resolve_dynamic_biased(&hello, 0), Some("none"));
        assert_eq!(prof.resolve_dynamic_biased(&hello, 1), Some("minimal"));
    }

    #[test]
    fn the_ladder_only_ever_names_a_preset_the_model_actually_has() {
        // A model with no level called "medium": the middle must land on a real
        // preset, not on one that was wished for.
        let odd = ThinkingProfile {
            presets: vec!["off".to_string(), "low".to_string(), "high".to_string()],
            protocol: ThinkingProtocol::ReasoningEffort,
            supported: true,
            default_preset: Some("low".to_string()),
        };
        for bias in -1..=1 {
            for prompt in ["Hello", "Write a parser for this format in Rust", "Fix compilation error in main.rs"] {
                let msgs = vec![ChatMessage::user(prompt)];
                let got = odd.resolve_dynamic_biased(&msgs, bias);
                assert!(got.is_some_and(|p| odd.presets.iter().any(|k| k == p)), "{prompt} bias {bias} -> {got:?}");
            }
        }
        assert_eq!(odd.resolve_dynamic_biased(&[ChatMessage::user("Fix compilation error in main.rs")], 0), Some("high"));
    }

    #[test]
    fn a_two_level_model_is_never_handled_a_middle_it_does_not_have() {
        let binary = ThinkingProfile {
            presets: vec!["off".to_string(), "on".to_string()],
            protocol: ThinkingProtocol::LmStudio,
            supported: true,
            default_preset: Some("on".to_string()),
        };
        let ordinary = vec![ChatMessage::user("Write a parser function in Rust")];
        assert_eq!(binary.resolve_dynamic_biased(&ordinary, 0), Some("on"), "an ordinary request must not turn thinking off");
        let hello = vec![ChatMessage::user("Hello")];
        assert_eq!(binary.resolve_dynamic_biased(&hello, 0), Some("off"), "but a greeting still may");
    }

    #[test]
    fn a_model_with_one_level_never_falls_off_the_end() {
        let single = ThinkingProfile {
            presets: vec!["medium".to_string()],
            protocol: ThinkingProtocol::ReasoningEffort,
            supported: true,
            default_preset: Some("medium".to_string()),
        };
        for bias in -1..=1 {
            assert_eq!(single.resolve_dynamic_biased(&[ChatMessage::user("Fix compilation error in main.rs")], bias), Some("medium"));
        }
    }

    #[test]
    fn tgbot_auto_maps_three_level_deepseek_cleanly() {
        let deepseek = ThinkingProfile {
            presets: vec!["low".into(), "high".into(), "max".into()],
            protocol: ThinkingProtocol::ReasoningEffort,
            supported: true,
            default_preset: Some("high".into()),
        };

        // Background chatter containing "подробно" and long text must NOT inflate a simple ping.
        let ping_with_bg = vec![ChatMessage::user(
            "[TURN_CONTEXT] sender: id:1 @owner flashback | role: owner | room: users | thread: msg:712\n\
             msg:712 [владелец] flashback (@flashback2k) (id:6834341973): @FlashAgentb731bot жив?\n\n\
             [фон комнаты — только чтобы понять текущее сообщение]\n\
             юзер: подробно расскажи про все настройки эквалайзера и кроссфейда в приложении, очень длинный текст\n\n\
             [Ответь ровно на msg:712 от flashback: остальные сообщения не адресаты.]",
        )];
        assert_eq!(deepseek.resolve_tgbot_biased(&ping_with_bg, 0), Some("low"));

        let simple_faq = vec![ChatMessage::user(
            "[TURN_CONTEXT] sender: id:7 @u Юзер | role: user | room: users | thread: msg:10\n\
             msg:10 [юзер] Юзер (@u) (id:7): @bot где скачать последнюю версию apk?",
        )];
        assert_eq!(deepseek.resolve_tgbot_biased(&simple_faq, 0), Some("low"));

        let bug_report = vec![ChatMessage::user(
            "[TURN_CONTEXT] sender: id:7 @u Юзер | role: user | room: users | thread: msg:11\n\
             msg:11 [юзер] Юзер (@u) (id:7): @bot у меня вылетает плеер при открытии очереди",
        )];
        assert_eq!(deepseek.resolve_tgbot_biased(&bug_report, 0), Some("high"));

        let issue_with_shot = vec![ChatMessage::user(
            "[TURN_CONTEXT] sender: id:7 @u Юзер | role: user | room: users | thread: report-12\n\
             msg:12 Пользователь [юзер] Юзер (@u) (id:7) просит завести issue: «не ставится обложка».\n\
             [скриншот сохранён: shots/1.webp — открой через read mode=image]",
        )];
        assert_eq!(deepseek.resolve_tgbot_biased(&issue_with_shot, 0), Some("high"));

        let crash_trace = vec![ChatMessage::user(
            "[TURN_CONTEXT] sender: id:7 @u Юзер | role: user | room: users | thread: msg:13\n\
             msg:13 [юзер] Юзер (@u) (id:7): @bot NullPointerException at com.rentalx.playa.PlayerService",
        )];
        assert_eq!(deepseek.resolve_tgbot_biased(&crash_trace, 0), Some("max"));

        let explicit_deep = vec![ChatMessage::user(
            "[TURN_CONTEXT] sender: id:7 @u Юзер | role: user | room: users | thread: msg:14\n\
             msg:14 [юзер] Юзер (@u) (id:7): @bot подробно разбери почему пропадает звук",
        )];
        assert_eq!(deepseek.resolve_tgbot_biased(&explicit_deep, 0), Some("max"));

        let failed_tool = vec![
            bug_report[0].clone(),
            ChatMessage::tool_result("c1", "err: у Telegram нет сообщения 999"),
        ];
        assert_eq!(deepseek.resolve_tgbot_biased(&failed_tool, 0), Some("max"));
    }

    #[test]
    fn descending_preset_lists_keep_low_and_high_oriented() {
        use crate::ThinkingEffort;
        let profile = ThinkingProfile {
            supported: true,
            presets: vec!["max".into(), "xhigh".into(), "high".into(), "medium".into(), "low".into()],
            protocol: ThinkingProtocol::ReasoningEffort,
            default_preset: Some("max".into()),
        };
        assert_eq!(profile.resolve_effort(ThinkingEffort::Low), Some("low"));
        assert_eq!(profile.resolve_effort(ThinkingEffort::Medium), Some("medium"));
        assert_eq!(profile.resolve_effort(ThinkingEffort::High), Some("max"));
        let hi = vec![ChatMessage::user("hi")];
        assert_eq!(profile.resolve_dynamic_biased(&hi, 0), Some("low"));
        let deep = vec![ChatMessage::user("think deeply about why the cache misses")];
        assert_eq!(profile.resolve_dynamic_biased(&deep, 0), Some("max"));
    }
}

