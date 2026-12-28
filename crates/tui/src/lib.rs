//! Terminal client core: [`ChatView`] turns loop events into lines, and
//! [`TuiGate`] answers approvals from the keyboard. `main.rs` is a thin
//! crossterm shell over this.

use std::sync::Arc;

use async_trait::async_trait;
use flashagent_core::{ApprovalGate, ApprovalRequest, ContextUsage, Decision, DoneReason, LoopEvent};
use parking_lot::Mutex;
use unicode_width::UnicodeWidthChar;

pub mod agents;
pub mod agents_view;
pub mod anim;
pub mod autocomplete;
pub mod backend_error;
pub mod clipboard;
pub mod composer;
pub mod context_modal;
pub mod goal;
pub mod mcp_view;
pub mod notice_log;
pub mod orchestrator_view;
pub mod prefill;
pub mod providers;
pub mod rules_view;
pub mod sampling;
pub mod screen;
mod panel;
pub mod select;
pub mod settings;
pub mod session_store;
pub mod startup;
pub mod subagents_view;
pub mod tasks_view;
pub mod tools_view;
pub mod theme;
pub mod usage_view;
#[cfg(test)]
mod untranslated;
mod tool_cards;
mod work;
pub mod image_cost;
pub mod i18n;
pub mod memory_view;
pub mod whatsnew;
pub mod wizard;
pub mod text;
mod stages;
mod welcome;
mod markdown;
mod highlight;
mod gates;
pub use text::*;
pub use stages::*;
pub use welcome::*;
pub use markdown::*;
pub use gates::*;
pub use tool_cards::shell_exit_code;
pub use autocomplete::{AutocompleteCategory, AutocompleteItem, AutocompletePopup};
pub use composer::{search_history, Composer, ComposerLayout, HistorySearch};
pub use context_modal::ContextModal;
pub use mcp_view::{McpModal, McpModalAction, McpViewTab};
pub use orchestrator_view::{OrchestratorAction, OrchestratorView};
pub use prefill::{BucketStats, ContextBucket, ModelPrefillProfile, PrefillTracker};
pub use providers::{ProvidersAction, ProvidersView};
pub use subagents_view::{SubagentsAction, SubagentsView};
pub use sampling::{SamplingAction, SamplingView};
pub use select::{ConfirmChoice, ConfirmSelect, SelectItem, SelectMenu};
pub use settings::{effort_for_model, SettingsAction, SettingsView};
pub use startup::{StartupAction, TrustScreen, TrustScreenMode};
pub use tasks_view::{TasksAction, TasksModal};
pub use wizard::{run_wizard, run_wizard_channel, SetupWizard};

use crossterm::event::{KeyCode, KeyModifiers, MouseEvent};
use flashagent_llm::{ChatMessage, ServerDiscovery};

/// What one compaction produced. The summary is also written into the system
/// message; the card reads it from here.
#[derive(Debug, Clone)]
pub struct CompactionResult {
    /// Tokens the window got back, in the unit the status line uses.
    pub saved: usize,
    /// The window as the bar showed it when the summary started, and what is
    /// left of it once the freed tokens are gone. The card's rule speaks in
    /// these numbers: it is read against the bar, not against the bill.
    pub window_before: usize,
    pub window_after: usize,
    /// The summary as it was stored, with the card's headings.
    pub summary: String,
    /// The summarising call's prompt and answer, when the server reported them;
    /// estimated from the conversation otherwise.
    pub input_tokens: usize,
    pub output_tokens: usize,
    /// The conversation the summary replaced, kept with the session so the
    /// exact words of the earlier turns are not lost.
    pub archive: Vec<ChatMessage>,
}

#[derive(Debug)]
pub enum UiEvent {
    /// Tagged with the turn that produced it.
    Loop { turn_id: u64, event: LoopEvent },
    Key(KeyCode, KeyModifiers),
    Paste(String),
    Mouse(MouseEvent),
    Resize(u16, u16),
    /// `turn_id` lets the UI drop results of a turn it already gave up on.
    Finished {
        turn_id: u64,
        /// On failure: the error text and the history up to it.
        result: Result<(Vec<ChatMessage>, DoneReason), (String, Vec<ChatMessage>)>,
    },
    ServerDiscovered(ServerDiscovery),
    /// A look at the server at this address got no answer (or an empty list).
    ServerSilent(String),
    /// The client now talks to the provider at `url`, and this is what that
    /// server said it runs; `None` if it did not answer.
    ProviderReady { url: String, discovery: Option<ServerDiscovery> },
    /// Settings → "Run Tool Test".
    ToolTestResult(String),
    /// Discovered model list for a saved provider (used by Orchestrator / Subagent pickers).
    ProviderModelsLoaded { provider: String, models: Vec<String> },
    ImageCost { model: String, per_pixel: f32, fixed: f32 },
    /// A probe that did not answer. The model is free to be tried again later:
    /// a slot left marked in flight never retried for the whole run.
    ImageCostFailed { model: String },
    /// Or why it could not be written.
    MemorySummary(Result<memory_view::MemorySummary, String>),
    BackgroundRecap {
        turn_id: u64,
        /// The session the recap was asked about. Aborting the task cannot
        /// recall an event already sent, and a recap that lands after a
        /// switch of sessions would otherwise name and annotate the one on
        /// screen, which is not the one it describes.
        session: String,
        recap: String,
        suggestion: Option<String>,
        /// A name for the session, from the same call. `None` when the model
        /// did not offer one; the first prompt stays what the picker shows.
        title: Option<String>,
    },
    /// A background command of this session ended.
    TaskEnded(flashagent_tools::TaskNotice),
    /// One provider answered the limits check `/usage` asked for.
    UsageLimits { provider: String, outcome: flashagent_llm::limits::LimitsOutcome },
    /// A notice the model posted through `user_interaction` mode notify.
    UserNotice { level: String, text: String },
    /// The wait before an automatic reconnect is over. The generation makes a
    /// timer from a superseded turn harmless.
    Retry { generation: u64 },
    /// Something a running subagent did, tagged with which child did it.
    SubagentEvent(flashagent_core::SubagentEvent),
    /// What a child has finished, said, or what the parent made of a report.
    SubagentOutbound(flashagent_core::SubagentOutbound),
    /// A piece of a compaction summary, as the model writes it.
    CompactionDelta(String),
    /// The previous summary attempt was refused: the open card starts again.
    CompactionReset,
    /// A compaction finished; history returns unchanged when no summary landed.
    Compacted {
        /// The session the summary was made for. The task outlives the screen it
        /// was started from, and a result that lands after a switch of sessions
        /// would otherwise be written into the conversation on screen.
        session: String,
        /// The history epoch when compaction started; prevents stale results
        /// from overwriting newer turns, `/clear`, `/rewind`, or `/resume`.
        epoch: u64,
        history: Vec<ChatMessage>,
        card: Result<CompactionResult, String>,
    },
}

/// Drives terminal colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    User,
    Assistant,
    Reasoning,
    Tool,
    ToolError,
    Diff,
    System,
    /// A compaction card: a rule, the summary, and a rule with what it cost.
    Compaction,
    /// A centred rule naming the model or thinking level the session runs on
    /// now. Written with the first message that uses the switch, not when the
    /// menu opened.
    Model,
    /// A running subagent: its role, what it is doing now, and what it spent.
    Subagent,
}

/// Tool semantics used by the reasoning stage label. Only Explore calls
/// actually fold together; the other variants describe separate cards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolGroupKind {
    Command { count: usize, last_cmd: String, is_running: bool },
    Explore { files: usize, searches: usize, last_target: String, is_running: bool },
    Edit { path: String, added: usize, deleted: usize, is_running: bool },
    Subagent { count: usize, last_task: String, is_running: bool },
    Memory { scopes: Vec<String>, is_running: bool },
    Generic { name: String, summary: String, is_running: bool },
}

pub mod tool_views;

/// Cap retained tool output stored in ChatView for rendering/copy so long
/// sessions with huge tool outputs do not grow RAM without bound.
pub const MAX_RETAINED_TOOL_RESULT_BYTES: usize = 64 * 1024;

pub(crate) fn cap_tool_result(text: &str) -> String {
    if text.len() <= MAX_RETAINED_TOOL_RESULT_BYTES {
        return text.to_string();
    }
    let mut end = MAX_RETAINED_TOOL_RESULT_BYTES;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    let omitted = text.len() - end;
    let note = crate::i18n::tr_fill(
        "… [{omitted} bytes truncated]",
        &[("omitted", &omitted.to_string())],
    );
    format!("{}\n{note}", &text[..end])
}

/// One retained call, alone or inside an adjacent read/search group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCallRecord {
    /// The call's own id, so a finish finds the row it belongs to while other
    /// calls of the same batch are still running.
    pub id: String,
    pub name: String,
    pub args_json: String,
    pub result: Option<String>,
    pub is_error: bool,
    pub is_running: bool,
    /// Counts from the real diff, taken before the call runs and before the
    /// retained diff text is bounded.
    pub added: usize,
    pub deleted: usize,
    /// The retained real diff. Sessions do not persist it; replayed calls
    /// show their retained result and label any argument-derived preview.
    pub diff: Option<String>,
    /// Measured execution time, if supplied by the caller. ToolStarted may
    /// precede approval, so its arrival is not an execution clock.
    pub elapsed_ms: Option<u64>,
}

impl ToolCallRecord {
    pub fn state(&self, waiting: bool) -> tool_views::CallState {
        if !self.is_running && self.result.as_deref().and_then(tool_cards::not_run_note).is_some() {
            tool_views::CallState::NotRun
        } else {
            tool_views::CallState::of(self.is_running, self.is_error, waiting)
        }
    }
}

/// One compaction as the transcript shows it: a header while the summary is
/// being written, then the summary and what the call cost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompactionCard {
    pub state: CompactionState,
    pub started_at_ms: Option<u64>,
    pub summary: String,
    /// `None` for a card restored from a session file, which stores the
    /// summary but not the summarising call's bill.
    pub input_tokens: Option<usize>,
    pub output_tokens: Option<usize>,
    /// The window before and after the summary; zero when the card came from
    /// a session file, which stores no sizes.
    pub window_before: usize,
    pub window_after: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompactionState {
    Started,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatLine {
    pub kind: LineKind,
    /// Without prefix.
    pub text: String,
    /// Raw arguments, also kept for old/synthetic tool notices.
    pub details: Option<String>,
    pub tool_group: Option<ToolGroupKind>,
    /// For reasoning blocks.
    pub reasoning_secs: Option<u64>,
    pub tool_name: Option<String>,
    pub tool_result: Option<String>,
    /// Per-card expansion override.
    pub is_expanded: Option<bool>,
    /// A preview was cut short and the owner asked for all retained content.
    /// Folding clears this, so the next open is a preview again.
    pub full: bool,
    /// Exact arguments are an optional inspector, not the default card body.
    pub tool_arguments_open: bool,
    pub tool_calls: Vec<ToolCallRecord>,
    /// Which running subagent this line reports, so its row can be updated in
    /// place as the child works instead of a new line per event.
    /// Set on a [`LineKind::Compaction`] line.
    pub compaction: Option<CompactionCard>,
}

impl ChatLine {
    pub fn new(kind: LineKind, text: impl Into<String>) -> Self {
        Self {
            kind,
            text: text.into(),
            details: None,
            tool_group: None,
            reasoning_secs: None,
            tool_name: None,
            tool_result: None,
            is_expanded: None,
            full: false,
            tool_arguments_open: false,
            tool_calls: Vec::new(),
            compaction: None,
        }
    }

    pub fn with_details(kind: LineKind, text: impl Into<String>, details: impl Into<String>) -> Self {
        Self {
            kind,
            text: text.into(),
            details: Some(details.into()),
            tool_group: None,
            reasoning_secs: None,
            tool_name: None,
            tool_result: None,
            is_expanded: None,
            full: false,
            tool_arguments_open: false,
            tool_calls: Vec::new(),
            compaction: None,
        }
    }
}

#[derive(Default, Clone)]
struct SettledRenderCache {
    lines: SettledLines,
    /// Beside `lines`, see `RowOwners`.
    owners: std::sync::Arc<Vec<Option<Click>>>,
    tool_zones: std::sync::Arc<Vec<ToolActionZone>>,
    boundary: usize,
    width: usize,
    expansion: ReasoningExpansion,
    language: i18n::Lang,
    /// The `last_user_idx` this cache was built for (relevant under `verbose: last`).
    last_user_idx: usize,
    /// Everything before the current turn, including its click map, can
    /// survive a fold or a change of the latest turn under verbose: last.
    stable_boundary: usize,
    stable_rows: usize,
    stable_zones: usize,
}

/// For each row of the last `render_split`, settled then live, the line a click
/// on it opens or folds: a thought or a tool call. `None` for every other row.
#[derive(Default)]
struct RowOwners {
    settled: std::sync::Arc<Vec<Option<Click>>>,
    live: Vec<Option<Click>>,
    settled_tool_zones: std::sync::Arc<Vec<ToolActionZone>>,
    /// Relative to the first live row; public hit tests translate it.
    live_tool_zones: Vec<ToolActionZone>,
}

/// Shared, not copied: a long session has tens of thousands of rows, and
/// copying them each frame cost as much as the whole history.
pub type SettledLines = std::sync::Arc<Vec<RenderLine>>;

/// What a click on a transcript row reaches: a block's header, which folds
/// or opens it, or the cut of a preview, which shows the whole block. The
/// body of an open block reaches nothing: it is text to read, and a click
/// there used to fold pages of thought away by accident.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Click {
    Work(usize),
    Fold(usize),
    Expand(usize),
}

/// Cell-level controls on the shared tool shell. Kept separate from `Click`
/// so old callers that only toggle transcript rows stay compatible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolAction {
    Close(usize),
    Copy(usize),
    Arguments(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolActionZone {
    /// Transcript row: settled rows, then live rows, as in `owner_at`.
    pub row: usize,
    pub from: usize,
    /// Exclusive visible-cell end, not a byte or character offset.
    pub to: usize,
    pub action: ToolAction,
}

/// The rows of an opened block shown before the cut. A long thought or a
/// chatty tool used to pour hundreds of rows into the transcript and push
/// the conversation off the screen; a preview keeps the box to a glance,
/// and the cut answers a click with the whole block.
pub const BLOCK_PREVIEW_ROWS: usize = 20;

/// The one measure of a conversation block: wide enough for code, never so
/// wide that prose runs across a 200-column terminal. The welcome card, tool
/// cards, thoughts, the goal card and the report all use it, so their right
/// edges agree.
pub fn content_width(cols: usize) -> usize {
    cols.min(108)
}

#[derive(Default)]
/// A tool call the model is still writing. Its arguments arrive a piece at a
/// time, and the screen says what is being prepared before the call is whole
/// enough to run: a long edit takes seconds, and silence reads as a stall.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolDraft {
    pub bytes: usize,
    pub name: String,
    pub args: String,
}

#[derive(Default)]
pub struct ChatView {
    work: work::WorkLog,
    lines: Vec<ChatLine>,
    /// The calls being written right now, by the stream's own index.
    drafts: std::collections::BTreeMap<usize, ToolDraft>,
    preview: Option<flashagent_llm::ToolPreview>,
    /// An approval or question card is up: the call in flight has not run.
    awaiting_user: Option<usize>,
    /// The assistant line being streamed.
    streaming: Option<usize>,
    streaming_reasoning: Option<usize>,
    reasoning_start: Option<std::time::Instant>,
    /// Started but not finished; drawn with a spinner.
    open_tool: Option<usize>,
    /// Lines in the welcome card.
    card_len: usize,
    /// The card's own buttons: (card row, from column, to column, what a click
    /// there does). Columns count visible cells of the row as painted.
    welcome_zones: Vec<(usize, usize, usize, crate::welcome::WelcomeButton)>,
    needs_reprint: bool,
    /// Settled lines rendered once, not re-parsed every frame.
    settled_cache: Mutex<SettledRenderCache>,
    row_owners: Mutex<RowOwners>,
    /// Where the transcript stood when the context was last compacted: the
    /// lines before it are no longer sent, so they no longer count.
    ///
    /// A boundary and not a number: the baseline used to be counted in
    /// characters and subtracted from a count in tokens, and after every
    /// compaction the gauge read zero.
    context_baseline_line: usize,
}

/// A thin rule with a centred label, the way a compaction card opens and
/// closes. The label is dimmer than the body so the summary stays the thing
/// the eye lands on.
fn compaction_rule(label: &str, width: usize) -> String {
    const RULE: &str = "\x1b[38;2;95;90;85m";
    const LABEL: &str = "\x1b[38;2;160;155;145m";
    let width = width.max(20);
    let text = format!(" {label} ");
    let label_width = visible_width(&text);
    if label_width >= width {
        return format!("{LABEL}{}\x1b[0m", clip_ansi(&text, width));
    }
    let left = (width - label_width) / 2;
    let right = width - label_width - left;
    format!("{RULE}{}{LABEL}{text}{RULE}{}\x1b[0m", "─".repeat(left), "─".repeat(right))
}

/// Markdown headings keep their emphasis but lose the list-style mark the
/// transcript uses elsewhere: a compaction summary is a document, not a block
/// of the chat. Heading levels stay distinguishable by weight.
fn restyle_compaction_heading(row: &str) -> String {
    for (mark, colour) in [
        ("\x1b[1;38;2;255;255;255m♦ ", "\x1b[1;38;2;232;227;218m"),
        ("\x1b[1;38;2;160;155;145m◊ ", "\x1b[1;38;2;232;227;218m"),
        ("\x1b[1;38;2;225;230;240m▸ ", "\x1b[1;38;2;205;200;190m"),
        ("\x1b[38;2;180;185;200m▪ ", "\x1b[38;2;232;227;218m"),
    ] {
        if let Some(rest) = row.strip_prefix(mark) {
            return format!("{colour}{rest}");
        }
    }
    row.to_string()
}

/// The card that takes the place of the turns a summary replaced: a rule, the
/// summary rendered as markdown, and a rule saying what the call cost.
fn render_compaction_card(card: &CompactionCard, width: usize, now_ms: u64) -> Vec<RenderLine> {
    let mut out = Vec::new();
    out.push((LineKind::Compaction, compaction_rule(crate::i18n::tr("Session compaction started"), width)));
    out.push((LineKind::Compaction, String::new()));
    match card.state {
        CompactionState::Started => {
            // The summary follows the header word by word, and the spinner sits
            // under what has arrived, so a quiet prefill still looks alive.
            if !card.summary.is_empty() {
                let inner = width.saturating_sub(4).max(20);
                for row in render_markdown_text(&card.summary, inner) {
                    out.push((LineKind::Compaction, format!("  {}", restyle_compaction_heading(&row))));
                }
                out.push((LineKind::Compaction, String::new()));
            }
            // Drawn from the clock, not from event count: the open card is live
            // while the model writes, so the spinner shows the wait is moving.
            let elapsed = crate::goal::human_duration(std::time::Duration::from_millis(
                now_ms.saturating_sub(card.started_at_ms.unwrap_or(now_ms)),
            ));
            let status = crate::i18n::tr_fill("Writing a summary of the conversation… {elapsed}", &[("elapsed", &elapsed)]);
            let status = format!(
                "\x1b[38;2;145;140;134m{}\x1b[0m {}",
                anim::spinner(now_ms),
                anim::shimmer(&status, now_ms, 2200, anim::Rgb(190, 185, 178), anim::Rgb(245, 240, 230))
            );
            for row in wrap(&status, width.saturating_sub(2)) {
                out.push((LineKind::Compaction, format!("  {row}")));
            }
        }
        CompactionState::Failed => {
            let body = format!("  \x1b[38;2;230;110;95m{}\x1b[0m", card.summary);
            for row in wrap(&body, width.saturating_sub(2)) {
                out.push((LineKind::Compaction, row));
            }
        }
        CompactionState::Done => {
            let inner = width.saturating_sub(4).max(20);
            for row in render_markdown_text(&card.summary, inner) {
                out.push((LineKind::Compaction, format!("  {}", restyle_compaction_heading(&row))));
            }
        }
    }
    // The card opens when the summary starts and closes when it lands: a rule
    // at the bottom while it is still being written would be claiming a result.
    if card.state != CompactionState::Started {
        out.push((LineKind::Compaction, String::new()));
        // The bill belongs to the calls that wrote the summary; the rule below
        // belongs to the window. Side by side they read as one figure, which is
        // how "298k in" ended up beside a bar showing 50k.
        if card.state == CompactionState::Done {
            if let (Some(input), Some(output)) = (card.input_tokens, card.output_tokens) {
                let cost = crate::i18n::tr_fill(
                    "summary cost {input} in · {output} out",
                    &[
                        ("input", &ContextUsage::format_tokens(input)),
                        ("output", &ContextUsage::format_tokens(output)),
                    ],
                );
                out.push((LineKind::Compaction, format!("  \x1b[38;2;135;130;125m{cost}\x1b[0m")));
            }
        }
        let footer = match card.state {
            CompactionState::Failed => crate::i18n::tr("Session compaction failed").to_string(),
            _ if card.window_before > card.window_after => crate::i18n::tr_fill(
                "Session compacted · {before} → {after}",
                &[
                    ("before", &ContextUsage::format_tokens(card.window_before)),
                    ("after", &ContextUsage::format_tokens(card.window_after)),
                ],
            ),
            _ => crate::i18n::tr("Session compacted").to_string(),
        };
        out.push((LineKind::Compaction, compaction_rule(&footer, width)));
    }
    out
}

/// Its `path`, then each of its `files`.
fn call_paths(parsed: &serde_json::Value) -> Vec<String> {
    let single = parsed.get("path").and_then(|p| p.as_str());
    let batch = parsed
        .get("files")
        .and_then(|f| f.as_array())
        .into_iter()
        .flatten()
        .filter_map(|f| f.get("path").and_then(|p| p.as_str()));
    single.into_iter().chain(batch).filter(|p| !p.is_empty()).map(str::to_string).collect()
}

/// Across all of its files.
fn call_edits(parsed: &serde_json::Value) -> Vec<&serde_json::Value> {
    let single = parsed.get("edits").and_then(|e| e.as_array()).into_iter().flatten();
    let batch = parsed
        .get("files")
        .and_then(|f| f.as_array())
        .into_iter()
        .flatten()
        .filter_map(|f| f.get("edits").and_then(|e| e.as_array()))
        .flatten();
    single.chain(batch).collect()
}

/// Characters of diff retained per call. Full expansion shows this retained
/// text, not discarded data or a fresh diff against files that have changed.
pub(crate) const STORED_DIFF_CHARS: usize = 24_000;

/// What one call changed, counted before its text is cut, and the text to keep.
pub(crate) fn stored_change(diff: &str) -> (usize, usize, String) {
    let (added, deleted) = counts_from_diff(diff);
    let kept = if diff.chars().count() > STORED_DIFF_CHARS {
        crate::truncate_middle(diff, STORED_DIFF_CHARS)
    } else {
        diff.to_string()
    };
    (added, deleted, kept)
}

/// Added and removed lines of a unified diff, past its two header lines.
fn counts_from_diff(diff: &str) -> (usize, usize) {
    let mut added = 0;
    let mut removed = 0;
    for line in diff.lines().skip(2) {
        if line.starts_with('+') && !line.starts_with("+++") {
            added += 1;
        } else if line.starts_with('-') && !line.starts_with("---") {
            removed += 1;
        }
    }
    (added, removed)
}

impl ChatView {
    /// Semantic transcript before terminal wrapping, for native frontends.
    pub fn transcript(&self) -> &[ChatLine] {
        &self.lines
    }

    /// First still-changing line, or `lines.len()`. Everything before it is
    /// printed to the scrollback once and never touched again.
    pub fn settled_boundary(&self) -> usize {
        // An open compaction card carries a spinner. Its rows are drawn from
        // the clock, so they stay in the live tail until the summary lands.
        let open_card = self.lines.iter().rposition(|l| {
            l.kind == LineKind::Compaction
                && l.compaction.as_ref().is_some_and(|c| c.state == CompactionState::Started)
        });
        // min(): taking the first Some() would freeze a line that still receives appends.
        self.streaming
            .into_iter()
            .chain(self.streaming_reasoning)
            .chain(self.open_tool)
            .chain(self.work.first_running())
            .chain(open_card)
            .min()
            .unwrap_or(self.lines.len())
    }

    /// The same four numbers, counted as tokens with the counter of the model
    /// in use.
    ///
    /// The transcript is what is on the screen, and while a turn runs it holds
    /// more than the history does: the answer is being written. Counting
    /// characters and dividing by four was a different number from the one
    /// the budget used, and for Russian it was far off: a letter is two
    /// bytes, and the bar said the window was half full when the model had
    /// read a third of it.
    pub fn raw_content_tokens(&self, count: &dyn Fn(&str) -> usize) -> (usize, usize, usize, usize) {
        self.all_content_tokens(count)
    }

    fn all_content_tokens(&self, count: &dyn Fn(&str) -> usize) -> (usize, usize, usize, usize) {
        let mut user = 0;
        let mut assistant = 0;
        let mut reasoning = 0;
        let mut tools = 0;
        let from = self.context_baseline_line.min(self.lines.len());
        for l in &self.lines[from..] {
            match l.kind {
                LineKind::User => user += count(&l.text),
                LineKind::Assistant => assistant += count(&l.text),
                LineKind::Reasoning => reasoning += count(&l.text),
                LineKind::Tool | LineKind::ToolError => {
                    if let Some(ref d) = l.details {
                        tools += count(d);
                    }
                    tools += count(&l.text);
                }
                _ => {}
            }
        }
        (user, assistant, reasoning, tools)
    }

    /// After compaction the transcript still shows what the model no longer
    /// gets; counting it kept the gauge over the threshold, so every later turn
    /// compacted again.
    ///
    /// What is remembered is where the transcript stood, not a number: the
    /// baseline used to be counted in characters and subtracted from a count in
    /// tokens, so after every compaction the gauge read zero. The summary, the
    /// only thing the model gets now, was the one thing that was not counted.
    pub fn forget_counted_context(&mut self) {
        self.context_baseline_line = self.lines.len();
    }

    /// The baseline marks where the compacted part ended: the lines before it
    /// stand for a summary the model already has. A cut that removes them
    /// (`/rewind` past the compaction) leaves nothing to count from, and the
    /// gauge read zero for a conversation still on screen.
    fn drop_context_baseline_if_cut(&mut self) {
        if self.context_baseline_line >= self.lines.len() {
            self.context_baseline_line = 0;
        }
    }

    pub fn clear(&mut self) {
        self.work = work::WorkLog::default();
        self.awaiting_user = None;
        self.drafts.clear();
        self.preview = None;
        self.lines.clear();
        self.streaming = None;
        self.streaming_reasoning = None;
        self.reasoning_start = None;
        self.open_tool = None;
        self.card_len = 0;
        self.welcome_zones.clear();
        self.needs_reprint = false;
        self.context_baseline_line = 0;
        *self.settled_cache.lock() = SettledRenderCache::default();
    }

    pub fn last_assistant_text(&self) -> Option<String> {
        let mut lines = Vec::new();
        for l in self.lines.iter().rev() {
            if l.kind == LineKind::Assistant {
                lines.push(l.text.as_str());
            } else if !lines.is_empty() {
                break;
            }
        }
        if lines.is_empty() {
            None
        } else {
            lines.reverse();
            Some(lines.join("\n"))
        }
    }

    pub fn take_needs_reprint(&mut self) -> bool {
        std::mem::take(&mut self.needs_reprint)
    }

    /// Prompts and steering directives.
    pub fn user_turn_count(&self) -> usize {
        self.lines.iter().filter(|l| l.kind == LineKind::User).count()
    }

    pub fn has_user_message(&self) -> bool {
        self.lines.iter().any(|l| l.kind == LineKind::User)
    }

    /// Drops the last answer, its reasoning, tools and recap. True when a user
    /// message was found.
    pub fn truncate_to_last_user(&mut self) -> bool {
        if let Some(pos) = self.lines.iter().rposition(|l| l.kind == LineKind::User) {
            self.lines.truncate(pos + 1);
            self.work.truncate(self.lines.len());
            self.awaiting_user = None;
            self.streaming = None;
            self.streaming_reasoning = None;
            self.reasoning_start = None;
            self.open_tool = None;
            self.drop_context_baseline_if_cut();
            *self.settled_cache.lock() = SettledRenderCache::default();
            self.needs_reprint = true;
            true
        } else {
            false
        }
    }

    /// What taking the last `n` turns back leaves. False when there are fewer.
    pub fn truncate_before_nth_last_user(&mut self, n: usize) -> bool {
        if n == 0 {
            return false;
        }
        let Some(pos) = self
            .lines
            .iter()
            .enumerate()
            .filter(|(_, l)| l.kind == LineKind::User)
            .rev()
            .nth(n - 1)
            .map(|(i, _)| i)
        else {
            return false;
        };
        self.lines.truncate(pos);
        self.work.truncate(self.lines.len());
        self.awaiting_user = None;
        self.streaming = None;
        self.streaming_reasoning = None;
        self.reasoning_start = None;
        self.open_tool = None;
        self.drop_context_baseline_if_cut();
        *self.settled_cache.lock() = SettledRenderCache::default();
        self.needs_reprint = true;
        true
    }

    /// Only within the current turn, so a later recap never overwrites an
    /// earlier turn's.
    pub fn update_or_push_turn_system(&mut self, prefix: &str, text: &str) {
        self.settled_cache.lock().boundary = 0;
        let last_user_idx = self.lines.iter().rposition(|l| l.kind == LineKind::User).unwrap_or(0);
        let turn_lines = &mut self.lines[last_user_idx..];
        if let Some(rel_pos) = turn_lines.iter().rposition(|l| l.kind == LineKind::System && strip_ansi(&l.text).trim_start().starts_with(prefix)) {
            turn_lines[rel_pos].text = text.to_string();
        } else {
            self.streaming = None;
            self.streaming_reasoning = None;
            self.lines.push(ChatLine::new(LineKind::System, text.to_string()));
        }
    }

    /// `turn_id` counts user turns from 1. When later turns exist, the recap goes
    /// right before the next user message.
    pub fn attach_turn_recap(&mut self, turn_id: u64, recap_text: &str) {
        self.settled_cache.lock().boundary = 0;
        let user_indices: Vec<usize> = self
            .lines
            .iter()
            .enumerate()
            .filter(|(_, l)| l.kind == LineKind::User)
            .map(|(i, _)| i)
            .collect();

        if user_indices.is_empty() {
            self.update_or_push_turn_system("recap:", recap_text);
            return;
        }

        let target_turn_idx = (turn_id as usize).saturating_sub(1);
        if target_turn_idx >= user_indices.len() {
            self.update_or_push_turn_system("recap:", recap_text);
            return;
        }

        let start_user = user_indices[target_turn_idx];
        let end_idx = if target_turn_idx + 1 < user_indices.len() {
            user_indices[target_turn_idx + 1]
        } else {
            self.lines.len()
        };

        let turn_slice = &mut self.lines[start_user..end_idx];
        if let Some(rel_pos) = turn_slice
            .iter()
            .rposition(|l| l.kind == LineKind::System && strip_ansi(&l.text).trim_start().starts_with("recap:"))
        {
            turn_slice[rel_pos].text = recap_text.to_string();
        } else {
            self.insert_line(end_idx, ChatLine::new(LineKind::System, recap_text.to_string()));
        }
    }

    /// Keeps live-line indices on the same lines: a recap for an earlier turn can
    /// land while the current one is still streaming.
    fn insert_line(&mut self, at: usize, line: ChatLine) {
        self.lines.insert(at, line);
        self.work.inserted(at);
        for idx in [&mut self.streaming, &mut self.streaming_reasoning, &mut self.open_tool, &mut self.awaiting_user].into_iter().flatten() {
            if *idx >= at {
                *idx += 1;
            }
        }
    }

    /// The launcher belongs only to an empty session. Background discovery
    /// and terminal resizes can arrive after the first user message.
    pub fn update_welcome_card(&mut self, new_card: crate::welcome::WelcomeRender) {
        if !self.has_user_message() {
            self.replace_welcome_card(new_card);
        }
    }

    /// Preserve notices and any open streaming indices after the launcher.
    fn replace_welcome_card(&mut self, new_card: crate::welcome::WelcomeRender) {
        *self.settled_cache.lock() = SettledRenderCache::default();
        let old_card = self.card_len;
        let new_card_len = new_card.lines.len();
        let remaining: Vec<ChatLine> = if old_card > 0 {
            self.lines.drain(old_card.min(self.lines.len())..).collect()
        } else {
            std::mem::take(&mut self.lines)
        };
        self.lines.clear();
        self.card_len = new_card_len;
        self.welcome_zones = new_card.zones;
        for (kind, text) in new_card.lines {
            self.lines.push(ChatLine::new(kind, text));
        }
        self.lines.extend(remaining);
        // A live answer, thought or open tool card sits after the card; its
        // index moves by however much the card grew or shrank.
        let moved = |idx: usize| -> usize {
            if idx >= old_card {
                idx.saturating_sub(old_card) + new_card_len
            } else {
                idx
            }
        };
        for idx in [&mut self.streaming, &mut self.streaming_reasoning, &mut self.open_tool, &mut self.awaiting_user].into_iter().flatten() {
            *idx = moved(*idx);
        }
        if self.context_baseline_line >= old_card {
            self.context_baseline_line = self.context_baseline_line.saturating_sub(old_card) + new_card_len;
        }
    }

    /// The cells a welcome-card button occupies under the pointer, for the
    /// hover to light exactly them.
    /// The rows the welcome card takes at the top of the conversation, so a
    /// corner overlay can stand under it instead of over it.
    pub fn welcome_len(&self) -> usize {
        self.card_len
    }

    pub fn welcome_zone_at(&self, row: usize, col: usize) -> Option<(usize, usize)> {
        if row >= self.card_len {
            return None;
        }
        self.welcome_zones
            .iter()
            .find(|(r, from, to, _)| *r == row && *from <= col && col < *to)
            .map(|(_, from, to, _)| (*from, *to))
    }

    /// A welcome-card button under the pointer: `row` is the chat line the
    /// press landed on, `col` its visible column. Only the card's own rows
    /// carry buttons, and only where one was drawn.
    pub fn welcome_button_at(&self, row: usize, col: usize) -> Option<crate::welcome::WelcomeButton> {
        if row >= self.card_len {
            return None;
        }
        self.welcome_zones
            .iter()
            .find(|(r, from, to, _)| *r == row && *from <= col && col < *to)
            .map(|(_, _, _, button)| *button)
    }

    /// The streamed answer and thought are over; what follows starts blocks of its own.
    pub fn end_streaming(&mut self) {
        self.streaming = None;
        self.streaming_reasoning = None;
    }

    /// For a restored session, whose thought times were not saved.
    pub fn forget_thought_times(&mut self) {
        for line in &mut self.lines {
            line.reasoning_secs = None;
        }
        self.streaming_reasoning = None;
        self.reasoning_start = None;
        *self.settled_cache.lock() = SettledRenderCache::default();
        self.needs_reprint = true;
    }

    pub fn set_awaiting_user(&mut self, awaiting: bool) {
        self.set_waiting_line(self.open_tool.filter(|_| awaiting));
    }

    fn set_waiting_line(&mut self, line: Option<usize>) {
        if self.awaiting_user == line { return; }
        if let Some(previous) = self.awaiting_user {
            self.invalidate_from(previous);
        }
        self.awaiting_user = line;
        if let Some(i) = line {
            self.work.waiting(i);
            self.invalidate_from(i);
        }
        self.needs_reprint = true;
    }

    pub fn push_system(&mut self, text: &str) {
        self.streaming = None;
        self.streaming_reasoning = None;
        self.lines.push(ChatLine::new(LineKind::System, text.to_string()));
    }

    /// Searches user prompts, assistant replies, tool outputs, and thoughts for `query`.
    pub fn find_lines(&self, query: &str, max_hits: usize) -> Vec<(LineKind, String)> {
        let q_low = query.trim().to_lowercase();
        if q_low.is_empty() || max_hits == 0 {
            return Vec::new();
        }
        let mut hits = Vec::new();
        for line in &self.lines {
            if !matches!(
                line.kind,
                LineKind::User | LineKind::Assistant | LineKind::Tool | LineKind::ToolError | LineKind::Reasoning
            ) {
                continue;
            }
            let plain = strip_ansi(&line.text);
            if plain.is_empty() {
                continue;
            }
            let low = plain.to_lowercase();
            if let Some(pos) = low.find(&q_low) {
                let chars: Vec<char> = plain.chars().collect();
                let start_c = low[..pos].chars().count().saturating_sub(28);
                let end_c = (start_c + 88).min(chars.len());
                let snippet: String = chars[start_c..end_c]
                    .iter()
                    .map(|c| if *c == '\n' || *c == '\r' { ' ' } else { *c })
                    .collect();
                let prefix = if start_c > 0 { "…" } else { "" };
                let suffix = if end_c < chars.len() { "…" } else { "" };
                hits.push((line.kind, format!("{prefix}{snippet}{suffix}")));
                if hits.len() >= max_hits {
                    break;
                }
            }
        }
        hits
    }

    /// A centred rule that says what the session runs on now. The app writes
    /// it with the first message that uses the new state, so a menu pick alone
    /// never leaves a rule above an empty chat. The same rule twice in a row
    /// says nothing new. Returns whether a row was added.
    pub fn push_model_notice(&mut self, label: &str) -> bool {
        let label = label.trim();
        if label.is_empty() {
            return false;
        }
        if self.lines.last().is_some_and(|l| l.kind == LineKind::Model && l.text == label) {
            return false;
        }
        self.streaming = None;
        self.streaming_reasoning = None;
        self.lines.push(ChatLine::new(LineKind::Model, label));
        *self.settled_cache.lock() = SettledRenderCache::default();
        self.needs_reprint = true;
        true
    }

    /// One agent wrote to another, shown as a folded line the way a tool call is
    /// shown: who it is from, who it is for, and the message itself only when the
    /// line is opened. Dumped as text it read as the user having said it, and a
    /// long message pushed the conversation off the screen.
    pub fn push_subagent_message(&mut self, from_role: &str, from: &str, to: &str, text: &str) {
        self.streaming = None;
        self.streaming_reasoning = None;
        let head = format!("message from {from_role} {from} \u{b7} to {to}");
        let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
        // Cut by cells, not by characters: a CJK line is twice as wide as it is
        // long, and the preview has to fit where it is shown.
        let preview = tool_views::clip_ellipsis(first, 96);
        let mut line = ChatLine::with_details(LineKind::Subagent, head, text.to_string());
        line.tool_name = Some("subagent_message".to_string());
        // The first line of what was said stands in for the whole message while
        // the card is closed, so a glance shows the point without the wall.
        line.tool_result = Some(preview);
        self.lines.push(line);
    }

    /// What a finished child answered, as a card in the shape of a tool call.
    /// The answer used to reach the model as a notice and stop there: the user
    /// could see that a child had finished and never read what it found. Folded,
    /// the line is the child's own row plus what the answer cost; opened, it is
    /// the report. Dumped as plain rows it read as something the user had said,
    /// which is the one thing a report from a child must not read as.
    pub fn push_subagent_answer(
        &mut self,
        finished: &flashagent_core::SubagentFinished,
        role: &str,
        secs: u64,
    ) {
        let answer = finished.answer.as_str();
        self.streaming = None;
        self.streaming_reasoning = None;
        let said = if finished.done == DoneReason::Completed { crate::i18n::tr("answered") } else { crate::i18n::tr("stopped early") };
        let head = format!(
            "{role} {} {said} \u{b7} {} \u{b7} {} {} \u{b7} {secs}s",
            finished.id,
            crate::text::plural(finished.usage.steps as usize, "step", "steps"),
            goal::human_count(finished.usage.total_tokens() as i64),
            crate::i18n::tr("tokens"),
        );
        let mut line = ChatLine::with_details(LineKind::Tool, tool_line(&head, answer), answer.to_string());
        line.tool_name = Some("subagent_answer".to_string());
        // The first line of the report stands in for the whole of it while the
        // card is closed, so a glance says what was found without the wall.
        line.tool_result = Some(answer.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string());
        self.lines.push(line);
    }

    /// The rule and header that stand in the transcript while a summary is
    /// being written. Finished in place, so the header stays where it started.
    pub fn start_compaction_card(&mut self) {
        // Mid-turn the card lands between two steps: text that arrives after it
        // must start a new block below the card, not continue one above it.
        self.streaming = None;
        self.streaming_reasoning = None;
        let mut line = ChatLine::new(LineKind::Compaction, "");
        line.compaction = Some(CompactionCard {
            state: CompactionState::Started,
            started_at_ms: Some(anim::now_ms()),
            summary: String::new(),
            input_tokens: None,
            output_tokens: None,
            window_before: 0,
            window_after: 0,
        });
        self.lines.push(line);
        *self.settled_cache.lock() = SettledRenderCache::default();
        self.needs_reprint = true;
    }

    /// Adds the model's next words to the open card, so the summary is read as
    /// it is written rather than only when the call ends.
    pub fn append_compaction_delta(&mut self, delta: &str) {
        if let Some(card) = self.open_compaction_card() {
            card.summary.push_str(delta);
        }
    }

    /// Drops the open card's text before a refused summary is asked for again.
    pub fn restart_compaction_card(&mut self) {
        if let Some(card) = self.open_compaction_card() {
            card.summary.clear();
        }
    }

    fn open_compaction_card(&mut self) -> Option<&mut CompactionCard> {
        self.lines.iter_mut().rev().find_map(|line| match line.compaction.as_mut() {
            Some(card) if card.state == CompactionState::Started => Some(card),
            _ => None,
        })
    }

    /// Fills the card started for this compaction with the summary and what the
    /// call cost. A card that was not started (a compaction from an older
    /// build) still gets one, so the summary is never invisible.
    pub fn finish_compaction_card(&mut self, result: &CompactionResult) {
        let card = CompactionCard {
            state: CompactionState::Done,
            started_at_ms: None,
            summary: result.summary.clone(),
            input_tokens: Some(result.input_tokens),
            output_tokens: Some(result.output_tokens),
            window_before: result.window_before,
            window_after: result.window_after,
        };
        self.settle_compaction_card(card, &result.summary);
    }

    /// The card a resumed session gets: the summary is in the session file,
    /// along with the summarising call's token counts when this build stored
    /// them. Cards from older files show no bill rather than inventing one.
    pub fn push_restored_compaction_card(&mut self, summary: &str, input_tokens: Option<usize>, output_tokens: Option<usize>) {
        let card = CompactionCard {
            state: CompactionState::Done,
            started_at_ms: None,
            summary: summary.to_string(),
            input_tokens,
            output_tokens,
            window_before: 0,
            window_after: 0,
        };
        self.settle_compaction_card(card, summary);
    }

    fn settle_compaction_card(&mut self, card: CompactionCard, text: &str) {
        let found = self
            .lines
            .iter()
            .rposition(|l| l.kind == LineKind::Compaction && l.compaction.as_ref().is_some_and(|c| c.state == CompactionState::Started));
        match found {
            Some(i) => {
                self.lines[i].text = text.to_string();
                self.lines[i].compaction = Some(card);
            }
            None => {
                let mut line = ChatLine::new(LineKind::Compaction, text);
                line.compaction = Some(card);
                self.lines.push(line);
            }
        }
        *self.settled_cache.lock() = SettledRenderCache::default();
        self.needs_reprint = true;
    }

    /// The compaction did not happen: the card says so where the reader is
    /// already looking for the summary.
    pub fn fail_compaction_card(&mut self, reason: &str) {
        let card = CompactionCard {
            state: CompactionState::Failed,
            started_at_ms: None,
            summary: reason.to_string(),
            input_tokens: None,
            output_tokens: None,
            window_before: 0,
            window_after: 0,
        };
        let text = format!("Session compaction failed · {reason}");
        self.settle_compaction_card(card, &text);
    }

    /// Ends a card left open by a turn that stopped before its compaction
    /// reported. Only an open card is touched: every other turn ends with no
    /// card, and pushing a failure there would invent one.
    pub fn abandon_compaction_card(&mut self, reason: &str) -> bool {
        let open = self.lines.iter().any(|line| {
            line.kind == LineKind::Compaction && line.compaction.as_ref().is_some_and(|card| card.state == CompactionState::Started)
        });
        if open {
            self.fail_compaction_card(reason);
        }
        open
    }

    /// How many lines the child's transcript holds. Used by the subagent panel
    /// to bound it and to know when an event changed it.
    pub(crate) fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// Keep only the newest `keep` lines. A subagent may run 500 steps; the
    /// panel needs its recent history, not an unbounded transcript.
    pub(crate) fn trim_to_last(&mut self, keep: usize) {
        if self.lines.len() <= keep {
            return;
        }
        let drop = self.lines.len() - keep;
        self.lines.drain(..drop);
        for idx in [&mut self.streaming, &mut self.streaming_reasoning, &mut self.open_tool, &mut self.awaiting_user].into_iter().flatten() {
            *idx = idx.saturating_sub(drop);
        }
        *self.settled_cache.lock() = SettledRenderCache::default();
        self.needs_reprint = true;
    }

    pub fn push_line(&mut self, kind: LineKind, text: impl Into<String>) {
        self.streaming = None;
        self.streaming_reasoning = None;
        self.lines.push(ChatLine::new(kind, text.into()));
    }

    /// Stored unwrapped; [`Self::render`] wraps.
    pub fn push_user(&mut self, text: &str) {
        self.streaming = None;
        self.streaming_reasoning = None;
        self.open_tool = None;
        // Home is a launcher, never a message in the conversation. Keep
        // notices, and move all indices by the same amount as on resize.
        if self.card_len != 0 {
            self.replace_welcome_card(crate::welcome::WelcomeRender { lines: vec![], zones: vec![] });
        }
        self.lines.push(ChatLine::new(LineKind::User, text.to_string()));
    }

    fn finish_thought(&mut self) {
        let started = self.reasoning_start.take();
        if let Some(i) = self.streaming_reasoning.take() {
            self.lines[i].reasoning_secs.get_or_insert_with(|| thought_secs(started));
        }
    }

    pub fn on_event(&mut self, ev: &LoopEvent) {
        if matches!(ev, LoopEvent::StepStarted { .. } | LoopEvent::RoleSwitched { .. } | LoopEvent::Done(_)
            | LoopEvent::SteeringInjected(_) | LoopEvent::CompactionStarted)
        {
            self.preview = None;
            self.drafts.clear();
        }
        match ev {
            LoopEvent::Task(_) => {},
            LoopEvent::ToolPreview(hint) => {
                if hint.is_some() {
                    self.finish_thought();
                }
                self.preview.clone_from(hint);
                self.needs_reprint = true;
            }
            // Said by the app itself, as a system line; nothing streams for the
            // half minute a running turn spends summarizing itself.
            LoopEvent::CompactionStarted => {}
            LoopEvent::TurnDelta(d) => {
                self.open_tool = None;
                // The answer has begun, so the thinking is over: its time stops
                // here, not when the answer ends.
                // It stays open, so reasoning that comes back joins the same block.
                if let Some(i) = self.streaming_reasoning.filter(|_| !d.trim().is_empty()) {
                    self.lines[i].reasoning_secs.get_or_insert_with(|| thought_secs(self.reasoning_start.take()));
                }
                match self.streaming {
                    Some(i) => self.lines[i].text.push_str(d),
                    None => {
                        self.lines.push(ChatLine::new(LineKind::Assistant, d.clone()));
                        self.streaming = Some(self.lines.len() - 1);
                    }
                }
            }
            LoopEvent::ReasoningDelta(d) => {
                if self.reasoning_start.is_none() {
                    self.reasoning_start = Some(std::time::Instant::now());
                }
                match self.streaming_reasoning {
                    Some(i) => self.lines[i].text.push_str(d),
                    None => {
                        self.lines.push(ChatLine::new(LineKind::Reasoning, d.clone()));
                        self.streaming_reasoning = Some(self.lines.len() - 1);
                    }
                }
            }
            LoopEvent::ToolStarted { id, name, args_json } => self.tool_started_id(id, name, args_json, None),
            LoopEvent::ToolFinished { id, is_error, result, .. } => {
                self.tool_finished_id(id, *is_error, result.as_deref())
            }
            LoopEvent::Usage(_) => {}
            // The summary is not something the gauge counts up again.
            LoopEvent::Compacted { saved } => {
                if *saved > 0 {
                    self.forget_counted_context();
                }
            }
            LoopEvent::SteeringInjected(directive) if flashagent_core::is_task_notice(directive) => {}
            LoopEvent::SteeringInjected(directive) => {
                self.streaming = None;
                // Taken either way: left over, it would time the next thought from here.
                self.finish_thought();
                self.lines.push(ChatLine::new(LineKind::User, directive));
                self.needs_reprint = true;
            }
            // Status line only, so the transcript does not gain a line per iteration.
            LoopEvent::ToolPreparing { index, name, args_delta } => {
                // A call being written means the thought that led to it is over:
                // the block takes its time and stops spinning while the
                // arguments stream. Left open, the screen said "Thinking…"
                // while the model was already naming tools.
                self.finish_thought();
                self.preview = None;
                let draft = self.drafts.entry(*index).or_default();
                if !name.is_empty() {
                    draft.name = name.clone();
                }
                draft.bytes = draft.bytes.saturating_add(args_delta.len());
                // Retain a bounded prefix for the target, never a second copy of a large edit.
                let mut end = args_delta.len().min(4096usize.saturating_sub(draft.args.len()));
                while !args_delta.is_char_boundary(end) { end -= 1; }
                draft.args.push_str(&args_delta[..end]);
                self.needs_reprint = true;
            }
            LoopEvent::StepStarted { .. } | LoopEvent::ExecutorContext { .. } => {}
            LoopEvent::RoleSwitched { .. } => {
                self.streaming = None;
                self.finish_thought();
                self.open_tool = None;
                self.drafts.clear();
            }
            LoopEvent::Done(reason) => {
                // An abandoned turn may never report back to App::finish_turn.
                if !matches!(reason, flashagent_core::DoneReason::Completed) {
                    self.finish_work(false);
                }
                self.streaming = None;
                // Taken either way: left over, it would time the next thought from here.
                self.finish_thought();
                self.open_tool = None;
                self.drafts.clear();
                let said = match reason {
                    flashagent_core::DoneReason::StepLimit => Some(crate::i18n::tr("stopped: the step limit was reached")),
                    flashagent_core::DoneReason::TokenBudget => Some(crate::i18n::tr("stopped: the token budget was spent")),
                    flashagent_core::DoneReason::TimeLimit => Some(crate::i18n::tr("stopped: the time limit was reached")),
                    // The explanation of what failed follows; a line announcing it said it twice.
                    flashagent_core::DoneReason::Failed
                    | flashagent_core::DoneReason::Cancelled
                    | flashagent_core::DoneReason::Completed => None,
                };
                if let Some(said) = said {
                    self.lines.push(ChatLine::new(LineKind::System, format!("— {said} —")));
                }
            }
        }
    }
}

/// Whole seconds, rounded, and at least one: 0.8 s read "(0s)".
pub(crate) fn thought_secs(started: Option<std::time::Instant>) -> u64 {
    started.map_or(1, |t| ((t.elapsed().as_millis() + 500) / 1000).max(1) as u64)
}

/// `none()`: all collapsed; `all()`: all expanded (Ctrl+Shift+O, persists);
/// `last_only()`: the latest block (Ctrl+O, this turn).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReasoningExpansion {
    pub all: bool,
    pub last: bool,
}

impl ReasoningExpansion {
    pub fn none() -> Self {
        Self { all: false, last: false }
    }

    pub fn all() -> Self {
        Self { all: true, last: false }
    }

    #[cfg(test)]
    pub fn last_only() -> Self {
        Self { all: false, last: true }
    }
}

impl From<bool> for ReasoningExpansion {
    fn from(b: bool) -> Self {
        if b {
            Self::all()
        } else {
            Self::none()
        }
    }
}

/// A tool line the way a tool line reads: the margin mark, the words, and the
/// chevron that says the row opens. `subject` is what the call was about, and
/// sits in the same bright grey every other tool line puts it in.
fn tool_line(head: &str, subject_source: &str) -> String {
    const MUTED: &str = "\x1b[38;2;160;165;180m";
    const STRONG: &str = "\x1b[38;2;225;230;240m";
    const FAINT: &str = "\x1b[38;2;135;130;125m";
    const OFF: &str = "\x1b[0m";
    let subject = subject_source.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
    let mut out = format!("  {FAINT}{}{OFF} {MUTED}{head}{OFF}", tool_cards::TOOL_MARK);
    if !subject.is_empty() {
        // Cut by cells, not by characters: the line it is shown on has a width,
        // and a CJK line is twice as wide as it is long.
        let clipped = tool_views::clip_ellipsis(subject, 72);
        out.push_str(&format!(" {STRONG}{clipped}{OFF}"));
    }
    out.push_str(&format!(" {FAINT}\u{203a}{OFF}"));
    out
}

fn render_single_tool_body(call: &ToolCallRecord, parsed: &serde_json::Value, waiting: bool, width: usize) -> Vec<RenderLine> {
    use tool_views::CallState;
    let state = call.state(waiting);
    let name = call.name.as_str();
    let result = call.result.as_deref();
    let mut rows = Vec::new();
    if let Some(intent) = parsed.get("header").and_then(|h| h.as_str()).filter(|h| !h.trim().is_empty()) {
        rows.extend(tool_views::plain_body(intent, true));
    }
    let text = |key: &str| parsed.get(key).and_then(|s| s.as_str());
    let change = matches!(name, "edit_file" | "write_file" | "patch_file");
    if state == CallState::NotRun || (state == CallState::Failed && name != "run_shell" && !change) {
        if let Some(result) = result {
            rows.extend(tool_views::plain_body(result, true));
        }
        return rows;
    }
    match name {
        "run_shell" => {
            if let Some(command) = text("command") {
                rows.extend(tool_views::command_body(text("cwd"), command, result, state));
            } else if let Some(result) = result {
                rows.extend(tool_views::plain_body(result, false));
            }
        }
        "read_file" => {
            if let Some(result) = result {
                let offset = parsed.get("offset").and_then(|s| s.as_u64()).unwrap_or(0) as usize;
                rows.extend(tool_views::read_body(result, offset));
            }
        }
        "grep" => {
            if let Some(result) = result {
                rows.extend(tool_views::search_body(text("pattern").unwrap_or(""), result));
            }
        }
        "list_dir" | "glob" => {
            if let Some(result) = result { rows.extend(tool_views::directory_body(result)); }
        }
        "edit" | "edit_file" | "write_file" | "patch_file" => {
            // A failed change may have partly happened. Its result says what
            // did; its proposed diff must not look like an applied change.
            if state != CallState::Failed {
                if let Some(diff) = &call.diff {
                    if state != CallState::Done { rows.push(tool_views::section(crate::i18n::tr("Proposed change"))); }
                    rows.extend(tool_views::diff_body(diff));
                } else {
                    let (_, _, body) = tool_cards::requested_change(name, parsed);
                    if let Some(body) = body {
                        rows.push(tool_views::section(crate::i18n::tr("Requested change · original diff not retained")));
                        if name == "write_file" { rows.extend(tool_views::written_body(&body)); }
                        else { rows.extend(tool_views::diff_body(&body)); }
                    }
                }
            }
            if let Some(result) = result {
                // A change that applied says so in its diff; its result line
                // ("applied 1 edit(s)") repeats what the diff already shows.
                let echo_is_the_whole_answer = state == CallState::Done && call.diff.is_some();
                if !echo_is_the_whole_answer {
                    if !rows.is_empty() { rows.push((LineKind::Tool, String::new())); }
                    rows.extend(tool_views::plain_body(result, state == CallState::Failed));
                }
            }
        }
        "git_diff" => {
            if let Some(result) = result { rows.extend(tool_views::diff_body(result)); }
        }
        "git_status" => {
            if let Some(result) = result { rows.extend(tool_views::git_status_body(result)); }
        }
        _ if tool_cards::is_web_search(name, parsed) => {
            if let Some(result) = result { rows.extend(tool_views::web_search_body(result, width)); }
        }
        "spawn_agent" => {
            if let Some(task) = text("task") {
                rows.push(tool_views::section(crate::i18n::tr("Task")));
                rows.extend(tool_views::plain_body(task, false));
            }
            if let Some(result) = result { rows.extend(tool_views::plain_body(result, false)); }
        }
        "subagent_answer" => rows.extend(tool_views::plain_body(&call.args_json, false)),
        _ => {
            // Memory, web, outlines and MCP keep their readable retained
            // result. Exact technical arguments are an optional inspector.
            if let Some(result) = result { rows.extend(tool_views::plain_body(result, false)); }
        }
    }
    if rows.is_empty() {
        let note = if state == CallState::Waiting { crate::i18n::tr("Runs once you allow it") }
            else if state == CallState::Running { crate::i18n::tr("no output yet") }
            else { crate::i18n::tr("No result retained") };
        rows.push(tool_views::section(note));
    }
    rows
}

fn synthetic_tool_call(line: &ChatLine) -> ToolCallRecord {
    ToolCallRecord {
        id: String::new(),
        name: line.tool_name.clone().unwrap_or_default(),
        args_json: line.details.clone().unwrap_or_default(),
        result: line.tool_result.clone(),
        is_error: line.kind == LineKind::ToolError,
        is_running: false,
        added: 0,
        deleted: 0,
        diff: None,
        elapsed_ms: None,
    }
}

fn render_tool_line_card(line: &ChatLine, width: usize, waiting: bool) -> tool_views::ToolCard {
    let synthetic;
    let calls = if line.tool_calls.is_empty() {
        synthetic = [synthetic_tool_call(line)];
        synthetic.as_slice()
    } else {
        line.tool_calls.as_slice()
    };
    let title = if line.tool_calls.is_empty() {
        // An old grouped notice only retains its label and concatenated
        // result; do not invent individual calls from that raw text.
        let folded = strip_ansi(&line.text);
        let folded = folded.trim_start().trim_start_matches(tool_cards::TOOL_MARK).trim_start();
        let folded = folded.trim_end().trim_end_matches('›').trim_end();
        let state = calls[0].state(waiting);
        format!("{}{}\x1b[0m {folded}", state.colour(), state.marker(true))
    } else if calls.len() == 1 {
        tool_cards::call_title(&calls[0], waiting)
    } else {
        tool_cards::group_title(line, waiting)
    };
    let mut body = Vec::new();
    let mut full = line.full || line.tool_arguments_open;
    for (i, call) in calls.iter().enumerate() {
        let parsed = tool_cards::arguments(call);
        // A search already returns bounded excerpts. The generic preview cut
        // can hide entire results or break a URL in the middle on narrow screens.
        if calls.len() == 1 && tool_cards::is_web_search(&call.name, &parsed)
            && call.state(waiting) == tool_views::CallState::Done
            && call.result.as_deref().and_then(flashagent_tools::web::result_count).is_some()
        {
            full = true;
        }
        if calls.len() > 1 {
            if i > 0 { body.push((LineKind::Tool, String::new())); }
            body.push((LineKind::Tool, tool_cards::call_title(call, waiting)));
        }
        body.extend(render_single_tool_body(call, &parsed, waiting, width));
    }
    let has_arguments = calls.iter().any(|call| call.name != "subagent_answer" && !call.args_json.is_empty());
    if line.tool_arguments_open {
        body.push((LineKind::Tool, String::new()));
        body.push(tool_views::section(crate::i18n::tr("arguments")));
        for call in calls.iter().filter(|call| call.name != "subagent_answer") {
            if calls.len() > 1 { body.push(tool_views::section(&call.name)); }
            let formatted = serde_json::from_str::<serde_json::Value>(&call.args_json)
                .ok().and_then(|value| serde_json::to_string_pretty(&value).ok())
                .unwrap_or_else(|| call.args_json.clone());
            body.extend(tool_views::plain_body(&formatted, true));
        }
    }
    let can_copy = calls.iter().any(|call| call.result.is_some()
        || (!call.is_error && call.state(waiting) != tool_views::CallState::NotRun && call.diff.is_some())
        || call.name == "subagent_answer");
    tool_views::render_card(&title, body, width, full, can_copy, has_arguments)
}

/// A blank line goes between blocks, so the question, the work and the
/// answer read as three things.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Block {
    Ask,
    /// Thinking and tool calls.
    Work,
    /// A paragraph between steps in an open work summary.
    Comment,
    Answer,
    /// Cards, diffs and notices bring their own spacing.
    Other,
}

fn block_of(kind: LineKind) -> Block {
    match kind {
        LineKind::User => Block::Ask,
        LineKind::Reasoning | LineKind::Tool | LineKind::ToolError => Block::Work,
        LineKind::Assistant => Block::Answer,
        LineKind::Diff | LineKind::System => Block::Other,
        // The card and the switch rule bring their own spacing.
        LineKind::Compaction | LineKind::Model => Block::Other,
        // A subagent is work under way, next to the parent's own tool calls.
        LineKind::Subagent => Block::Work,
    }
}

impl ChatView {
    /// Changes inside the newest turn are frequent. Keep all older rows
    /// and their exact hit targets. Older edits still invalidate the cache.
    fn invalidate_from(&self, line: usize) {
        let mut cache = self.settled_cache.lock();
        if cache.boundary <= line { return; }
        if cache.stable_boundary == 0 || cache.stable_boundary > line {
            *cache = SettledRenderCache::default();
            return;
        }
        let rows = cache.stable_rows;
        let zones = cache.stable_zones;
        std::sync::Arc::make_mut(&mut cache.lines).truncate(rows);
        std::sync::Arc::make_mut(&mut cache.owners).truncate(rows);
        std::sync::Arc::make_mut(&mut cache.tool_zones).truncate(zones);
        cache.boundary = cache.stable_boundary;
    }

    /// `expansion` decides which reasoning blocks expand.
    pub fn render_split(
        &self,
        width: usize,
        expansion: impl Into<ReasoningExpansion>,
    ) -> (SettledLines, Vec<RenderLine>) {
        let expansion = expansion.into();
        let language = i18n::current();
        let boundary = self.settled_boundary();
        let last_user_idx = self.lines.iter().rposition(|l| l.kind == LineKind::User).unwrap_or(0);
        // A steering message can fall inside one section. Do not reuse half
        // of an open section after the next question changes verbose: last.
        let stable_target = boundary.min(self.work.turn_start(last_user_idx));
        let mut settled: Vec<RenderLine> = Vec::new();
        let mut live = Vec::new();
        let mut previous_block: Option<Block> = None;

        // The rows for the lines before the boundary do not change when the
        // boundary moves forward: the same lines, drawn the same way. So the
        // cache is kept when it covers fewer lines than the new boundary, and
        // only the lines after it are drawn again.
        let cached_prefix = {
            let mut cache = self.settled_cache.lock();
            if cache.width == width && cache.expansion == expansion && cache.language == language && !cache.lines.is_empty() {
                let same_turn = expansion.all || !expansion.last || cache.last_user_idx == last_user_idx;
                if same_turn && cache.boundary > 0 && cache.boundary <= boundary {
                    // When appending, move the old buffers into this render.
                    // Callers that retained a frame still see a stable snapshot.
                    let lines = if cache.boundary == boundary {
                        cache.lines.clone()
                    } else {
                        std::mem::take(&mut cache.lines)
                    };
                    Some((
                        cache.boundary,
                        lines,
                        cache.owners.clone(),
                        cache.tool_zones.clone(),
                        cache.stable_rows,
                        cache.stable_zones,
                    ))
                } else if !same_turn
                    && cache.stable_boundary > 0
                    && cache.stable_boundary <= stable_target
                    && cache.stable_rows <= cache.lines.len()
                    && cache.stable_rows <= cache.owners.len()
                    && cache.stable_zones <= cache.tool_zones.len()
                {
                    Some((
                        cache.stable_boundary,
                        std::sync::Arc::new(cache.lines[..cache.stable_rows].to_vec()),
                        std::sync::Arc::new(cache.owners[..cache.stable_rows].to_vec()),
                        std::sync::Arc::new(cache.tool_zones[..cache.stable_zones].to_vec()),
                        cache.stable_rows,
                        cache.stable_zones,
                    ))
                } else {
                    None
                }
            } else {
                None
            }
        };
        // The lines the cached rows already cover.
        let cached_boundary = cached_prefix.as_ref().map(|(b, ..)| *b).unwrap_or(0);
        // Where each line's rows start, in settled or live, for `RowOwners`.
        let mut starts: Vec<(bool, usize, usize, bool)> = Vec::new();
        let mut tool_zones: Vec<(bool, ToolActionZone)> = Vec::new();
        let mut tool_cuts: Vec<(bool, usize, usize)> = Vec::new();
        let mut thought_cuts = Vec::new();
        let mut work_headers = Vec::new();

        let mut push_reasoning = |target: &mut Vec<RenderLine>, i: usize, text: &str, is_streaming: bool, is_expanded: bool, nested: bool| {
            let secs = self.lines[i].reasoning_secs;
            let layout = work::StepLayout::new(width, nested, !is_expanded);
            let width = layout.width;
            if !is_expanded {
                let elapsed = if is_streaming {
                    self.reasoning_start.map(|t| t.elapsed()).filter(|d| d.as_secs() > 0)
                } else {
                    secs.map(std::time::Duration::from_secs)
                };
                let row = work::thought_row(text, width, is_streaming, elapsed);
                target.push((LineKind::Reasoning, layout.place(row)));
            } else {
                let start = target.len();
                let trimmed_text = text.trim();
                // "Thinking:" used to stay under a finished answer.
                let verb = if is_streaming { "Thinking" } else { "Thought" };
                let elapsed = match (is_streaming, secs) {
                    (false, Some(s)) => format!(" ({})", work::duration(std::time::Duration::from_secs(s))),
                    _ => String::new(),
                };
                let preview = work::reasoning_preview(text);
                let title_vis = if is_streaming {
                    if preview.is_empty() { format!("{}…", crate::i18n::tr(verb)) } else { format!("{} · {preview}", crate::i18n::tr(verb)) }
                } else if elapsed.is_empty() {
                    crate::i18n::tr(verb).to_string()
                } else {
                    format!("{}{elapsed}", crate::i18n::tr(verb))
                };
                let title_styled = format!("\x1b[1;38;2;160;155;145m{title_vis}\x1b[0m");
                let box_w = crate::content_width(width);
                let border_color = "\x1b[38;2;95;90;85m";
                let reset = "\x1b[0m";

                let header_prefix = "╭─ ";
                // A long stage name is cut to the box: unclipped, the header ran
                // past the body and its corner fell off the screen.
                let title_room = box_w.saturating_sub(6);
                let (title_styled, title_w) = if visible_width(&title_vis) > title_room {
                    let clipped = tool_views::clip_ellipsis(&title_styled, title_room);
                    let w = visible_width(&clipped);
                    (clipped, w)
                } else {
                    (title_styled, visible_width(&title_vis))
                };
                let vis_header_len = 3 + title_w + 1;
                let dash_count = box_w.saturating_sub(vis_header_len + 1);
                target.push((
                    LineKind::Reasoning,
                    format!("{border_color}{header_prefix}{reset}{title_styled} {border_color}{}╮{reset}", "─".repeat(dash_count)),
                ));
                let inner_w = box_w.saturating_sub(6).max(15);
                // Tabs as spaces before the rows are measured and padded.
                let safe_text: Vec<String> = trimmed_text.lines().map(terminal_safe).collect();
                let mut body: Vec<RenderLine> = Vec::new();
                for chunk in wrap(&safe_text.join("\n"), inner_w) {
                    let styled_chunk = md(&chunk);
                    let vis_len = visible_width(&styled_chunk);
                    let pad = " ".repeat(inner_w.saturating_sub(vis_len));
                    if chunk.is_empty() {
                        let empty_pad = " ".repeat(inner_w);
                        body.push((LineKind::Reasoning, format!("{border_color}│{reset}  {empty_pad}  {border_color}│{reset}")));
                    } else {
                        body.push((LineKind::Reasoning, format!("{border_color}│{reset}  {}{pad}  {border_color}│{reset}", styled_chunk)));
                    }
                }
                // The preview: a thought runs to hundreds of rows, and opening
                // one poured them all into the transcript. The cut answers a
                // click with the whole block; the header still folds it all.
                let hidden = body.len().saturating_sub(BLOCK_PREVIEW_ROWS);
                if hidden > 0 && !self.lines[i].full {
                    target.extend(body.drain(..BLOCK_PREVIEW_ROWS));
                    thought_cuts.push((i < boundary, target.len(), i));
                    let note = crate::i18n::tr_fill("… {n} more lines · click to show all", &[("n", &hidden.to_string())]);
                    let note = clip_ansi(&note, inner_w);
                    let pad = " ".repeat(inner_w.saturating_sub(visible_width(&note)));
                    target.push((LineKind::Reasoning, format!("{border_color}│{reset}  {note}{pad}  {border_color}│{reset}")));
                } else {
                    target.append(&mut body);
                }
                let bot_dashes = box_w.saturating_sub(2);
                target.push((
                    LineKind::Reasoning,
                    format!("{border_color}╰{}╯{reset}", "─".repeat(bot_dashes)),
                ));
                if nested {
                    for (_, row) in &mut target[start..] {
                        *row = layout.place(std::mem::take(row));
                    }
                }
            }
        };

        let mut current_turn_user_idx = 0usize;

        let has_cached = cached_prefix.is_some();
        // With settled rows cached, only the turn the boundary falls in is re-read;
        // earlier turns ended at their next question, where state resets.
        let scan_from = if has_cached {
            self.lines[..cached_boundary.min(self.lines.len())].iter().rposition(|l| l.kind == LineKind::User).unwrap_or(0)
        } else {
            0
        };

        let mut new_stable_rows = 0usize;
        let mut new_stable_zones = 0usize;

        for (i, line) in self.lines.iter().enumerate().skip(scan_from) {
            if i >= cached_boundary && i < boundary && i == stable_target {
                new_stable_rows = settled.len();
                new_stable_zones = tool_zones.iter().filter(|(s, _)| *s).count();
            }
            if i < cached_boundary && has_cached {
                if line.kind == LineKind::User {
                    current_turn_user_idx = i;
                }
                previous_block = Some(block_of(line.kind));
                continue;
            }

            let section = self.work.at(i);
            let header = section.filter(|s| s.first() == i);
            let folded = section.is_some_and(|s| !s.open(expansion, last_user_idx));
            let member = section.is_some_and(|s| s.hides(i));
            let hidden = folded && member;
            if hidden && header.is_none() { continue; }

            // Failures stay visible when folded. When opened, they line up
            // with the other tools. User steering and the answer stay outside.
            let open = section.is_some() && !folded;
            let nested = open && (member || block_of(line.kind) == Block::Work);
            let assistant = (line.kind == LineKind::Assistant).then(|| extract_thinking_from_text(&line.text));
            let inline = assistant.as_ref().and_then(|(thought, _)| thought.as_deref()).filter(|_| {
                // A native thought before a previous tool belongs to
                // that step. It must not hide a later inline thought.
                !folded && !self.lines[current_turn_user_idx.min(i)..i].iter().rev()
                    .take_while(|l| !matches!(l.kind, LineKind::Assistant | LineKind::Tool | LineKind::ToolError))
                    .any(|l| l.kind == LineKind::Reasoning)
            });

            // The row above may be on the other side of the settled boundary, or in the
            // cache: the question settles while its thinking is still live.
            let blank = |row: &RenderLine| row.1.trim().is_empty() || row.1 == work::GUIDE;
            let row_above_blank = if i < boundary {
                // The row above is the last one drawn; with the cached rows in
                // front, that is their last row.
                settled
                    .last()
                    .or_else(|| cached_prefix.as_ref().and_then(|(_, rows, ..)| rows.last()))
                    .map(blank)
            } else {
                live.last()
                    .or_else(|| settled.last())
                    // The rows the cache holds are the ones above, when the
                    // boundary moved and the new rows start after them.
                    .or_else(|| cached_prefix.as_ref().and_then(|(_, rows, ..)| rows.last()))
                    .map(blank)
            };
            let target = if i < boundary { &mut settled } else { &mut live };
            // A blank row between asking, working and answering.
            let body = if nested && line.kind == LineKind::Assistant { Block::Comment } else { block_of(line.kind) };
            let block = if header.is_some() || (open && inline.is_some()) { Block::Work } else { body };
            if let Some(previous) = previous_block {
                let crossing = previous != block && previous != Block::Other && block != Block::Other;
                if crossing && row_above_blank == Some(false) {
                    let inside = header.is_none() && nested && previous != Block::Ask;
                    target.push((LineKind::System, if inside { work::GUIDE.to_owned() } else { String::new() }));
                }
            }
            previous_block = Some(block);
            if let Some(section) = header {
                work_headers.push((i < boundary, target.len(), i));
                target.push((LineKind::Tool, section.header(width, !folded)));
                if hidden { continue; }
                previous_block = Some(body);
            }
            starts.push((i < boundary, target.len(), i, true));
            let is_last_turn = i >= last_user_idx;
            // A card the user opened or folded by clicking keeps that.
            let is_expanded = line.is_expanded.unwrap_or(expansion.all || (expansion.last && is_last_turn));
            if matches!(line.kind, LineKind::Tool | LineKind::ToolError | LineKind::Subagent) {
                let has_card = !line.tool_calls.is_empty() || line.tool_name.is_some() || line.details.is_some();
                starts.last_mut().unwrap().3 = !is_expanded || has_card;
            }

            if line.kind == LineKind::User {
                current_turn_user_idx = i;
            }

            if line.kind == LineKind::Reasoning {
                // Once the answer below it has words, the thought is over, though a
                // server that interleaves may still add to it.
                let answer_begun = self.streaming.is_some_and(|a| a > i && !self.lines[a].text.trim().is_empty());
                let is_streaming = self.streaming_reasoning == Some(i) && !answer_begun;
                push_reasoning(target, i, &line.text, is_streaming, is_expanded, nested);
                continue;
            }

            if line.kind == LineKind::Model {
                target.push((line.kind, compaction_rule(&line.text, width)));
                continue;
            }

            if line.kind == LineKind::Compaction {
                if let Some(card) = &line.compaction {
                    target.extend(render_compaction_card(card, width, anim::now_ms()));
                }
                continue;
            }

            if let Some((thought, answer)) = &assistant {
                let layout = work::StepLayout::new(width, nested, false);
                if let Some(think_text) = inline {
                    // A provider can send the last thought and the final
                    // answer on one line. End the guide between the two.
                    push_reasoning(target, i, think_text, self.streaming == Some(i), is_expanded, open);
                    if open && !answer.is_empty() {
                        target.push((LineKind::System, layout.place(String::new())));
                        previous_block = Some(body);
                    }
                }
                if thought.is_some() && answer.is_empty() { continue; }
                for chunk in render_markdown_text(answer, layout.width) {
                    target.push((LineKind::Assistant, layout.place(chunk)));
                }
                // A blinking caret where the next words will land.
                if thought.is_none() && self.streaming == Some(i) {
                    if let Some((_, last)) = target.last_mut().filter(|(k, _)| *k == LineKind::Assistant) {
                        if visible_width(last) < width && anim::blink_on(anim::now_ms()) {
                            last.push_str("\x1b[38;2;225;175;95m▌\x1b[0m");
                        }
                    }
                }
                continue;
            }

            if matches!(line.kind, LineKind::Tool | LineKind::ToolError | LineKind::Subagent) {
                let has_card = !line.tool_calls.is_empty() || line.tool_name.is_some() || line.details.is_some();
                let waiting = self.awaiting_user == Some(i);
                if is_expanded && has_card {
                    let at = target.len();
                    let layout = work::StepLayout::new(width, nested, false);
                    let card = render_tool_line_card(line, layout.width, waiting);
                    for (row, from, to, control) in card.zones {
                        let action = match control {
                            tool_views::CardControl::Close => ToolAction::Close(i),
                            tool_views::CardControl::Copy => ToolAction::Copy(i),
                            tool_views::CardControl::Arguments => ToolAction::Arguments(i),
                        };
                        tool_zones.push((i < boundary, ToolActionZone {
                            row: at + row, from: from + layout.inset, to: to + layout.inset, action,
                        }));
                    }
                    if let Some(cut) = card.cut { tool_cuts.push((i < boundary, at + cut, i)); }
                    target.extend(card.lines.into_iter().map(|(kind, row)| (kind, layout.place(row))));
                    continue;
                }
                if !line.tool_calls.is_empty() {
                    // Exactly one row, including failures: detail stays in the
                    // card rather than wrapping the collapsed summary.
                    let elapsed = line.tool_calls.last().filter(|call| call.is_running && !waiting)
                        .and_then(|call| self.work.running_time(&call.id));
                    let layout = work::StepLayout::new(width, nested, true);
                    let row = tool_cards::compact_row(line, waiting, layout.width, elapsed);
                    target.push((line.kind, layout.place(row)));
                    continue;
                }
                // Old tool notices without a retained call are ordinary text.
                // Keep their error prose readable, rather than applying a
                // fabricated call summary to a session diagnostic.
                let layout = work::StepLayout::new(width, nested, false);
                let plain = strip_ansi(&line.text);
                if line.kind == LineKind::ToolError && visible_width(&plain) > layout.width {
                    let indent = plain.chars().count() - plain.trim_start().chars().count();
                    let pad = " ".repeat(indent);
                    for chunk in wrap(line.text.trim_start(), layout.width.saturating_sub(indent).max(1)) {
                        target.push((line.kind, layout.place(format!("{pad}{chunk}"))));
                    }
                    continue;
                }
                target.push((line.kind, layout.place(tool_views::clip_ellipsis(&line.text, layout.width))));
                continue;
            }

            let is_box_border = line.kind == LineKind::System
                && (line.text.contains('╭') || line.text.contains('╰') || line.text.contains('├') || line.text.contains('│'));
            if is_box_border {
                target.push((line.kind, clip_ansi(&line.text, width)));
                continue;
            }

            // Tabs as spaces before measuring, or the row came out wider than
            // counted and its end was clipped.
            let safe: Vec<String> = line.text.split('\n').map(terminal_safe).collect();
            let wrapped = wrap(&safe.join("\n"), if line.kind == LineKind::User { width.saturating_sub(2) } else { width });
            for chunk in wrapped {
                let text = match line.kind {
                    // A prompt the user typed is the one thing on screen they can
                    // be sure of, and it used to sit in the same plain rows as the
                    // model's answer. A bar down the side and air around it make
                    // the two read as different kinds of thing without having to
                    // read either of them first.
                    LineKind::User => {
                        // Two columns for the bar, on every row: three on the
                        // continuation rows would push the last one past the
                        // window and wrap it into a row of its own.
                        format!("\x1b[38;2;225;175;95m{USER_BAR}\x1b[0m\x1b[1;38;2;232;227;218m {chunk}\x1b[0m")
                    }
                    LineKind::System => chunk,
                    _ => md(&chunk),
                };
                target.push((line.kind, text));
            }
            // Air under the prompt, so the answer that follows does not read as
            // more of what was asked.
            if line.kind == LineKind::User && i + 1 < self.lines.len() {
                target.push((LineKind::System, String::new()));
            }
        }
        if stable_target >= boundary {
            new_stable_rows = settled.len();
            new_stable_zones = tool_zones.iter().filter(|(s, _)| *s).count();
        }
        let owners_of = |rows: &[RenderLine], settled_rows: bool| {
            let mut owners: Vec<Option<Click>> = vec![None; rows.len()];
            let marks: Vec<(usize, usize, bool)> = starts.iter().filter(|(s, ..)| *s == settled_rows).map(|(_, at, i, control)| (*at, *i, *control)).collect();
            for (k, (at, i, control)) in marks.iter().enumerate() {
                let end = marks.get(k + 1).map_or(rows.len(), |(next, ..)| *next);
                let foldable = matches!(self.lines[*i].kind, LineKind::Reasoning | LineKind::Tool | LineKind::ToolError | LineKind::Subagent | LineKind::Assistant);
                // A line can own no rows at all: an answer that was nothing but a
                // think block, when reasoning has its own line already. There is
                // nothing to fold and no row to put a click on.
                if !foldable || *at >= end || rows[*at].1.trim().is_empty() {
                    continue;
                }
                // The header is the whole control: a click there folds or
                // opens. The cut of a preview opens the block the rest of
                // the way; the body of an open block is text to read. Only
                // a header of a block kind counts. An answer that happens
                // to open a span answers no click.
                if *control && matches!(rows[*at].0, LineKind::Reasoning | LineKind::Tool | LineKind::ToolError) {
                    owners[*at] = Some(Click::Fold(*i));
                }
            }
            for &(settled, row, i) in &work_headers {
                if settled == settled_rows { owners[row] = Some(Click::Work(i)); }
            }
            // Use the exact rendered control, even inside nested frames.
            // The body may itself contain a line starting with an ellipsis.
            for (settled, row, i) in tool_cuts.iter().chain(&thought_cuts) {
                if *settled == settled_rows && *row < owners.len() { owners[*row] = Some(Click::Expand(*i)); }
            }
            owners
        };
        let mut live_owners = owners_of(&live, false);
        // What the model is writing right now. A tool's arguments arrive a
        // piece at a time, and the call's own card replaces these rows the
        // moment the call is whole: a draft answers no click.
        for draft in self.drafts.values() {
            live.push((LineKind::Tool, tool_cards::preparing_row(&draft.name, &draft.args, draft.bytes, width)));
            live_owners.push(None);
        }
        if let Some(hint) = &self.preview {
            live.push((LineKind::Tool, tool_cards::preparing_row(&hint.name, "", hint.bytes, width)));
            live_owners.push(None);
        }
        let live_tool_zones = tool_zones.iter().filter(|(settled, _)| !settled).map(|(_, zone)| *zone).collect();
        let zones_of_settled = || tool_zones.iter().filter(|(settled, _)| *settled).map(|(_, zone)| *zone).collect::<Vec<_>>();
        let (settled, settled_owners, settled_tool_zones) = match cached_prefix {
            // The whole settled part is cached: nothing to draw or clone.
            Some((cached_b, lines, owners, zones, ..)) if cached_b == boundary => (lines, owners, zones),
            // The boundary moved forward: the rows for the lines before it are
            // the same, so they are kept and the new ones are added after.
            Some((cached_b, lines, owners, zones, prev_stable_rows, prev_stable_zones)) => {
                let new_owners = owners_of(&settled, true);
                let offset = lines.len();
                let (total_stable_rows, total_stable_zones) = if stable_target < cached_b {
                    (prev_stable_rows, prev_stable_zones)
                } else if stable_target == cached_b {
                    (lines.len(), zones.len())
                } else {
                    (lines.len() + new_stable_rows, zones.len() + new_stable_zones)
                };
                let mut rows = std::sync::Arc::unwrap_or_clone(lines);
                rows.extend(settled);
                let rows = std::sync::Arc::new(rows);
                let mut all_owners = owners.as_ref().clone();
                all_owners.extend(new_owners);
                let all_owners = std::sync::Arc::new(all_owners);
                let mut all_zones = zones.as_ref().clone();
                all_zones.extend(zones_of_settled().into_iter().map(|mut zone| { zone.row += offset; zone }));
                let all_zones = std::sync::Arc::new(all_zones);
                if boundary > 0 {
                    let mut cache = self.settled_cache.lock();
                    cache.lines = rows.clone();
                    cache.owners = all_owners.clone();
                    cache.tool_zones = all_zones.clone();
                    cache.boundary = boundary;
                    cache.width = width;
                    cache.expansion = expansion;
                    cache.language = language;
                    cache.last_user_idx = last_user_idx;
                    cache.stable_boundary = stable_target;
                    cache.stable_rows = total_stable_rows;
                    cache.stable_zones = total_stable_zones;
                }
                (rows, all_owners, all_zones)
            }
            None => {
                let owners = std::sync::Arc::new(owners_of(&settled, true));
                let zones = std::sync::Arc::new(zones_of_settled());
                let settled = std::sync::Arc::new(settled);
                if boundary > 0 {
                    let mut cache = self.settled_cache.lock();
                    cache.lines = settled.clone();
                    cache.owners = owners.clone();
                    cache.tool_zones = zones.clone();
                    cache.boundary = boundary;
                    cache.width = width;
                    cache.expansion = expansion;
                    cache.language = language;
                    cache.last_user_idx = last_user_idx;
                    cache.stable_boundary = stable_target;
                    cache.stable_rows = new_stable_rows;
                    cache.stable_zones = new_stable_zones;
                }
                (settled, owners, zones)
            }
        };
        *self.row_owners.lock() = RowOwners { settled: settled_owners, live: live_owners, settled_tool_zones, live_tool_zones };
        (settled, live)
    }

    /// Folds or opens the block at line `i`, as a click on its header does.
    /// A block folded again loses its shown-everything mark: a fresh open is
    /// a glance, and the cut offers the rest.
    pub fn toggle_line(&mut self, i: usize, expansion: impl Into<ReasoningExpansion>) -> bool {
        // No kind check here: a thought lifted out of an answer's own
        // `<think>` lives on an assistant line, and the owner map is what
        // already says this line answers a click.
        let expansion = expansion.into();
        let last_user_idx = self.lines.iter().rposition(|l| l.kind == LineKind::User).unwrap_or(0);
        let Some(line) = self.lines.get_mut(i) else { return false };
        let shown = line.is_expanded.unwrap_or(expansion.all || (expansion.last && i >= last_user_idx));
        line.is_expanded = Some(!shown);
        line.full = false;
        if shown { line.tool_arguments_open = false; }
        self.invalidate_from(i);
        true
    }

    /// Shows every row of a block the preview cut short. True when there was
    /// something left to show.
    pub fn show_full(&mut self, i: usize) -> bool {
        let Some(line) = self.lines.get_mut(i) else { return false };
        if line.full || line.is_expanded == Some(false) {
            return false;
        }
        // Keyboard expansion has no per-line override until the preview is clicked.
        line.is_expanded = Some(true);
        line.full = true;
        self.invalidate_from(i);
        true
    }

    /// What a click on a rendered row reaches, if anything: the same map the
    /// hover reads. A block's header and a preview's cut answer; the body of
    /// an open block and every answer beside a block do not.
    pub fn owner_at(&self, row: usize) -> Option<Click> {
        let owners = self.row_owners.lock();
        match row.checked_sub(owners.settled.len()) {
            None => owners.settled.get(row).copied().flatten(),
            Some(live_row) => owners.live.get(live_row).copied().flatten(),
        }
    }

    /// A cell-level control on a tool card, in the coordinates of the last
    /// render_split. Check this before the row-only `owner_at` click.
    pub fn tool_action_at(&self, row: usize, col: usize) -> Option<ToolAction> {
        self.tool_action_zone_at(row, col).map(|zone| zone.action)
    }

    /// The same zone hover and pressed styling should light. Its row is a
    /// transcript row; callers map it with their existing chat_screen_row.
    pub fn tool_action_zone_at(&self, row: usize, col: usize) -> Option<ToolActionZone> {
        let owners = self.row_owners.lock();
        let (zones, local_row, offset) = match row.checked_sub(owners.settled.len()) {
            None => (owners.settled_tool_zones.as_slice(), row, 0),
            Some(live_row) => (owners.live_tool_zones.as_slice(), live_row, owners.settled.len()),
        };
        let mut zone = *zones.iter().find(|zone| zone.row == local_row && col >= zone.from && col < zone.to)?;
        zone.row += offset;
        Some(zone)
    }

    /// Raw retained results in call order, not the styled/clipped preview.
    /// A retained diff is included too unless the call failed or never ran;
    /// no file is read again.
    pub fn tool_copy_text(&self, i: usize) -> Option<String> {
        let line = self.lines.get(i)?;
        if line.tool_calls.is_empty() {
            return if line.tool_name.as_deref() == Some("subagent_answer") { line.details.clone() } else { line.tool_result.clone() };
        }
        let mut parts = Vec::new();
        for call in &line.tool_calls {
            let mut text = String::new();
            if !call.is_error && call.state(false) != tool_views::CallState::NotRun {
                if let Some(diff) = &call.diff { text.push_str(diff); }
            }
            if let Some(result) = &call.result {
                if !text.is_empty() { text.push_str("\n\n"); }
                text.push_str(result);
            } else if call.name == "subagent_answer" {
                text.push_str(&call.args_json);
            }
            if call.result.is_some() || !text.is_empty() {
                if line.tool_calls.len() > 1 { text = format!("{}\n{text}", call.name); }
                parts.push(text);
            }
        }
        (!parts.is_empty()).then(|| parts.join("\n\n---\n\n"))
    }

    /// Exact original argument bytes, not the resolver's normalized value.
    /// One element per retained call; an old concatenated group is one raw
    /// element because its removed per-call records cannot be reconstructed.
    pub fn tool_arguments(&self, i: usize) -> Option<Vec<(String, String)>> {
        let line = self.lines.get(i)?;
        if line.tool_calls.is_empty() {
            if line.tool_name.as_deref() == Some("subagent_answer") { return None; }
            return Some(vec![(line.tool_name.clone().unwrap_or_default(), line.details.clone()?)]);
        }
        Some(line.tool_calls.iter().filter(|call| call.name != "subagent_answer")
            .map(|call| (call.name.clone(), call.args_json.clone())).collect())
    }

    pub fn toggle_tool_arguments(&mut self, i: usize) -> bool {
        let Some(line) = self.lines.get_mut(i) else { return false };
        if !matches!(line.kind, LineKind::Tool | LineKind::ToolError) { return false; }
        let has_arguments = line.details.is_some() && line.tool_name.as_deref() != Some("subagent_answer")
            || line.tool_calls.iter().any(|call| call.name != "subagent_answer" && !call.args_json.is_empty());
        if !has_arguments { return false; }
        line.tool_arguments_open = !line.tool_arguments_open;
        line.is_expanded = Some(true);
        self.invalidate_from(i);
        true
    }

    /// Close is idempotent even when keyboard expansion is globally enabled.
    pub fn close_tool_card(&mut self, i: usize) -> bool {
        let Some(line) = self.lines.get_mut(i) else { return false };
        if !matches!(line.kind, LineKind::Tool | LineKind::ToolError) { return false; }
        line.is_expanded = Some(false);
        line.full = false;
        line.tool_arguments_open = false;
        self.invalidate_from(i);
        true
    }

    /// `›` prefix on user lines.
    pub fn render(&self, width: usize) -> Vec<(LineKind, String)> {
        let (settled, live) = self.render_split(width, true);
        let mut all = std::sync::Arc::unwrap_or_clone(settled);
        all.extend(live);
        all
    }
}

/// Kind and text.
pub type RenderLine = (LineKind, String);

/// The bar down the side of a prompt the user typed.
///
/// Not the filled `▌`: that one is the caret on a line the model is writing this
/// second, and two tests exist to keep it off restored text. A prompt wearing it
/// reads as an answer still being typed, which is the opposite of what it is.
pub const USER_BAR: &str = "│";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_explore_line_says_what_happened_in_the_language_of_the_interface() {
        let mut chat = ChatView::default();
        chat.tool_started("read_file", r#"{"paths":["src/a.rs","src/b.rs"]}"#, None);
        chat.tool_finished(false, Some("read"));
        chat.tool_started("grep", r#"{"pattern":"needle"}"#, None);
        chat.tool_finished(false, Some("no matches"));
        let (settled, live) = chat.render_split(100, ReasoningExpansion::none());
        let line = settled.iter().chain(live.iter()).map(|(_, row)| strip_ansi(row)).collect::<Vec<_>>().join("\n");
        assert!(line.contains("Explored") && line.contains("2 files") && line.contains("1 search"), "{line}");
        let ru = crate::i18n::Lang::Russian;
        for phrase in ["Exploring", "Explored", "Reading", "Read", "Searching", "Searched"] {
            assert_ne!(crate::i18n::translate(ru, phrase), phrase, "{phrase:?} has no Russian version");
        }
    }

    #[test]
    fn late_recap_for_an_earlier_turn_does_not_derail_the_live_turn() {
        let mut chat = ChatView::default();
        chat.push_user("first");
        chat.on_event(&LoopEvent::TurnDelta("answer one".into()));
        chat.on_event(&LoopEvent::Done(DoneReason::Completed));
        chat.push_user("second");
        chat.on_event(&LoopEvent::ToolStarted { id: "c".into(), name: "run_shell".into(), args_json: r#"{"command":"ls"}"#.into() });
        // Turn 1's recap arrives while turn 2's tool is still running.
        chat.attach_turn_recap(1, "recap: one");
        chat.on_event(&LoopEvent::ToolFinished {
                        name: "test".into(), id: "c".into(), is_error: false, result_len: 1, result: Some("x".into()) });
        chat.on_event(&LoopEvent::TurnDelta("answer two".into()));
        let (settled, live) = chat.render_split(100, ReasoningExpansion::default());
        let text: Vec<String> = settled.iter().chain(live.iter()).map(|(_, l)| strip_ansi(l)).collect();
        let joined = text.join("\n");
        assert!(joined.contains("Ran     ls"), "{joined}");
        assert!(!joined.contains("Running ls"), "{joined}");
        let user2 = text.iter().find(|l| l.contains("second")).unwrap();
        assert!(!user2.contains("answer two"), "stream leaked into the user line: {user2}");
        assert!(joined.find("recap: one").unwrap() < joined.find("second").unwrap());
    }

    #[test]
    fn the_baseline_after_a_compaction_is_counted_in_tokens() {
        // The baseline used to be counted in characters and subtracted from a
        // count in tokens, so the gauge read zero after every compaction: the
        // summary, the only thing the model gets now, was the one thing that
        // was not counted.
        let model = "gpt-4o";
        let mut chat = ChatView::default();
        chat.push_user(&"a".repeat(600));
        chat.forget_counted_context();
        chat.push_user("the summary");
        let count = |text: &str| flashagent_llm::count_tokens(model, text);
        let (user, ..) = chat.raw_content_tokens(&count);
        assert!(user > 0, "the summary after a compaction counts as nothing: {user}");
        assert!(user < 600, "the compacted conversation is still counted: {user}");
    }

    #[test]
    fn chat_view_accumulates_stream_and_tools() {
        let mut v = ChatView::default();
        v.push_user("hello");
        v.on_event(&LoopEvent::TurnDelta("Hel".into()));
        v.on_event(&LoopEvent::TurnDelta("lo!".into()));
        v.on_event(&LoopEvent::ToolStarted {
            id: "t1".into(),
            name: "grep".into(),
            args_json: r#"{"pattern":"x"}"#.into(),
        });
        v.on_event(&LoopEvent::ToolFinished {
                        name: "test".into(), id: "t1".into(), is_error: false, result_len: 10, result: None });
        v.on_event(&LoopEvent::Done(flashagent_core::DoneReason::Completed));

        let lines = v.render(80);
        assert!(lines.iter().any(|(k, t)| *k == LineKind::User && strip_ansi(t).contains(&format!("{USER_BAR} hello"))));
        assert!(lines.iter().any(|(k, t)| *k == LineKind::Assistant && t.contains("Hello!")));
        assert!(lines.iter().any(|(k, t)| *k == LineKind::Tool && (t.contains("Explored") || t.contains("Searched") || t.contains("Grep") || t.contains('x'))));
        assert!(!lines.iter().any(|(k, t)| *k == LineKind::System && t.contains("Completed")));
    }

    /// Finding one's own prompt in a long transcript is the one thing the
    /// transcript has to make easy. It used to open with a `›` among many marks,
    /// in the same rows as the answer.
    #[test]
    fn a_prompt_reads_as_a_block_of_its_own_and_not_as_part_of_the_answer() {
        let mut v = ChatView::default();
        v.push_user("what does the gate at line 41 do");
        v.push_line(LineKind::Assistant, "It approves a tool call before it runs.");
        let lines = v.render(80);

        let bar = lines
            .iter()
            .find(|(k, _)| *k == LineKind::User)
            .expect("the prompt is on screen");
        assert!(bar.1.contains(USER_BAR), "a bar down the side: {:?}", bar.1);
        assert!(
            bar.1.contains("what does the gate"),
            "and the words the user actually typed: {:?}",
            bar.1
        );

        // The answer carries no bar, so the eye separates them without reading.
        let answer = lines
            .iter()
            .find(|(k, _)| *k == LineKind::Assistant)
            .expect("the answer is on screen");
        assert!(!answer.1.contains(USER_BAR), "the answer is not marked as a prompt: {:?}", answer.1);

        // Air under the prompt: the answer does not read as more of what was asked.
        let at = lines.iter().position(|(k, _)| *k == LineKind::User).unwrap();
        assert!(
            lines.get(at + 1).is_some_and(|(_, t)| t.trim().is_empty()),
            "a blank row under the prompt: {:?}",
            lines.get(at + 1)
        );
    }

    #[test]
    fn a_long_prompt_wraps_and_keeps_its_bar_on_every_row() {
        let mut v = ChatView::default();
        v.push_user(&"a fairly long question that has to wrap across several rows to fit the window ".repeat(2));
        let lines = v.render(40);
        let rows: Vec<&String> = lines
            .iter()
            .filter(|(k, _)| *k == LineKind::User)
            .map(|(_, t)| t)
            .collect();
        assert!(rows.len() > 1, "the prompt wrapped: {rows:?}");
        for row in &rows {
            assert!(row.contains(USER_BAR), "every row of a prompt is part of it: {row:?}");
            assert!(strip_ansi(row).chars().count() <= 40, "and fits the window: {row:?}");
        }
    }

    #[test]
    fn welcome_card_and_visible_width() {
        let card = welcome_card(&WelcomeCard {
            model: "gpt-4",
            cwd: "/home/user/repo",
            memory_docs: 2,
            thinking: Some("high"),
            context_window: Some("32k ctx"),
            width: 80,
            ..Default::default()
        });
        let cur_ver = flashagent_svc::updater::current_version();
        // The header shows the bare version: a stable tag's build metadata
        // (v1.0.0+b610) is dropped so the line fits its column.
        let shown = cur_ver.split('+').next().unwrap_or(cur_ver);
        assert!(card.lines.iter().any(|(_, t)| t.contains(">_ FlashAgent") && (t.contains(shown) || t.contains("v0.1.0"))));

        let card80 = welcome_card(&WelcomeCard {
            model: "qwen3.6-35b-a3b-mtp",
            cwd: "/home/user/repo",
            memory_docs: 2,
            thinking: Some("high"),
            context_window: Some("128k ctx"),
            width: 80,
            ..Default::default()
        });
        let card100 = welcome_card(&WelcomeCard {
            model: "qwen3.6-35b-a3b-mtp",
            cwd: "/home/user/repo",
            memory_docs: 2,
            thinking: Some("high"),
            context_window: Some("128k ctx"),
            width: 100,
            ..Default::default()
        });
        let card120 = welcome_card(&WelcomeCard {
            model: "qwen3.6-35b-a3b-mtp",
            cwd: "/home/user/repo",
            memory_docs: 2,
            thinking: Some("high"),
            context_window: Some("128k ctx"),
            width: 120,
            ..Default::default()
        });
        let w80 = visible_width(&card80.lines[0].1);
        let w100 = visible_width(&card100.lines[0].1);
        let w120 = visible_width(&card120.lines[0].1);
        assert!(w120 > w80);
        assert_eq!(w80, 80);
        assert_eq!(w100, 100);
        assert_eq!(w120, 120);

        let raw = "\x1b[1;38;2;255;0;0mHello World\x1b[0m";
        assert_eq!(visible_width(raw), 11);
        let boxed = pad_box_row("test", 20);
        assert_eq!(visible_width(&boxed), 20);

        let colored_line = "\x1b[38;2;95;90;85m│\x1b[0m \x1b[38;2;160;155;145mmodel:\x1b[0m \x1b[38;2;225;175;95mcustom-model-v1\x1b[0m";
        let wrapped = wrap(colored_line, 80);
        assert_eq!(wrapped.len(), 1, "Line with visible_width <= 80 must not be split by ANSI codes");
    }

    #[test]
    fn the_welcome_card_s_click_zones_lay_on_their_own_words() {
        let card = welcome_card(&WelcomeCard {
            model: "deepseek-v4.1-flash",
            provider: Some("OpenCode Go"),
            cwd: "~/work",
            thinking: Some("max (F4)"),
            context_window: Some("1M ctx"),
            width: 100,
            height: 40,
            ..Default::default()
        });
        assert!(card.zones.len() >= 8, "the card offers its buttons: {:?}", card.zones.len());
        let cells = |row: usize| strip_ansi(&card.lines[row].1).chars().collect::<Vec<_>>();
        for (row, from, to, _) in &card.zones {
            let line = cells(*row);
            assert!(*to > *from && *to <= 100, "a zone runs off its row: {row} {from}..{to}");
            assert!(!line[*from..*to].iter().collect::<String>().trim().is_empty(), "an empty zone at row {row} {from}..{to}");
        }
        // Each key zone lands on the key it is named for.
        for (row, from, to, button) in &card.zones {
            let line = cells(*row).into_iter().collect::<String>();
            let word = match button {
                crate::welcome::WelcomeButton::Context => "F1",
                crate::welcome::WelcomeButton::Verbose => "F2",
                crate::welcome::WelcomeButton::ModelKey => "F3",
                crate::welcome::WelcomeButton::Effort => "F4",
                crate::welcome::WelcomeButton::Settings => "Tab",
                crate::welcome::WelcomeButton::Palette => "Ctrl+K",
                crate::welcome::WelcomeButton::Resume => "/resume",
                crate::welcome::WelcomeButton::Regen => "Ctrl+R",
                crate::welcome::WelcomeButton::PasteImage => "Ctrl+V",
                crate::welcome::WelcomeButton::Help => "/help",
                crate::welcome::WelcomeButton::Goal => "/goal",
                crate::welcome::WelcomeButton::Model => "deepseek-v4.1-flash",
                crate::welcome::WelcomeButton::Provider => "OpenCode Go",
                crate::welcome::WelcomeButton::Orchestrator => "/orchestrator",
                crate::welcome::WelcomeButton::Mascot => continue,
            };
            let zone: String = line.chars().skip(*from).take(to - from).collect();
            // The effort zone covers the value and its (F4) hint together.
            let ok = match button {
                crate::welcome::WelcomeButton::Effort => zone.contains("F4"),
                crate::welcome::WelcomeButton::Goal => zone.starts_with("/goal"),
                _ => zone.starts_with(word),
            };
            assert!(ok, "{word}: zone holds {zone:?} at row {row}");
        }
        // The model zone is where the model's name is on screen.
        let model_zone = card.zones.iter().find(|(_, _, _, b)| *b == crate::welcome::WelcomeButton::Model).unwrap();
        let line = cells(model_zone.0).into_iter().collect::<String>();
        let zone: String = line.chars().skip(model_zone.1).take(model_zone.2 - model_zone.1).collect();
        assert_eq!(zone, "deepseek-v4.1-flash");
        // Swift's rows sit in the left column, and the left column of a
        // two-column card ends at the divider.
        let mascot = card.zones.iter().filter(|(_, _, _, b)| *b == crate::welcome::WelcomeButton::Mascot).count();
        assert!(mascot >= 6, "the whole sprite answers a click: {mascot}");
        // Quitting is never a button: Ctrl+D stays key-only.
        assert!(!card.zones.iter().any(|(r, f, t, _)| {
            let l = cells(*r).into_iter().collect::<String>();
            l.chars().skip(*f).take(t - f).collect::<String>() == "Ctrl+D"
        }));
        // Rendered rows must stay 1-to-1 with card.lines so click/hover hitboxes
        // never drift by dropped empty lines.
        let mut chat = ChatView::default();
        let expected_len = card.lines.len();
        chat.update_welcome_card(card);
        let (settled, live) = chat.render_split(120, ReasoningExpansion::default());
        assert_eq!(settled.len() + live.len(), expected_len, "welcome card lines dropped during render");
    }

    #[test]
    fn a_welcome_button_s_zone_is_what_the_hover_lights() {
        let make = || {
            welcome_card(&WelcomeCard {
                model: "mock-model",
                cwd: "~/work",
                width: 100,
                height: 40,
                ..Default::default()
            })
        };
        let (row, from, to) = {
            let card = make();
            let &(row, from, to, _) = card
                .zones
                .iter()
                .find(|(_, _, _, b)| *b == crate::welcome::WelcomeButton::Model)
                .expect("the model value is a button");
            (row, from, to)
        };
        let mut v = ChatView::default();
        v.update_welcome_card(make());
        // The zone is where the hover lights and the click presses.
        assert_eq!(v.welcome_zone_at(row, from), Some((from, to)));
        assert_eq!(v.welcome_zone_at(row, to - 1), Some((from, to)), "the zone reaches its last cell");
        assert_eq!(v.welcome_zone_at(row, to), None, "the cell past the zone is not the button");
        assert!(matches!(
            v.welcome_button_at(row, from),
            Some(crate::welcome::WelcomeButton::Model)
        ));
        // Past the card there is nothing to light.
        assert_eq!(v.welcome_zone_at(v.lines.len() + 3, from), None);
    }

    #[test]
    fn failed_tool_marks_with_cross() {
        let mut v = ChatView::default();
        v.on_event(&LoopEvent::ToolStarted {
            id: "t2".into(),
            name: "run_shell".into(),
            args_json: r#"{"command":"false"}"#.into(),
        });
        v.on_event(&LoopEvent::ToolFinished {
                        name: "test".into(), id: "t2".into(), is_error: true, result_len: 0, result: None });
        let (settled, live) = v.render_split(80, false);
        let lines: Vec<_> = settled.iter().cloned().chain(live).collect();
        assert!(lines.iter().any(|(k, t)| *k == LineKind::ToolError && t.contains("Failed") && t.contains("false") && (t.contains('›') || t.contains('>'))));
    }

    #[test]
    fn test_collapsed_tools_formatting() {
        let mut v = ChatView::default();
        v.on_event(&LoopEvent::ToolStarted {
            id: "c1".into(),
            name: "run_shell".into(),
            args_json: r#"{"command":"cargo test -p flashagent-llm"}"#.into(),
        });
        v.on_event(&LoopEvent::ToolFinished {
                        name: "test".into(), id: "c1".into(), is_error: false, result_len: 100, result: None });
        let (settled, live) = v.render_split(100, false);
        let all: Vec<_> = settled.iter().cloned().chain(live).collect();
        assert!(all.iter().any(|(_, t)| t.contains("Ran") && t.contains("cargo test -p flashagent-llm") && (t.contains('›') || t.contains('>'))));

        let mut v2 = ChatView::default();
        v2.on_event(&LoopEvent::ToolStarted {
            id: "c1".into(),
            name: "run_shell".into(),
            args_json: r#"{"command":"cargo check"}"#.into(),
        });
        v2.on_event(&LoopEvent::ToolFinished {
                        name: "test".into(), id: "c1".into(), is_error: false, result_len: 10, result: None });
        v2.on_event(&LoopEvent::ToolStarted {
            id: "c2".into(),
            name: "run_shell".into(),
            args_json: r#"{"command":"cargo test"}"#.into(),
        });
        v2.on_event(&LoopEvent::ToolFinished {
                        name: "test".into(), id: "c2".into(), is_error: false, result_len: 10, result: None });
        v2.on_event(&LoopEvent::ToolStarted {
            id: "c3".into(),
            name: "run_shell".into(),
            args_json: r#"{"command":"cargo clippy"}"#.into(),
        });
        v2.on_event(&LoopEvent::ToolFinished {
                        name: "test".into(), id: "c3".into(), is_error: false, result_len: 10, result: None });
        let (settled2, live2) = v2.render_split(100, false);
        let all2: Vec<_> = settled2.iter().cloned().chain(live2).collect();
        let text2 = all2.iter().map(|(_, t)| strip_ansi(t)).collect::<Vec<_>>().join("\n");
        assert_eq!(all2.len(), 3, "commands remain separate");
        for command in ["cargo check", "cargo test", "cargo clippy"] { assert!(text2.contains(command), "{text2}"); }
        assert!(!text2.contains("Ran 3 commands"));

        let mut v3 = ChatView::default();
        v3.on_event(&LoopEvent::ToolStarted {
            id: "e1".into(),
            name: "edit_file".into(),
            args_json: r#"{"path":"crates/tui/src/lib.rs","edits":[{"old_string":"","new_string":"line1\nline2\n"}]}"#.into(),
        });
        v3.on_event(&LoopEvent::ToolFinished {
                        name: "test".into(), id: "e1".into(), is_error: false, result_len: 50, result: None });
        let (settled3, live3) = v3.render_split(100, false);
        let all3: Vec<_> = settled3.iter().cloned().chain(live3).collect();
        assert!(all3.iter().any(|(_, t)| t.contains("Edited") && t.contains("crates/tui/src/lib.rs") && t.contains("requested") && t.contains("+2")));
        assert!(!all3.iter().any(|(_, t)| t.contains("-0")), "zero deletions are not a change");

        let mut v4 = ChatView::default();
        for i in 1..=4 {
            v4.on_event(&LoopEvent::ToolStarted {
                id: format!("f{i}"),
                name: "read_file".into(),
                args_json: format!(r#"{{"path":"file{i}.rs"}}"#),
            });
            v4.on_event(&LoopEvent::ToolFinished {
                        name: "test".into(), id: format!("f{i}"), is_error: false, result_len: 10, result: None });
        }
        v4.on_event(&LoopEvent::ToolStarted {
            id: "s1".into(),
            name: "grep".into(),
            args_json: r#"{"pattern":"needle"}"#.into(),
        });
        v4.on_event(&LoopEvent::ToolFinished {
                        name: "test".into(), id: "s1".into(), is_error: false, result_len: 10, result: None });
        let (settled4, live4) = v4.render_split(100, false);
        let all4: Vec<_> = settled4.iter().cloned().chain(live4).collect();
        assert!(all4.iter().any(|(_, t)| t.contains("Explored 4 files, 1 search") && (t.contains('›') || t.contains('>'))));

        let mut v5 = ChatView::default();
        v5.on_event(&LoopEvent::ToolStarted {
            id: "m1".into(),
            name: "memory_read".into(),
            args_json: r#"{"scope":"project"}"#.into(),
        });
        v5.on_event(&LoopEvent::ToolFinished {
                        name: "test".into(), id: "m1".into(), is_error: false, result_len: 100, result: None });
        let (settled5, live5) = v5.render_split(100, false);
        let all5: Vec<_> = settled5.iter().cloned().chain(live5).collect();
        assert!(all5.iter().any(|(_, t)| t.contains("Read memory") && t.contains("[project]") && (t.contains('›') || t.contains('>'))));
        assert!(!all5.iter().any(|(_, t)| t.contains("{\"scope\":\"project\"}")));

        // Memory is not a filesystem read/search group.
        let mut v5b = ChatView::default();
        v5b.on_event(&LoopEvent::ToolStarted {
            id: "m1".into(),
            name: "memory_read".into(),
            args_json: r#"{"scope":"project"}"#.into(),
        });
        v5b.on_event(&LoopEvent::ToolFinished {
                        name: "test".into(), id: "m1".into(), is_error: false, result_len: 50, result: None });
        v5b.on_event(&LoopEvent::ToolStarted {
            id: "m2".into(),
            name: "memory_read".into(),
            args_json: r#"{"scope":"global"}"#.into(),
        });
        v5b.on_event(&LoopEvent::ToolFinished {
                        name: "test".into(), id: "m2".into(), is_error: false, result_len: 50, result: None });
        let (settled5b, live5b) = v5b.render_split(100, false);
        let all5b: Vec<_> = settled5b.iter().cloned().chain(live5b).collect();
        assert_eq!(all5b.len(), 2, "memory reads remain separate");
        assert!(all5b.iter().any(|(_, t)| t.contains("Read memory") && t.contains("[project]")));
        assert!(all5b.iter().any(|(_, t)| t.contains("Read memory") && t.contains("[global]")));

        let mut v6 = ChatView::default();
        v6.on_event(&LoopEvent::ToolStarted {
            id: "u1".into(),
            name: "user_interaction".into(),
            args_json: r#"{"question":"Deploy now?"}"#.into(),
        });
        v6.on_event(&LoopEvent::ToolFinished {
                        name: "test".into(), id: "u1".into(), is_error: false, result_len: 5, result: None });
        let (settled6, live6) = v6.render_split(100, false);
        let all6: Vec<_> = settled6.iter().cloned().chain(live6).collect();
        assert!(all6.iter().any(|(_, t)| t.contains("Asked user:") && t.contains("Deploy now?") && (t.contains('›') || t.contains('>'))));
    }

    #[test]
    fn settled_boundary_splits_live_from_printed() {
        let mut v = ChatView::default();
        v.push_user("q");
        v.on_event(&LoopEvent::TurnDelta("partial".into()));
        // A streaming line is live, so the boundary is its index.
        assert_eq!(v.settled_boundary(), 1);
        v.on_event(&LoopEvent::Done(flashagent_core::DoneReason::Completed));
        // Counts transcript lines, not drawn rows.
        assert_eq!(v.settled_boundary(), v.lines.len());
        let (settled, live) = v.render_split(80, true);
        assert!(live.is_empty(), "nothing is live once the turn is over: {live:?}");
        assert!(!settled.is_empty());
    }

    #[test]
    fn an_open_compaction_card_stays_live_until_the_summary_lands() {
        let mut v = ChatView::default();
        v.push_user("go");
        let before_card = v.lines.len();
        v.start_compaction_card();
        assert_eq!(v.settled_boundary(), before_card, "a spinning card must not be printed and frozen");
        let (settled, live) = v.render_split(80, false);
        // The status line shimmers, so the colour codes land between letters and
        // a raw contains() would depend on the clock. Read the text without them.
        assert!(
            live.iter().any(|(k, t)| *k == LineKind::Compaction && strip_ansi(t).contains("Writing a summary")),
            "the card is not in the live tail: {live:?}"
        );
        assert!(
            !settled.iter().any(|(_, t)| strip_ansi(t).contains("Writing a summary")),
            "the card was also printed: {settled:?}"
        );
        v.finish_compaction_card(&CompactionResult {
            archive: Vec::new(),
            saved: 10,
            window_before: 100,
            window_after: 90,
            summary: "## Objective\nship it".into(),
            input_tokens: 20,
            output_tokens: 5,
        });
        assert_eq!(v.settled_boundary(), v.lines.len(), "a finished card may be printed once");
    }

    #[test]
    fn a_compaction_card_shows_the_summary_while_it_streams() {
        let mut v = ChatView::default();
        v.start_compaction_card();
        v.append_compaction_delta("## Objective\nship");
        let (settled, live) = v.render_split(80, false);
        assert!(
            live.iter().any(|(k, t)| *k == LineKind::Compaction && t.contains("Objective")),
            "the streamed heading is not in the card: {live:?}"
        );
        assert!(
            live.iter().any(|(_, t)| t.contains("ship")),
            "the streamed text is not in the card: {live:?}"
        );
        assert!(
            live.iter().any(|(_, t)| strip_ansi(t).contains("Writing a summary")),
            "the spinner left the open card: {live:?}"
        );
        assert!(settled.is_empty(), "an open card must not be printed and frozen: {settled:?}");

        v.append_compaction_delta(" it");
        let (_, live) = v.render_split(80, false);
        assert!(
            live.iter().any(|(_, t)| t.contains("ship it")),
            "the next delta was not appended: {live:?}"
        );

        // A refused attempt is cleared before the second one starts, not left
        // above the answer that replaces it.
        v.restart_compaction_card();
        let (_, live) = v.render_split(80, false);
        assert!(
            !live.iter().any(|(_, t)| t.contains("ship")),
            "the refused summary was not cleared: {live:?}"
        );
        assert!(
            live.iter().any(|(_, t)| strip_ansi(t).contains("Writing a summary")),
            "the card lost its spinner after the reset: {live:?}"
        );

        v.finish_compaction_card(&CompactionResult {
            archive: Vec::new(),
            saved: 10,
            window_before: 200,
            window_after: 190,
            summary: "## Objective\nfinal".into(),
            input_tokens: 20,
            output_tokens: 5,
        });
        v.append_compaction_delta(" after it landed");
        let (settled, live) = v.render_split(80, false);
        assert!(live.is_empty(), "a finished card belongs to the printed transcript: {live:?}");
        assert!(
            settled.iter().any(|(_, t)| t.contains("final")),
            "the accepted summary is not in the printed card: {settled:?}"
        );
        assert!(
            !settled.iter().any(|(_, t)| t.contains("after it landed")),
            "a late delta changed a finished card: {settled:?}"
        );
    }

    #[test]
    fn a_model_switch_is_a_centred_rule_and_is_not_repeated() {
        let mut v = ChatView::default();
        assert!(v.push_model_notice("Model: next"), "the first message after a switch opens with the rule");
        let rows = v.render(80);
        let rule = rows
            .iter()
            .find(|(k, _)| *k == LineKind::Model)
            .map(|(_, t)| strip_ansi(t))
            .expect("the rule is in the transcript");
        assert!(rule.contains("Model: next"), "{rule:?}");
        assert!(rule.trim_start().starts_with('─') && rule.trim_end().ends_with('─'), "not a centred rule: {rule:?}");
        assert!(!v.push_model_notice("Model: next"), "the same rule twice in a row says nothing new");
    }

    #[test]
    fn long_lines_wrap_within_width() {
        let mut v = ChatView::default();
        v.push_user(&"word ".repeat(40));
        let lines = v.render(40);
        assert!(lines.len() > 1);
        for (_, l) in &lines {
            // Colours are in the row on purpose, so it is the visible width that
            // has to fit and not the character count.
            assert!(strip_ansi(l).chars().count() <= 40, "too long: {}", strip_ansi(l));
        }
        // Every row of a prompt is marked, so a wrapped one still reads as one
        // block rather than as several separate lines.
        let prompt: Vec<String> = lines
            .iter()
            .filter(|(k, _)| *k == LineKind::User)
            .map(|(_, l)| strip_ansi(l))
            .collect();
        assert!(prompt.len() > 1, "the prompt wrapped: {prompt:?}");
        assert!(prompt.iter().all(|l| l.starts_with(USER_BAR)), "{prompt:?}");
    }

    #[test]
    fn a_long_error_is_wrapped_so_its_end_is_seen() {
        let mut v = ChatView::default();
        v.push_line(
            LineKind::ToolError,
            "Session 'session_1' is unreadable, so a new session starts; the file is left as it was: /var/folders/36/tjdph2t965j8snz9/T/.tmpUNpSjP/.flashagent/sessions/session_1.json",
        );
        let rows = v.render(40);
        assert!(rows.iter().all(|(_, t)| visible_width(t) <= 40), "{rows:#?}");
        let all: String = rows.iter().map(|(_, t)| strip_ansi(t)).collect();
        assert!(all.contains("unreadable") && all.contains("session_1.json"), "{rows:#?}");
    }


    #[test]
    fn a_collapsed_thought_row_is_clickable_by_its_label() {
        let mut v = ChatView::default();
        v.push_user("hi");
        v.on_event(&LoopEvent::ReasoningDelta("Weighing the options carefully. Hidden detail.".into()));
        v.on_event(&LoopEvent::Done(flashagent_core::DoneReason::Completed));
        let (settled, live) = v.render_split(120, ReasoningExpansion::none());
        let rows: Vec<String> = settled.iter().chain(live.iter()).map(|(_, t)| strip_ansi(t)).collect();
        let at = rows.iter().position(|row| row.contains("› Thought ")).expect("a thought row");
        assert!(v.owner_at(at).is_some(), "the thought row is not a fold target: {rows:?}");
        assert!(v.toggle_line(0, ReasoningExpansion::none()));
        let opened: String = v.render(120).iter().map(|(_, t)| strip_ansi(t)).collect::<Vec<_>>().join("\n");
        assert!(opened.contains("Hidden detail"), "the expanded body lost the rest: {opened}");
    }

    #[test]
    fn a_finished_thought_is_not_still_called_thinking() {
        // Seen: the answer was on screen and the block above still read "Thinking".
        let mut v = ChatView::default();
        v.push_user("Hi!");
        v.on_event(&LoopEvent::ReasoningDelta("The user sent a greeting.".into()));
        v.on_event(&LoopEvent::TurnDelta("Hello!".into()));
        v.on_event(&LoopEvent::Done(DoneReason::Completed));
        let dump: String = v.render(100).iter().map(|(_, t)| strip_ansi(t)).collect::<Vec<_>>().join("\n");
        assert!(dump.contains("Thought"), "{dump}");
        assert!(!dump.contains("Thinking"), "{dump}");
    }

    #[test]
    fn preview_is_live_only_bounded_and_replaced_by_real_calls() {
        let mut v = ChatView::default();
        v.push_user("change");
        let preview = LoopEvent::ToolPreview(Some(flashagent_llm::ToolPreview {name:"edit".into(), bytes:1536}));
        v.on_event(&preview);
        let dump = |v: &ChatView| v.render(90).iter().map(|(_, t)| strip_ansi(t)).collect::<Vec<_>>().join("\n");
        assert!(dump(&v).contains("Preparing edit · 1.5 KiB"));
        assert_eq!(v.lines.len(),1);
        v.on_event(&LoopEvent::ToolPreparing {index:3, name:"edit".into(),args_delta:"漢".repeat(5000)});
        assert_eq!(dump(&v).matches("Preparing edit").count(),1);
        assert!(v.drafts[&3].args.len()<=4096);
        assert_eq!(v.drafts[&3].bytes,15000);
        v.clear();
        assert!(!dump(&v).contains("Preparing"));
        v.on_event(&preview);
        v.on_event(&LoopEvent::Done(DoneReason::Cancelled));
        assert!(!dump(&v).contains("Preparing"));
    }

    #[test]
    fn a_thought_ends_when_a_call_starts_being_written() {
        // Seen: the model was already ripping a tool call's arguments and the
        // block above still read "Thinking", so the screen lied about what it
        // was doing. Preparing a call is the end of that thought.
        let mut v = ChatView::default();
        v.push_user("do it");
        v.on_event(&LoopEvent::ReasoningDelta("Picking the tool. Hidden detail.".into()));
        v.on_event(&LoopEvent::ToolPreparing {
            index: 0,
            name: "edit".into(),
            args_delta: "{\"pa".into(),
        });
        assert!(v.streaming_reasoning.is_none(), "the thought is still marked as running");
        // The next thought is its own block, not more words in a finished one.
        v.on_event(&LoopEvent::ReasoningDelta("Now the rest.".into()));
        let dump: String = v.render(100).iter().map(|(_, t)| strip_ansi(t)).collect::<Vec<_>>().join("\n");
        assert!(dump.contains("Thought"), "{dump}");
    }

    #[test]
    fn a_batch_keeps_its_prepared_rows_until_their_turn_comes() {
        // Seen: five prepared edits, and the first one starting wiped the other
        // four rows, so the batch looked like a single call.
        let mut chat = ChatView::default();
        chat.push_user("five edits");
        for index in 0..3 {
            chat.on_event(&LoopEvent::ToolPreparing {
                index,
                name: "edit".into(),
                args_delta: format!(r#"{{"path":"f{index}.rs","edits":["#),
            });
        }
        assert_eq!(chat.drafts.len(), 3);
        chat.tool_started_id("a", "edit", r#"{"path":"f0.rs"}"#, None);
        assert_eq!(chat.drafts.len(), 2, "the calls still waiting kept their rows");
        let dump: String = chat.render(100).iter().map(|(_, row)| strip_ansi(row)).collect::<Vec<_>>().join("\n");
        assert!(dump.contains("Preparing"), "the queue is not on screen: {dump}");
    }

    #[test]
    fn two_calls_of_one_batch_finish_on_their_own_rows() {
        // Seen: five calls started together, and every answer landed on the row
        // that had opened last, so a batch looked like one call that kept
        // changing its name.
        let mut chat = ChatView::default();
        chat.push_user("look at both");
        chat.tool_started_id("a", "read", r#"{"path":"a.rs"}"#, None);
        chat.tool_started_id("b", "read", r#"{"path":"b.rs"}"#, None);
        // The second read comes back first, which is what a parallel batch does.
        chat.tool_finished_id("b", false, Some("second answer"));
        chat.tool_finished_id("a", true, Some("first failed"));
        let rows: Vec<&ChatLine> = chat
            .lines
            .iter()
            .filter(|line| matches!(line.kind, LineKind::Tool | LineKind::ToolError))
            .collect();
        assert_eq!(rows.len(), 2, "a batch gets one row per call");
        let calls: Vec<&ToolCallRecord> = rows.iter().flat_map(|line| line.tool_calls.iter()).collect();
        let failed = calls.iter().find(|call| call.result.as_deref() == Some("first failed")).expect("the failed call keeps its own row");
        assert!(failed.is_error && !failed.is_running);
        let answered = calls.iter().find(|call| call.result.as_deref() == Some("second answer")).expect("the answered call keeps its own row");
        assert!(!answered.is_error && !answered.is_running);
    }

    #[test]
    fn thinking_that_came_out_of_the_answer_is_also_finished() {
        // <think> in content leaves no duration, but it is not still going.
        let mut v = ChatView::default();
        v.push_user("hi");
        v.on_event(&LoopEvent::TurnDelta("<think>weighing it up</think>Hello!".into()));
        v.on_event(&LoopEvent::Done(DoneReason::Completed));
        let dump: String = v.render(100).iter().map(|(_, t)| strip_ansi(t)).collect::<Vec<_>>().join("\n");
        assert!(dump.contains("Thought"), "{dump}");
        assert!(!dump.contains("Thinking"), "{dump}");
    }

    #[test]
    fn a_rewind_past_the_compaction_mark_counts_the_conversation_again() {
        let mut v = ChatView::default();
        v.push_user("first");
        v.on_event(&LoopEvent::TurnDelta("answer".into()));
        // The compaction summarized what came before this point.
        v.forget_counted_context();
        v.push_user("second");
        v.on_event(&LoopEvent::TurnDelta("another".into()));
        assert!(v.truncate_before_nth_last_user(1), "the first turn is a turn");
        let (user, assistant, _, _) = v.all_content_tokens(&|text| text.len());
        assert!(user + assistant > 0, "the gauge counts nothing after the mark was cut off");
    }

    #[test]
    fn an_answer_that_was_only_a_think_block_draws_no_click_zone() {
        // The line owns no rows at all while a reasoning line already stands: the
        // click map used to index the row after the end of the screen and panic.
        let mut v = ChatView::default();
        v.push_user("q");
        v.on_event(&LoopEvent::ReasoningDelta("the native thoughts".into()));
        v.on_event(&LoopEvent::TurnDelta("<think>the same thought, written out</think>".into()));
        let rows = v.render(100);
        assert!(!rows.is_empty(), "the frame came out empty");
    }

    #[test]
    fn while_it_is_still_thinking_it_says_so() {
        let mut v = ChatView::default();
        v.push_user("hi");
        v.on_event(&LoopEvent::ReasoningDelta("still going".into()));
        let dump: String = v.render(100).iter().map(|(_, t)| strip_ansi(t)).collect::<Vec<_>>().join("\n");
        assert!(dump.contains("Thinking"), "{dump}");
    }

    #[test]
    fn reasoning_deltas_merge_into_one_block() {
        let mut v = ChatView::default();
        for w in ["thinking", " about", " task"] {
            v.on_event(&LoopEvent::ReasoningDelta(w.into()));
        }
        v.on_event(&LoopEvent::TurnDelta("Response".into()));
        v.on_event(&LoopEvent::TurnDelta(" ready".into()));

        let lines = v.render(80);
        let reasoning: Vec<_> = lines.iter().filter(|(k, _)| *k == LineKind::Reasoning).collect();
        assert_eq!(reasoning.len(), 3, "reasoning rendered as boxed container: {reasoning:?}");
        // The answer has begun, so the thought reads as finished.
        assert!(reasoning[0].1.contains("Thought"), "{reasoning:?}");
        assert!(reasoning[1].1.contains("thinking about task"));
        assert!(reasoning[2].1.contains('╰'));
        let assistant: Vec<_> = lines.iter().filter(|(k, _)| *k == LineKind::Assistant).collect();
        assert_eq!(assistant.len(), 1);
        assert!(assistant[0].1.contains("Response ready"));
    }

    #[test]
    fn interleaved_reasoning_keeps_assistant_line() {
        let mut v = ChatView::default();
        v.on_event(&LoopEvent::TurnDelta("Hel".into()));
        v.on_event(&LoopEvent::ReasoningDelta("thinking".into()));
        v.on_event(&LoopEvent::TurnDelta("lo!".into()));
        v.on_event(&LoopEvent::ReasoningDelta(" more".into()));
        v.on_event(&LoopEvent::TurnDelta(" All good".into()));

        let assistant: Vec<_> = v.lines.iter().filter(|l| l.kind == LineKind::Assistant).collect();
        assert_eq!(assistant.len(), 1, "no per-word fragmentation");
        assert_eq!(assistant[0].text, "Hello! All good");
        let reasoning: Vec<_> = v.lines.iter().filter(|l| l.kind == LineKind::Reasoning).collect();
        assert_eq!(reasoning.len(), 1, "reasoning deltas merge into one block");
        assert_eq!(reasoning[0].text, "thinking more");
        // Appends continue after reasoning.
        assert_eq!(v.streaming, Some(0));
        assert_eq!(v.settled_boundary(), 0);
    }

    #[test]
    fn a_path_inside_the_project_is_shown_relative_to_it() {
        // The path was all prefix before.
        let cwd = std::env::current_dir().unwrap().to_string_lossy().to_string();
        assert_eq!(format_cmd(&format!("Read {cwd}/src/main.rs")), "Read src/main.rs");
        assert_eq!(format_cmd(&format!("cat {cwd}")), "cat .");
        assert_eq!(format_cmd("Read /etc/hosts"), "Read /etc/hosts", "paths elsewhere are left alone");
    }

    #[test]
    fn model_intent_stays_inside_the_card_and_never_replaces_action_target_or_size() {
        let mut chat = ChatView::default();
        chat.push_user("add a line");
        chat.on_event(&LoopEvent::ToolStarted {
            id: "e".into(),
            name: "edit_file".into(),
            args_json: r#"{"header":"Add a second println to main","path":"src/main.rs","edits":[{"old_string":"one","new_string":"one\ntwo"}]}"#.into(),
        });
        chat.on_event(&LoopEvent::ToolFinished {
                        name: "test".into(), id: "e".into(), is_error: false, result_len: 1, result: Some("ok".into()) });
        let (settled, live) = chat.render_split(110, ReasoningExpansion::none());
        let dump = settled.iter().chain(live.iter()).map(|(_, t)| strip_ansi(t)).collect::<Vec<_>>().join("\n");
        assert!(dump.contains("Edited  src/main.rs") && dump.contains("requested +2 -1"), "{dump}");
        assert!(!dump.contains("Add a second println to main"), "intent does not replace the compact facts");
        let (settled, live) = chat.render_split(110, ReasoningExpansion::all());
        let dump = settled.iter().chain(live.iter()).map(|(_, t)| strip_ansi(t)).collect::<Vec<_>>().join("\n");
        assert!(dump.contains("Add a second println to main") && dump.contains("src/main.rs"), "{dump}");
        assert!(dump.contains("Requested change · original diff not retained"), "a replay does not invent a real diff: {dump}");
        assert_eq!(dump.chars().filter(|c| *c == '╭').count(), 1, "one coherent card");
    }

    #[test]
    fn an_edit_card_shows_the_diff_instead_of_the_tools_own_echo() {
        // The body used to fall through to the result text — "applied 1 edit(s)" —
        // because only the old `edit_file` name was recognised, so the one row
        // that carries the change showed a sentence about it instead.
        let call = ToolCallRecord {
            id: "e".into(),
            name: "edit".into(),
            args_json: r#"{"path":"src/main.rs","edits":[{"old_string":"one","new_string":"one\ntwo"}]}"#.into(),
            result: Some("applied 1 edit(s) to src/main.rs".into()),
            is_error: false,
            is_running: false,
            added: 1,
            deleted: 0,
            diff: Some("+    two\n".into()),
            elapsed_ms: Some(12),
        };
        let body = render_single_tool_body(&call, &tool_cards::arguments(&call), false, 80)
            .iter()
            .map(|(_, text)| strip_ansi(text))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(body.contains("two"), "the diff is not in the body: {body}");
        assert!(!body.contains("applied 1 edit"), "the tool's echo is the body: {body}");
    }


    #[test]
    fn a_header_that_already_names_the_file_is_not_made_to_repeat_it() {
        let mut chat = ChatView::default();
        chat.push_user("read it");
        chat.on_event(&LoopEvent::ToolStarted {
            id: "r".into(),
            name: "read_file".into(),
            args_json: r#"{"header":"Read main.rs","path":"main.rs"}"#.into(),
        });
        let (settled, live) = chat.render_split(110, ReasoningExpansion::default());
        let dump: String = settled.iter().chain(live.iter()).map(|(_, t)| strip_ansi(t)).collect::<Vec<_>>().join("\n");
        assert!(dump.contains("Reading main.rs"), "{dump}");
        assert!(!dump.contains("main.rs · main.rs"), "said twice:\n{dump}");
    }

    #[test]
    fn a_headed_shell_card_names_the_command() {
        let mut chat = ChatView::default();
        chat.push_user("list files");
        chat.on_event(&LoopEvent::ToolStarted {
            id: "s".into(),
            name: "run_shell".into(),
            args_json: r#"{"header":"List the files in the project","command":"ls -1"}"#.into(),
        });
        let (settled, live) = chat.render_split(110, ReasoningExpansion::default());
        let dump: String = settled.iter().chain(live.iter()).map(|(_, t)| strip_ansi(t)).collect::<Vec<_>>().join("\n");
        assert!(!dump.contains("List the files in the project"), "collapsed rows keep the actual command");
        assert!(dump.contains("ls -1"), "{dump}");
        let (settled, live) = chat.render_split(110, ReasoningExpansion::all());
        let dump = settled.iter().chain(live.iter()).map(|(_, t)| strip_ansi(t)).collect::<Vec<_>>().join("\n");
        assert!(dump.contains("List the files in the project") && dump.contains("$ ls -1"), "{dump}");
    }

    #[test]
    fn listing_the_working_directory_reads_as_a_sentence() {
        // It used to show "Searched search".
        let mut chat = ChatView::default();
        chat.push_user("look around");
        chat.on_event(&LoopEvent::ToolStarted { id: "a".into(), name: "list_dir".into(), args_json: "{}".into() });
        chat.on_event(&LoopEvent::ToolFinished {
                        name: "test".into(), id: "a".into(), is_error: false, result_len: 1, result: Some("x".into()) });
        let (settled, live) = chat.render_split(100, ReasoningExpansion::default());
        let dump: String = settled.iter().chain(live.iter()).map(|(_, t)| strip_ansi(t)).collect::<Vec<_>>().join("\n");
        assert!(dump.contains("Analyzed . · 1 entry"), "the exact directory and its result stay visible: {dump}");
        assert!(!dump.contains("Searched search"), "{dump}");
    }

    #[test]
    fn the_interface_stays_english_in_a_russian_chat() {
        // UI labels stay English even when the model answers in another language.
        let mut chat = ChatView::default();
        chat.push_user("Осмотри проект и расскажи что он делает");
        chat.on_event(&LoopEvent::ReasoningDelta("Сначала посмотрю структуру проекта.".into()));
        chat.on_event(&LoopEvent::TurnDelta("Готово.".into()));
        chat.on_event(&LoopEvent::Done(DoneReason::Completed));
        let (settled, live) = chat.render_split(100, ReasoningExpansion::default());
        let dump: String = settled.iter().chain(live.iter()).map(|(_, t)| strip_ansi(t)).collect::<Vec<_>>().join("\n");
        assert!(dump.contains("Сначала посмотрю структуру проекта"), "the model's reasoning is shown as it wrote it: {dump}");
        assert!(dump.contains("Готово."), "the model's own answer is shown as it wrote it: {dump}");
    }

    #[test]
    fn collapsed_preview_shows_the_models_own_clause() {
        let mut v = ChatView::default();
        v.on_event(&LoopEvent::ReasoningDelta(
            "The file is three lines long. I will read it before changing anything.".into(),
        ));
        let (_, live) = v.render_split(200, false);
        let plain = |t: &String| strip_ansi(t);
        assert!(live.iter().any(|(_, t)| plain(t).contains("The file is three lines long") && (t.contains('›') || t.contains('>'))), "live: {live:?}");
        assert!(!live.iter().any(|(_, t)| plain(t).contains("I will read it before")));

        v.on_event(&LoopEvent::Done(flashagent_core::DoneReason::Completed));
        let (settled, _) = v.render_split(200, false);
        assert!(settled.iter().any(|(_, t)| plain(t).contains("The file is three lines long") && (t.contains('›') || t.contains('>'))));

        // Free-form reasoning shows a clean status, not dumped sentences.
        let mut v2 = ChatView::default();
        v2.on_event(&LoopEvent::ReasoningDelta("freeform thoughts about task".into()));
        let (_, live2) = v2.render_split(100, false);
        // Plain text: while streaming the title shimmers, a colour per letter, when
        // animations are on (a global other tests switch).
        let plain = |t: &String| strip_ansi(t);
        assert!(live2.iter().any(|(_, t)| (plain(t).contains("Thinking") || plain(t).contains("Thought")) && (t.contains('›') || t.contains('>'))));
        v2.on_event(&LoopEvent::Done(flashagent_core::DoneReason::Completed));
        let (settled2, _) = v2.render_split(100, false);
        assert!(settled2.iter().any(|(_, t)| (t.contains("Thought") || t.contains("Thinking")) && (t.contains('›') || t.contains('>'))));
    }

    #[test]
    fn restore_line_color_reapplies_after_embedded_resets() {
        let prefix = "\x1b[38;2;120;120;120m";
        // A bold span ends with a full reset; the colour must come back after it.
        let s = restore_line_color(&format!("{prefix}before\x1b[1mbold\x1b[0mafter"), prefix);
        assert!(s.contains("\x1b[0m\x1b[38;2;120;120;120mafter"));
        // Foreground-only resets (from code spans) too.
        let s2 = restore_line_color("a\x1b[39mb", prefix);
        assert!(s2.ends_with("\x1b[39m\x1b[38;2;120;120;120mb"));
    }

    #[test]
    fn clip_ansi_keeps_sequences_and_width() {
        let s = clip_ansi("ab\x1b[39mcd", 3);
        assert_eq!(s, "ab\x1b[39mc");
        // Cut inside styled text: the sequence is not printed literally.
        assert!(!clip_ansi("\x1b[1mbold text\x1b[0m here", 6).contains("[0m here"));
        assert_eq!(clip_ansi("plain", 10), "plain");
        assert!(clip_ansi("\x1b[1mx\x1b[0m", 0).contains('\x1b'));
    }

    #[test]
    fn reasoning_expansion_modes_last_and_all() {
        let mut v = ChatView::default();
        v.push_user("msg 1");
        v.on_event(&LoopEvent::ReasoningDelta("Thinking Process:\n1. Plan: step 1\ndetails of turn 1".into()));
        v.on_event(&LoopEvent::TurnDelta("answer 1".into()));
        v.on_event(&LoopEvent::Done(flashagent_core::DoneReason::Completed));

        v.push_user("msg 2");
        v.on_event(&LoopEvent::ReasoningDelta("Thinking Process:\n1. Plan: step 2\ndetails of turn 2".into()));
        v.on_event(&LoopEvent::TurnDelta("answer 2".into()));
        v.on_event(&LoopEvent::Done(flashagent_core::DoneReason::Completed));

        let (all, _) = v.render_split(200, ReasoningExpansion::none());
        assert!(all.iter().all(|(_, t)| !t.contains("details of turn 1")));
        assert!(all.iter().all(|(_, t)| !t.contains("details of turn 2")));

        let (all_last, _) = v.render_split(200, ReasoningExpansion::last_only());
        assert!(all_last.iter().all(|(_, t)| !t.contains("details of turn 1")));
        assert!(all_last.iter().any(|(_, t)| t.contains("details of turn 2")));

        let (all_exp, _) = v.render_split(200, ReasoningExpansion::all());
        assert!(all_exp.iter().any(|(_, t)| t.contains("details of turn 1")));
        assert!(all_exp.iter().any(|(_, t)| t.contains("details of turn 2")));
    }

    #[test]
    fn a_thought_is_over_once_the_answer_begins() {
        let mut v = ChatView::default();
        v.push_user("q");
        v.on_event(&LoopEvent::ReasoningDelta("**Formulating Response**
ok".into()));
        v.on_event(&LoopEvent::TurnDelta("
".into()));
        let rows = |v: &ChatView| {
            let (settled, live) = v.render_split(100, ReasoningExpansion::none());
            settled.iter().chain(live.iter()).map(|(_, t)| crate::strip_ansi(t)).collect::<Vec<_>>()
        };
        assert!(rows(&v).iter().any(|t| t.contains("Thinking ")), "a blank delta is not the answer yet");
        v.on_event(&LoopEvent::TurnDelta("The answer".into()));
        let (settled, live) = v.render_split(100, ReasoningExpansion::none());
        let rows: Vec<String> = settled.iter().chain(live.iter()).map(|(_, t)| crate::strip_ansi(t)).collect();
        assert!(rows.iter().any(|t| t.contains("› Thought ")), "{rows:#?}");
        assert!(!rows.iter().any(|t| t.contains("Thinking ")), "{rows:#?}");
    }

    #[test]
    fn a_thoughts_time_stops_when_the_answer_starts_not_when_it_ends() {
        // ~2 s of thinking read "(12s)": the clock ran through the answer.
        let mut v = ChatView::default();
        v.push_user("q");
        v.on_event(&LoopEvent::ReasoningDelta("**Analyzing Request**".into()));
        v.reasoning_start = Some(std::time::Instant::now() - std::time::Duration::from_millis(2_400));
        v.on_event(&LoopEvent::TurnDelta("The answer".into()));
        let thought = v.lines.iter().position(|l| l.kind == LineKind::Reasoning).unwrap();
        assert_eq!(v.lines[thought].reasoning_secs, Some(2));
        v.on_event(&LoopEvent::TurnDelta(" goes on for a while".into()));
        v.on_event(&LoopEvent::ReasoningDelta(" and one more thought".into()));
        v.on_event(&LoopEvent::Done(flashagent_core::DoneReason::Completed));
        assert_eq!(v.lines[thought].reasoning_secs, Some(2), "the end of the answer changed it");
        assert!(v.reasoning_start.is_none(), "the next turn's thought would be timed from here");
        // Rounded, and never "(0s)".
        assert_eq!(thought_secs(Some(std::time::Instant::now() - std::time::Duration::from_millis(800))), 1);
        assert_eq!(thought_secs(Some(std::time::Instant::now() - std::time::Duration::from_millis(2_600))), 3);
    }

    #[test]
    fn a_live_thought_keeps_its_distance_from_the_settled_question() {
        let mut v = ChatView::default();
        v.push_user("first");
        v.on_event(&LoopEvent::TurnDelta("answer".into()));
        v.on_event(&LoopEvent::Done(flashagent_core::DoneReason::Completed));
        v.push_user("second");
        v.on_event(&LoopEvent::ReasoningDelta("**Understanding the Request**
hm".into()));
        // Twice: the second frame reads the settled rows from the cache.
        for _ in 0..2 {
            let (settled, live) = v.render_split(100, ReasoningExpansion::none());
            let rows: Vec<String> = settled.iter().chain(live.iter()).map(|(_, t)| crate::strip_ansi(t)).collect();
            let ask = rows.iter().position(|t| t.contains("second")).unwrap();
            assert!(rows[ask + 1].trim().is_empty(), "no blank row under the question: {rows:#?}");
            assert!(rows[ask + 2].contains("Thinking"), "{rows:#?}");
        }
    }

    #[test]
    fn a_click_opens_one_thought_and_leaves_the_others() {
        let mut v = ChatView::default();
        for n in 1..=2 {
            v.push_user(&format!("msg {n}"));
            v.on_event(&LoopEvent::ReasoningDelta(format!("Thinking Process:\n1. Plan: step {n}\ndetails of turn {n}")));
            v.on_event(&LoopEvent::TurnDelta(format!("answer {n}")));
            v.on_event(&LoopEvent::Done(flashagent_core::DoneReason::Completed));
        }
        let rows = |v: &ChatView| {
            let (settled, live) = v.render_split(200, ReasoningExpansion::none());
            settled.iter().chain(live.iter()).map(|(_, t)| crate::strip_ansi(t)).collect::<Vec<_>>()
        };
        let before = rows(&v);
        let first_thought = before.iter().position(|t| t.contains("› Thought ")).expect("a folded thought");
        // The answer next to it is not a card.
        let answer = before.iter().position(|t| t.contains("answer 1")).unwrap();
        assert!(v.owner_at(answer).is_none(), "an answer answers no click");

        let fold = |v: &mut ChatView, row: usize| -> bool {
            match v.owner_at(row) {
                Some(Click::Fold(i)) => v.toggle_line(i, ReasoningExpansion::none()),
                _ => false,
            }
        };
        assert!(fold(&mut v, first_thought), "the header is a click target");
        let after = rows(&v);
        assert!(after.iter().any(|t| t.contains("details of turn 1")), "{after:#?}");
        assert!(!after.iter().any(|t| t.contains("details of turn 2")), "the other thought opened too");

        // The body of an open block is text to read: a click there folds
        // nothing. Only the header closes it again.
        let body_row = after.iter().position(|t| t.contains("details of turn 1")).unwrap();
        assert!(v.owner_at(body_row).is_none(), "the body answers no click");
        assert!(fold(&mut v, first_thought));
        assert!(!rows(&v).iter().any(|t| t.contains("details of turn 1")));
    }

    #[tokio::test]
    async fn tui_gate_roundtrip() {
        let gate = TuiGate::new();
        let g2 = gate.clone();
        let req = ApprovalRequest {
            tool: "run_shell".into(),
            args_json: "{}".into(),
            category: flashagent_core::Category::Shell,
            diff: None,
        };
        let handle = tokio::spawn(async move { g2.approve(&req).await });
        for _ in 0..100 {
            if gate.pending().is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(gate.pending().is_some());
        gate.respond(Decision::Allow);
        assert_eq!(handle.await.unwrap(), Decision::Allow);
        assert!(gate.pending().is_none());
    }

    #[test]
    fn extract_thinking_from_text_parses_tags_and_steps() {
        let (think, ans) = extract_thinking_from_text("<think>internal plan</think>\nActual response");
        assert_eq!(think.as_deref(), Some("internal plan"));
        assert_eq!(ans, "Actual response");

        let (think2, ans2) = extract_thinking_from_text("<think>streaming in progress");
        assert_eq!(think2.as_deref(), Some("streaming in progress"));
        assert_eq!(ans2, "");

        let text_with_steps = "Thinking Process:\n\
                               1. Analyze the Request: foo\n\
                               2. Determine the Goal: bar\n\n\
                               Hello, user!";
        let (think3, ans3) = extract_thinking_from_text(text_with_steps);
        assert!(think3.is_some());
        assert!(think3.unwrap().contains("Determine the Goal"));
        assert_eq!(ans3, "Hello, user!");

        let (think4, ans4) = extract_thinking_from_text("Just a normal answer");
        assert!(think4.is_none());
        assert_eq!(ans4, "Just a normal answer");
    }

    #[test]
    fn bold_stage_titles_with_no_lead_in_are_still_recognized_as_thinking() {
        // What this project's prompt asks a model without a reasoning channel to
        // write: bold stage titles with paragraphs, no lead-in. It used to print in
        // full as the answer.
        let text = "**Understanding the Request**\n\
                     The user wants me to explore the project structure. I must plan, \
                     execute, and verify without user input.\n\n\
                     **Analyzing the Task**\n\
                     To look around the project, I need to start by listing the contents \
                     of the current directory.\n\n\
                     **Planning Implementation**\n\
                     1. List the contents of the current directory.\n\
                     2. Update the plan to reflect the initial exploration step.\n\n\
                     **Formulating Response**\n\
                     I will start by listing the files in the current directory.";
        let (think, ans) = extract_thinking_from_text(text);
        let think = think.expect("four progressing stage titles must be recognized as thinking");
        assert!(think.contains("Understanding the Request"), "{think}");
        assert!(think.contains("Formulating Response"), "{think}");
        assert_eq!(ans, "", "nothing followed the last stage yet, so there is no answer to show");
    }

    #[test]
    fn a_bold_stage_title_followed_by_the_real_answer_splits_at_the_answer() {
        let text = "**Understanding the Request**\n\
                     The user wants the tests fixed.\n\n\
                     **Formulating Response**\n\
                     Planning the fix.\n\n\
                     Done — the failing test now passes.";
        let (think, ans) = extract_thinking_from_text(text);
        let think = think.expect("two stage titles must be recognized as thinking");
        assert!(!think.contains("Done"), "{think}");
        assert_eq!(ans, "Done — the failing test now passes.");
    }

    #[test]
    fn a_real_answer_that_opens_with_its_own_heading_is_not_swallowed() {
        // A single heading is not a stage progression.
        let (think, ans) = extract_thinking_from_text("**Summary**\nHere is what changed.");
        assert!(think.is_none(), "a lone heading must not be read as thinking");
        assert_eq!(ans, "**Summary**\nHere is what changed.");

        // Two headings outside the stage vocabulary: still a real answer.
        let (think2, ans2) = extract_thinking_from_text(
            "**Summary**\nHere is what changed.\n\n**Next Steps**\nRun the tests.",
        );
        assert!(think2.is_none(), "headings outside the stage vocabulary must not be read as thinking");
        assert_eq!(ans2, "**Summary**\nHere is what changed.\n\n**Next Steps**\nRun the tests.");
    }

    #[test]
    fn duplicate_reasoning_in_assistant_text_is_deduplicated() {
        let mut v = ChatView::default();
        v.push_user("do something");
        v.on_event(&LoopEvent::ReasoningDelta("1. Analyze the Request: goal".into()));
        // The model repeats its thinking in the content too.
        v.on_event(&LoopEvent::TurnDelta(
            "Thinking Process:\n1. Analyze the Request: duplicate\n2. Determine the Goal: duplicate\n\nReal Answer".into(),
        ));
        v.on_event(&LoopEvent::Done(flashagent_core::DoneReason::Completed));

        let (settled, _) = v.render_split(200, ReasoningExpansion::none());
        let thinking_lines: Vec<_> = settled.iter().filter(|(k, _)| *k == LineKind::Reasoning).collect();
        assert_eq!(thinking_lines.len(), 1);
        assert!(!settled.iter().any(|(_, t)| t.contains("duplicate")));
        assert!(settled.iter().any(|(k, t)| *k == LineKind::Assistant && t.contains("Real Answer")));
    }

    #[test]
    fn text_only_thinking_is_rendered_as_collapsible_reasoning() {
        let mut v = ChatView::default();
        v.push_user("question");
        // No native reasoning: thinking arrives in the content.
        v.on_event(&LoopEvent::TurnDelta(
            "Thinking Process:\n1. Analyze the Request: text model\n\nFinal direct answer".into(),
        ));
        v.on_event(&LoopEvent::Done(flashagent_core::DoneReason::Completed));

        let (settled, _) = v.render_split(200, ReasoningExpansion::none());
        assert!(settled.iter().any(|(k, t)| *k == LineKind::Reasoning && strip_ansi(t).contains("Thinking") && (t.contains('›') || t.contains('>'))), "{settled:?}");
        assert!(settled.iter().any(|(k, t)| *k == LineKind::Assistant && t.contains("Final direct answer")));
    }

    #[test]
    fn update_or_push_turn_system_retains_per_turn_recaps() {
        let mut v = ChatView::default();
        v.push_user("Turn 1 user query");
        v.push_line(LineKind::Assistant, "Turn 1 assistant answer");
        v.update_or_push_turn_system("recap:", "recap: Turn 1 recap");

        assert_eq!(v.lines.len(), 3);
        assert_eq!(v.lines[2].text, "recap: Turn 1 recap");

        v.push_user("Turn 2 user query");
        v.push_line(LineKind::Assistant, "Turn 2 assistant answer");
        v.update_or_push_turn_system("recap:", "recap: Turn 2 recap");

        // Turn 1's recap is kept and turn 2's appended.
        assert_eq!(v.lines.len(), 6);
        assert_eq!(v.lines[2].text, "recap: Turn 1 recap");
        assert_eq!(v.lines[5].text, "recap: Turn 2 recap");

        v.update_or_push_turn_system("recap:", "recap: Turn 2 updated recap");
        assert_eq!(v.lines.len(), 6);
        assert_eq!(v.lines[2].text, "recap: Turn 1 recap");
        assert_eq!(v.lines[5].text, "recap: Turn 2 updated recap");
    }

    #[test]
    fn update_welcome_card_replaces_card_and_preserves_notices() {
        let mut v = ChatView::default();
        v.update_welcome_card(crate::welcome::WelcomeRender {
            lines: vec![(LineKind::System, "banner-v1".to_string())],
            zones: Vec::new(),
        });
        v.push_line(LineKind::System, "[Verbose mode: last]");
        assert!(!v.has_user_message());

        let new_card = crate::welcome::WelcomeRender {
            lines: vec![(LineKind::System, "banner-v2".to_string())],
            zones: Vec::new(),
        };
        v.update_welcome_card(new_card);

        assert!(v.lines.iter().any(|l| l.text.contains("banner-v2")));
        assert!(!v.lines.iter().any(|l| l.text.contains("banner-v1")));
        // A later notice is preserved.
        assert_eq!(v.lines.last().unwrap().text, "[Verbose mode: last]");

        v.push_user("hello");
        assert!(v.has_user_message());
        assert_eq!(v.card_len, 0);
        assert!(v.welcome_zones.is_empty());
        v.update_welcome_card(crate::welcome::WelcomeRender {
            lines: vec![(LineKind::System, "banner-v3".to_string())],
            zones: Vec::new(),
        });
        assert!(!v.lines.iter().any(|l| l.text.contains("banner-")));
        assert!(v.lines.iter().any(|l| l.text == "[Verbose mode: last]"));
        assert_eq!(v.lines.last().unwrap().text, "hello");
    }

    #[test]
    fn welcome_card_normalizes_cwd_with_slash() {
        let card = welcome_card(&WelcomeCard {
            model: "test-model",
            cwd: "~FlashAgent",
            memory_docs: 1,
            thinking: Some("high"),
            context_window: Some("128k"),
            width: 80,
            ..Default::default()
        });
        let joined = card.lines.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>().join("\n");
        assert!(joined.contains("~/FlashAgent"), "welcome card must contain '~/FlashAgent', got: {joined}");
    }

    #[test]
    fn expanded_reasoning_borders_have_matching_width() {
        let mut v = ChatView::default();
        v.lines.push(ChatLine::new(LineKind::Reasoning, "Analyzing the request and formulating a thorough step-by-step resolution."));
        let (settled, live) = v.render_split(80, ReasoningExpansion { all: true, last: true });
        let all: Vec<_> = settled.iter().cloned().chain(live).collect();
        assert!(all.len() >= 3);
        let top_line = &all[0].1;
        let bot_line = &all[all.len() - 1].1;
        let top_vis = visible_width(top_line);
        let bot_vis = visible_width(bot_line);
        assert_eq!(top_vis, bot_vis, "top and bottom borders must have identical visible width: top={top_vis}, bot={bot_vis}");
        for line in &all[1..all.len() - 1] {
            let vis = visible_width(&line.1);
            assert!(vis <= top_vis, "content line {vis} must not exceed box width {top_vis}");
        }
    }


    #[test]
    fn compact_facts_remain_true_when_the_model_supplies_an_intent_header() {
        let mut v = ChatView::default();
        let args = r#"{"header":"Add the missing null check to parser.rs","path":"src/parser.rs","edits":[]}"#;
        v.on_event(&LoopEvent::ToolStarted {
            id: "1".into(),
            name: "edit_file".into(),
            args_json: args.into(),
        });
        let collapsed = |v: &ChatView| -> String {
            let (settled, live) = v.render_split(120, ReasoningExpansion::none());
            settled.iter().chain(live.iter()).map(|(_, t)| strip_ansi(t)).collect::<Vec<_>>().join("\n")
        };
        let running = collapsed(&v);
        assert!(running.contains("Editing src/parser.rs"), "{running}");
        assert!(!running.contains("Add the missing null check"), "the model's intent stays in the body");
        v.on_event(&LoopEvent::ToolFinished {
                        name: "test".into(),
            id: "1".into(),
            is_error: true,
            result_len: 5,
            result: Some("error: no such file".into()),
        });
        let failed = collapsed(&v);
        assert!(failed.contains("× Failed to edit src/parser.rs · no such file"), "{failed}");
        let opened = v.render(120).iter().map(|(_, t)| strip_ansi(t)).collect::<Vec<_>>().join("\n");
        assert!(opened.contains("Add the missing null check to parser.rs"), "intent is still retained: {opened}");
    }

    /// A child that finished, as the app hears about it.
    fn finished(answer: &str) -> flashagent_core::SubagentFinished {
        flashagent_core::SubagentFinished {
            id: "sub1".into(),
            role: "researcher".into(),
            answer: answer.into(),
            done: DoneReason::Completed,
            usage: flashagent_core::ChildUsage { steps: 4, prompt_tokens: 9_000, completion_tokens: 3_500, cached_tokens: 0 },
        }
    }

    #[test]
    fn a_subagent_answer_reaches_the_transcript_as_a_folded_card() {
        let mut v = ChatView::default();
        v.push_subagent_answer(&finished("The retry loop drops the last error.\nIt lives in loop_.rs, not in the client."), "researcher", 7);
        let line = v.lines.last().expect("the answer is a line of the transcript");
        assert_eq!(line.kind, LineKind::Tool, "a report is work, not a message from the user");
        assert_eq!(line.tool_name.as_deref(), Some("subagent_answer"));
        assert_eq!(line.details.as_deref(), Some("The retry loop drops the last error.\nIt lives in loop_.rs, not in the client."));

        // Folded: what it found, and what it cost, without the report itself.
        let folded = {
            let (settled, live) = v.render_split(100, ReasoningExpansion::default());
            strip_ansi(&settled.iter().chain(live.iter()).map(|(_, t)| t.as_str()).collect::<Vec<_>>().join("\n"))
        };
        assert!(folded.contains("researcher sub1 answered \u{b7} 4 steps \u{b7} 12.5k tokens \u{b7} 7s"), "{folded}");
        assert!(folded.contains("The retry loop drops the last error."), "{folded}");
        assert!(!folded.contains("loop_.rs"), "the report stays folded: {folded}");

        // Opened, the whole report is there.
        let opened = strip_ansi(&v.render(100).iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>().join("\n"));
        assert!(opened.contains("It lives in loop_.rs, not in the client."), "{opened}");
    }

    #[test]
    fn the_answer_card_folds_and_unfolds_on_a_click() {
        let mut v = ChatView::default();
        v.push_subagent_answer(&finished("Found it in the retry loop.\nSecond line."), "researcher", 3);
        let row = 0;
        let frame = |v: &ChatView| -> String {
            let (settled, live) = v.render_split(100, ReasoningExpansion::default());
            settled.iter().chain(live.iter()).map(|(_, t)| strip_ansi(t)).collect::<Vec<_>>().join("\n")
        };
        assert!(!frame(&v).contains("Second line."), "folded to begin with");

        // The header of the card is the whole control; the body of the open
        // card answers no click.
        let Some(Click::Fold(i)) = v.owner_at(row) else { panic!("the folded card's header is a click target") };
        assert!(v.toggle_line(i, ReasoningExpansion::default()), "the folded card opens");
        let opened = frame(&v);
        assert!(opened.contains("Found it in the retry loop."), "{opened}");
        assert!(opened.contains("Second line."), "{opened}");

        let body = opened.lines().position(|t| t.contains("Second line.")).expect("the body is on screen");
        assert!(v.owner_at(body).is_none(), "the body of an open card answers no click");
        assert!(v.toggle_line(i, ReasoningExpansion::default()), "the opened card folds again");
        assert!(!frame(&v).contains("Second line."), "the click closed it again");
    }

    #[test]
    fn a_call_without_a_header_keeps_the_built_in_line() {
        let mut v = ChatView::default();
        v.on_event(&LoopEvent::ToolStarted {
            id: "1".into(),
            name: "run_shell".into(),
            args_json: r#"{"command":"cargo test"}"#.into(),
        });
        let (settled, live) = v.render_split(120, ReasoningExpansion::none());
        let line = strip_ansi(&settled.iter().chain(live.iter()).next().unwrap().1);
        assert!(line.contains("Running"), "{line}");
        assert!(line.contains("cargo test"), "{line}");
    }

    #[test]
    fn a_line_built_from_facts_drops_whole_facts_when_narrow() {
        let parts = vec![
            ("gemma-4-e2b".to_string(), "\x1b[31mgemma-4-e2b\x1b[0m".to_string()),
            ("auto".to_string(), "\x1b[32mauto\x1b[0m".to_string()),
            ("64k".to_string(), "\x1b[33m64k\x1b[0m".to_string()),
        ];
        let sep = " · ";

        let wide = strip_ansi(&fit_parts(&parts, sep, 40));
        assert_eq!(wide, "gemma-4-e2b · auto · 64k");

        // The third part is dropped whole, not cut.
        let narrow = strip_ansi(&fit_parts(&parts, sep, 20));
        assert_eq!(narrow, "gemma-4-e2b · auto");

        // Colour codes do not count as width.
        assert!(visible_width(&fit_parts(&parts, sep, 20)) <= 20);

        // Nothing fits: empty rather than broken.
        assert_eq!(fit_parts(&parts, sep, 3), "");
    }

    #[test]
    fn the_welcome_card_leaves_room_for_the_composer_at_any_size() {
        // A card taller than the space left pushes its own top off the screen.
        for width in [30usize, 44, 60, 80, 98, 120, 200] {
            for height in [8usize, 10, 12, 14, 16, 18, 21, 24, 30, 50] {
                let card = welcome_card(&WelcomeCard {
                    model: "gemma-4-e2b-it-qat@q4_k_xl",
                    cwd: "/home/someone/projects/flashagent",
                    thinking: Some("auto [off, on]"),
                    context_window: Some("64k ctx"),
                    width,
                    height,
                    ..Default::default()
                });
                let room = height.saturating_sub(7);
                assert!(
                    card.lines.len() <= room,
                    "at {width}x{height} the card took {} of the {room} rows it had",
                    card.lines.len()
                );
                for (_, line) in &card.lines {
                    assert!(
                        visible_width(line) <= width,
                        "at {width}x{height} a card line came out {} wide",
                        visible_width(line)
                    );
                }
            }
        }
    }

    #[test]
    fn a_taller_window_gets_at_least_as_much_of_the_card() {
        // Growing the window must never take something away.
        let card_at = |height: usize| {
            welcome_card(&WelcomeCard {
                model: "m",
                cwd: "~/work",
                width: 100,
                height,
                ..Default::default()
            })
            .lines
            .len()
        };
        for height in 9..40 {
            assert!(
                card_at(height) <= card_at(height + 1),
                "the card shrank when the window grew, at {height} rows"
            );
        }
    }

    #[test]
    fn the_welcome_card_never_overflows_a_narrow_terminal() {
        for width in [30usize, 36, 46, 56, 80, 120] {
            let card = welcome_card(&WelcomeCard {
                model: "gemma-4-e2b-it-qat@q4_k_xl",
                cwd: "/home/someone/projects/flashagent",
                thinking: Some("auto [off, on]"),
                context_window: Some("64k ctx"),
                width,
                mood: MascotMood::Happy,
                ..Default::default()
            });
            for (_, line) in &card.lines {
                assert!(
                    visible_width(line) <= width,
                    "{width} cols: row is {} wide: {:?}",
                    visible_width(line),
                    strip_ansi(line)
                );
            }
        }
    }

    #[test]
    fn mascot_lines_are_a_fixed_width_grid() {
        for mood in [MascotMood::Checking, MascotMood::Happy, MascotMood::Offline] {
            for tick in [0usize, 19, 46, 47, 60] {
                for line in &mascot_swift_lines_mood(tick, mood) {
                    assert_eq!(
                        visible_width(line),
                        16,
                        "every mascot row is 16 columns so the rows stay aligned: {line}"
                    );
                }
            }
        }
    }

    #[test]
    fn mascot_blinks() {
        let open = mascot_swift_lines_mood(0, MascotMood::Happy);
        let blink = mascot_swift_lines_mood(46, MascotMood::Happy);
        // Row 2 carries the eyes (pixel rows 4-5).
        assert!(open[2].contains("255;255;255"), "open eyes are white: {}", open[2]);
        assert!(!blink[2].contains("255;255;255"), "shut eyes show no white: {}", blink[2]);

        // The crown highlight breathes smoothly across the cycle while keeping width stable.
        let still = mascot_swift_lines_mood(0, MascotMood::Happy);
        let later = mascot_swift_lines_mood(18, MascotMood::Happy);
        assert_ne!(still[0], later[0], "the crown highlight breathes");
        assert_eq!(visible_width(&still[0]), visible_width(&later[0]));
    }

    #[test]
    fn mascot_face_reports_the_server_state() {
        let happy = mascot_swift_lines_mood(0, MascotMood::Happy);
        let offline = mascot_swift_lines_mood(0, MascotMood::Offline);
        let checking = mascot_swift_lines_mood(0, MascotMood::Checking);
        assert!(happy != offline && happy != checking && checking != offline);
        // Offline must not use the healthy body colour.
        assert!(!offline.concat().contains("138;180;248"), "offline must not use the healthy blue");
        assert!(happy.concat().contains("138;180;248"));
    }

    #[test]
    fn mascot_repaints_only_when_it_changed() {
        // Blinks + smooth crown breathing pulse stay well below redrawing every tick.
        let repaints = (0..100).filter(|t| mascot_needs_repaint(*t)).count();
        assert!(repaints >= 2, "the mascot must blink and breathe: {repaints}");
        assert!(repaints <= 35, "too many card rebuilds: {repaints}");
        assert!(mascot_needs_repaint(46), "the blink must trigger a repaint");
    }
    #[test]
    fn test_render_markdown_tables_headings_and_lists() {
        let md_input = "## Stack\n\n\
                        | Layer | Decision |\n\
                        |---|---|\n\
                        | Core | Rust |\n\
                        | UI | wgpu |\n\n\
                        ## Architecture\n\
                        - First item\n\
                        - Second item with **bold** text";

        let rendered = render_markdown_text(md_input, 80);
        let joined = rendered.join("\n");

        assert!(!joined.contains("## Stack"));
        assert!(joined.contains("◊ Stack"));
        assert!(joined.contains("◊ Architecture"));

        assert!(joined.contains('╭'));
        assert!(joined.contains('├'));
        assert!(joined.contains('╰'));
        assert!(joined.contains("Layer"));
        assert!(joined.contains("Decision"));
        assert!(joined.contains("Core"));
        assert!(joined.contains("Rust"));

        assert!(joined.contains('•'));
        assert!(joined.contains("First item"));
        assert!(joined.contains("Second item"));
    }

    #[test]
    fn test_render_markdown_table_exact_border_alignment() {
        let md_input = "| Crate | Responsibility |\n\
                        |---|---|\n\
                        | core | Agent loop, modes, permissions, subagents, memory |\n\
                        | llm | Trait `LlmBackend`, adapters (OpenAI-compatible), multiparser |\n\
                        | tools | 9 builtin tools, MCP client, registry |\n\
                        | data | SQLite + FTS5, sessions, migrations |\n\
                        | app | Main binary |";

        let rendered = render_markdown_text(md_input, 100);
        assert!(!rendered.is_empty());

        // Every border and content row has the same visible width.
        let widths: Vec<usize> = rendered.iter().map(|l| visible_width(l)).collect();
        let expected_w = widths[0];
        for (idx, &w) in widths.iter().enumerate() {
            assert_eq!(
                w, expected_w,
                "Table line {idx} width ({w}) does not match expected width ({expected_w}):\n{}",
                rendered[idx]
            );
        }
    }

    #[test]
    fn test_render_markdown_code_block_exact_border_alignment() {
        let md_input = "```rust\nfn main() {\n    println!(\"Hello, world!\");\n}\n```";
        let width = 80;
        let rendered = render_markdown_text(md_input, width);
        assert_eq!(rendered.len(), 5); // top, 3 code lines, bottom

        for (idx, line) in rendered.iter().enumerate() {
            let vis_w = visible_width(line);
            assert_eq!(
                vis_w, width,
                "Code block line {idx} width ({vis_w}) does not match expected width ({width}):\n{line}"
            );
            let clean = strip_ansi(line);
            assert!(clean.ends_with('╮') || clean.ends_with('╯') || clean.ends_with('│'));
        }
    }

    #[test]
    fn test_render_markdown_advanced_lists_multiline_and_tasks() {
        let md_input = r#"- [x] Task 1 completed
- [ ] Task 2 in progress
1. **Core system**:
   Full implementation of agent loop and memory.
2. **LLM module**:
   Streaming and prefix caching support.
- Level 1
  - Level 2
1) Alternative numbering"#;

        let rendered = render_markdown_text(md_input, 80);
        let joined = rendered.join("\n");

        assert!(joined.contains('■'));
        assert!(joined.contains('□'));

        assert!(joined.contains('•'));
        assert!(joined.contains('◦'));

        assert!(joined.contains("Full implementation of agent loop"));

        assert!(joined.contains("1)"));
    }

    #[test]
    fn test_chat_view_last_assistant_text_multi_line() {
        let mut chat = ChatView::default();
        assert_eq!(chat.last_assistant_text(), None);

        chat.push_user("Hello");
        chat.push_line(LineKind::Assistant, "Line 1 of answer");
        chat.push_line(LineKind::Assistant, "Line 2 of answer");
        assert_eq!(chat.last_assistant_text(), Some("Line 1 of answer\nLine 2 of answer".into()));

        chat.push_user("Followup question");
        chat.push_line(LineKind::Assistant, "Followup answer");
        assert_eq!(chat.last_assistant_text(), Some("Followup answer".into()));
    }

    #[test]
    fn a_long_thought_opens_to_a_preview_with_a_cut_that_answers() {
        let mut v = ChatView::default();
        v.push_user("hi");
        let long_thought = vec!["строка размышления о мире и его устройстве"; 40].join("\n");
        v.push_line(LineKind::Reasoning, long_thought);
        v.push_line(LineKind::Assistant, "the answer");

        let rows = |v: &ChatView| -> Vec<String> {
            let (settled, live) = v.render_split(100, ReasoningExpansion::none());
            settled.iter().chain(live.iter()).map(|(_, t)| strip_ansi(t)).collect()
        };
        // Folded first; the header opens the preview.
        let folded = rows(&v);
        let header = folded.iter().position(|t| t.contains("› Thought ")).expect("the thought is folded");
        let Some(Click::Fold(i)) = v.owner_at(header) else { panic!("the header answers") };
        assert!(v.toggle_line(i, ReasoningExpansion::none()));

        let opened = rows(&v);
        let cut = opened.iter().position(|t| t.contains("more lines")).expect("the preview is cut");
        let shown_body = cut - header - 1;
        assert_eq!(shown_body, BLOCK_PREVIEW_ROWS, "the preview shows its share, not the hundreds");
        // The cut opens the block the rest of the way; body rows answer nothing.
        assert!(matches!(v.owner_at(cut), Some(Click::Expand(_))), "the cut is a click target");
        assert!(v.owner_at(cut - 1).is_none(), "the body answers no click");
        assert!(v.show_full(i));
        let full = rows(&v);
        assert!(!full.iter().any(|t| t.contains("more lines")), "the whole block is on screen");
        assert!(full.iter().any(|t| t.contains("строка размышления")), "{full:?}");

        // Folding again forgets the shown-everything: a fresh open is a glance.
        assert!(v.toggle_line(i, ReasoningExpansion::none()));
        assert!(v.toggle_line(i, ReasoningExpansion::none()));
        assert!(rows(&v).iter().any(|t| t.contains("more lines")), "a fresh open is a preview again");
    }

    #[test]
    fn a_keyboard_expanded_thought_can_show_the_rest_of_its_preview() {
        let mut chat = ChatView::default();
        chat.push_user("hi");
        chat.push_line(LineKind::Reasoning, vec!["a long thought"; 40].join("\n"));
        chat.push_line(LineKind::Assistant, "the answer");
        let (settled, live) = chat.render_split(100, ReasoningExpansion { all: true, last: false });
        let cut = settled.iter().chain(live.iter()).position(|(_, row)| strip_ansi(row).contains("more lines")).unwrap();
        let Some(Click::Expand(index)) = chat.owner_at(cut) else { panic!("the preview has a click target") };
        assert_eq!(chat.lines[index].is_expanded, None, "keyboard expansion has no per-line override");
        assert!(chat.show_full(index));
        let (settled, live) = chat.render_split(100, ReasoningExpansion::none());
        assert!(!settled.iter().chain(live.iter()).any(|(_, row)| strip_ansi(row).contains("more lines")));
        assert!(chat.toggle_line(index, ReasoningExpansion::none()));
        assert!(!chat.show_full(index), "an explicitly folded block stays folded");
    }

    #[test]
    fn a_thought_row_has_an_owner_and_an_answer_row_does_not() {
        // The hover marks the rows a click would reach (the thought, the tool
        // call) and leaves the answer beside them alone.
        let mut chat = ChatView::default();
        chat.push_user("hi");
        chat.push_line(LineKind::Reasoning, "the thought the model had");
        chat.push_line(LineKind::Assistant, "the answer");
        let _ = chat.render_split(100, ReasoningExpansion { all: false, last: false });
        let thought_row = chat.render(100).iter().position(|(k, _)| *k == LineKind::Reasoning).expect("the thought is rendered");
        assert!(chat.owner_at(thought_row).is_some(), "the thought answers a click");
        let answer_row = chat
            .render(100)
            .iter()
            .rposition(|(k, _)| *k == LineKind::Assistant)
            .expect("the answer is rendered");
        assert!(chat.owner_at(answer_row).is_none(), "the answer is not a fold");
    }

    #[test]
    fn test_chat_view_truncate_to_last_user() {
        let mut chat = ChatView::default();
        assert!(!chat.truncate_to_last_user());

        chat.push_system("Welcome to FlashAgent");
        chat.push_user("Turn 1 Question");
        chat.push_line(LineKind::Assistant, "Turn 1 Answer");
        chat.push_system("  recap: Answered turn 1");

        chat.push_user("Turn 2 Question");
        chat.push_line(LineKind::Reasoning, "Thinking about turn 2...");
        chat.push_line(LineKind::Assistant, "Turn 2 Answer");
        chat.push_system("  recap: Answered turn 2");

        assert!(chat.truncate_to_last_user());
        assert_eq!(chat.lines.last().map(|l| (l.kind, l.text.as_str())), Some((LineKind::User, "Turn 2 Question")));
        assert_eq!(chat.lines.len(), 5); // Welcome, Turn 1 Q, Turn 1 A, Recap 1, Turn 2 Q

        assert!(chat.truncate_to_last_user());
        assert_eq!(chat.lines.last().map(|l| (l.kind, l.text.as_str())), Some((LineKind::User, "Turn 2 Question")));
    }

    #[test]
    fn test_expanded_tools_render_split() {
        let mut chat = ChatView::default();
        chat.push_user("Run checks");
        chat.on_event(&LoopEvent::ToolStarted {
            id: "t1".into(),
            name: "run_shell".into(),
            args_json: r#"{"command":"cargo check"}"#.into(),
        });
        chat.on_event(&LoopEvent::ToolFinished {
                        name: "test".into(),
            id: "t1".into(),
            is_error: false,
            result_len: 20,
            result: Some("Finished dev profile".into()),
        });
        chat.on_event(&LoopEvent::ToolStarted {
            id: "t2".into(),
            name: "read_file".into(),
            args_json: r#"{"path":"src/main.rs"}"#.into(),
        });
        chat.on_event(&LoopEvent::ToolFinished {
                        name: "test".into(),
            id: "t2".into(),
            is_error: false,
            result_len: 25,
            result: Some("fn main() {\n    println!(\"hello\");\n}".into()),
        });
        chat.on_event(&LoopEvent::ToolStarted {
            id: "t3".into(),
            name: "list_dir".into(),
            args_json: r#"{"path":".audit"}"#.into(),
        });
        chat.on_event(&LoopEvent::ToolFinished {
                        name: "test".into(),
            id: "t3".into(),
            is_error: false,
            result_len: 30,
            result: Some("2026-09-07-a0-skeleton.md\n2026-09-08-a1-data.md".into()),
        });

        let (settled_collapsed, live_collapsed) = chat.render_split(100, false);
        let all_collapsed: Vec<_> = settled_collapsed.iter().cloned().chain(live_collapsed).collect();
        let collapsed_text = all_collapsed.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>().join("\n");
        assert!(collapsed_text.contains("Ran") && collapsed_text.contains("cargo check"));
        assert!(collapsed_text.contains("Explored") || collapsed_text.contains("Read"));

        let (settled_expanded, live_expanded) = chat.render_split(100, true);
        let all_expanded: Vec<_> = settled_expanded.iter().cloned().chain(live_expanded).collect();
        let expanded_text = all_expanded.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>().join("\n");
        let plain_expanded = strip_ansi(&expanded_text);

        assert!(plain_expanded.contains("$ cargo check"));
        assert!(plain_expanded.contains("Finished dev profile"));

        assert!(plain_expanded.contains("Read") && plain_expanded.contains("src/main.rs"));
        assert!(expanded_text.contains("\x1b[48;2;38;36;33m"), "Read view must have soft blue background");

        assert!(plain_expanded.contains("list_dir · .audit"));
        assert!(plain_expanded.contains("2026-09-07-a0-skeleton.md"));
    }

    fn tool_rows(chat: &ChatView, width: usize, expansion: ReasoningExpansion) -> Vec<String> {
        let (settled, live) = chat.render_split(width, expansion);
        settled.iter().chain(live.iter()).map(|(_, row)| strip_ansi(row)).collect()
    }

    #[test]
    fn opening_a_search_once_shows_all_the_results_even_at_phone_width() {
        let output = (1..=5).map(|n| format!(
            "{n}. Guide {n}\nhttps://example.org/guide/{n}/a-long-section-name\n{}end-{n}\n\n",
            "A paragraph about the guide. ".repeat(6)
        )).collect::<String>();
        for (name, args) in [
            ("web", r#"{"action":" SEARCH ","q":"guide"}"#),
            ("web_search", r#"{"query":"guide"}"#),
        ] {
            let mut chat = ChatView::default();
            chat.tool_started(name, args, None);
            chat.tool_finished(false, Some(&output));
            let folded = tool_rows(&chat, 96, ReasoningExpansion::none());
            let row = folded.iter().position(|line| line.contains("5 results")).unwrap();
            let Some(Click::Fold(i)) = chat.owner_at(row) else { panic!("search must open") };
            for width in [96, 44, 24] {
                assert!(chat.toggle_line(i, false));
                let rows = tool_rows(&chat, width, ReasoningExpansion::none());
                assert!(rows.len() > BLOCK_PREVIEW_ROWS);
                assert!(!(0..rows.len()).any(|r| matches!(chat.owner_at(r), Some(Click::Expand(_)))));
                let compact = |s: &str| s.chars().filter(|c| !c.is_whitespace() && *c != '│').collect::<String>();
                assert!(compact(&rows.join("")).contains(&compact(&output)), "{name}, width {width}");
                assert_eq!(chat.tool_copy_text(i).as_deref(), Some(output.as_str()));
                assert!(chat.close_tool_card(i));
            }
        }

        let mut page = ChatView::default();
        page.tool_started("web", r#"{"action":"fetch","url":"https://example.org/"}"#, None);
        page.tool_finished(false, Some(&output));
        assert!(tool_rows(&page, 96, ReasoningExpansion::all()).iter().any(|row| row.contains("click to show all")));
    }

    #[test]
    fn full_tool_expansion_keeps_every_retained_shell_line_past_the_old_fifteen_line_cap() {
        let mut chat = ChatView::default();
        chat.push_user("check it");
        chat.tool_started("run_shell", r#"{"command":"cargo test"}"#, None);
        let output = format!("exit code: 0\noutput:\n{}", (1..=45).map(|i| format!("retained shell line {i}")).collect::<Vec<_>>().join("\n"));
        chat.tool_finished(false, Some(&output));
        let folded = tool_rows(&chat, 100, ReasoningExpansion::none());
        let header = folded.iter().position(|row| row.contains("Ran     cargo test")).unwrap();
        let Some(Click::Fold(i)) = chat.owner_at(header) else { panic!("the entire folded row opens its call") };
        assert!(chat.toggle_line(i, ReasoningExpansion::none()));
        let preview = tool_rows(&chat, 100, ReasoningExpansion::none());
        let cut = preview.iter().position(|row| row.contains("click to show all")).unwrap();
        assert_eq!(chat.owner_at(cut), Some(Click::Expand(i)));
        assert!(chat.owner_at(cut - 1).is_none(), "body text is not a fold");
        assert_eq!(preview.iter().filter(|row| row.starts_with('╭')).count(), 1);
        assert_eq!(preview.iter().filter(|row| row.starts_with('╰')).count(), 1);
        assert!(!preview.iter().any(|row| row.contains("retained shell line 45")));
        assert!(chat.show_full(i));
        let full = tool_rows(&chat, 100, ReasoningExpansion::none());
        for n in 1..=45 {
            assert!(full.iter().any(|row| row.contains(&format!("retained shell line {n}"))), "line {n} did not survive full expansion");
        }
        assert!(!full.iter().any(|row| row.contains("click to show all")));
        assert_eq!(chat.tool_copy_text(i).as_deref(), Some(output.as_str()), "copy is raw retained data, not the preview");
        let close = full.iter().enumerate().find_map(|(row, text)| {
            (0..visible_width(text)).find_map(|col| {
                let zone = chat.tool_action_zone_at(row, col)?;
                (zone.action == ToolAction::Close(i)).then_some(zone)
            })
        }).unwrap();
        assert_eq!(chat.tool_action_at(close.row, close.from), Some(ToolAction::Close(i)));
        assert!(chat.close_tool_card(i));
        assert!(!chat.lines[i].full, "close resets the full flag immediately");
        assert!(chat.toggle_line(i, ReasoningExpansion::none()));
        assert!(tool_rows(&chat, 100, ReasoningExpansion::none()).iter().any(|row| row.contains("click to show all")), "reopening is a preview");
    }

    #[test]
    fn an_old_grouped_line_still_toggles_as_one_block_with_one_shell() {
        let mut chat = ChatView::default();
        let mut line = ChatLine::with_details(LineKind::Tool, "  ▸ Ran 2 commands ›", "{\"command\":\"ls\"}\n\n---\n\n{\"command\":\"pwd\"}");
        line.tool_group = Some(ToolGroupKind::Command { count: 2, last_cmd: "pwd".into(), is_running: false });
        line.tool_name = Some("run_shell".into());
        line.tool_result = Some((1..=40).map(|n| format!("old retained line {n}")).collect::<Vec<_>>().join("\n"));
        chat.lines.push(line);
        let folded = tool_rows(&chat, 100, ReasoningExpansion::none());
        assert_eq!(folded.len(), 1);
        assert_eq!(chat.owner_at(0), Some(Click::Fold(0)));
        assert!(chat.toggle_line(0, ReasoningExpansion::none()));
        let preview = tool_rows(&chat, 100, ReasoningExpansion::none());
        assert_eq!(preview.iter().filter(|row| row.starts_with('╭')).count(), 1);
        let cut = preview.iter().position(|row| row.contains("click to show all")).unwrap();
        assert_eq!(chat.owner_at(cut), Some(Click::Expand(0)));
        assert!(chat.show_full(0));
        assert!(tool_rows(&chat, 100, ReasoningExpansion::none()).iter().any(|row| row.contains("old retained line 40")));
        assert!(chat.toggle_line(0, ReasoningExpansion::none()));
        assert!(!chat.lines[0].full);
        assert!(chat.toggle_line(0, ReasoningExpansion::none()));
        assert!(tool_rows(&chat, 100, ReasoningExpansion::none()).iter().any(|row| row.contains("click to show all")));
    }

    #[test]
    fn adjacent_read_search_records_share_one_shell_and_a_single_preview_cut() {
        let mut chat = ChatView::default();
        chat.tool_started("read_file", r#"{"path":"src/config.rs","offset":20}"#, None);
        let read = (21..=60).map(|n| format!("{n:>6}\tread {n}")).collect::<Vec<_>>().join("\n");
        chat.tool_finished(false, Some(&read));
        chat.tool_started("grep", r#"{"pattern":"needle"}"#, None);
        chat.tool_finished(false, Some("src/config.rs:42:needle"));
        assert_eq!(chat.lines.len(), 1);
        let preview = tool_rows(&chat, 100, ReasoningExpansion::all());
        assert_eq!(preview.iter().filter(|row| row.starts_with('╭')).count(), 1);
        assert_eq!(preview.iter().filter(|row| row.contains("click to show all")).count(), 1);
        assert!(chat.show_full(0));
        let full = tool_rows(&chat, 100, ReasoningExpansion::all());
        assert!(full.iter().any(|row| row.contains("read 60")) && full.iter().any(|row| row.contains("needle")));
        assert!(full.iter().any(|row| row.contains("read_file · src/config.rs")));
        assert!(full.iter().any(|row| row.contains("grep · \"needle\"")));
        let row = full.iter().position(|row| row.contains("read 60")).unwrap();
        assert!(chat.owner_at(row).is_none());
    }

    #[test]
    fn tool_controls_use_visible_cells_and_survive_settled_cache_growth_and_resize() {
        let mut chat = ChatView::default();
        chat.tool_started("run_shell", r#"{"command":"printf 日本語"}"#, None);
        chat.tool_finished(false, Some("日本語 output"));
        for _ in 0..2 {
            let rows = tool_rows(&chat, 80, ReasoningExpansion::all());
            let copy = rows.iter().enumerate().find_map(|(row, text)| {
                (0..visible_width(text)).find_map(|col| match chat.tool_action_zone_at(row, col) {
                    Some(zone) if zone.action == ToolAction::Copy(0) => Some(zone),
                    _ => None,
                })
            }).unwrap();
            for col in copy.from..copy.to { assert_eq!(chat.tool_action_at(copy.row, col), Some(ToolAction::Copy(0))); }
            assert!(chat.tool_action_at(copy.row, copy.to).is_none(), "zone end is exclusive");
        }
        // The settled prefix is cached, then a separate command arrives live
        // and settles. Its zones must be offset by all preceding rows.
        chat.tool_started("run_shell", r#"{"command":"pwd"}"#, None);
        let live = tool_rows(&chat, 80, ReasoningExpansion::all());
        let second = live.iter().position(|row| row.starts_with('╭') && row.contains("pwd")).unwrap();
        let close = (0..visible_width(&live[second])).find_map(|col| match chat.tool_action_zone_at(second, col) {
            Some(zone) if zone.action == ToolAction::Close(1) => Some(zone),
            _ => None,
        }).unwrap();
        assert_eq!(close.row, second);
        chat.tool_finished(false, Some("/work"));
        for width in [24, 40, 80] {
            let rows = tool_rows(&chat, width, ReasoningExpansion::all());
            assert!(rows.iter().all(|row| visible_width(row) <= width), "{width}: {rows:?}");
            for i in 0..2 {
                assert!(rows.iter().enumerate().any(|(row, text)| {
                    (0..visible_width(text)).any(|col| chat.tool_action_at(row, col) == Some(ToolAction::Close(i)))
                }));
            }
        }
    }

    #[test]
    fn a_failed_read_detaches_from_a_cached_group_and_its_click_owners_are_rebuilt() {
        let mut chat = ChatView::default();
        chat.tool_started("read_file", r#"{"path":"a.rs"}"#, None);
        chat.tool_finished(false, Some("     1\tfirst"));
        chat.tool_started("grep", r#"{"pattern":"first"}"#, None);
        chat.tool_finished(false, Some("a.rs:1:first"));
        let _ = tool_rows(&chat, 80, ReasoningExpansion::all());
        chat.tool_started("read_file", r#"{"path":"missing.rs"}"#, None);
        chat.tool_finished(true, Some("error: no such file"));
        let rows = tool_rows(&chat, 80, ReasoningExpansion::all());
        assert_eq!(chat.lines.len(), 2);
        assert_eq!(rows.iter().filter(|row| row.starts_with('╭')).count(), 2);
        let failed = rows.iter().position(|row| row.starts_with('╭') && row.contains("missing.rs")).unwrap();
        assert_eq!(chat.owner_at(failed), Some(Click::Fold(1)));
        assert!(rows.iter().any(|row| row.contains("no such file")));
        assert!(!rows.iter().any(|row| row.contains("1 failed")), "the failure has its own card, not a group tail");
    }

    #[test]
    fn raw_arguments_are_optional_and_do_not_reappear_as_a_default_json_wall() {
        let mut chat = ChatView::default();
        let args = r#"{"query":"select 1","opaque":{"secret_marker":"not in default body"}}"#;
        chat.tool_started("mcp__sqlite__query", args, None);
        chat.tool_finished(false, Some("answer: 1"));
        let rows = tool_rows(&chat, 100, ReasoningExpansion::all());
        assert!(!rows.iter().any(|row| row.contains("secret_marker")));
        assert!(rows.iter().any(|row| row.contains("answer: 1")));
        assert_eq!(chat.tool_arguments(0), Some(vec![("mcp__sqlite__query".into(), args.into())]));
        assert!(chat.toggle_tool_arguments(0));
        assert!(tool_rows(&chat, 100, ReasoningExpansion::none()).iter().any(|row| row.contains("secret_marker")));
        assert!(chat.close_tool_card(0));
        assert!(!chat.lines[0].tool_arguments_open);
        assert!(chat.toggle_line(0, ReasoningExpansion::none()));
        assert!(!tool_rows(&chat, 100, ReasoningExpansion::none()).iter().any(|row| row.contains("secret_marker")));
    }

    #[test]
    fn a_retained_ellipsis_is_output_not_a_false_show_full_control() {
        let mut chat = ChatView::default();
        chat.tool_started("run_shell", r#"{"command":"printf output"}"#, None);
        chat.tool_finished(false, Some("… a literal output line"));
        let rows = tool_rows(&chat, 80, ReasoningExpansion::all());
        let at = rows.iter().position(|row| row.contains("literal output line")).unwrap();
        assert!(chat.owner_at(at).is_none());
        assert!(chat.tool_action_at(at, 3).is_none());
    }

    #[test]
    fn optional_elapsed_is_shown_only_when_a_measured_duration_is_supplied() {
        let mut chat = ChatView::default();
        chat.tool_started("run_shell", r#"{"command":"cargo test"}"#, None);
        chat.tool_finished(false, Some("exit code: 0"));
        let unknown = tool_rows(&chat, 80, ReasoningExpansion::none());
        assert!(unknown[0].ends_with("exit 0"), "{unknown:?}");
        assert!(chat.set_last_tool_elapsed_ms(3200));
        let measured = tool_rows(&chat, 80, ReasoningExpansion::none());
        assert!(measured[0].ends_with("  3.2s"), "{measured:?}");
        assert_eq!(visible_width(&measured[0]), 78);
    }

    #[test]
    fn the_full_card_shows_retained_notes_but_never_claims_removed_tool_data() {
        let mut chat = ChatView::default();
        chat.tool_started("grep", r#"{"pattern":"needle"}"#, None);
        chat.tool_finished(false, Some("src/lib.rs:1:needle\n...[limit 200 reached]"));
        assert!(chat.show_full(0));
        let rows = tool_rows(&chat, 100, ReasoningExpansion::all());
        assert!(rows.iter().any(|row| row.contains("...[limit 200 reached]")));
        assert!(!rows.iter().any(|row| row.contains("more lines")), "the UI cannot recover the tool's removed matches");
        assert!(rows.iter().any(|row| row.contains("1 match")), "only retained matches are counted");
    }

    #[test]
    fn test_attach_turn_recap_preserves_turn_order() {
        let mut chat = ChatView::default();
        chat.push_user("First question");
        chat.on_event(&LoopEvent::TurnDelta("First answer".into()));
        chat.on_event(&LoopEvent::Done(flashagent_core::DoneReason::Completed));

        chat.push_user("Second question");
        chat.on_event(&LoopEvent::TurnDelta("Second answer".into()));

        // A late recap for turn 1.
        chat.attach_turn_recap(1, "recap: explained first question in detail");

        let (settled, live) = chat.render_split(80, false);
        let all: Vec<_> = settled.iter().cloned().chain(live).collect();
        let full_text = all.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>().join("\n");

        assert!(full_text.contains("recap: explained first question in detail"));
        let recap_pos = full_text.find("recap: explained first question in detail").unwrap();
        let second_user_pos = full_text.find("Second question").unwrap();
        assert!(recap_pos < second_user_pos, "Historical recap must attach before second user turn");
    }

    #[test]
    fn test_welcome_card_responsive_scales_to_terminal_dimensions() {
        // 80x24: two columns, at most 14 rows.
        let card_80x24 = welcome_card(&WelcomeCard {
            model: "test-model",
            cwd: "/home/user/project",
            memory_docs: 3,
            thinking: Some("auto"),
            context_window: Some("128k"),
            width: 80,
            height: 24,
            ..Default::default()
        });
        assert!(card_80x24.lines.len() <= 14, "Standard card must be at most 14 lines, got {}", card_80x24.lines.len());
        for line in &card_80x24.lines {
            let width = visible_width(&line.1);
            assert!(width <= 80, "Line width {} exceeds terminal width 80", width);
        }

        // 50x16: one column, at most 14 rows.
        let card_50x16 = welcome_card(&WelcomeCard {
            model: "test-model",
            cwd: "/home/user/project",
            memory_docs: 3,
            thinking: Some("auto"),
            context_window: Some("128k"),
            width: 50,
            height: 16,
            ..Default::default()
        });
        assert!(card_50x16.lines.len() <= 14, "Compact card must be at most 14 lines, got {}", card_50x16.lines.len());
        for line in &card_50x16.lines {
            let width = visible_width(&line.1);
            assert!(width <= 50, "Line width {} exceeds terminal width 50", width);
        }

        // 36x12: minimal, at most 12 rows.
        let card_36x12 = welcome_card(&WelcomeCard {
            model: "test-model",
            cwd: "/home/user/project",
            memory_docs: 3,
            thinking: Some("auto"),
            context_window: Some("128k"),
            width: 36,
            height: 12,
            ..Default::default()
        });
        assert!(card_36x12.lines.len() <= 12, "Ultra compact card must be at most 12 lines, got {}", card_36x12.lines.len());
        for line in &card_36x12.lines {
            let width = visible_width(&line.1);
            assert!(width <= 36, "Line width {} exceeds terminal width 36", width);
        }
    }

    #[test]
    fn test_render_session_saved_card_closed_borders() {
        for w in [60, 80, 100, 120] {
            let card = render_session_saved_card("session_1789119858", w);
            assert_eq!(card.len(), 3);
            let expected_w = visible_width(&card[0]);
            assert!(expected_w <= w, "Card width {expected_w} exceeds terminal width {w}");
            for (idx, line) in card.iter().enumerate() {
                assert_eq!(
                    visible_width(line),
                    expected_w,
                    "Line {idx} width mismatch at terminal width {w}"
                );
            }
            assert!(card[0].ends_with("╮\x1b[0m"));
            assert!(card[1].ends_with("│\x1b[0m"));
            assert!(card[2].ends_with("╯\x1b[0m"));
            assert!(card[1].contains("session_1789119858"));
        }
    }

    #[test]
    fn multi_turn_chat_with_extracted_thinking_never_panics_on_render() {
        let mut chat = ChatView::default();
        chat.push_user("Hello");
        chat.push_line(LineKind::Assistant, "<think>First turn thoughts</think>First answer");
        chat.push_user("Second question");
        chat.push_line(LineKind::Assistant, "Second answer");
        // Slices across the settled/live boundary must never be inverted.
        let (settled, live) = chat.render_split(80, false);
        assert!(!settled.is_empty() || !live.is_empty());

        chat.render_split(80, true);
        chat.render_split(80, ReasoningExpansion { all: false, last: true });
    }

    #[test]
    fn a_kept_diff_is_capped_but_still_counts_every_line() {
        let mut diff = String::from("--- f\n+++ f\n@@ -1 +1,900 @@\n");
        for i in 0..900 {
            // Long enough that nine hundred of them pass the cap.
            diff.push_str(&format!("+line {i} {}\n", "z".repeat(40)));
        }
        let (added, deleted, kept) = stored_change(&diff);
        assert!(diff.chars().count() > STORED_DIFF_CHARS, "the test must build a diff worth cutting");
        // The numbers are of the whole change, not of the part kept.
        assert_eq!((added, deleted), (900, 0));
        assert!(kept.chars().count() <= STORED_DIFF_CHARS, "kept {} chars", kept.chars().count());
        assert!(kept.contains('…'), "a cut diff says so");
    }

    #[test]
    fn a_small_diff_is_kept_whole() {
        let diff = "--- f\n+++ f\n@@ -1 +1,2 @@\n one\n+two\n";
        let (added, deleted, kept) = stored_change(diff);
        assert_eq!((added, deleted), (1, 0));
        assert_eq!(kept, diff, "a diff a card can show must not be cut");
    }

    #[test]
    fn the_card_counts_a_real_diff_and_labels_argument_derived_sizes_as_requested() {
        let args = r#"{"path":"notes.md","edits":[{"old_string":"first line\n","new_string":"first line\nsecond line\n"}]}"#;
        let mut replayed = ChatView::default();
        replayed.tool_started("edit_file", args, None);
        replayed.tool_finished(false, Some("ok"));
        assert!(tool_rows(&replayed, 100, ReasoningExpansion::none())[0].contains("notes.md · requested +2 -1"));
        let mut real = ChatView::default();
        real.tool_started("edit_file", args, Some("--- notes.md\n+++ notes.md\n@@ -1,3 +1,4 @@\n # Notes\n \n first line\n+second line\n".into()));
        real.tool_finished(false, Some("ok"));
        let row = &tool_rows(&real, 100, ReasoningExpansion::none())[0];
        assert!(row.contains("notes.md · +1"), "{row}");
        assert!(!row.contains("-0") && !row.contains("requested"));
    }

    #[test]
    fn a_diff_is_counted_past_its_two_header_lines() {
        assert_eq!(counts_from_diff("--- a.txt\n+++ a.txt\n@@ -1 +1,2 @@\n one\n+two\n"), (1, 0));
        assert_eq!(counts_from_diff("--- n.txt\n+++ n.txt\n+only\n"), (1, 0));
        assert_eq!(counts_from_diff("--- n.txt\n+++ n.txt\n"), (0, 0));
        assert_eq!(counts_from_diff("--- n.txt\n+++ n.txt\n-gone\n"), (0, 1));
    }

    fn summary_with_card_shape() -> &'static str {
        "## Objective\nShip the release.\n\n## Requirements\n- none\n\n## Decisions\n- none\n\n## Work State\n### Completed\n- work\n### Active\n- none\n### Blocked\n- none\n\n## Next Move\n1. ship\n\n## Relevant Files\n- `a.rs`\n\n## Important Context\n- none"
    }

    #[test]
    fn a_compaction_card_draws_rules_around_the_summary() {
        let card = CompactionCard {
            state: CompactionState::Done,
            started_at_ms: None,
            summary: summary_with_card_shape().into(),
            input_tokens: Some(90_000),
            output_tokens: Some(5_100),
            window_before: 520_000,
            window_after: 48_000,
        };
        let rows: Vec<String> = render_compaction_card(&card, 80, 0).into_iter().map(|(_, row)| row).collect();
        let text = rows.iter().map(|row| strip_ansi(row)).collect::<Vec<_>>().join("\n");
        assert!(text.contains(crate::i18n::tr("Session compaction started")), "{text}");
        // The rule the reader checks against the bar, and the bill named as a
        // bill: the two figures used to sit together as if they were one.
        let footer = format!(
            "Session compacted · {} → {}",
            ContextUsage::format_tokens(520_000),
            ContextUsage::format_tokens(48_000)
        );
        assert!(text.contains(&footer), "{text}");
        let cost = format!(
            "summary cost {} in · {} out",
            ContextUsage::format_tokens(90_000),
            ContextUsage::format_tokens(5_100)
        );
        assert!(text.contains(&cost), "{text}");
        assert!(text.contains("Objective") && text.contains("Next Move"), "{text}");
        assert!(!text.contains('◊') && !text.contains('▸'), "the card's headings are not list marks: {text}");
        assert_eq!(rows.iter().filter(|row| strip_ansi(row).starts_with('─')).count(), 2, "{rows:?}");
    }

    #[test]
    fn a_started_compaction_card_opens_with_the_header_only() {
        let card = CompactionCard {
            state: CompactionState::Started,
            started_at_ms: Some(0),
            summary: String::new(),
            input_tokens: None,
            output_tokens: None,
            window_before: 0,
            window_after: 0,
        };
        let rows: Vec<String> = render_compaction_card(&card, 80, 0).into_iter().map(|(_, row)| row).collect();
        let text = rows.iter().map(|row| strip_ansi(row)).collect::<Vec<_>>().join("\n");
        assert!(text.contains(crate::i18n::tr("Session compaction started")), "{text}");
        assert!(text.contains("Writing a summary"), "{text}");
        assert!(!text.contains(crate::i18n::tr("Session compacted")), "{text}");
    }

    #[test]
    fn a_compaction_wait_has_a_clock_before_any_summary_arrives() {
        let card = CompactionCard {
            state: CompactionState::Started,
            started_at_ms: Some(1000),
            summary: String::new(),
            input_tokens: None,
            output_tokens: None,
            window_before: 0,
            window_after: 0,
        };
        let status = |now| render_compaction_card(&card, 80, now).into_iter()
            .map(|(_, row)| strip_ansi(&row)).find(|row| row.contains("Writing a summary")).unwrap();
        assert!(status(1000).contains("0.0s"));
        assert!(status(2200).contains("1.2s"));
        assert!(status(94000).contains("1m33s"));
        for width in [24, 40, 80] {
            for (_, row) in render_compaction_card(&card, width, 94000) {
                assert!(visible_width(&row) <= width, "the waiting card overflowed {width} columns: {row:?}");
            }
        }
    }

    #[test]
    fn the_waiting_status_reads_the_same_at_every_shimmer_phase() {
        // The band lights a few letters and puts a colour code between them, so a
        // raw contains() depends on the clock: it failed on the first letter.
        // Whatever the phase, the words are there once the codes are removed.
        let card = CompactionCard {
            state: CompactionState::Started,
            started_at_ms: Some(0),
            summary: String::new(),
            input_tokens: None,
            output_tokens: None,
            window_before: 0,
            window_after: 0,
        };
        let mut lit_first_letter = false;
        for now_ms in (0..2200).step_by(37) {
            let rows = render_compaction_card(&card, 80, now_ms);
            lit_first_letter |= rows.iter().any(|(_, row)| row.contains("W\x1b"));
            let text = rows.into_iter().map(|(_, row)| strip_ansi(&row)).collect::<Vec<_>>().join("\n");
            assert!(text.contains("Writing a summary"), "at {now_ms}ms: {text:?}");
        }
        assert!(lit_first_letter, "the band never lit the first letter; the phase sweep proves less than it claims");
    }

    #[test]
    fn a_failed_compaction_keeps_the_transcript_in_the_context_count() {
        let mut chat = ChatView::default();
        chat.push_user("keep the original question");
        chat.on_event(&LoopEvent::TurnDelta("and the answer".into()));
        let count = |text: &str| text.len();
        let before = chat.raw_content_tokens(&count);
        chat.start_compaction_card();
        chat.on_event(&LoopEvent::Compacted { saved: 0 });
        assert_eq!(chat.raw_content_tokens(&count), before);
    }

    #[test]
    fn a_restored_compaction_card_says_compacted_without_a_bill() {
        let card = CompactionCard {
            state: CompactionState::Done,
            started_at_ms: None,
            summary: summary_with_card_shape().into(),
            input_tokens: None,
            output_tokens: None,
            window_before: 0,
            window_after: 0,
        };
        let rows: Vec<String> = render_compaction_card(&card, 80, 0).into_iter().map(|(_, row)| row).collect();
        let text = rows.iter().map(|row| strip_ansi(row)).collect::<Vec<_>>().join("\n");
        assert!(text.contains(crate::i18n::tr("Session compacted")), "{text}");
        assert!(!text.contains(" in · ") && !text.contains(" out"), "no bill was kept: {text}");
    }

    #[test]
    fn a_failed_compaction_card_says_the_conversation_is_unchanged() {
        let card = CompactionCard {
            state: CompactionState::Failed,
            started_at_ms: None,
            summary: "the conversation is unchanged".into(),
            input_tokens: None,
            output_tokens: None,
            window_before: 0,
            window_after: 0,
        };
        let rows: Vec<String> = render_compaction_card(&card, 80, 0).into_iter().map(|(_, row)| row).collect();
        let text = rows.iter().map(|row| strip_ansi(row)).collect::<Vec<_>>().join("\n");
        assert!(text.contains(crate::i18n::tr("Session compaction failed")), "{text}");
        assert!(text.contains("unchanged"), "{text}");
        assert!(!text.contains(crate::i18n::tr("Session compacted")), "{text}");
    }

    /// A turn can end while its mid-turn compaction is still writing (Esc, a
    /// failed request). The card promised a summary, so it is withdrawn rather
    /// than left spinning, but only when one is open: every other turn ends
    /// with no card, and pushing a failure there would invent one.
    #[test]
    fn abandoning_a_mid_turn_compaction_settles_only_an_open_card() {
        let mut chat = ChatView::default();
        chat.push_user("go");
        assert!(!chat.abandon_compaction_card("no card was open"), "nothing to settle");
        let settled = chat.render(80);
        assert!(!settled.iter().any(|(_, t)| t.contains(crate::i18n::tr("Session compaction failed"))), "{settled:?}");

        chat.start_compaction_card();
        assert!(chat.abandon_compaction_card("the turn ended before the summary landed"));
        let settled = chat.render(80);
        assert!(
            settled.iter().any(|(k, t)| *k == LineKind::Compaction && t.contains(crate::i18n::tr("Session compaction failed"))),
            "{settled:?}"
        );
        assert!(
            settled.iter().any(|(_, t)| t.contains("the turn ended before the summary landed")),
            "{settled:?}"
        );
        // A second abandon is a no-op: the card is already settled.
        assert!(!chat.abandon_compaction_card("again"));
    }

    /// Mid-turn the card lands between two steps: text that arrives after it
    /// must start a new block below the card, not continue the answer above it.
    #[test]
    fn a_mid_turn_card_resets_the_stream_so_the_answer_continues_below_it() {
        let mut chat = ChatView::default();
        chat.push_user("go");
        chat.on_event(&LoopEvent::TurnDelta("before".into()));
        chat.start_compaction_card();
        chat.on_event(&LoopEvent::TurnDelta("after".into()));
        let lines = chat.render(80);
        let card_pos = lines
            .iter()
            .position(|(k, _)| *k == LineKind::Compaction)
            .expect("the card is on screen");
        let after_pos = lines
            .iter()
            .position(|(_, t)| t.contains("after"))
            .expect("the continued answer is on screen");
        assert!(after_pos > card_pos, "the answer continues below the card: {lines:?}");
        assert!(
            lines[..card_pos].iter().any(|(_, t)| t.contains("before")),
            "the text before the card stays above it: {lines:?}"
        );
    }
}



#[cfg(test)]
mod bench_tmp {
    use super::*;
    use std::time::Instant;

    #[test]
    fn where_does_the_time_go() {
        let call = ToolCallRecord {
            id: String::new(),
            name: "read_file".into(),
            args_json: r#"{"header":"Reading the file","path":"src/main.rs"}"#.into(),
            result: Some("fn main() {}".into()),
            is_error: false,
            is_running: false,
            added: 0,
            deleted: 0,
            diff: None,
            elapsed_ms: None,
        };
        let n = 10_000;
        let t = Instant::now();
        for _ in 0..n {
            let _ = render_single_tool_body(&call, &tool_cards::arguments(&call), false, 80);
        }
        println!("tool card: {:.1} ms for {n} cards", t.elapsed().as_secs_f64() * 1000.0);

        let text = "It parses the arguments, **opens the config** and starts the loop.\n\n- one\n- two\n\n```rust\nfn main() {}\n```\n";
        let t = Instant::now();
        for _ in 0..n {
            let _ = render_markdown_text(text, 120);
        }
        println!("render_markdown_text: {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
    }
}
