//! One foreground task. No background worker, autonomous permission switch,
//! or synthetic goal prompt. The clock also covers tools and reconnects.
use super::*;
use flashagent_llm::{TaskEvent, TaskWindow};
use flashagent_tui::goal::human_duration;
use flashagent_tui::i18n::{tr, tr_fill};
use std::time::Duration;

pub(crate) const LEVELS: [&str; 4] = ["low", "high", "xhigh", "max"];

pub(crate) fn native_level(value: &str) -> &'static str {
    LEVELS.iter().copied().find(|s| s.eq_ignore_ascii_case(value))
        .unwrap_or_else(|| if value.eq_ignore_ascii_case("persistent") { "max" } else { "high" })
}

/// The slug goes on the wire. The human-readable spelling is for the picker and dock.
pub(crate) fn title(level: &str) -> &'static str {
    match level {
        "low" => "Low",
        "xhigh" => "XHigh",
        "max" => "Max",
        _ => "High",
    }
}

pub(crate) fn hosted(source: &BackendSource) -> bool {
    source.0.flash_inference().is_some()
}

pub(crate) struct Run {
    pub report_ledger: Option<GoalLedger>,
    pub window: TaskWindow,
    pub budgets: GoalBudgets,
    pub server: bool,
    pub effort: String,
    pub steps: u32,
    pub output: i64,
    pub selected: Option<&'static str>,
    choices: [u32; 3],
    selection_ms: u64,
    phase: Option<&'static str>,
    wake: Option<tokio::time::Instant>,
}

impl Run {
    pub fn new(server: bool, effort: &str, budgets: GoalBudgets) -> Self {
        Self {
            window: TaskWindow::new(budgets.time), report_ledger: None, budgets, server, effort: effort.to_string(),
            steps: 0, output: 0, selected: None, choices: [0; 3], selection_ms: 0, phase: None, wake: None,
        }
    }

    pub fn remaining(&self) -> GoalBudgets {
        GoalBudgets {
            steps: self.budgets.steps.map(|n| n.saturating_sub(self.steps)),
            time: Some(self.window.remaining()),
            output_tokens: self.budgets.output_tokens.map(|n| n.saturating_sub(self.output).max(0)),
        }
    }

    pub fn track(&mut self, ev: &LoopEvent) {
        if let Some(ledger) = &mut self.report_ledger {
            ledger.on_event(ev);
        }
        match ev {
            LoopEvent::Task(TaskEvent::Started {server, remaining_ms}) => {
                self.server = *server;
                self.window = self.window.limited_to(Duration::from_millis(*remaining_ms));
                self.phase = None;
                self.wake = None;
                self.selected = None;
            }
            LoopEvent::Task(TaskEvent::Effort {level, selector_ms}) => {
                if let Some(i) = LEVELS[..3].iter().position(|v| v == level) {
                    self.selected = Some(level);
                    self.choices[i] = self.choices[i].saturating_add(1);
                    self.selection_ms = self.selection_ms.saturating_add(*selector_ms);
                }
                self.phase = None;
                self.wake = None;
            }
            LoopEvent::StepStarted { .. } => {
                self.steps = self.steps.saturating_add(1);
                self.phase = None;
                self.selected = None;
                self.wake = None;
            }
            LoopEvent::Task(TaskEvent::Spent { output }) => {
                self.output = self.output.saturating_add((*output).max(0));
            }
            LoopEvent::Task(TaskEvent::Checkpoint) => self.phase = Some(tr("Checkpoint saved")),
            LoopEvent::Task(TaskEvent::Waiting { duration_ms }) => {
                self.wake = Some(tokio::time::Instant::now() + Duration::from_millis(*duration_ms));
            }
            LoopEvent::Task(TaskEvent::Verifying) => self.phase = Some(tr("Verifying the result")),
            LoopEvent::Task(TaskEvent::Expired) => self.window = self.window.limited_to(Duration::ZERO),
            LoopEvent::Task(TaskEvent::Resumed) | LoopEvent::TurnDelta(_) | LoopEvent::ReasoningDelta(_)
            | LoopEvent::ToolStarted { .. } | LoopEvent::ToolPreparing { .. } | LoopEvent::ToolPreview(Some(_)) => {
                self.phase = None;
                self.wake = None;
            }
            _ => {}
        }
    }

    pub fn activity(&self) -> Option<String> {
        if let Some(until) = self.wake {
            Some(tr_fill("Waiting · {time}", &[("time", &human_duration(until.saturating_duration_since(tokio::time::Instant::now())))]))
        } else {
            self.phase.map(str::to_owned)
        }
    }

    pub fn caption(&self) -> String {
        let label = if self.server { "FlashInference" } else { tr("Client") };
        let left = human_duration(self.window.remaining());
        tr_fill("Persistent · {host} · {time} left", &[("host",label),("time",&left)])
    }

    fn report(&self, running: bool) -> String {
        let label = if running { self.caption() } else if self.server { tr("Last task · FlashInference").into() } else { tr("Last task · client").into() };
        let steps = flashagent_tui::text::plural(self.steps as usize, "step", "steps");
        let count = tr_fill("{count} generated tokens", &[("count", &self.output.to_string())]);
        let mut lines = vec![label, format!("{steps} · {count}")];
        if self.choices != [0; 3] {
            let [low, high, xhigh] = self.choices;
            lines.push(tr_fill("Model choices · Low {low} · High {high} · XHigh {xhigh} · {ms} ms total", &[
                ("low",&low.to_string()),("high",&high.to_string()),("xhigh",&xhigh.to_string()),("ms",&self.selection_ms.to_string())]));
        }
        lines.join("\n")
    }
}

impl App {
    pub(crate) fn persistent_enabled(&self, source:&BackendSource) -> bool {
        self.config.persistent_mode || (hosted(source) && native_level(&self.current_effort) == "max")
    }

    pub(crate) fn dock_effort(&self, source: &BackendSource) -> String {
        if let Some(run) = self.persistent_run.as_ref().filter(|_| self.running) {
            if run.server {
                return run.selected.map_or_else(|| "Max".to_string(), |level| format!("Max → {}", title(level)));
            }
            return run.effort.clone();
        }
        if hosted(source) {
            if self.persistent_enabled(source) { "Max".to_string() } else { title(native_level(&self.current_effort)).to_owned() }
        } else {
            self.current_effort.clone()
        }
    }

    pub(crate) fn sync_task_provider(&mut self, source:&BackendSource) {
        let server = hosted(source);
        flashagent_tui::autocomplete::set_flash_inference(server);
        if server && self.config.active_orchestrator_preset().is_none() {
            self.current_effort = native_level(&self.current_effort).into();
        }
    }

    pub(crate) fn persistent_command(&mut self, cx: &LoopCtx<'_>, arg: &str) {
        match arg.trim().to_ascii_lowercase().as_str() {
            "" | "status" => {
                let host = if hosted(cx.source) { "FlashInference" } else { tr("Client") };
                let mode = if self.persistent_enabled(cx.source) { tr("Enabled") } else { tr("Disabled") };
                let mut text = tr_fill("New tasks · Persistent · {mode} · {host}", &[("mode",mode),("host",host)]);
                if let Some(run) = &self.persistent_run {
                    text.push('\n');
                    text.push_str(&run.report(self.running));
                }
                if arg.trim().is_empty() {
                    text.push('\n');
                    text.push_str(tr("/persistent <task> runs once · /persistent on, off or status"));
                    text.push('\n');
                    text.push_str(tr("Up to 24h while connected · current permissions · limits in Settings → Goal"));
                }
                self.chat.push_system(&text);
                self.renderer.mark_dirty();
            }
            _ if self.running || self.compacting => {
                self.notice(tr("A turn is running · use /persistent status or press Esc to interrupt"));
            }
            mode @ ("on" | "off") => {
                let on = mode == "on";
                self.config.persistent_mode = on;
                if !on && hosted(cx.source) && native_level(&self.current_effort) == "max" {
                    self.current_effort = "high".into();
                    self.config.thinking_effort = "high".into();
                }
                self.save_config();
                self.refresh_welcome_state(cx.source, cx.mascot_mood);
                self.notice(if on {tr("Persistent enabled for new tasks")} else {tr("Persistent disabled for new tasks")});
            }
            _ => self.start_persistent(cx, arg),
        }
    }
}
