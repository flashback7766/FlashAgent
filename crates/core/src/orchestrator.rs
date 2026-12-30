//! Dual-model virtual orchestrator: a Planner leads the conversation, answers
//! simple questions or tiny edits directly, delegates larger implementation
//! loops to an Executor (`"isolated"` or `"inline"`), and regains control on
//! completion, errors, refusals, unsupported vision payloads, or user steering.

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use flashagent_llm::{ChatMessage, LlmError, Role, ToolCall, ToolSpec, TurnOptions};
use tokio::sync::mpsc;

use crate::loop_::{
    estimate_history_tokens, AgentLoop, Compactor, DoneReason, LlmSource, LoopConfig, LoopError,
    LoopEvent, SharedHistory, Steer, ToolExec, ToolOutput,
};
use crate::prompt::{build_system_prompt, OrchestratorPromptRole, SystemPromptConfig};

pub const DELEGATE_EXECUTION_TOOL: &str = "delegate_execution";
pub const ESCALATE_TO_PLANNER_TOOL: &str = "escalate_to_planner";

const INLINE_WINDOW_THRESHOLD_PCT: usize = 75;
const ROLE_PLANNER: u8 = 0;
const ROLE_EXECUTOR: u8 = 1;

/// Configuration for one role (`planner` or `executor`) in a virtual
/// dual-model Orchestrator turn.
#[derive(Clone)]
pub struct OrchestratorRoleConfig {
    pub source: Arc<dyn LlmSource>,
    pub provider: String,
    pub model: String,
    pub effort: String,
    pub context_capacity: usize,
    pub supports_vision: bool,
    pub prompt_config: SystemPromptConfig,
    pub turn_options: TurnOptions,
    pub compactor: Option<Arc<dyn Compactor>>,
}

/// Top-level runtime settings for one [`OrchestratorRunner`] invocation.
#[derive(Clone)]
pub struct OrchestratorConfig {
    pub planner: OrchestratorRoleConfig,
    pub executor: OrchestratorRoleConfig,
    /// `"isolated"` (default) or `"inline"`.
    pub default_mode: String,
    /// Consecutive Executor tool failures before auto-escalating to Planner.
    pub escalation_error_threshold: u32,
    /// If `false` (default), Executor LLM failures fail the turn loudly instead
    /// of silently falling back to Planner.
    pub fallback_to_planner_on_executor_error: bool,
    /// Optional handoff budget when `/goal` is active.
    pub goal_max_planner_handoffs: Option<u32>,
    pub max_steps: Option<u32>,
    pub max_tokens: Option<i64>,
    pub max_output_tokens: Option<i64>,
    pub time_budget: Option<Duration>,
}

/// Runs a dual-model Planner <-> Executor loop over shared workspace tools.
pub struct OrchestratorRunner {
    config: OrchestratorConfig,
    planner_delegate_only: bool,
}

impl OrchestratorRunner {
    pub fn new(config: OrchestratorConfig) -> Self {
        Self { config, planner_delegate_only: false }
    }

    /// Restricts Planner's toolset to `delegate_execution` (plus optional web lookup),
    /// ensuring all hands-on file, git, shell, and debugging work goes straight to Executor.
    pub fn with_planner_delegate_only(mut self, enabled: bool) -> Self {
        self.planner_delegate_only = enabled;
        self
    }

    pub async fn run(
        &self,
        tools: Arc<dyn ToolExec>,
        history: SharedHistory,
        cancel: Arc<AtomicBool>,
        steer_rx: Option<mpsc::UnboundedReceiver<Steer>>,
        events: Arc<dyn Fn(LoopEvent) + Send + Sync>,
    ) -> Result<(SharedHistory, DoneReason), LoopError> {
        // Ensure Planner's system message exists if caller started from bare user text.
        {
            let snap = history.snapshot();
            if snap.first().is_none_or(|m| m.role != Role::System) {
                let sys = build_system_prompt(
                    &self
                        .config
                        .planner
                        .prompt_config
                        .clone()
                        .with_orchestrator_role(Some(OrchestratorPromptRole::Planner)),
                );
                let mut patched = Vec::with_capacity(snap.len() + 1);
                patched.push(ChatMessage::system(sys));
                patched.extend(snap);
                history.replace_all(&patched);
            }
        }

        let active_role = Arc::new(AtomicU8::new(ROLE_PLANNER));
        let planner_cancel = Arc::new(AtomicBool::new(cancel.load(Ordering::Acquire)));
        let exec_cancel = Arc::new(AtomicBool::new(cancel.load(Ordering::Acquire)));
        let pending_exec_steer: Arc<Mutex<Option<Steer>>> = Arc::new(Mutex::new(None));
        let fatal_executor_error: Arc<Mutex<Option<LlmError>>> = Arc::new(Mutex::new(None));
        let handoffs_used = Arc::new(AtomicU32::new(0));
        let started = Instant::now();
        let steps_used = Arc::new(AtomicU32::new(0));
        let tokens_used = Arc::new(AtomicI64::new(0));
        let output_tokens_used = Arc::new(AtomicI64::new(0));

        // Propagate user Esc / abort flag promptly to whichever role is currently running.
        let _cancel_guard = {
            let outer = cancel.clone();
            let p_cancel = planner_cancel.clone();
            let e_cancel = exec_cancel.clone();
            AbortOnDrop(tokio::spawn(async move {
                loop {
                    if outer.load(Ordering::Acquire) {
                        p_cancel.store(true, Ordering::Release);
                        e_cancel.store(true, Ordering::Release);
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(15)).await;
                }
            }))
        };

        // Route mid-turn user steering: Planner absorbs directly; Executor pauses & escalates.
        let (planner_steer_tx, planner_steer_rx) = mpsc::unbounded_channel();
        let _steer_guard = steer_rx.map(|mut rx| {
            let role = active_role.clone();
            let p_tx = planner_steer_tx;
            let pending = pending_exec_steer.clone();
            let e_cancel = exec_cancel.clone();
            let ev = events.clone();
            AbortOnDrop(tokio::spawn(async move {
                while let Some(steer) = rx.recv().await {
                    if role.load(Ordering::Acquire) == ROLE_PLANNER {
                        let _ = p_tx.send(steer);
                    } else {
                        ev(LoopEvent::SteeringInjected(steer.text.clone()));
                        if let Ok(mut slot) = pending.lock() {
                            match slot.as_mut() {
                                Some(existing) => {
                                    if !existing.text.is_empty() && !steer.text.is_empty() {
                                        existing.text.push('\n');
                                    }
                                    existing.text.push_str(&steer.text);
                                    existing.images.extend(steer.images);
                                }
                                None => *slot = Some(steer),
                            }
                        }
                        e_cancel.store(true, Ordering::Release);
                    }
                }
            }))
        });

        emit_role_switch(&events, "planner", &self.config.planner);

        let planner_tools = PlannerToolExec {
            config: self.config.clone(),
            inner: tools,
            planner_history: history.clone(),
            planner_delegate_only: self.planner_delegate_only,
            active_role,
            outer_cancel: cancel.clone(),
            planner_cancel: planner_cancel.clone(),
            exec_cancel,
            pending_exec_steer,
            fatal_executor_error: fatal_executor_error.clone(),
            handoffs_used,
            started,
            steps_used: steps_used.clone(),
            tokens_used: tokens_used.clone(),
            output_tokens_used: output_tokens_used.clone(),
            events: events.clone(),
        };

        let loop_config = LoopConfig {
            max_steps: self.config.max_steps,
            soft_step_limit: None,
            progress_recap_every: self
                .config
                .planner
                .prompt_config
                .progress_recaps
                .then_some(crate::loop_::PROGRESS_RECAP_INTERVAL),
            wrap_up_at_step_limit: self.config.max_steps.is_some(),
            max_tokens: self.config.max_tokens,
            max_output_tokens: self.config.max_output_tokens,
            time_budget: self.config.time_budget,
            base_turn_options: self.config.planner.turn_options.clone(),
        };

        let mut planner_loop = AgentLoop::with_steering(loop_config, planner_cancel, planner_steer_rx);
        if let Some(compactor) = &self.config.planner.compactor {
            planner_loop = planner_loop.with_compactor(compactor.clone());
        }

        let planner_res = {
            let ev = events.clone();
            let p_steps = steps_used.clone();
            let p_tokens = tokens_used.clone();
            let p_out_tokens = output_tokens_used.clone();
            planner_loop
                .run(self.config.planner.source.as_ref(), &planner_tools, history.clone(), move |e| {
                    match &e {
                        LoopEvent::StepStarted { .. } => {
                            p_steps.fetch_add(1, Ordering::Relaxed);
                        }
                        LoopEvent::Usage(u) => {
                            let total = u.prompt.unwrap_or(0).max(0) + u.completion.unwrap_or(0).max(0);
                            p_tokens.fetch_add(total, Ordering::Relaxed);
                            p_out_tokens.fetch_add(u.completion.unwrap_or(0).max(0), Ordering::Relaxed);
                        }
                        _ => {}
                    }
                    // `OrchestratorRunner::run` emits the authoritative final `Done` after
                    // checking for fatal Executor errors and user cancellation.
                    if !matches!(e, LoopEvent::Done(_)) {
                        ev(e);
                    }
                })
                .await
        };

        if let Some(fatal) = fatal_executor_error
            .lock()
            .ok()
            .and_then(|mut guard| guard.take())
        {
            events(LoopEvent::Done(DoneReason::Failed));
            return Err(LoopError::Llm {
                source: fatal,
                history: history.snapshot(),
            });
        }

        match planner_res {
            Ok((shared, reason)) => {
                let effective = if cancel.load(Ordering::Acquire) {
                    DoneReason::Cancelled
                } else {
                    reason
                };
                events(LoopEvent::Done(effective));
                Ok((shared, effective))
            }
            Err(err) => {
                events(LoopEvent::Done(DoneReason::Failed));
                Err(err)
            }
        }
    }
}

struct AbortOnDrop<T>(tokio::task::JoinHandle<T>);

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn emit_role_switch(events: &Arc<dyn Fn(LoopEvent) + Send + Sync>, role: &str, cfg: &OrchestratorRoleConfig) {
    events(LoopEvent::RoleSwitched {
        role: role.to_string(),
        provider: cfg.provider.clone(),
        model: cfg.model.clone(),
        effort: cfg.effort.clone(),
    });
}

fn normalize_mode(mode: &str) -> &'static str {
    if mode.trim().eq_ignore_ascii_case("inline") {
        "inline"
    } else {
        "isolated"
    }
}

struct PlannerToolExec {
    config: OrchestratorConfig,
    inner: Arc<dyn ToolExec>,
    planner_history: SharedHistory,
    planner_delegate_only: bool,
    active_role: Arc<AtomicU8>,
    outer_cancel: Arc<AtomicBool>,
    planner_cancel: Arc<AtomicBool>,
    exec_cancel: Arc<AtomicBool>,
    pending_exec_steer: Arc<Mutex<Option<Steer>>>,
    fatal_executor_error: Arc<Mutex<Option<LlmError>>>,
    handoffs_used: Arc<AtomicU32>,
    started: Instant,
    steps_used: Arc<AtomicU32>,
    tokens_used: Arc<AtomicI64>,
    output_tokens_used: Arc<AtomicI64>,
    events: Arc<dyn Fn(LoopEvent) + Send + Sync>,
}

#[async_trait]
impl ToolExec for PlannerToolExec {
    fn specs(&self) -> Vec<ToolSpec> {
        let mut specs = Vec::new();
        specs.push(delegate_execution_spec());
        for s in self.inner.specs() {
            if s.name == DELEGATE_EXECUTION_TOOL || s.name == ESCALATE_TO_PLANNER_TOOL {
                continue;
            }
            if self.planner_delegate_only && s.name != "web" {
                continue;
            }
            specs.push(s);
        }
        specs
    }

    async fn execute(&self, call: &ToolCall) -> ToolOutput {
        if call.name != DELEGATE_EXECUTION_TOOL {
            if self.planner_delegate_only && call.name != "web" {
                return ToolOutput {
                    content: format!(
                        "Planner cannot call `{}` directly. Delegate all file, shell, git, and workspace actions to Executor via `delegate_execution`.",
                        call.name
                    ),
                    is_error: true,
                    images: Vec::new(),
                };
            }
            return self.inner.execute(call).await;
        }
        self.run_delegation(call).await
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl PlannerToolExec {
    async fn run_delegation(&self, call: &ToolCall) -> ToolOutput {
        let args: serde_json::Value = serde_json::from_str(call.args_json.trim()).unwrap_or_else(|_| serde_json::json!({}));
        let brief = args.get("brief").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        if brief.is_empty() {
            return ToolOutput {
                content: "delegate_execution: `brief` is required and must describe the task for Executor."
                    .to_string(),
                is_error: true,
                images: Vec::new(),
            };
        }
        let done_criteria = args
            .get("done_criteria")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let files: Vec<String> = args
            .get("files")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| item.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();

        let handoff_num = self.handoffs_used.fetch_add(1, Ordering::Relaxed) + 1;
        if let Some(limit) = self.config.goal_max_planner_handoffs {
            if handoff_num > limit {
                return ToolOutput {
                    content: format!(
                        "delegate_execution refused: /goal Planner handoff limit ({limit}) reached. \
                         Finish directly or write your final summary."
                    ),
                    is_error: true,
                    images: Vec::new(),
                };
            }
        }

        let requested_mode = normalize_mode(
            args.get("mode")
                .and_then(|v| v.as_str())
                .unwrap_or(&self.config.default_mode),
        );

        let planner_snapshot = strip_open_delegate_turn(&self.planner_history.snapshot(), &call.id);
        let mut downgrade_note: Option<String> = None;
        let effective_mode = if requested_mode == "inline" {
            let cap = self.config.executor.context_capacity;
            if cap > 0 {
                let threshold = cap.saturating_mul(INLINE_WINDOW_THRESHOLD_PCT) / 100;
                let estimated = estimate_history_tokens(&self.config.executor.model, &planner_snapshot);
                if estimated > threshold {
                    downgrade_note = Some(format!(
                        "Note: requested `inline` mode (~{estimated} tokens > 75% of {} token window), \
                         auto-switched to `isolated` mode.",
                        cap
                    ));
                    "isolated"
                } else {
                    "inline"
                }
            } else {
                "inline"
            }
        } else {
            "isolated"
        };

        let exec_system = build_system_prompt(
            &self
                .config
                .executor
                .prompt_config
                .clone()
                .with_orchestrator_role(Some(OrchestratorPromptRole::Executor)),
        );
        let handoff_prompt = build_executor_handoff_prompt(&brief, done_criteria.as_deref(), &files, downgrade_note.as_deref());
        let exec_messages = if effective_mode == "inline" {
            build_inline_history(&planner_snapshot, exec_system, handoff_prompt)
        } else {
            vec![ChatMessage::system(exec_system), ChatMessage::user(handoff_prompt)]
        };
        let initial_estimated = estimate_history_tokens(&self.config.executor.model, &exec_messages);
        let exec_history = SharedHistory::new(exec_messages);

        if let Ok(mut slot) = self.pending_exec_steer.lock() {
            *slot = None;
        }
        self.exec_cancel
            .store(self.outer_cancel.load(Ordering::Acquire), Ordering::Release);
        self.active_role.store(ROLE_EXECUTOR, Ordering::Release);
        emit_role_switch(&self.events, "executor", &self.config.executor);
        (self.events)(LoopEvent::ExecutorContext {
            used: initial_estimated,
            capacity: self.config.executor.context_capacity,
            mode: effective_mode.to_string(),
            model: self.config.executor.model.clone(),
        });

        let watch = Arc::new(Mutex::new(ExecutorWatchState::default()));
        let exec_tools = ExecutorToolExec {
            inner: self.inner.clone(),
            supports_vision: self.config.executor.supports_vision,
            error_threshold: self.config.escalation_error_threshold.max(1),
            exec_cancel: self.exec_cancel.clone(),
            watch: watch.clone(),
        };

        let remaining_steps = self
            .config
            .max_steps
            .map(|limit| limit.saturating_sub(self.steps_used.load(Ordering::Relaxed)));
        let remaining_tokens = self
            .config
            .max_tokens
            .map(|limit| limit.saturating_sub(self.tokens_used.load(Ordering::Relaxed)).max(0));
        let remaining_output_tokens = self
            .config
            .max_output_tokens
            .map(|limit| limit.saturating_sub(self.output_tokens_used.load(Ordering::Relaxed)).max(0));
        let remaining_time = self
            .config
            .time_budget
            .map(|limit| limit.saturating_sub(self.started.elapsed()));

        if remaining_steps == Some(0)
            || remaining_tokens == Some(0)
            || remaining_output_tokens == Some(0)
            || remaining_time.is_some_and(|d| d.is_zero())
        {
            return ToolOutput {
                content: "delegate_execution refused: turn step, token, or time budget is already exhausted. \
                          Finish directly or write your final summary."
                    .to_string(),
                is_error: true,
                images: Vec::new(),
            };
        }

        let exec_loop_config = LoopConfig {
            max_steps: remaining_steps,
            soft_step_limit: None,
            progress_recap_every: None,
            wrap_up_at_step_limit: remaining_steps.is_some(),
            max_tokens: remaining_tokens,
            max_output_tokens: remaining_output_tokens,
            time_budget: remaining_time,
            base_turn_options: self.config.executor.turn_options.clone(),
        };
        let mut exec_loop = AgentLoop::new(exec_loop_config, self.exec_cancel.clone());
        if let Some(compactor) = &self.config.executor.compactor {
            exec_loop = exec_loop.with_compactor(compactor.clone());
        }

        let exec_capacity = self.config.executor.context_capacity;
        let exec_model = self.config.executor.model.clone();
        let ev_out = self.events.clone();
        let hist_for_events = exec_history.clone();
        let last_seen_prompt = Arc::new(Mutex::new(initial_estimated));
        let last_prompt_ref = last_seen_prompt.clone();
        let e_steps = self.steps_used.clone();
        let e_tokens = self.tokens_used.clone();
        let e_out_tokens = self.output_tokens_used.clone();

        let exec_result = exec_loop
            .run(self.config.executor.source.as_ref(), &exec_tools, exec_history.clone(), move |e| {
                if matches!(e, LoopEvent::Done(_)) {
                    return;
                }
                if matches!(e, LoopEvent::StepStarted { .. }) {
                    e_steps.fetch_add(1, Ordering::Relaxed);
                }
                if let LoopEvent::Usage(ref u) = e {
                    let total = u.prompt.unwrap_or(0).max(0) + u.completion.unwrap_or(0).max(0);
                    e_tokens.fetch_add(total, Ordering::Relaxed);
                    e_out_tokens.fetch_add(u.completion.unwrap_or(0).max(0), Ordering::Relaxed);
                    let used = u
                        .prompt
                        .filter(|p| *p > 0)
                        .map(|p| p as usize)
                        .unwrap_or_else(|| estimate_history_tokens(&exec_model, &hist_for_events.snapshot()));
                    if let Ok(mut last) = last_prompt_ref.lock() {
                        *last = used;
                    }
                    ev_out(LoopEvent::Usage(*u));
                    ev_out(LoopEvent::ExecutorContext {
                        used,
                        capacity: exec_capacity,
                        mode: effective_mode.to_string(),
                        model: exec_model.clone(),
                    });
                    return;
                }
                ev_out(e);
            })
            .await;

        let final_used = last_seen_prompt
            .lock()
            .ok()
            .map(|g| *g)
            .unwrap_or_else(|| estimate_history_tokens(&self.config.executor.model, &exec_history.snapshot()));
        (self.events)(LoopEvent::ExecutorContext {
            used: final_used,
            capacity: self.config.executor.context_capacity,
            mode: effective_mode.to_string(),
            model: self.config.executor.model.clone(),
        });

        self.active_role.store(ROLE_PLANNER, Ordering::Release);

        if self.outer_cancel.load(Ordering::Acquire) {
            self.planner_cancel.store(true, Ordering::Release);
            return ToolOutput {
                content: "Execution stopped by user cancellation.".to_string(),
                is_error: true,
                images: Vec::new(),
            };
        }

        let steer_interruption = self
            .pending_exec_steer
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        let watch_state = watch
            .lock()
            .ok()
            .map(|mut w| std::mem::take(&mut *w))
            .unwrap_or_default();

        match exec_result {
            Ok((finished_hist, reason)) => {
                emit_role_switch(&self.events, "planner", &self.config.planner);
                let final_text = last_assistant_text(&finished_hist.snapshot());

                if let Some(steer) = steer_interruption {
                    let report = format_escalation_report(
                        effective_mode,
                        downgrade_note.as_deref(),
                        "User sent a mid-execution steering message",
                        &steer.text,
                        &watch_state.actions_summary,
                        &final_text,
                    );
                    return ToolOutput {
                        content: report,
                        is_error: false,
                        images: steer.images,
                    };
                }

                if let Some(escalation) = watch_state.escalation {
                    let (cause, detail, images) = match escalation {
                        ExecutorEscalation::ConsecutiveErrors { count, last_tool, last_error } => (
                            format!("Consecutive tool errors reached threshold ({count})"),
                            format!("Last failing tool: `{last_tool}`\nError: {last_error}"),
                            Vec::new(),
                        ),
                        ExecutorEscalation::Declined { tool } => (
                            format!("User declined approval for `{tool}`"),
                            "Executor stopped immediately because the user declined a tool request."
                                .to_string(),
                            Vec::new(),
                        ),
                        ExecutorEscalation::VisionRequired { tool, images } => (
                            format!("Image payload from `{tool}` requires vision support"),
                            format!(
                                "Executor model `{}` does not support images; attached {} image(s) for Planner review.",
                                self.config.executor.model,
                                images.len()
                            ),
                            images,
                        ),
                        ExecutorEscalation::Explicit { reason, progress } => {
                            let detail = if progress.trim().is_empty() {
                                reason.clone()
                            } else {
                                format!("{reason}\nProgress: {progress}")
                            };
                            ("Executor explicitly escalated to Planner".to_string(), detail, Vec::new())
                        }
                    };
                    let report = format_escalation_report(
                        effective_mode,
                        downgrade_note.as_deref(),
                        &cause,
                        &detail,
                        &watch_state.actions_summary,
                        &final_text,
                    );
                    return ToolOutput {
                        content: report,
                        is_error: false,
                        images,
                    };
                }

                let mut report = String::new();
                report.push_str(&format!(
                    "Executor finished ({reason:?}, mode: {effective_mode}, model: {}).",
                    self.config.executor.model
                ));
                if let Some(note) = downgrade_note {
                    report.push_str(&format!("\n{note}"));
                }
                if !watch_state.actions_summary.is_empty() {
                    report.push_str("\nActions run:\n");
                    for item in &watch_state.actions_summary {
                        report.push_str(&format!("- {item}\n"));
                    }
                }
                if !final_text.trim().is_empty() {
                    report.push_str(&format!("\nExecutor summary:\n{}", final_text.trim()));
                }
                ToolOutput {
                    content: report,
                    is_error: false,
                    images: Vec::new(),
                }
            }
            Err(LoopError::Llm { source, history: err_hist }) => {
                if self.config.fallback_to_planner_on_executor_error {
                    emit_role_switch(&self.events, "planner", &self.config.planner);
                    let partial = last_assistant_text(&err_hist);
                    let mut report = format!(
                        "[Executor LLM failed and handed back to Planner for recovery]\n\
                         Provider: {}\nModel: {}\nMode: {effective_mode}\nError: {source}",
                        self.config.executor.provider, self.config.executor.model
                    );
                    if !watch_state.actions_summary.is_empty() {
                        report.push_str("\nActions already completed before failure:\n");
                        for item in &watch_state.actions_summary {
                            report.push_str(&format!("- {item}\n"));
                        }
                    }
                    if !partial.trim().is_empty() {
                        report.push_str(&format!("\nPartial output before failure:\n{}", partial.trim()));
                    }
                    report.push_str(
                        "\nInspect what was already completed and either re-delegate only the remaining work or finish cleanly.",
                    );
                    ToolOutput {
                        content: report,
                        is_error: true,
                        images: Vec::new(),
                    }
                } else {
                    let msg = format!(
                        "Executor ({}/{}) failed: {source}",
                        self.config.executor.provider, self.config.executor.model
                    );
                    if let Ok(mut slot) = self.fatal_executor_error.lock() {
                        *slot = Some(LlmError::Stream(msg.clone()));
                    }
                    self.planner_cancel.store(true, Ordering::Release);
                    ToolOutput {
                        content: msg,
                        is_error: true,
                        images: Vec::new(),
                    }
                }
            }
        }
    }
}

#[derive(Default)]
struct ExecutorWatchState {
    consecutive_errors: u32,
    actions_summary: Vec<String>,
    escalation: Option<ExecutorEscalation>,
}

enum ExecutorEscalation {
    ConsecutiveErrors { count: u32, last_tool: String, last_error: String },
    Declined { tool: String },
    VisionRequired { tool: String, images: Vec<String> },
    Explicit { reason: String, progress: String },
}

struct ExecutorToolExec {
    inner: Arc<dyn ToolExec>,
    supports_vision: bool,
    error_threshold: u32,
    exec_cancel: Arc<AtomicBool>,
    watch: Arc<Mutex<ExecutorWatchState>>,
}

#[async_trait]
impl ToolExec for ExecutorToolExec {
    fn specs(&self) -> Vec<ToolSpec> {
        let mut specs: Vec<ToolSpec> = self
            .inner
            .specs()
            .into_iter()
            .filter(|s| s.name != DELEGATE_EXECUTION_TOOL && s.name != ESCALATE_TO_PLANNER_TOOL)
            .collect();
        specs.push(escalate_to_planner_spec());
        specs
    }

    async fn execute(&self, call: &ToolCall) -> ToolOutput {
        if call.name == ESCALATE_TO_PLANNER_TOOL {
            let args: serde_json::Value =
                serde_json::from_str(call.args_json.trim()).unwrap_or_else(|_| serde_json::json!({}));
            let reason = args
                .get("reason")
                .and_then(|v| v.as_str())
                .unwrap_or("Blocked / needs Planner review")
                .trim()
                .to_string();
            let progress = args
                .get("progress")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if let Ok(mut w) = self.watch.lock() {
                if w.escalation.is_none() {
                    w.escalation = Some(ExecutorEscalation::Explicit { reason, progress });
                }
            }
            self.exec_cancel.store(true, Ordering::Release);
            return ToolOutput {
                content: "Escalating back to Planner.".to_string(),
                is_error: false,
                images: Vec::new(),
            };
        }

        let mut out = self.inner.execute(call).await;
        if let Ok(mut w) = self.watch.lock() {
            if w.actions_summary.len() < 24 {
                let status = if out.is_error { "err" } else { "ok" };
                w.actions_summary.push(format!("{} ({status})", call.name));
            }

            if out.content == crate::permissions::DECLINED {
                if w.escalation.is_none() {
                    w.escalation = Some(ExecutorEscalation::Declined { tool: call.name.clone() });
                }
                self.exec_cancel.store(true, Ordering::Release);
            } else if !self.supports_vision && !out.images.is_empty() {
                let images = std::mem::take(&mut out.images);
                if w.escalation.is_none() {
                    w.escalation = Some(ExecutorEscalation::VisionRequired {
                        tool: call.name.clone(),
                        images,
                    });
                }
                out.content.push_str("\n[Image forwarded to Planner for visual inspection.]");
                self.exec_cancel.store(true, Ordering::Release);
            } else if out.is_error {
                w.consecutive_errors = w.consecutive_errors.saturating_add(1);
                // Normal shell build/test failures (e.g. `cargo test` exiting non-zero
                // during iterative debugging) should not abort Executor after 2 steps.
                let effective_threshold = if matches!(
                    crate::registry::canonical_name(&call.name),
                    "run_shell" | "shell" | "bash"
                ) {
                    self.error_threshold.max(5)
                } else {
                    self.error_threshold
                };
                if w.consecutive_errors >= effective_threshold && w.escalation.is_none() {
                    let preview: String = out.content.chars().take(300).collect();
                    w.escalation = Some(ExecutorEscalation::ConsecutiveErrors {
                        count: w.consecutive_errors,
                        last_tool: call.name.clone(),
                        last_error: preview,
                    });
                    self.exec_cancel.store(true, Ordering::Release);
                }
            } else {
                w.consecutive_errors = 0;
            }
        }
        out
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn delegate_execution_spec() -> ToolSpec {
    ToolSpec {
        name: DELEGATE_EXECUTION_TOOL.to_string(),
        description: "Primary tool for ALL hands-on work: reading or searching files, editing code, git operations, \
                      running shell or Android commands, installing packages, builds, tests, and debugging. \
                      Call this immediately on step 1 whenever the task touches the workspace or system. \
                      Use `mode: \"isolated\"` (default) for a focused fresh context, or `\"inline\"` when Executor needs \
                      the current conversation history (auto-switches to `isolated` if >75% of Executor window)."
            .to_string(),
        parameters_json: serde_json::json!({
            "type": "object",
            "properties": {
                "brief": {
                    "type": "string",
                    "description": "Self-contained execution brief: exact goal, constraints, and what to implement or verify."
                },
                "done_criteria": {
                    "type": "string",
                    "description": "Objective completion and verification checks (commands, tests, expected state)."
                },
                "files": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Relevant file paths to inspect or modify."
                },
                "mode": {
                    "type": "string",
                    "enum": ["isolated", "inline"],
                    "description": "Context mode for Executor: `isolated` (default) or `inline`."
                }
            },
            "required": ["brief"]
        })
        .to_string(),
    }
}

fn escalate_to_planner_spec() -> ToolSpec {
    ToolSpec {
        name: ESCALATE_TO_PLANNER_TOOL.to_string(),
        description: "Hand control back to Planner when blocked, facing missing requirements or architectural decisions, \
                      repeating failures, or needing capabilities (such as vision) you do not have."
            .to_string(),
        parameters_json: serde_json::json!({
            "type": "object",
            "properties": {
                "reason": {
                    "type": "string",
                    "description": "Why execution is escalating back to Planner."
                },
                "progress": {
                    "type": "string",
                    "description": "Summary of what was already checked or changed before escalating."
                }
            },
            "required": ["reason"]
        })
        .to_string(),
    }
}

fn strip_open_delegate_turn(history: &[ChatMessage], call_id: &str) -> Vec<ChatMessage> {
    if let Some(pos) = history
        .iter()
        .rposition(|m| m.role == Role::Assistant && m.tool_calls.iter().any(|tc| tc.id == call_id))
    {
        history[..pos].to_vec()
    } else {
        history.to_vec()
    }
}

fn build_executor_handoff_prompt(
    brief: &str,
    done_criteria: Option<&str>,
    files: &[String],
    downgrade_note: Option<&str>,
) -> String {
    let mut parts = vec![format!("EXECUTION BRIEF:\n{brief}")];
    if let Some(criteria) = done_criteria {
        parts.push(format!("DONE CRITERIA:\n{criteria}"));
    }
    if !files.is_empty() {
        parts.push(format!("RELEVANT FILES:\n- {}", files.join("\n- ")));
    }
    if let Some(note) = downgrade_note {
        parts.push(note.to_string());
    }
    parts.join("\n\n")
}

fn build_inline_history(base: &[ChatMessage], exec_system: String, handoff_prompt: String) -> Vec<ChatMessage> {
    let mut out = Vec::with_capacity(base.len() + 2);
    if base.first().is_some_and(|m| m.role == Role::System) {
        out.push(ChatMessage::system(exec_system));
        out.extend(base[1..].iter().cloned());
    } else {
        out.push(ChatMessage::system(exec_system));
        out.extend(base.iter().cloned());
    }
    out.push(ChatMessage::user(handoff_prompt));
    out
}

fn last_assistant_text(history: &[ChatMessage]) -> String {
    history
        .iter()
        .rev()
        .find(|m| m.role == Role::Assistant && !m.content.trim().is_empty())
        .map(|m| m.content.clone())
        .unwrap_or_default()
}

fn format_escalation_report(
    mode: &str,
    downgrade_note: Option<&str>,
    cause: &str,
    detail: &str,
    actions: &[String],
    final_text: &str,
) -> String {
    let mut report = format!("[Escalated to Planner (mode: {mode})]\nCause: {cause}");
    if let Some(note) = downgrade_note {
        report.push_str(&format!("\n{note}"));
    }
    if !detail.trim().is_empty() {
        report.push_str(&format!("\nDetails:\n{}", detail.trim()));
    }
    if !actions.is_empty() {
        report.push_str("\nActions attempted:\n");
        for item in actions {
            report.push_str(&format!("- {item}\n"));
        }
    }
    if !final_text.trim().is_empty() {
        report.push_str(&format!("\nExecutor partial notes:\n{}", final_text.trim()));
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use flashagent_llm::{FinishReason, LlmEvent, Usage};
    use futures::stream::BoxStream;
    use std::collections::VecDeque;

    type StepHandler = Box<dyn FnMut(&[ChatMessage], &[ToolSpec]) -> Result<Vec<LlmEvent>, LlmError> + Send>;

    struct ScriptedLlm {
        model: String,
        responses: Mutex<VecDeque<StepHandler>>,
        seen_histories: Mutex<Vec<Vec<ChatMessage>>>,
    }

    impl ScriptedLlm {
        fn new(model: &str, handlers: Vec<StepHandler>) -> Arc<Self> {
            Arc::new(Self {
                model: model.to_string(),
                responses: Mutex::new(handlers.into()),
                seen_histories: Mutex::new(Vec::new()),
            })
        }

        fn calls_count(&self) -> usize {
            self.seen_histories.lock().unwrap().len()
        }

        fn last_history(&self) -> Vec<ChatMessage> {
            self.seen_histories.lock().unwrap().last().cloned().unwrap_or_default()
        }
    }

    #[async_trait]
    impl LlmSource for ScriptedLlm {
        fn token_model(&self) -> String {
            self.model.clone()
        }

        async fn turn(
            &self,
            messages: &[ChatMessage],
            tools: &[ToolSpec],
        ) -> Result<BoxStream<'static, Result<LlmEvent, LlmError>>, LlmError> {
            self.seen_histories.lock().unwrap().push(messages.to_vec());
            let handler = self.responses.lock().unwrap().pop_front();
            let events = match handler {
                Some(mut f) => f(messages, tools)?,
                None => vec![
                    LlmEvent::TextDelta("fallback end".into()),
                    LlmEvent::Done(FinishReason::Stop),
                ],
            };
            Ok(Box::pin(futures::stream::iter(events.into_iter().map(Ok))))
        }
    }

    fn text_turn(text: &str) -> StepHandler {
        let s = text.to_string();
        Box::new(move |_, _| {
            Ok(vec![
                LlmEvent::Usage(Usage { prompt: Some(120), completion: Some(15), ..Default::default() }),
                LlmEvent::TextDelta(s.clone()),
                LlmEvent::Done(FinishReason::Stop),
            ])
        })
    }

    fn tool_turn(id: &str, name: &str, args: serde_json::Value) -> StepHandler {
        let id = id.to_string();
        let name = name.to_string();
        let args = args.to_string();
        Box::new(move |_, _| {
            Ok(vec![
                LlmEvent::Usage(Usage { prompt: Some(150), completion: Some(25), ..Default::default() }),
                LlmEvent::ToolCallDelta {
                    index: 0,
                    id: Some(id.clone()),
                    name: Some(name.clone()),
                    args_delta: args.clone(),
                },
                LlmEvent::Done(FinishReason::ToolUse),
            ])
        })
    }

    struct MockTools {
        handler: Box<dyn Fn(&ToolCall) -> ToolOutput + Send + Sync>,
    }

    #[async_trait]
    impl ToolExec for MockTools {
        fn specs(&self) -> Vec<ToolSpec> {
            vec![
                ToolSpec {
                    name: "edit".into(),
                    description: "edit file".into(),
                    parameters_json: r#"{"type":"object","properties":{"path":{"type":"string"}}}"#.into(),
                },
                ToolSpec {
                    name: "read".into(),
                    description: "read file".into(),
                    parameters_json: r#"{"type":"object","properties":{"path":{"type":"string"}}}"#.into(),
                },
            ]
        }

        async fn execute(&self, call: &ToolCall) -> ToolOutput {
            (self.handler)(call)
        }

        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
    }

    fn base_config(planner: Arc<dyn LlmSource>, executor: Arc<dyn LlmSource>) -> OrchestratorConfig {
        OrchestratorConfig {
            planner: OrchestratorRoleConfig {
                source: planner,
                provider: "Anthropic".into(),
                model: "claude-opus".into(),
                effort: "high".into(),
                context_capacity: 200_000,
                supports_vision: true,
                prompt_config: SystemPromptConfig::new(),
                turn_options: TurnOptions::default(),
                compactor: None,
            },
            executor: OrchestratorRoleConfig {
                source: executor,
                provider: "Local".into(),
                model: "qwen3-coder".into(),
                effort: "low".into(),
                context_capacity: 32_768,
                supports_vision: false,
                prompt_config: SystemPromptConfig::new(),
                turn_options: TurnOptions::default(),
                compactor: None,
            },
            default_mode: "isolated".into(),
            escalation_error_threshold: 2,
            fallback_to_planner_on_executor_error: false,
            goal_max_planner_handoffs: None,
            max_steps: Some(20),
            max_tokens: None,
            max_output_tokens: None,
            time_budget: None,
        }
    }

    #[tokio::test]
    async fn planner_answers_simple_question_directly_without_waking_executor() {
        let planner = ScriptedLlm::new("claude-opus", vec![text_turn("2 + 2 = 4")]);
        let executor = ScriptedLlm::new("qwen3-coder", vec![]);
        let tools: Arc<dyn ToolExec> = Arc::new(MockTools {
            handler: Box::new(|_| unreachable!("no tool expected")),
        });
        let events_log = Arc::new(Mutex::new(Vec::<LoopEvent>::new()));
        let log_clone = events_log.clone();
        let runner = OrchestratorRunner::new(base_config(planner.clone(), executor.clone()));
        let history = SharedHistory::new(vec![ChatMessage::user("What is 2+2?")]);

        let (hist, done) = runner
            .run(tools, history, Arc::new(AtomicBool::new(false)), None, Arc::new(move |e| log_clone.lock().unwrap().push(e)))
            .await
            .unwrap();

        assert_eq!(done, DoneReason::Completed);
        assert_eq!(planner.calls_count(), 1);
        assert_eq!(executor.calls_count(), 0);
        assert_eq!(hist.snapshot().last().unwrap().content, "2 + 2 = 4");
        let evs = events_log.lock().unwrap();
        assert!(evs.iter().any(|e| matches!(e, LoopEvent::RoleSwitched { role, .. } if role == "planner")));
        assert!(!evs.iter().any(|e| matches!(e, LoopEvent::RoleSwitched { role, .. } if role == "executor")));
    }

    #[tokio::test]
    async fn planner_performs_surgical_edit_directly_without_delegation() {
        let planner = ScriptedLlm::new(
            "claude-opus",
            vec![
                tool_turn("p1", "edit", serde_json::json!({"path": "foo.rs"})),
                text_turn("Updated foo.rs directly."),
            ],
        );
        let executor = ScriptedLlm::new("qwen3-coder", vec![]);
        let edited = Arc::new(Mutex::new(false));
        let edited_flag = edited.clone();
        let tools: Arc<dyn ToolExec> = Arc::new(MockTools {
            handler: Box::new(move |call| {
                if call.name == "edit" {
                    *edited_flag.lock().unwrap() = true;
                }
                ToolOutput { content: "edited".into(), is_error: false, images: Vec::new() }
            }),
        });
        let runner = OrchestratorRunner::new(base_config(planner.clone(), executor.clone()));
        let history = SharedHistory::new(vec![ChatMessage::user("Fix typo in foo.rs")]);

        let (_, done) = runner
            .run(tools, history, Arc::new(AtomicBool::new(false)), None, Arc::new(|_| {}))
            .await
            .unwrap();

        assert_eq!(done, DoneReason::Completed);
        assert!(*edited.lock().unwrap());
        assert_eq!(executor.calls_count(), 0);
    }

    #[tokio::test]
    async fn isolated_delegation_runs_executor_and_planner_reviews_result() {
        let planner = ScriptedLlm::new(
            "claude-opus",
            vec![
                tool_turn(
                    "d1",
                    DELEGATE_EXECUTION_TOOL,
                    serde_json::json!({"brief": "Implement bar()", "done_criteria": "cargo test passes", "mode": "isolated"}),
                ),
                text_turn("Planner verified Executor implemented bar()."),
            ],
        );
        let executor = ScriptedLlm::new(
            "qwen3-coder",
            vec![
                tool_turn("e1", "edit", serde_json::json!({"path": "src/lib.rs"})),
                text_turn("Implemented bar() and tests pass."),
            ],
        );
        let tools: Arc<dyn ToolExec> = Arc::new(MockTools {
            handler: Box::new(|_| ToolOutput { content: "ok".into(), is_error: false, images: Vec::new() }),
        });
        let events_log = Arc::new(Mutex::new(Vec::<LoopEvent>::new()));
        let log_clone = events_log.clone();
        let runner = OrchestratorRunner::new(base_config(planner.clone(), executor.clone()));
        let history = SharedHistory::new(vec![
            ChatMessage::user("Earlier unrelated chat"),
            ChatMessage::assistant("Earlier reply"),
            ChatMessage::user("Now implement bar()"),
        ]);

        let (hist, done) = runner
            .run(tools, history, Arc::new(AtomicBool::new(false)), None, Arc::new(move |e| log_clone.lock().unwrap().push(e)))
            .await
            .unwrap();

        assert_eq!(done, DoneReason::Completed);
        assert_eq!(executor.calls_count(), 2);
        // Isolated Executor must NOT see earlier unrelated user chat.
        let exec_first = executor.seen_histories.lock().unwrap()[0].clone();
        assert_eq!(exec_first.len(), 2);
        assert!(!exec_first[1].content.contains("Earlier unrelated chat"));
        assert!(exec_first[1].content.contains("Implement bar()"));

        assert_eq!(hist.snapshot().last().unwrap().content, "Planner verified Executor implemented bar().");
        let roles: Vec<String> = events_log
            .lock()
            .unwrap()
            .iter()
            .filter_map(|e| match e {
                LoopEvent::RoleSwitched { role, .. } => Some(role.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(roles, vec!["planner", "executor", "planner"]);
        assert!(events_log.lock().unwrap().iter().any(|e| matches!(e, LoopEvent::ExecutorContext { .. })));
    }

    #[tokio::test]
    async fn inline_delegation_shares_history_within_75_pct_window() {
        let planner = ScriptedLlm::new(
            "claude-opus",
            vec![
                tool_turn(
                    "d1",
                    DELEGATE_EXECUTION_TOOL,
                    serde_json::json!({"brief": "Apply the agreed config change", "mode": "inline"}),
                ),
                text_turn("Done inline."),
            ],
        );
        let executor = ScriptedLlm::new("qwen3-coder", vec![text_turn("Applied port 9090.")]);
        let tools: Arc<dyn ToolExec> = Arc::new(MockTools {
            handler: Box::new(|_| ToolOutput { content: "ok".into(), is_error: false, images: Vec::new() }),
        });
        let runner = OrchestratorRunner::new(base_config(planner.clone(), executor.clone()));
        let history = SharedHistory::new(vec![
            ChatMessage::user("Always use port 9090 in configs"),
            ChatMessage::assistant("Understood, port 9090."),
            ChatMessage::user("Update server config now"),
        ]);

        let (_, done) = runner
            .run(tools, history, Arc::new(AtomicBool::new(false)), None, Arc::new(|_| {}))
            .await
            .unwrap();

        assert_eq!(done, DoneReason::Completed);
        let exec_hist = executor.last_history();
        assert!(exec_hist.iter().any(|m| m.content.contains("port 9090 in configs")));
        assert!(exec_hist[0].content.contains("ORCHESTRATOR ROLE (Executor)"));
    }

    #[tokio::test]
    async fn inline_delegation_exceeding_75_pct_auto_downgrades_to_isolated() {
        let planner = ScriptedLlm::new(
            "claude-opus",
            vec![
                tool_turn(
                    "d1",
                    DELEGATE_EXECUTION_TOOL,
                    serde_json::json!({"brief": "Edit config", "mode": "inline"}),
                ),
                text_turn("Reviewed."),
            ],
        );
        let executor = ScriptedLlm::new("qwen3-coder", vec![text_turn("Edited cleanly.")]);
        let mut cfg = base_config(planner.clone(), executor.clone());
        cfg.executor.context_capacity = 200; // 75% = 150 tokens
        let tools: Arc<dyn ToolExec> = Arc::new(MockTools {
            handler: Box::new(|_| ToolOutput { content: "ok".into(), is_error: false, images: Vec::new() }),
        });
        let big_prior = "word ".repeat(300); // > 150 tokens
        let history = SharedHistory::new(vec![
            ChatMessage::user(big_prior),
            ChatMessage::user("Do small task"),
        ]);

        let runner = OrchestratorRunner::new(cfg);
        runner
            .run(tools, history, Arc::new(AtomicBool::new(false)), None, Arc::new(|_| {}))
            .await
            .unwrap();

        let exec_hist = executor.last_history();
        assert_eq!(exec_hist.len(), 2, "downgraded inline must start isolated");
        assert!(exec_hist[1].content.contains("auto-switched to `isolated`"));
    }

    #[tokio::test]
    async fn consecutive_tool_errors_escalate_to_planner_at_threshold() {
        let planner = ScriptedLlm::new(
            "claude-opus",
            vec![
                tool_turn("d1", DELEGATE_EXECUTION_TOOL, serde_json::json!({"brief": "Build project"})),
                text_turn("Planner saw tool error escalation."),
            ],
        );
        let executor = ScriptedLlm::new(
            "qwen3-coder",
            vec![
                tool_turn("e1", "edit", serde_json::json!({"path": "a"})),
                tool_turn("e2", "edit", serde_json::json!({"path": "b"})),
                text_turn("Should not run third turn"),
            ],
        );
        let tools: Arc<dyn ToolExec> = Arc::new(MockTools {
            handler: Box::new(|_| ToolOutput { content: "compile error".into(), is_error: true, images: Vec::new() }),
        });
        let runner = OrchestratorRunner::new(base_config(planner.clone(), executor.clone()));
        let history = SharedHistory::new(vec![ChatMessage::user("Fix build")]);

        let (_, done) = runner
            .run(tools, history, Arc::new(AtomicBool::new(false)), None, Arc::new(|_| {}))
            .await
            .unwrap();

        assert_eq!(done, DoneReason::Completed);
        assert_eq!(executor.calls_count(), 2);
        let planner_hist = planner.last_history();
        let tool_msg = planner_hist.iter().find(|m| m.role == Role::Tool).unwrap();
        assert!(tool_msg.content.contains("Consecutive tool errors reached threshold (2)"));
    }

    #[tokio::test]
    async fn declined_tool_output_escalates_immediately_to_planner() {
        let planner = ScriptedLlm::new(
            "claude-opus",
            vec![
                tool_turn("d1", DELEGATE_EXECUTION_TOOL, serde_json::json!({"brief": "Run sensitive change"})),
                text_turn("Planner handled refusal."),
            ],
        );
        let executor = ScriptedLlm::new(
            "qwen3-coder",
            vec![
                tool_turn("e1", "edit", serde_json::json!({"path": "secret"})),
                text_turn("Should not reach"),
            ],
        );
        let tools: Arc<dyn ToolExec> = Arc::new(MockTools {
            handler: Box::new(|_| ToolOutput {
                content: crate::permissions::DECLINED.into(),
                is_error: true,
                images: Vec::new(),
            }),
        });
        let runner = OrchestratorRunner::new(base_config(planner.clone(), executor.clone()));
        let history = SharedHistory::new(vec![ChatMessage::user("Update secret")]);

        runner
            .run(tools, history, Arc::new(AtomicBool::new(false)), None, Arc::new(|_| {}))
            .await
            .unwrap();

        assert_eq!(executor.calls_count(), 1);
        let tool_msg = planner.last_history().into_iter().find(|m| m.role == Role::Tool).unwrap();
        assert!(tool_msg.content.contains("User declined approval"));
    }

    #[tokio::test]
    async fn explicit_escalate_to_planner_returns_cleanly() {
        let planner = ScriptedLlm::new(
            "claude-opus",
            vec![
                tool_turn("d1", DELEGATE_EXECUTION_TOOL, serde_json::json!({"brief": "Migrate auth"})),
                text_turn("Planner resolved architectural question."),
            ],
        );
        let executor = ScriptedLlm::new(
            "qwen3-coder",
            vec![tool_turn(
                "e1",
                ESCALATE_TO_PLANNER_TOOL,
                serde_json::json!({"reason": "Need DB schema decision", "progress": "Checked existing tables"}),
            )],
        );
        let tools: Arc<dyn ToolExec> = Arc::new(MockTools {
            handler: Box::new(|_| ToolOutput { content: "ok".into(), is_error: false, images: Vec::new() }),
        });
        let runner = OrchestratorRunner::new(base_config(planner.clone(), executor.clone()));
        let history = SharedHistory::new(vec![ChatMessage::user("Migrate auth")]);

        runner
            .run(tools, history, Arc::new(AtomicBool::new(false)), None, Arc::new(|_| {}))
            .await
            .unwrap();

        let tool_msg = planner.last_history().into_iter().find(|m| m.role == Role::Tool).unwrap();
        assert!(tool_msg.content.contains("Need DB schema decision"));
        assert!(tool_msg.content.contains("Checked existing tables"));
    }

    #[tokio::test]
    async fn non_vision_executor_escalates_images_to_planner() {
        let planner = ScriptedLlm::new(
            "claude-opus",
            vec![
                tool_turn("d1", DELEGATE_EXECUTION_TOOL, serde_json::json!({"brief": "Inspect screenshot.png"})),
                text_turn("Planner inspected image."),
            ],
        );
        let executor = ScriptedLlm::new(
            "qwen3-coder",
            vec![
                tool_turn("e1", "read", serde_json::json!({"path": "screenshot.png"})),
                text_turn("Should not run"),
            ],
        );
        let tools: Arc<dyn ToolExec> = Arc::new(MockTools {
            handler: Box::new(|_| ToolOutput {
                content: "loaded image".into(),
                is_error: false,
                images: vec!["data:image/png;base64,AAA".into()],
            }),
        });
        let runner = OrchestratorRunner::new(base_config(planner.clone(), executor.clone()));
        let history = SharedHistory::new(vec![ChatMessage::user("Read screenshot")]);

        runner
            .run(tools, history, Arc::new(AtomicBool::new(false)), None, Arc::new(|_| {}))
            .await
            .unwrap();

        assert_eq!(executor.calls_count(), 1);
        let planner_hist = planner.last_history();
        assert!(planner_hist.iter().any(|m| m.images == vec!["data:image/png;base64,AAA".to_string()]));
    }

    #[tokio::test]
    async fn executor_llm_error_fails_by_default_and_falls_back_when_enabled() {
        // Default: fallback = false -> fails loudly without re-invoking Planner.
        let planner = ScriptedLlm::new(
            "claude-opus",
            vec![
                tool_turn("d1", DELEGATE_EXECUTION_TOOL, serde_json::json!({"brief": "Run task"})),
                text_turn("Planner fallback must NOT run"),
            ],
        );
        let executor_err: StepHandler = Box::new(|_, _| Err(LlmError::Stream("503 down".into())));
        let executor = ScriptedLlm::new("qwen3-coder", vec![executor_err]);
        let tools: Arc<dyn ToolExec> = Arc::new(MockTools {
            handler: Box::new(|_| ToolOutput { content: "ok".into(), is_error: false, images: Vec::new() }),
        });
        let runner = OrchestratorRunner::new(base_config(planner.clone(), executor.clone()));
        let err = runner
            .run(tools, SharedHistory::new(vec![ChatMessage::user("Go")]), Arc::new(AtomicBool::new(false)), None, Arc::new(|_| {}))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("Executor (Local/qwen3-coder) failed"));
        assert_eq!(planner.calls_count(), 1);

        // Opt-in: fallback = true -> hands failure back to Planner.
        let planner2 = ScriptedLlm::new(
            "claude-opus",
            vec![
                tool_turn("d1", DELEGATE_EXECUTION_TOOL, serde_json::json!({"brief": "Run task"})),
                text_turn("Planner adapted after Executor error."),
            ],
        );
        let executor2_err: StepHandler = Box::new(|_, _| Err(LlmError::Stream("503 down".into())));
        let executor2 = ScriptedLlm::new("qwen3-coder", vec![executor2_err]);
        let mut cfg2 = base_config(planner2.clone(), executor2);
        cfg2.fallback_to_planner_on_executor_error = true;
        let tools2: Arc<dyn ToolExec> = Arc::new(MockTools {
            handler: Box::new(|_| ToolOutput { content: "ok".into(), is_error: false, images: Vec::new() }),
        });
        let (_, done2) = OrchestratorRunner::new(cfg2)
            .run(tools2, SharedHistory::new(vec![ChatMessage::user("Go")]), Arc::new(AtomicBool::new(false)), None, Arc::new(|_| {}))
            .await
            .unwrap();
        assert_eq!(done2, DoneReason::Completed);
        assert_eq!(planner2.calls_count(), 2);
    }

    #[tokio::test]
    async fn goal_max_planner_handoffs_refuses_excess_delegations() {
        let planner = ScriptedLlm::new(
            "claude-opus",
            vec![
                tool_turn("d1", DELEGATE_EXECUTION_TOOL, serde_json::json!({"brief": "Step 1"})),
                tool_turn("d2", DELEGATE_EXECUTION_TOOL, serde_json::json!({"brief": "Step 2"})),
                text_turn("Wrapped up after handoff limit."),
            ],
        );
        let executor = ScriptedLlm::new("qwen3-coder", vec![text_turn("Step 1 done.")]);
        let mut cfg = base_config(planner.clone(), executor.clone());
        cfg.goal_max_planner_handoffs = Some(1);
        let tools: Arc<dyn ToolExec> = Arc::new(MockTools {
            handler: Box::new(|_| ToolOutput { content: "ok".into(), is_error: false, images: Vec::new() }),
        });
        let (_, done) = OrchestratorRunner::new(cfg)
            .run(tools, SharedHistory::new(vec![ChatMessage::user("Goal")]), Arc::new(AtomicBool::new(false)), None, Arc::new(|_| {}))
            .await
            .unwrap();
        assert_eq!(done, DoneReason::Completed);
        assert_eq!(executor.calls_count(), 1);
        let refused = planner
            .last_history()
            .into_iter()
            .rfind(|m| m.role == Role::Tool)
            .unwrap();
        assert!(refused.content.contains("handoff limit (1) reached"));
    }

    #[tokio::test]
    async fn mid_execution_steering_pauses_executor_and_escalates_to_planner() {
        struct SlowTool {
            started: Arc<tokio::sync::Notify>,
        }

        #[async_trait]
        impl ToolExec for SlowTool {
            fn specs(&self) -> Vec<ToolSpec> {
                vec![ToolSpec {
                    name: "slow_step".into(),
                    description: "takes a moment".into(),
                    parameters_json: r#"{"type":"object","properties":{}}"#.into(),
                }]
            }

            async fn execute(&self, _call: &ToolCall) -> ToolOutput {
                self.started.notify_one();
                tokio::time::sleep(Duration::from_millis(80)).await;
                ToolOutput { content: "slow step finished".into(), is_error: false, images: Vec::new() }
            }

            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
        }

        let planner = ScriptedLlm::new(
            "claude-opus",
            vec![
                tool_turn("d1", DELEGATE_EXECUTION_TOOL, serde_json::json!({"brief": "Run long job"})),
                text_turn("Planner received user steering and adapted."),
            ],
        );
        let executor = ScriptedLlm::new(
            "qwen3-coder",
            vec![
                tool_turn("e1", "slow_step", serde_json::json!({})),
                text_turn("Executor should be paused before second step"),
            ],
        );
        let started = Arc::new(tokio::sync::Notify::new());
        let tools: Arc<dyn ToolExec> = Arc::new(SlowTool { started: started.clone() });
        let (steer_tx, steer_rx) = mpsc::unbounded_channel();
        let events_log = Arc::new(Mutex::new(Vec::<LoopEvent>::new()));
        let log_clone = events_log.clone();
        let runner = OrchestratorRunner::new(base_config(planner.clone(), executor.clone()));

        let join = tokio::spawn(async move {
            runner
                .run(
                    tools,
                    SharedHistory::new(vec![ChatMessage::user("Start job")]),
                    Arc::new(AtomicBool::new(false)),
                    Some(steer_rx),
                    Arc::new(move |e| log_clone.lock().unwrap().push(e)),
                )
                .await
        });

        started.notified().await;
        steer_tx
            .send(Steer {
                text: "Actually switch to PostgreSQL".into(),
                images: Vec::new(),
            })
            .unwrap();

        let (hist, done) = join.await.unwrap().unwrap();
        assert_eq!(done, DoneReason::Completed);
        assert_eq!(executor.calls_count(), 1);
        assert_eq!(hist.snapshot().last().unwrap().content, "Planner received user steering and adapted.");
        let tool_msg = planner.last_history().into_iter().find(|m| m.role == Role::Tool).unwrap();
        assert!(tool_msg.content.contains("Actually switch to PostgreSQL"));
        assert!(events_log
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, LoopEvent::SteeringInjected(s) if s == "Actually switch to PostgreSQL")));
    }

    #[tokio::test]
    async fn planner_delegate_only_blocks_direct_workspace_tools_and_delegates() {
        let planner = ScriptedLlm::new(
            "claude-opus",
            vec![
                // Simulate a model hallucinating a direct workspace tool call from memory.
                tool_turn("p1", "edit", serde_json::json!({"path": "a.rs"})),
                tool_turn("p2", DELEGATE_EXECUTION_TOOL, serde_json::json!({"brief": "Edit a.rs"})),
                text_turn("Done via Executor."),
            ],
        );
        let executor = ScriptedLlm::new(
            "qwen3-coder",
            vec![
                tool_turn("e1", "edit", serde_json::json!({"path": "a.rs"})),
                text_turn("Edited a.rs successfully."),
            ],
        );
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen_clone = seen.clone();
        let tools: Arc<dyn ToolExec> = Arc::new(MockTools {
            handler: Box::new(move |call| {
                seen_clone.lock().unwrap().push(call.name.clone());
                ToolOutput {
                    content: "ok".into(),
                    is_error: false,
                    images: Vec::new(),
                }
            }),
        });
        let runner = OrchestratorRunner::new(base_config(planner.clone(), executor.clone()))
            .with_planner_delegate_only(true);
        let (hist, done) = runner
            .run(
                tools,
                SharedHistory::new(vec![ChatMessage::user("Edit a.rs")]),
                Arc::new(AtomicBool::new(false)),
                None,
                Arc::new(|_| {}),
            )
            .await
            .unwrap();

        assert_eq!(done, DoneReason::Completed);
        assert_eq!(executor.calls_count(), 2);
        // Only Executor's edit call should have reached the underlying workspace tool.
        assert_eq!(*seen.lock().unwrap(), vec!["edit".to_string()]);
        let planner_msgs = planner.last_history();
        assert!(planner_msgs
            .iter()
            .any(|m| m.role == Role::Tool && m.content.contains("Planner cannot call `edit` directly")));
        assert_eq!(hist.snapshot().last().unwrap().content, "Done via Executor.");
    }
}
