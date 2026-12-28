use super::*;
use flashagent_tui::i18n::tr_fill;

/// Checking while a look may still answer; offline once one got nothing
/// (after a moment, so the face does not flash) or when none has answered
/// for half a minute.
pub(crate) fn server_mood(switching: bool, answered: bool, silent: bool, since_start: std::time::Duration) -> MascotMood {
    if switching {
        MascotMood::Checking
    } else if answered {
        MascotMood::Happy
    } else if (silent && since_start >= std::time::Duration::from_secs(2)) || since_start >= std::time::Duration::from_secs(30) {
        MascotMood::Offline
    } else {
        MascotMood::Checking
    }
}

impl App {
    /// The model's name as the screen shows it: the server's own name when it
    /// gave one, the id prettified when it did not. Every API call keeps the
    /// raw id; this is for eyes only.
    pub(crate) fn model_display(&self, source: &BackendSource, raw: &str) -> String {
        if raw.is_empty() {
            return raw.to_string();
        }
        source
            .discovery()
            .and_then(|disc| disc.model(raw).and_then(|m| m.display_name.clone()))
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| flashagent_tui::prettify_model_id(raw))
    }

    /// One event from the terminal, the agent loop or a background task.
    pub(crate) async fn on_ui_event(&mut self, cx: &mut LoopCtx<'_>, ev: UiEvent) -> Flow {
        match ev {
            UiEvent::BackgroundRecap { turn_id, session, recap, suggestion, title } => {
                // A recap asked about one session must not arrive in another:
                // the switch aborts the task, but an answer already sent is
                // already on its way. Compared by the id, not by turn counts,
                // which mean something in every session.
                if session == cx.session_id.as_str() {
                    self.on_recap(cx, turn_id, &recap, suggestion, title);
                }
            }
            UiEvent::MemorySummary(result) => self.on_memory_summary(result),
            UiEvent::UsageLimits { provider, outcome } => {
                if let Some(Overlay::Usage(view)) = self.overlay.as_mut() {
                    view.set_limits(provider, outcome);
                    self.renderer.mark_dirty();
                }
            }
            UiEvent::ImageCostFailed { model } => self.image_cost_failed(&model),
            UiEvent::ImageCost { model, per_pixel, fixed } => {
                self.image_costs.set(&model, flashagent_tui::image_cost::ImageCost { per_pixel, fixed });
                self.image_costs.save();
                self.image_cost_probe = None;
                self.renderer.mark_dirty();
            }
            UiEvent::ToolTestResult(verdict) => {
                match self.settings_view_mut() {
                    Some(s) => s.tool_test_status = Some(verdict),
                    None => self.notice(tr_fill("Tool test: {verdict}", &[("verdict", &verdict)])),
                }
                self.renderer.mark_dirty();
            }
            UiEvent::ProviderModelsLoaded { provider, models } => {
                match self.overlay.as_mut() {
                    Some(Overlay::Orchestrator(view)) => {
                        view.set_provider_models(&provider, models);
                        self.renderer.mark_dirty();
                    }
                    Some(Overlay::Subagents(view)) => {
                        view.set_provider_models(&provider, models);
                        self.renderer.mark_dirty();
                    }
                    _ => {}
                }
            }
            UiEvent::ProviderReady { url, discovery } => {
                self.provider_ready(cx, &url, discovery);
                self.renderer.mark_dirty();
            }
            // From a server the client has since left (a provider switch after
            // startup's first look), or overtaken by a switch under way.
            UiEvent::ServerDiscovered(disc) if self.provider_switch.is_some() || disc.base_url != cx.source.0.base_url() => {}
            UiEvent::ServerDiscovered(disc) => {
                self.server_silent = false;
                self.on_server_discovered(cx, disc);
                self.renderer.mark_dirty();
            }
            UiEvent::Retry { generation } => {
                if generation == self.retry_generation && self.retry_after_error && !self.running {
                    self.resume_failed_turn(cx);
                    self.renderer.mark_dirty();
                }
            }
            UiEvent::UserNotice { level, text } => {
                let heading = match level.as_str() {
                    "success" => "[ok] ",
                    "warning" => "[!] ",
                    "error" => "[x] ",
                    _ => "",
                };
                self.chat.push_system(&format!("  {heading}{text}"));
                self.renderer.mark_dirty();
            }
            UiEvent::ServerSilent(url) => {
                self.server_silent = self.provider_switch.is_none() && url == cx.source.0.base_url();
                self.renderer.mark_dirty();
            }
            UiEvent::CompactionDelta(delta) => {
                self.chat.append_compaction_delta(&delta);
                self.renderer.mark_dirty();
            }
            UiEvent::CompactionReset => {
                self.chat.restart_compaction_card();
                self.renderer.mark_dirty();
            }
            UiEvent::Compacted { session, epoch, history, card } => self.on_compacted(cx, &session, epoch, history, card),
            UiEvent::Loop { turn_id, event } => {
                self.on_loop_event(cx, turn_id, &event);
                self.renderer.mark_dirty();
            }
            UiEvent::Finished { turn_id, result } => {
                let flow = self.finish_turn(cx, turn_id, result).await;
                self.renderer.mark_dirty();
                return flow;
            }
            UiEvent::Resize(cols, rows) => {
                self.handle_resize(cols, rows, cx.source, cx.mascot_mood);
            }
            UiEvent::Mouse(m) => self.on_mouse(cx, m).await,
            UiEvent::Paste(pasted) => {
                self.postpone_recap();
                self.on_paste(cx, &pasted);
                self.renderer.mark_dirty();
            }
            UiEvent::TaskEnded(notice) => {
                self.on_task_ended(cx, notice);
                self.renderer.mark_dirty();
            }
            UiEvent::SubagentEvent(event) => {
                self.on_subagent_event(&event);
                self.renderer.mark_dirty();
            }
            UiEvent::SubagentOutbound(out) => {
                self.on_subagent_outbound(cx, out);
                self.renderer.mark_dirty();
            }
            UiEvent::Key(code, mods) => {
                self.postpone_recap();
                let flow = match self.handle_overlay_key(cx, code, mods).await {
                    Flow::Next => self.handle_key(cx, code, mods).await,
                    claimed => claimed,
                };
                self.renderer.mark_dirty();
                if matches!(flow, Flow::Quit) && !self.quit_confirmed(cx) {
                    return Flow::Continue;
                }
                return flow;
            }
        }
        Flow::Next
    }

    /// The face shows whether the model server answered. Discovery reruns,
    /// so starting the server later turns it around on its own. Offline once
    /// a look got no answer, not merely because it is slow: a cloud API's
    /// model list can take longer than a few seconds, and was reported down.
    pub(crate) fn server_mood(&self, source: &BackendSource, started_at: std::time::Instant) -> MascotMood {
        server_mood(self.provider_switch.is_some(), source.has_discovery(), self.server_silent, started_at.elapsed())
    }

    /// An unreachable server is announced once, and taken back when it answers.
    pub(crate) fn announce_mood(&mut self, mood: MascotMood, _source: &BackendSource) {
        if mood == self.announced_mood {
            return;
        }
        let previous = std::mem::replace(&mut self.announced_mood, mood);
        match mood {
            MascotMood::Offline => {
                let width = self.last_term_size.0 as usize;
                let action = tr("/provider picks another");
                let head = offline_notice();
                let room = width.saturating_sub(visible_width(head) + visible_width(action) + 7);
                let provider = flashagent_tui::truncate_middle(&self.config.active_profile().name, room);
                let text = if room >= 5 {
                    format!("{head} {provider} · {action}")
                } else {
                    format!("{} · /provider", tr("No model list"))
                };
                self.say(BackgroundNotice::fading(text, 8).warning());
            }
            MascotMood::Happy => {
                // The server answered: the "no answer" notice is no longer true,
                // however it got there. Coming from Offline say so briefly;
                // otherwise just take the stale notice away.
                if previous == MascotMood::Offline {
                    self.say(BackgroundNotice::fading(
                        flashagent_tui::i18n::tr_fill("Model server is answering \u{b7} {model}", &[("model", &self.current_model)]),
                        5,
                    ));
                } else if self.background.as_ref().is_some_and(|b| b.text.starts_with(offline_notice())) {
                    self.background = None;
                    self.renderer.mark_dirty();
                }
            }
            _ => {}
        }
    }

    /// Only while the prompt is a command and nothing else has the keyboard.
    pub(crate) fn autocomplete_popup(&self, gate: &TuiGate, question_gate: &TuiQuestionGate) -> Option<AutocompletePopup> {
        if self.running || !self.input.starts_with('/') || self.overlay.is_some() || gate.pending().is_some() || question_gate.pending().is_some() {
            return None;
        }
        AutocompletePopup::for_input(&self.input, std::path::Path::new("."), self.autocomplete_idx)
    }

    pub(crate) fn on_channel_target(&mut self, target: ChannelTarget) {
        if let Some(sw) = self.channel_switch.as_mut() {
            sw.target = target;
            self.renderer.mark_dirty();
        }
    }

    pub(crate) fn on_update_notice(&mut self, notice: UpdateNotice) {
        match notice {
            UpdateNotice::Available { version, asset_name, download_url, checksums_url } => {
                self.pending_update = Some((version.clone(), asset_name, download_url, checksums_url));
                self.say(BackgroundNotice::sticky(tr_fill(
                    "Update available: {version} · /update installs it",
                    &[("version", &version)],
                )));
                if let Some(s) = self.settings_view_mut() {
                    s.update_check_status = Some(flashagent_tui::i18n::tr("Available: {version} (/update)").to_string());
                }
            }
            UpdateNotice::Progress { version, stage } => {
                // Kept either way, so /update can show a download that started unasked.
                if self.update_watched {
                    BackgroundNotice::update_sticky(&mut self.background, update_progress_line(&version, stage));
                }
                self.update_progress = Some((version, stage));
            }
            UpdateNotice::Ready { version } => {
                self.pending_update = None;
                self.update_progress = None;
                self.update_watched = false;
                self.say(BackgroundNotice::sticky(flashagent_tui::i18n::tr_fill(
                    "Updated to {version} \u{b7} restart FlashAgent to use it",
                    &[("version", &version)]
                )));
                if let Some(s) = self.settings_view_mut() {
                    s.update_check_status = Some(flashagent_tui::i18n::tr("Ready: {version} (restart to apply)").to_string());
                }
            }
            UpdateNotice::UpToDate { version } => {
                if let Some(s) = self.settings_view_mut() {
                    s.update_check_status = Some(flashagent_tui::i18n::tr_fill("Up to date ({version})", &[("version", &version)]));
                }
                if std::mem::take(&mut self.update_watched) {
                    let on_stable = self.config.update_channel == flashagent_core::config::UpdateChannel::Stable;
                    self.say(BackgroundNotice::fading(Self::up_to_date_line(&version, on_stable), 6));
                }
            }
            UpdateNotice::Failed { error } => {
                self.update_progress = None;
                if let Some(s) = self.settings_view_mut() {
                    s.update_check_status = Some(format!("Error: {error}"));
                }
                if std::mem::take(&mut self.update_watched) {
                    self.say(
                        BackgroundNotice::fading(
                            tr_fill(
                                "Update failed: {error}",
                                &[("error", &flashagent_tui::truncate_middle(&error, 90))],
                            ),
                            10,
                        )
                        .warning(),
                    );
                }
            }
        }
        self.renderer.mark_dirty();
    }

    /// Single source of truth for terminal resize handling so `last_term_size`
    /// is never pre-updated before welcome state refreshes.
    fn handle_resize(&mut self, cols: u16, rows: u16, source: &BackendSource, mascot_mood: MascotMood) {
        let term_resized = (cols, rows) != self.last_term_size;
        self.last_term_size = (cols, rows);
        if term_resized {
            self.animate_welcome(source, mascot_mood, Some(cols as usize), None);
        }
        self.renderer.request_reprint();
    }

    /// The idle clock: expiring notices, a turn that would not
    /// stop, and the welcome card while the conversation has not started.
    pub(crate) fn on_tick(&mut self, cx: &LoopCtx<'_>) {
        self.tick_n += 1;
        // A trackpad flick arrives as a burst; what is left of it is spent here so
        // it glides instead of stopping at the last event.
        if self.settle_wheel() {
            self.renderer.mark_dirty();
        }
        // A question that timed out (a /goal one after 120 s) goes without a
        // key; its selection and half-written answer must not open the next.
        if cx.question_gate.pending().is_none() {
            self.question_ui_state = QuestionUiState::default();
        }
        if self.background.as_ref().is_some_and(BackgroundNotice::expired) {
            self.background = None;
            self.renderer.mark_dirty();
        }
        if self.running && self.cancel_requested.is_some_and(|t| t.elapsed() > std::time::Duration::from_secs(3)) {
            self.abort_stuck_turn(cx);
        }
        // Periodic fallback poll (~1.3s) for terminals that do not deliver Resize events.
        if self.tick_n.is_multiple_of(16) {
            let (cols, rows) = crossterm::terminal::size().unwrap_or(self.last_term_size);
            if (cols, rows) != self.last_term_size {
                self.handle_resize(cols, rows, cx.source, cx.mascot_mood);
            }
        }
        // Rebuilt only on ticks where the card actually looks different.
        let mood_changed = cx.mascot_mood != self.last_mascot_mood;
        self.last_mascot_mood = cx.mascot_mood;
        if !self.running
            && !self.chat.has_user_message()
            && (mood_changed || flashagent_tui::mascot_needs_repaint(self.tick_n))
        {
            self.animate_welcome(cx.source, cx.mascot_mood, Some(self.last_term_size.0 as usize), None);
        }
    }

    /// The loop did not wind down in time (a tool ignoring cancellation). History
    /// keeps the prompt but not the partial turn, and the user is told.
    fn abort_stuck_turn(&mut self, cx: &LoopCtx<'_>) {
        if let Some(handle) = self.active_turn_handle.take() {
            handle.abort();
        }
        self.running = false;
        self.active_usage_role = flashagent_core::UsageRole::Main;
        self.active_usage_provider = None;
        self.active_usage_model = None;
        self.restore_unsent_steering();
        self.turn_started = None;
        self.cancel_requested = None;
        self.aborted_turn = Some(self.turn_counter);
        self.inflight_tool_args.clear();
        self.chat.abandon_compaction_card(flashagent_tui::i18n::tr("the turn was abandoned before the summary landed"));
        self.mid_turn_report = None;
        // The turn's own history, dropped with the turn. Left set, the next
        // turn's autosave_during_turn wrote this one back over the session file
        // for as long as it kept running: the abandoned turn's half steps
        // resurrected behind the new one.
        self.turn_history = None;
        flashagent_core::mark_cut_short(&mut self.history, flashagent_core::CutShort::Abandoned);
        self.bump_history_epoch();
        // A turn that will not wind down is a turn whose tools have already
        // changed files, and the note that tells the next one to check them is
        // the part that must not be lost with the process.
        self.autosave(cx.session_id, cx.cwd_display);
        self.task_inbox.turn_aborted();
        self.flush_task_lines();
        self.token_tracker.on_finished();
        // The same handback as any other ending: a run that would not wind
        // down is a run that ended, and the app must not stay in its mode.
        if self.end_goal(cx, DoneReason::Cancelled) {
            self.apply_personality();
        }
        self.chat.on_event(&LoopEvent::Done(DoneReason::Cancelled));
        self.flash_turn_end(Some(DoneReason::Cancelled));
        self.custom_placeholder = Some(flashagent_tui::i18n::tr("Turn aborted; its partial output was not kept in the model context").to_string());
        self.renderer.mark_dirty();
    }

    /// Asks the server again what it runs, unless a turn or another look is
    /// already talking to it.
    pub(crate) fn poll_server(&mut self, cx: &LoopCtx<'_>) {
        self.warm_prompt_cache(cx.source, cx.perm);
        if !should_poll_server(self.running, cx.source.0.requests_in_flight(), cx.is_discovering.load(Ordering::Relaxed)) {
            return;
        }
        cx.is_discovering.store(true, Ordering::Relaxed);
        let source = cx.source.clone();
        let tx = cx.tx.clone();
        let flag = cx.is_discovering.clone();
        tokio::spawn(async move {
            let url = source.0.base_url();
            let _ = tx.send(match source.discover_server().await {
                Some(disc) => UiEvent::ServerDiscovered(disc),
                None => UiEvent::ServerSilent(url),
            });
            flag.store(false, Ordering::Relaxed);
        });
    }

    /// The compaction task came back with the history it was given, shortened
    /// or untouched. The card in the transcript carries the result, so there is
    /// no second status line under the prompt to keep.
    pub(crate) fn on_compacted(
        &mut self,
        cx: &LoopCtx<'_>,
        session: &str,
        epoch: u64,
        history: Vec<ChatMessage>,
        card: Result<CompactionResult, String>,
    ) {
        // The compaction task outlives the screen it was started from: a result
        // for a session that is no longer open or whose history moved on is dropped.
        let window_after = card.as_ref().ok().map(|card| card.window_after).filter(|after| *after > 0);
        if !self.apply_compaction_result(session, cx.session_id, epoch, history, card, cx.cwd_display) {
            return;
        }
        update_context_usage(&self.current_model, &mut self.context_usage, &self.history, &self.memory_block, &self.chat, cx.perm);
        // The card named the window it left behind, and the bar stands on that
        // number until the server reports again: the rule under the summary and
        // the gauge then say the same thing instead of almost the same thing.
        if let Some(after) = window_after {
            self.context_usage.server_seen = Some(after);
            self.context_usage.server_baseline = Some(self.context_usage.local_used());
        }
        // Whatever was typed while compaction ran goes out now (whether the
        // summary was saved or not) as steering if a turn is under way, or a
        // fresh turn otherwise.
        self.send_queued_after_compaction(cx);
    }

    /// Applies a result made for the open session and matching history epoch,
    /// and drops stale ones. Never overwrites `self.history` on error/cancel
    /// or after `history_epoch` advanced.
    pub(crate) fn apply_compaction_result(
        &mut self,
        produced_for: &str,
        open: &str,
        epoch: u64,
        history: Vec<ChatMessage>,
        card: Result<CompactionResult, String>,
        cwd_display: &str,
    ) -> bool {
        if produced_for != open || epoch != self.history_epoch {
            return false;
        }
        self.compacting = false;
        self.compaction_cancel = None;
        match card {
            Ok(result) => {
                self.history = history;
                self.bump_history_epoch();
                self.record_compaction(result);
                // On disk now, not at the next turn or at the exit: a machine that
                // loses power here used to lose the compaction with it, and the
                // conversation came back as it was before the summary.
                self.autosave(open, cwd_display);
            }
            Err(reason) => {
                self.chat.fail_compaction_card(&reason);
                self.renderer.mark_dirty();
            }
        }
        true
    }

    /// A cost probe that failed frees the model it was for, so the next picture
    /// asks again. Only the model in flight can be freed: a late failure for an
    /// older one must not free the probe of the current picture.
    pub(crate) fn image_cost_failed(&mut self, model: &str) {
        if self.image_cost_probe.as_deref() == Some(model) {
            self.image_cost_probe = None;
        }
    }

    /// Every successful compaction retires the old request's count and keeps
    /// the replaced turns, whether it ran by command, between turns or mid-turn.
    pub(crate) fn record_compaction(&mut self, result: CompactionResult) {
        // Mid-turn the core publishes the shortened handle before its event.
        if let Some(history) = &self.turn_history {
            self.history = history.snapshot();
            self.bump_history_epoch();
        }
        self.chat.finish_compaction_card(&result);
        self.archive.extend(result.archive);
        self.chat.forget_counted_context();
        self.context_usage.invalidate_server();
        self.renderer.mark_dirty();
    }

    /// The model a discovery answers for. A cloud listing names no active model
    /// but does name the one in use, and resolving by name is what stops the
    /// 131k fallback from outliving the discovery: corrected only on the
    /// active_model branch, a 1M model on OpenRouter stayed at 128k and
    /// compacted against a third of the window it actually had.
    pub(crate) fn resolve_discovered_model(
        disc: &flashagent_llm::ServerDiscovery,
        current: &str,
    ) -> Option<flashagent_llm::DiscoveredModel> {
        disc.active_model.clone().or_else(|| disc.model(current).cloned())
    }

    pub(crate) fn on_server_discovered(&mut self, cx: &LoopCtx<'_>, disc: flashagent_llm::ServerDiscovery) {
        self.available_models = flashagent_tui::providers::offered_models(&disc);
        // A cloud listing names no loaded model, so the one above never
        // renames `models/gemini-…`, saved that way, when the listing is late.
        if let Some(listed) = disc.active_model.is_none().then(|| flashagent_tui::providers::listed_name(&self.current_model, &disc)).flatten() {
            self.current_model = listed;
            cx.source.set_model(&self.current_model);
            if self.on_active_provider(cx.source) {
                self.config.active_profile_mut().model = self.current_model.clone();
                self.save_config();
            }
            self.refresh_welcome_state(cx.source, cx.mascot_mood);
            self.renderer.mark_dirty();
        }
        // Kept rather than swapped for a model that would be billed instead,
        // so the user hears about it before the first request fails.
        if disc.active_model.is_none() && self.on_active_provider(cx.source) && self.config.endpoint().api_key.is_some() && !self.current_model.is_empty() && disc.model(&self.current_model).is_none() {
            self.custom_placeholder = Some(tr_fill(
                "{name} does not list {model} · F3 picks one of its models",
                &[("name", &self.config.active_profile().name), ("model", &self.current_model)],
            ));
            self.suggested_prompt = None;
            self.renderer.mark_dirty();
        }
        self.sync_task_provider(cx.source);
        // A cloud listing names no active model, but it does name the one in use.
        let resolved = Self::resolve_discovered_model(&disc, &self.current_model);
        if let Some(active) = resolved {
            let new_ctx_len = active.prompt_budget().or(self.config.active_profile().context_window).unwrap_or(0);
            let new_ctx_disp = active.context_display();
            let model_changed = active.id != self.current_model;
            let ctx_changed = self.context_usage.total_capacity != new_ctx_len || self.current_context != new_ctx_disp;

            if model_changed || ctx_changed {
                let old_m = self.current_model.clone();
                let old_ctx_len = self.context_usage.total_capacity;
                self.current_model = active.id.clone();
                self.current_context = new_ctx_disp;
                self.context_usage.total_capacity = new_ctx_len;
                cx.tools_arc.set_prompt_tokens(self.prompt_tokens);
                cx.source.set_model(&self.current_model);
                // The schemas are counted for this model, not for whatever was
                // in use when the window was first read.
                cx.tools_arc.set_model_name(&self.current_model);
                cx.source.set_effort_bias(self.effort_memory.steps(&self.current_model));
                cx.tools_arc.set_vision_supported(model_sees_images(cx.source, &self.current_model));
                update_context_usage(&self.current_model, &mut self.context_usage, &self.history, &self.memory_block, &self.chat, cx.perm);

                // Only for the provider the client talks to: another's model
                // must not be written beside it.
                if model_changed && self.on_active_provider(cx.source) {
                    self.config.active_profile_mut().model = self.current_model.clone();
                    self.save_config();
                }
                if model_changed {
                    // The effort is the user's choice. A non-reasoning model just gets no
                    // thinking fields; turning "auto" into "off" here lost it for later models.
                    if self.current_effort.is_empty() {
                        self.current_effort = "auto".to_string();
                    }
                }

                self.refresh_welcome_state(cx.source, cx.mascot_mood);
                let ctx_tag = self.current_context.clone().unwrap_or_default();

                if model_changed {
                    let msg = tr_fill(
                        "Server active model switched: {old} -> {new}",
                        &[("old", &old_m), ("new", &self.current_model)],
                    );
                    self.custom_placeholder = Some(msg);
                    self.suggested_prompt = None;
                } else if ctx_changed {
                    let old_formatted = ContextUsage::format_tokens(old_ctx_len);
                    let new_formatted = ContextUsage::format_tokens(new_ctx_len);
                    let msg = tr_fill(
                        "Model context capacity: {old} -> {new} ({tag})",
                        &[("old", &old_formatted), ("new", &new_formatted), ("tag", &ctx_tag)],
                    );
                    self.custom_placeholder = Some(msg);
                    self.suggested_prompt = None;
                }
                self.renderer.mark_dirty();
            }
        }
        self.warm_prompt_cache(cx.source, cx.perm);
    }

    fn on_recap(&mut self, cx: &LoopCtx<'_>, turn_id: u64, recap: &str, suggestion: Option<String>, title: Option<String>) {
        let formatted = format!("  \x1b[38;2;155;165;180mrecap:\x1b[0m \x1b[38;2;225;230;240m{recap}\x1b[0m");
        // The ordinal of the user message the recap is about; regenerate and steering
        // make turn_counter drift.
        let current_turn = self.chat.user_turn_count() as u64;
        // The session takes its name from the first recap that offers one. A later
        // one would rename work the picker already shows under this name. A recap
        // of a turn the screen no longer holds (`/clear`, `/rewind` shrank the
        // count) names a conversation the file will not keep.
        if self.session_title.is_none() && turn_id <= current_turn {
            let named = title.is_some();
            self.session_title = title;
            // The file takes the name now, not only on the way out: a crash or a
            // second window should not list this conversation under its prompt.
            if named {
                self.autosave(cx.session_id, cx.cwd_display);
            }
        }
        if turn_id == current_turn {
            self.chat.update_or_push_turn_system("recap:", &formatted);
            self.latest_suggestion = suggestion.clone();
            self.custom_placeholder = None;
            if self.input.is_empty() && self.active_turn_handle.is_none() {
                self.suggested_prompt = suggestion;
            }
            self.renderer.mark_dirty();
        } else if turn_id < current_turn {
            self.chat.attach_turn_recap(turn_id, &formatted);
            self.renderer.mark_dirty();
        }
    }

    fn on_memory_summary(&mut self, result: Result<flashagent_tui::memory_view::MemorySummary, String>) {
        if let Ok(summary) = &result {
            save_summary(summary);
        }
        if let Some(Overlay::Memory(modal)) = self.overlay.as_mut() {
            modal.summary = match result {
                Ok(summary) => flashagent_tui::memory_view::SummaryState::Ready(summary),
                Err(why) => flashagent_tui::memory_view::SummaryState::Failed(why),
            };
        }
        self.renderer.mark_dirty();
    }

    fn on_loop_event(&mut self, cx: &LoopCtx<'_>, turn_id: u64, e: &LoopEvent) {
        // Late events of an aborted or superseded turn.
        if turn_id != self.turn_counter || self.aborted_turn == Some(turn_id) {
            return;
        }
        self.track_turn(e);
        self.track_goal(cx.cwd, e);
        // A tool call is where the work of a turn actually lands: a read, an
        // edit, a command. Written down as it happens (throttled), so a machine
        // that loses power does not take the work with it. Reported live: a
        // session saved only after the turn ended kept nothing of a turn that
        // never finished.
        if matches!(e, LoopEvent::ToolFinished { .. }) {
            self.autosave_during_turn(cx);
        }
        // The real diff is taken now, while the file still is what the call
        // expects: once the edit lands, its old_string is gone and the change
        // cannot be worked out from the files afterwards.
        if let LoopEvent::ToolStarted { id, name, args_json, .. } = e {
            let call = flashagent_llm::ToolCall { id: String::new(), name: name.clone(), args_json: args_json.clone() };
            let diff = flashagent_core::WritePreview::write_preview(cx.tools_arc.as_ref(), &call);
            self.chat.tool_started_id(id, name, args_json, diff);
        } else {
            self.chat.on_event(e);
        }
        if let LoopEvent::RoleSwitched { role, model, effort, .. } = e {
            let role_title = if role == "executor" {
                flashagent_tui::i18n::tr("Executor")
            } else {
                flashagent_tui::i18n::tr("Planner")
            };
            let eff = if effort.trim().is_empty() { "auto" } else { effort.trim() };
            let label = if model.trim().is_empty() {
                format!("{role_title} ({eff})")
            } else {
                format!("{role_title} \u{b7} {} ({eff})", flashagent_tui::prettify_model_id(model))
            };
            self.chat.push_model_notice(&label);
            self.renderer.mark_dirty();
        }
        if self.chat.take_needs_reprint() {
            self.renderer.mark_dirty();
        }
        // Avoid O(T^2) full BPE recount on every streaming delta; `track_turn`
        // bumps streaming tokens incrementally and non-delta boundaries reconcile.
        if !matches!(
            e,
            LoopEvent::TurnDelta(_) | LoopEvent::ReasoningDelta(_) | LoopEvent::ToolPreparing { .. }
                | LoopEvent::ToolPreview(_) | LoopEvent::Task(_)
        ) {
            update_context_usage(&self.current_model, &mut self.context_usage, &self.history, &self.memory_block, &self.chat, cx.perm);
        }
    }

    /// The live phase, the token rate and what the turn did, for the status
    /// line and the effort memory.
    fn track_turn(&mut self, e: &LoopEvent) {
        if let Some(run) = &mut self.persistent_run { run.track(e); }
        match e {
            LoopEvent::TurnDelta(text) => {
                let added = self.token_tracker.on_delta(text);
                self.context_usage.assistant_tokens = self.context_usage.assistant_tokens.saturating_add_signed(added);
                self.turn_outcome.answer_chars += text.chars().count();
                self.turn_phase = TurnPhase::Writing;
            }
            LoopEvent::ReasoningDelta(text) => {
                let added = self.token_tracker.on_stream_delta(text, true);
                self.context_usage.reasoning_tokens = self.context_usage.reasoning_tokens.saturating_add_signed(added);
                self.turn_outcome.reasoning_chars += text.chars().count();
                self.turn_phase = TurnPhase::Thinking;
            }
            LoopEvent::ToolPreview(None) => {
                if self.turn_phase == TurnPhase::Preparing { self.turn_phase = TurnPhase::Waiting; }
            }
            LoopEvent::ToolPreparing { .. } | LoopEvent::ToolPreview(Some(_)) => {
                self.turn_phase = TurnPhase::Preparing;
                // The server is writing the call's arguments: the prompt was
                // read and the answer has begun.
                self.token_tracker.on_first_output();
            }
            LoopEvent::ToolStarted { id, name, args_json, .. } => {
                self.inflight_tool_args.insert(id.clone(), args_json.clone());
                self.turn_outcome.tool_calls += 1;
                // The model answered — with a call instead of prose. The prefill
                // line ends here either way; without this it counted on through
                // the whole call.
                self.token_tracker.on_first_output();
                self.token_tracker.on_tool_call(name, args_json);
                self.turn_phase = TurnPhase::Tool;
            }
            LoopEvent::ToolFinished { id, name, is_error, result, .. } => {
                let args_json = self.inflight_tool_args.remove(id);
                if *is_error {
                    self.turn_outcome.failed_tools += 1;
                }
                // Memory is written unasked, so it is announced, on the line under the input.
                let wrote_memory = name == "memory"
                    && result.as_deref().is_some_and(|r| {
                        ["Created ", "Replaced ", "Inserted ", "Deleted ", "Renamed ", "Imported "]
                            .iter()
                            .any(|prefix| r.starts_with(prefix))
                    });
                if wrote_memory && !*is_error {
                    if let Some(said) = result.as_deref().and_then(|r| r.lines().next()) {
                        self.say(BackgroundNotice::fading(
                            tr_fill("{said}  ·  /memory to see or change it", &[("said", said)]),
                            10,
                        ));
                    }
                }
                // The plan belongs to the session, not to a /goal run: a model
                // that planned a long task in ordinary chat shows it the same
                // way, updated in place as it works through the steps. The box
                // in the corner holds the plan when it fits; the transcript
                // keeps one short line then, and the whole checklist only when
                // the box has no room.
                if !*is_error && matches!(name.as_str(), "plan" | "update_plan") {
                    if let Some(args) = args_json.as_deref() {
                        if let Some(action) = flashagent_tools::plan_tool::parse_plan_args(args) {
                            if flashagent_tools::plan_tool::apply_plan_action(&mut self.plan, action) {
                                self.plan_hidden = false;
                                let (w, h) = self.last_term_size;
                                let block = if self.plan.is_empty() {
                                    format!("plan: {}", flashagent_tui::i18n::tr("cleared"))
                                } else if crate::render::plan_box_size(w as usize, h as usize, &self.plan).is_some() {
                                    flashagent_tools::plan_tool::format_plan_summary(&self.plan)
                                } else {
                                    format_plan(&self.plan)
                                };
                                self.chat.update_or_push_turn_system("plan:", &block);
                                self.renderer.mark_dirty();
                            }
                        }
                    }
                }
                self.turn_phase = TurnPhase::AfterTool;
            }
            LoopEvent::StepStarted { step, .. } => {
                self.token_tracker.on_request_start();
                self.context_request_tokens = self.context_usage.local_used();
                if *step > 1 {
                    self.turn_phase = TurnPhase::AfterTool;
                }
            }
            LoopEvent::RoleSwitched { role, provider, model, .. } => {
                self.active_usage_role = if role == "executor" {
                    flashagent_core::UsageRole::Executor
                } else {
                    flashagent_core::UsageRole::Planner
                };
                self.active_usage_provider = (!provider.trim().is_empty()).then(|| provider.clone());
                self.active_usage_model = (!model.trim().is_empty()).then(|| model.clone());
            }
            LoopEvent::ExecutorContext { used, capacity, mode, model } => {
                self.executor_context = Some(ExecutorContextState {
                    used: *used,
                    capacity: *capacity,
                    mode: mode.clone(),
                    model: model.clone(),
                });
            }
            LoopEvent::Usage(u) => {
                self.token_tracker.on_usage(u);
                // What the server read is the one honest size of the prompt: it
                // holds what stands in front of the conversation that the app
                // cannot count: a proxy's own system, tools and memory, the
                // chat template. Executor's separate window does not overwrite Planner's.
                if self.active_usage_role != flashagent_core::UsageRole::Executor {
                    if let Some(p) = u.prompt.filter(|p| *p > 0) {
                        self.context_usage.server_seen = Some(p as usize);
                        self.context_usage.server_baseline = Some(self.context_request_tokens);
                    }
                }
                // Only what the server priced. A local backend reports nothing,
                // and the ledger stays silent rather than inventing a bill.
                let provider = self
                    .active_usage_provider
                    .clone()
                    .unwrap_or_else(|| self.config.active_profile().name.clone());
                let model = self
                    .active_usage_model
                    .clone()
                    .unwrap_or_else(|| self.current_model.clone());
                self.cost.record_usage_for_role(self.active_usage_role, &provider, &model, u);
                self.record_usage_history(&provider, &model, u);
                if let Some(ledger) = self.goal_ledger.as_mut().or_else(|| self.persistent_run.as_mut()?.report_ledger.as_mut()) {
                    ledger.record_cost(&provider, u.cost);
                }
            }
            // A running turn is about to summarize itself. The card says why
            // the turn is quiet for a while, and stays in the transcript as
            // the record of what the model now remembers.
            LoopEvent::CompactionStarted => {
                self.chat.start_compaction_card();
                self.renderer.mark_dirty();
            }
            // A kept summary can save zero after its retained prompt and wrapper
            // are counted. The report distinguishes that success from a failure.
            LoopEvent::Compacted { saved } => {
                let report = self
                    .mid_turn_report
                    .as_ref()
                    .and_then(|slot| slot.lock().ok().and_then(|mut slot| slot.take()));
                match report {
                    Some(Ok(result)) => self.record_compaction(result),
                    Some(Err(reason)) => self.chat.fail_compaction_card(&reason),
                    None if *saved == 0 => self.chat.fail_compaction_card(flashagent_tui::i18n::tr("the conversation is unchanged and the window is still full")),
                    None => self.chat.fail_compaction_card(flashagent_tui::i18n::tr("the summary was not kept")),
                }
                self.renderer.mark_dirty();
            }
            LoopEvent::SteeringInjected(directive) if self.task_inbox.injected(directive) => {
                self.flush_task_lines();
                self.renderer.mark_dirty();
            }
            LoopEvent::SteeringInjected(directive) => {
                if let Some(pos) = self.pending_steers.iter().position(|(text, _)| text == directive) {
                    self.pending_steers.remove(pos);
                } else if !self.pending_steers.is_empty() {
                    self.pending_steers.remove(0);
                }
                self.renderer.mark_dirty();
            }
            _ => {}
        }
    }

    /// A /goal's plan and its milestone commits.
    fn track_goal(&mut self, cwd: &std::path::Path, e: &LoopEvent) {
        let Some(ledger) = self.goal_ledger.as_mut() else { return };
        let plan_changed = ledger.on_event(e);
        if plan_changed {
            // The box in the corner reads one plan, whoever updated it: the
            // goal ledger's copy is mirrored here so both paths feed it.
            self.plan = ledger.plan().to_vec();
            self.plan_hidden = false;
            let (w, h) = self.last_term_size;
            let block = if crate::render::plan_box_size(w as usize, h as usize, ledger.plan()).is_some() {
                flashagent_tools::plan_tool::format_plan_summary(ledger.plan())
            } else {
                format_plan(ledger.plan())
            };
            self.chat.update_or_push_turn_system("plan:", &block);
            self.renderer.mark_dirty();
        }
        if let LoopEvent::StepStarted { step, .. } = e {
            self.renderer.mark_dirty();
            let completed = step.saturating_sub(1);
            if completed > 0 && completed % MILESTONE_COMMIT_INTERVAL == 0 {
                if let Some(note) = commit_goal_milestone(ledger, cwd, completed) {
                    self.chat.push_system(&note);
                    self.renderer.mark_dirty();
                }
            }
        }
    }

    /// What the welcome card's buttons do. The keys among them act exactly as
    /// pressed keys would; the commands land in the composer for the user to
    /// finish and send.
    pub(crate) fn welcome_button(&mut self, cx: &LoopCtx<'_>, button: flashagent_tui::WelcomeButton) {
        use flashagent_tui::WelcomeButton;
        match button {
            // Swift is the door to Settings, same as Tab on an empty prompt.
            WelcomeButton::Mascot | WelcomeButton::Settings => self.open_settings(cx),
            WelcomeButton::Orchestrator => self.open_orchestrator_view(cx),
            WelcomeButton::Model | WelcomeButton::ModelKey => self.open_model_menu(cx.source),
            WelcomeButton::Provider => self.open_overlay(Overlay::Provider(flashagent_tui::providers::provider_menu(&self.config))),
            WelcomeButton::Effort => self.open_effort_menu(cx.source),
            WelcomeButton::Palette => self.open_palette(),
            WelcomeButton::Context => {
                self.open_context_modal(cx);
            }
            WelcomeButton::Verbose => self.cycle_verbose(),
            WelcomeButton::PasteImage => self.paste_clipboard(cx),
            WelcomeButton::Regen => {
                // A click is the key: while an answer is being written the key
                // refuses, and the card used to start a second turn under it.
                if self.running {
                    self.may_regenerate();
                } else if !self.regenerate(cx) {
                    self.copy_toast = Some((tr("No previous turn to regenerate").to_string(), std::time::Instant::now()));
                }
            }
            WelcomeButton::Resume => self.open_session_picker(cx.cwd_display, cx.session_id),
            WelcomeButton::Goal => self.type_command("/goal "),
            WelcomeButton::Help => self.type_command("/help"),
        }
        self.renderer.mark_dirty();
    }

    /// Tab on an empty prompt opens Settings; the mascot and the Tab button
    /// open the same screen.
    pub(crate) fn open_settings(&mut self, cx: &LoopCtx<'_>) {
        let view = self.runtime_settings(cx.perm.state().mode(), cx.source);
        self.open_overlay(Overlay::Settings(Box::new(view)));
    }

    /// What F2 does, and what a click on "F2 verbose" does: none -> last -> all.
    pub(crate) fn cycle_verbose(&mut self) {
        if !self.last_expanded && !self.all_expanded {
            self.last_expanded = true;
            self.all_expanded = false;
        } else if self.last_expanded && !self.all_expanded {
            self.last_expanded = false;
            self.all_expanded = true;
        } else {
            self.last_expanded = false;
            self.all_expanded = false;
        }
        self.renderer.mark_dirty();
    }

    /// Adds a picture unless the message already holds eight or this exact one.
    /// Whether it was added.
    pub(crate) fn attach(&mut self, att: Attachment) -> bool {
        if self.attachments.len() >= 8 || self.attachments.iter().any(|a| a.data_url == att.data_url) {
            return false;
        }
        self.attachments.push(att);
        true
    }

    /// What Ctrl+V does, and what a click on "Ctrl+V paste image" does: a
    /// screenshot on the clipboard first, then text.
    pub(crate) fn paste_clipboard(&mut self, cx: &LoopCtx<'_>) {
        // A screenshot on the clipboard is meant far more often than a path, so it
        // is looked for first.
        if let Some(image) = flashagent_tui::clipboard::get_clipboard_image() {
            maybe_measure_image_cost(&self.image_costs, &mut self.image_cost_probe, &self.current_model, cx.source, cx.tx);
            let att = Attachment::from_clipboard(image);
            let label = att.label();
            // The limit is the same on every path: a paste was the one that
            // could exceed it and send a request the server refuses.
            if !self.attach(att) {
                self.say(BackgroundNotice::sticky(tr("A message holds eight pictures at most")).warning());
                return;
            }
            self.suggested_prompt = None;
            if !model_sees_images(cx.source, &self.current_model) {
                self.say(
                    BackgroundNotice::sticky(flashagent_tui::i18n::tr_fill(
                        "{label} attached · {model} cannot see images: press F3 for one that can",
                        &[("label", &label), ("model", &self.current_model)],
                    ))
                    .warning(),
                );
            } else {
                self.say(BackgroundNotice::fading(
                    flashagent_tui::i18n::tr_fill("{label} attached · Ctrl+Z removes it", &[("label", &label)]),
                    8,
                ));
            }
        } else if let Some(text) = flashagent_tui::clipboard::get_clipboard_text() {
            if !text.is_empty() {
                self.input.insert_str(&text);
                self.history_index = None;
                self.autocomplete_idx = 0;
            }
        }
        self.renderer.mark_dirty();
    }

    /// Puts a command in the composer, ready to be finished and sent.
    fn type_command(&mut self, command: &str) {
        self.input.set(command.to_string());
        self.history_index = None;
        self.autocomplete_idx = 0;
    }

    async fn on_mouse(&mut self, cx: &mut LoopCtx<'_>, m: crossterm::event::MouseEvent) {
        // Shift belongs to the terminal: with the app holding the mouse, the
        // one modifier every terminal keeps for itself is the way to select
        // what the screen shows over what the app would do with the press.
        // A release while Shift is held still ends the drag the app was
        // tracking: left unhandled, it stranded the highlight and the
        // scrollbar, and kept the wheel dead for the rest of the session.
        if m.modifiers.contains(crossterm::event::KeyModifiers::SHIFT) {
            if matches!(m.kind, MouseEventKind::Up(crossterm::event::MouseButton::Left)) {
                let had_selection = self.selection_anchor.is_some();
                self.selection_anchor = None;
                self.selection_head = None;
                if had_selection {
                    self.renderer.mark_dirty();
                }
                self.renderer.scrollbar_drag = None;
                self.renderer.mark_dirty();
            }
            return;
        }
        self.mouse_at = Some((m.row, m.column));
        // The scrollbar reads the pointer's place too; it appears and leaves
        // with the hand, so crossing its edge is worth a frame.
        let scrollbar_was = self.renderer.scrollbar_visible();
        self.renderer.mouse_at = Some((m.row, m.column));
        match m.kind {
            // The pointer crossing anything a press could reach (a card's
            // row, or a thought or tool call in the transcript) marks it. A
            // frame is drawn only when the pointer crosses a row's boundary:
            // a motion inside one row changed nothing worth a repaint.
            MouseEventKind::Moved => {
                let want = self.hover_target(&m);
                if want != self.hovered || self.renderer.scrollbar_visible() != scrollbar_was {
                    self.hovered = want;
                    self.renderer.mark_dirty();
                }
            }
            MouseEventKind::ScrollUp => self.wheel_at(cx, -1),
            MouseEventKind::ScrollDown => self.wheel_at(cx, 1),
            // A thumb under the hand follows the mouse, and that is all it
            // does until the button comes back up. A selection being made
            // only paints: the clipboard is written once, when the button
            // comes up. Writing it on every motion was what made the
            // highlight crawl behind the hand.
            MouseEventKind::Drag(crossterm::event::MouseButton::Left) => {
                if self.renderer.scrollbar_follow(m.row) {
                    self.renderer.mark_dirty();
                    return;
                }
                self.selection_head = Some((m.row, m.column));
                if self.selection_anchor.is_some() {
                    self.renderer.mark_dirty();
                }
            }
            MouseEventKind::Down(crossterm::event::MouseButton::Left) => {
                self.press_at(cx, m).await;
            }
            MouseEventKind::Up(crossterm::event::MouseButton::Left) => {
                let was_dragging_scrollbar = self.renderer.scrollbar_drag.is_some();
                self.renderer.scrollbar_drag = None;
                // The drag decided what to copy; the release is when it is
                // decided. A TUI has no Ctrl+C for text the terminal itself
                // never held, so the copy is the one thing the release does.
                if let (Some((top, left)), Some((bottom, right))) = (self.selection_anchor, self.selection_head) {
                    let picked = self.renderer.text_in(top, bottom, left, right);
                    if picked.chars().count() > 1 {
                        if flashagent_tui::clipboard::set_clipboard_text(&picked) {
                            self.background =
                                Some(BackgroundNotice::fading(flashagent_tui::i18n::tr_fill("Copied {n} characters", &[("n", &picked.chars().count().to_string())]), 4));
                        }
                        self.renderer.mark_dirty();
                    }
                }
                let had_selection = self.selection_anchor.is_some();
                self.selection_anchor = None;
                self.selection_head = None;
                if had_selection || was_dragging_scrollbar {
                    self.renderer.mark_dirty();
                }
            }
            _ => {}
        }
    }

    /// What a press would reach at this position: a card's row, a thought or
    /// tool call in the transcript, or nothing. The hover paints from the
    /// screen itself each frame; this only decides whether the crossing of a
    /// row's boundary is worth a frame.
    fn hover_target(&self, m: &crossterm::event::MouseEvent) -> Option<HoverTarget> {
        // While a card owns the floor only its own rows invite: the widgets
        // behind it are not the next press, and lighting them would say they are.
        if self.renderer.card_owns_floor() {
            return self
                .renderer
                .card_line(m.row)
                .filter(|_| self.overlay.is_some())
                .map(|line| HoverTarget::Card(line, m.column));
        }
        if self.renderer.mode_press(m.row, m.column) {
            return Some(HoverTarget::Mode);
        }
        if self.renderer.gauge_press(m.row, m.column) {
            return Some(HoverTarget::Gauge);
        }
        if self.renderer.scroll_marker_press(m.row) {
            return Some(HoverTarget::Marker);
        }
        // The plan box's header lights under the pointer: a press anywhere on
        // the box sends it away until the plan changes again.
        if let Some((row, _, from, to)) = self.renderer.plan_zone {
            if (m.row as usize) == row && (from..to).contains(&(m.column as usize)) {
                return Some(HoverTarget::Plan);
            }
        }
        // The status row's provider and model names are buttons: one opens the
        // provider menu, the other the model menu.
        if self.renderer.status_provider_press(m.row, m.column) {
            return Some(HoverTarget::Provider);
        }
        if self.renderer.status_model_press(m.row, m.column) {
            return Some(HoverTarget::Model);
        }
        if self.renderer.chat_row_at(m.row).is_some() {
            if let Some(row) = self.renderer.chat_row_at(m.row) {
                // A thought or tool call lights its row; a welcome-card
                // button lights its own cells.
                if self.chat.owner_at(row).is_some() || self.chat.welcome_button_at(row, m.column as usize).is_some()
                    || self.chat.tool_action_at(row, m.column as usize).is_some()
                {
                    return Some(HoverTarget::Chat(m.row, m.column));
                }
            }
        }
        None
    }

    /// The wheel goes to what is on the screen: an open overlay's own list,
    /// or the transcript under it. A screen that does not scroll does not
    /// pass the wheel through to the conversation behind it.
    fn wheel_at(&mut self, cx: &LoopCtx<'_>, dir: i32) {
        if self.renderer.scrollbar_drag.is_some() {
            return;
        }
        if cx.gate.pending_id().is_some() && self.approval_review.open {
            self.approval_review.scroll(dir as isize * 3);
            self.renderer.mark_dirty();
            return;
        }
        // Safety cards own input even when a picker remains underneath.
        if cx.gate.pending().is_some() || cx.question_gate.pending().is_some()
            || self.uninstall_confirm || self.channel_switch.is_some()
        {
            self.wheel(dir);
            return;
        }
        if self.overlay.is_some() {
            if self.overlay.as_mut().is_some_and(|o| o.wheel(dir)) {
                self.renderer.mark_dirty();
            }
            return;
        }
        self.wheel(dir);
    }

    /// Where a press lands decides what it does: the scrollbar's thumb, the
    /// card that owns the floor, a pinned subagent row, or the transcript.
    async fn press_at(&mut self, cx: &mut LoopCtx<'_>, m: crossterm::event::MouseEvent) {
        // The scrollbar's column is the transcript's own widget; a press
        // there never selects text or folds a row.
        if self.renderer.scrollbar_press(m.row, m.column) {
            self.renderer.mark_dirty();
            return;
        }
        // A card owns the floor of the frame: the open overlay answers its
        // rows, a safety card its own buttons. Everything behind it waits,
        // the way the keys claim the board; a gauge press under an unsaved
        // Settings screen used to throw the edits away. Returning to the end
        // of the conversation stays, because reading above the card does.
        if self.renderer.card_owns_floor() {
            if self.renderer.scroll_marker_press(m.row) {
                self.zone_flash = Some((m.row, 0, self.last_term_size.0 as usize, flashagent_tui::anim::now_ms()));
                self.renderer.scroll_offset = 0;
                self.renderer.mark_dirty();
                return;
            }
            if let Some(line) = self.renderer.card_line(m.row) {
                if self.overlay.is_some() && cx.gate.pending_id().is_none() && cx.question_gate.pending().is_none() {
                    // The header shortcut follows exactly the keyboard path.
                    if self.renderer.overlay_close_hit(m.row, m.column) {
                        self.handle_overlay_key(cx, KeyCode::Esc, KeyModifiers::NONE).await;
                        self.renderer.mark_dirty();
                        return;
                    }
                    // The row answers for a moment even where nothing else
                    // moves: a click that toggled something one row down would
                    // otherwise read as lost.
                    self.click_flash = Some((line, flashagent_tui::anim::now_ms()));
                    self.overlay_click(cx, line, m.column as usize).await;
                    self.renderer.mark_dirty();
                } else if let Some(hit) = self.renderer.card_hit(line, m.column as usize) {
                    self.card_click(cx, hit);
                    self.renderer.mark_dirty();
                }
            }
            // The card's paper is not transcript: a press on it, or on the
            // footer under it, does not start a copy.
            return;
        }
        // The composer's own rows take the press as text, not as a selection.
        // The caret goes where the hand does once it can be placed; until
        // then the press stays out of the transcript.
        if let Some(line) = self.renderer.card_line(m.row) {
            if let Some(CardHit::Effort) = self.renderer.card_hit(line, m.column as usize) {
                self.open_effort_menu(cx.source);
                self.renderer.mark_dirty();
            }
            return;
        }
        // The permission-mode label cycles the mode, as Shift+Tab does.
        if self.renderer.mode_press(m.row, m.column) {
            self.zone_flash = self.renderer.mode_zone().map(|(row, from, to)| (row, from, to, flashagent_tui::anim::now_ms()));
            self.cycle_permission_mode(cx);
            self.renderer.mark_dirty();
            return;
        }
        // The context gauge at the end of the status line is a widget of its
        // own the same way: a press there opens what F1 opens.
        if self.renderer.gauge_press(m.row, m.column) {
            self.zone_flash = self.renderer.gauge_zone().map(|(row, from, to)| (row, from, to, flashagent_tui::anim::now_ms()));
            self.open_context_modal(cx);
            return;
        }
        // The provider's name opens what /provider opens; the model's name
        // opens what F3 opens. A switch itself waits for the turn to end, as
        // it always has.
        if self.renderer.status_provider_press(m.row, m.column) {
            self.zone_flash = self.renderer.status_provider_zone().map(|(row, from, to)| (row, from, to, flashagent_tui::anim::now_ms()));
            if self.config.active_orchestrator_preset().is_some() {
                self.open_orchestrator_view(cx);
            } else {
                self.open_overlay(Overlay::Provider(flashagent_tui::providers::provider_menu(&self.config)));
            }
            self.renderer.mark_dirty();
            return;
        }
        if self.renderer.status_model_press(m.row, m.column) {
            self.zone_flash = self.renderer.status_model_zone().map(|(row, from, to)| (row, from, to, flashagent_tui::anim::now_ms()));
            if self.config.active_orchestrator_preset().is_some() {
                self.open_orchestrator_view(cx);
            } else {
                self.open_model_menu(cx.source);
            }
            self.renderer.mark_dirty();
            return;
        }
        // The "more lines below" marker returns to the bottom, as End does.
        if self.renderer.scroll_marker_press(m.row) {
            self.zone_flash = Some((m.row, 0, self.last_term_size.0 as usize, flashagent_tui::anim::now_ms()));
            self.renderer.scroll_offset = 0;
            self.renderer.mark_dirty();
            return;
        }
        // A press anywhere on the plan box sends it away; the next plan call
        // brings it back. Every cell of it answers, so a press a row off the
        // header is still a press on the box and not a reader's miss.
        if let Some((rows_from, rows_to, from, to)) = self.renderer.plan_zone {
            let row = m.row as usize;
            if row >= rows_from && row < rows_to && (from..to).contains(&(m.column as usize)) {
                self.plan_hidden = true;
                self.renderer.mark_dirty();
                return;
            }
        }
        // The welcome card's own buttons: Swift opens Settings, the model
        // opens the model menu, and the Quick Commands keys act as pressed.
        if self.overlay.is_none() {
            if let Some(row) = self.renderer.chat_row_at(m.row) {
                if let Some(button) = self.chat.welcome_button_at(row, m.column as usize) {
                    if let Some((from, to)) = self.chat.welcome_zone_at(row, m.column as usize) {
                        if let Some(screen_row) = self.renderer.chat_screen_row(row) {
                            self.zone_flash = Some((screen_row, from, to, flashagent_tui::anim::now_ms()));
                        }
                    }
                    self.welcome_button(cx, button);
                    return;
                }
            }
        }
        // A click on a thought or a tool call opens or folds that one alone.
        // A subagent row opens its own detail too, and only the mouse does:
        // F2 is for the transcript and never touches the rows above the composer.
        if let Some(id) = self.renderer.agent_row_at(m.row).map(str::to_string) {
            self.open_agents_view(Some(&id));
            return;
        }
        if let Some(row) = self.renderer.chat_row_at(m.row) {
            if let Some(zone) = self.chat.tool_action_zone_at(row, m.column as usize) {
                let had_selection = self.selection_anchor.is_some();
                self.selection_anchor = None;
                self.selection_head = None;
                if had_selection {
                    self.renderer.mark_dirty();
                }
                self.zone_flash = Some((m.row, zone.from, zone.to, flashagent_tui::anim::now_ms()));
                let before = self.count_chat_rows();
                match zone.action {
                    flashagent_tui::ToolAction::Close(i) => { self.chat.close_tool_card(i); }
                    flashagent_tui::ToolAction::Arguments(i) => { self.chat.toggle_tool_arguments(i); }
                    flashagent_tui::ToolAction::Copy(i) => {
                        if let Some(text) = self.chat.tool_copy_text(i) {
                            let copied = flashagent_tui::clipboard::set_clipboard_text(&text);
                            self.copy_toast = Some((tr(if copied { "Copied tool output" } else { "Clipboard copy failed" }).to_string(), std::time::Instant::now()));
                        }
                    }
                }
                self.settle_block(before);
                self.renderer.mark_dirty();
                return;
            }
        }
        // The command popup's rows are items: a press picks one, the way Tab
        // completes the one in use, only without cycling past it.
        if self.overlay.is_none() {
            if let Some(rows) = self.renderer.popup_rows.as_ref() {
                if let Some(popup_row) = rows.row_at(m.row) {
                    if let Some(popup) = self.command_popup() {
                        if let Some(at) = popup.click_item_in(popup_row, rows.height()) {
                            if let Some(item) = popup.items.get(at) {
                                self.input.set(format!("{} ", item.trigger));
                                self.autocomplete_idx = 0;
                                self.renderer.mark_dirty();
                                return;
                            }
                        }
                    }
                }
            }
        }
        // What the scrollbar, a subagent row and the card left behind is the
        // transcript's: a selection starts here and nowhere else, so a drag
        // that begins on a card copies nothing on its release.
        self.selection_anchor = Some((m.row, m.column));
        let expansion = ReasoningExpansion { all: self.all_expanded, last: self.last_expanded };
        if let Some(row) = self.renderer.chat_row_at(m.row) {
            match self.chat.owner_at(row) {
                Some(flashagent_tui::Click::Work(i)) => {
                    let before = self.count_chat_rows();
                    if self.chat.toggle_work(i, expansion) {
                        self.settle_block(before);
                    }
                }
                Some(flashagent_tui::Click::Fold(i)) => {
                    let before = self.count_chat_rows();
                    if self.chat.toggle_line(i, expansion) {
                        self.settle_block(before);
                    }
                }
                Some(flashagent_tui::Click::Expand(i)) => {
                    let before = self.count_chat_rows();
                    if self.chat.show_full(i) {
                        self.settle_block(before);
                    }
                }
                None => {}
            }
        }
    }

    /// A press on a card's own button: the same path the keys take, so a
    /// click and a key cannot answer differently.
    fn card_click(&mut self, cx: &LoopCtx<'_>, hit: CardHit) {
        match hit {
            CardHit::Effort => self.open_effort_menu(cx.source),
            CardHit::Review => self.approval_key(cx, KeyCode::Char('v'), KeyModifiers::NONE),
            CardHit::Confirm(choice) => {
                self.confirm_select.selected = choice;
                self.approval_key(cx, KeyCode::Enter, KeyModifiers::NONE);
            }
            CardHit::Option(i) => {
                let Some(req) = cx.question_gate.pending() else { return };
                self.question_ui_state.is_writing = false;
                self.question_ui_state.selected_index = i;
                if req.multi_select {
                    // A click on a list that ticks answers this row alone; the
                    // keys still send the set with Enter.
                    self.question_key(cx, &req, KeyCode::Char(' '), KeyModifiers::NONE);
                } else {
                    self.question_key(cx, &req, KeyCode::Enter, KeyModifiers::NONE);
                }
            }
            CardHit::Write => {
                let Some(req) = cx.question_gate.pending() else { return };
                self.question_ui_state.selected_index = req.options.as_ref().map_or(0, |opts| opts.len());
                self.question_ui_state.is_writing = true;
            }
            CardHit::Yes(yes) => {
                if let Some(sw) = self.channel_switch.take() {
                    self.channel_switch_key(cx, sw, KeyCode::Char(if yes { 'y' } else { 'n' }));
                }
            }
        }
    }

    /// The transcript as the frame draws it: with the expansion the user
    /// actually runs, not every block forced open. A count taken with every
    /// block open would see a fold of a never-opened block as no change at
    /// all, and the header the pointer is on would drift off the screen.
    fn count_chat_rows(&self) -> usize {
        let expansion = ReasoningExpansion { all: self.all_expanded, last: self.last_expanded };
        let (settled, live) = self.chat.render_split(self.last_term_size.0 as usize, expansion);
        settled.len() + live.len()
    }

    /// A click opened or folded a block: the rows it gained or lost shift the
    /// view by the same amount, so the header the pointer is on holds still.
    fn settle_block(&mut self, before: usize) {
        let after = self.count_chat_rows();
        self.renderer.anchor_block(after as isize - before as isize);
        self.renderer.mark_dirty();
    }

    /// A wheel notch moves one line, not three. `dir` is negative for up.
    fn wheel(&mut self, dir: i32) {
        self.wheel_momentum = (self.wheel_momentum + dir).clamp(-24, 24);
        self.renderer.scroll_by(dir);
        self.renderer.mark_dirty();
    }

    /// Spends what is left of a wheel throw and lets it decay, so a trackpad
    /// flick glides to its end instead of stopping where the last event was.
    pub(crate) fn settle_wheel(&mut self) -> bool {
        if self.wheel_momentum == 0 {
            return false;
        }
        let step = self.wheel_momentum.signum();
        self.renderer.scroll_by(step);
        self.wheel_momentum = decayed(self.wheel_momentum);
        true
    }

    /// A paste goes to whatever has the keyboard first: a path pasted as a
    /// question's answer must not become an attachment.
    fn on_paste(&mut self, cx: &LoopCtx<'_>, pasted: &str) {
        if cx.gate.pending().is_some() || self.uninstall_confirm || self.channel_switch.is_some() {
            return;
        }
        let one_line = || pasted.replace("\r\n", " ").replace(['\n', '\r'], " ");
        if let Some(req) = cx.question_gate.pending() {
            // As typing does: the card turns to the answer of one's own.
            let state = &mut self.question_ui_state;
            if let Some(opts) = req.options.as_ref().filter(|_| !state.is_writing) {
                state.selected_index = opts.len();
                state.is_writing = true;
                state.write_in_text.clear();
            }
            state.write_in_text.insert_str(&one_line());
        } else if let Some(Overlay::Sampling(sm)) = self.overlay.as_mut() {
            for ch in one_line().chars() {
                sm.handle_key(KeyCode::Char(ch), KeyModifiers::NONE);
            }
        } else if let Some(Overlay::Providers(view)) = self.overlay.as_mut() {
            view.handle_paste(pasted);
        } else if let Some(Overlay::Orchestrator(view)) = self.overlay.as_mut() {
            view.handle_paste(pasted);
        } else if let Some(Overlay::Subagents(view)) = self.overlay.as_mut() {
            view.handle_paste(pasted);
        } else if let Some(menu) = self.overlay.as_mut().and_then(Overlay::select_menu_mut) {
            // A menu's filter (F3, Ctrl+K) takes the paste as typing.
            menu.push_filter(&one_line());
            if let Some(Overlay::Theme(picker)) = self.overlay.as_mut() {
                picker.refresh_preview();
            }
        } else if self.history_search.is_some() {
            // Ctrl+F: into the search, not the hidden prompt under it.
            for ch in one_line().chars() {
                self.history_search_key(KeyCode::Char(ch), KeyModifiers::NONE);
            }
        } else if self.overlay.is_some() || cx.gate.pending().is_some() {
            // Nothing there takes text.
        } else if let Some(att) = Attachment::from_dropped_path(pasted) {
            // A dropped picture's path means the picture.
            let label = att.label();
            if !self.attach(att) {
                self.say(BackgroundNotice::sticky(tr("A message holds eight pictures at most")).warning());
                return;
            }
            self.suggested_prompt = None;
            self.say(BackgroundNotice::fading(
                tr_fill("{label} attached · Ctrl+Z removes it", &[("label", &label)]),
                8,
            ));
        } else if !pasted.is_empty() {
            // Pasted code or logs keep their line breaks.
            self.input.insert_str(pasted);
            self.history_index = None;
            self.autocomplete_idx = 0;
        }
        self.renderer.mark_dirty();
    }
}

/// A wheel throw, one frame older. Losing a third of the rest reads as weight
/// rather than as a delay, and the floor is what makes it end: a third of one is
/// zero, so without it a single notch decayed to itself and the view glided for
/// ever, carrying the conversation off the screen with nobody touching anything.
fn decayed(momentum: i32) -> i32 {
    let sign = momentum.signum();
    sign * (momentum.abs() - (momentum.abs() / 3).max(1))
}

impl App {
    /// One request's tokens and money, added to the file that outlives the
    /// session. Written from the same usage report the session ledger takes.
    pub(crate) fn record_usage_history(&mut self, provider: &str, model: &str, usage: &flashagent_llm::Usage) {
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        self.usage_history.record(provider, model, usage, at);
        self.usage_dirty = true;
    }

    /// A turn ended, or the app is leaving: what was counted goes to disk.
    pub(crate) fn flush_usage_history(&mut self) {
        if !self.usage_dirty {
            return;
        }
        let Some(path) = flashagent_core::usage_history::usage_history_path() else { return };
        match flashagent_core::usage_history::save(&path, &self.usage_history) {
            Ok(()) => self.usage_dirty = false,
            Err(e) => self.notice(tr_fill("Usage history not saved: {e}", &[("e", &e.to_string())])),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_compaction_result_made_for_another_session_changes_nothing() {
        let mut app = crate::tests::test_app();
        app.config.auto_save_sessions = false;
        app.history = vec![ChatMessage::user("the open conversation")];
        app.chat.push_user("the open conversation");
        app.compacting = true;
        let epoch = app.history_epoch;
        let applied = app.apply_compaction_result(
            "another-session",
            "the-open-one",
            epoch,
            vec![ChatMessage::user("the stale result")],
            Err("stale failure".into()),
            "~/work",
        );
        assert!(!applied, "a result for another session was applied");
        assert_eq!(app.history[0].content, "the open conversation", "the conversation on screen was replaced");
        assert!(app.compacting, "the open session's card was closed by someone else's result");

        // A result whose history_epoch is stale is also dropped without touching history.
        app.bump_history_epoch();
        let stale_epoch_applied = app.apply_compaction_result(
            "the-open-one",
            "the-open-one",
            epoch,
            vec![ChatMessage::user("stale epoch result")],
            Ok(CompactionResult {
                saved: 100,
                window_before: 1000,
                window_after: 900,
                summary: "stale".into(),
                input_tokens: 100,
                output_tokens: 50,
                archive: Vec::new(),
            }),
            "~/work",
        );
        assert!(!stale_epoch_applied, "a stale epoch result was applied");
        assert_eq!(app.history[0].content, "the open conversation");

        // An error result for the open session and current epoch fails the card
        // WITHOUT overwriting `app.history`.
        app.chat.start_compaction_card();
        let current_epoch = app.history_epoch;
        let applied = app.apply_compaction_result(
            "the-open-one",
            "the-open-one",
            current_epoch,
            vec![ChatMessage::user("should not overwrite on error")],
            Err("stream stalled after 300s".into()),
            "~/work",
        );
        assert!(applied);
        assert_eq!(app.history[0].content, "the open conversation", "error must not overwrite history");
        assert!(!app.compacting);
        assert!(app.chat.render(120).iter().any(|(_, row)| row.contains("stream stalled after 300s")));

        // An Ok result for the open session and matching epoch DOES update history.
        app.chat.start_compaction_card();
        app.compacting = true;
        let ok_applied = app.apply_compaction_result(
            "the-open-one",
            "the-open-one",
            app.history_epoch,
            vec![ChatMessage::user("compacted conversation")],
            Ok(CompactionResult {
                saved: 200,
                window_before: 1000,
                window_after: 800,
                summary: "short summary".into(),
                input_tokens: 100,
                output_tokens: 50,
                archive: Vec::new(),
            }),
            "~/work",
        );
        assert!(ok_applied);
        assert_eq!(app.history[0].content, "compacted conversation");
        assert!(!app.compacting);
    }

    #[test]
    fn a_zero_saved_event_distinguishes_kept_and_failed_compaction() {
        for kept in [true, false] {
            let mut app = crate::tests::test_app();
            let original = vec![ChatMessage::system("original context"), ChatMessage::user("question"), ChatMessage::assistant("answer")];
            app.history = original.clone();
            app.context_usage.server_seen = Some(26_000);
            app.chat.push_user("question");
            app.chat.on_event(&LoopEvent::TurnDelta("answer".into()));
            let before = app.chat.raw_content_tokens(&|text| text.len());
            app.chat.start_compaction_card();
            app.turn_history = Some(flashagent_core::loop_::SharedHistory::new(if kept {
                vec![ChatMessage::system("compacted context"), ChatMessage::user("question")]
            } else {
                original
            }));
            app.mid_turn_report = Some(Arc::new(std::sync::Mutex::new(kept.then(|| Ok(CompactionResult {
                saved: 0, window_before: 0, window_after: 0,
                summary: "kept summary".into(), input_tokens: 26_000, output_tokens: 300,
                archive: vec![ChatMessage::assistant("answer")],
            })))));

            let event = LoopEvent::Compacted { saved: 0 };
            app.track_turn(&event);
            app.chat.on_event(&event);
            assert_eq!(app.context_usage.server_seen, if kept { None } else { Some(26_000) });
            assert_eq!(app.chat.raw_content_tokens(&|text| text.len()), if kept { (0, 0, 0, 0) } else { before });
            assert_eq!(app.archive.len(), usize::from(kept));
            assert_eq!(app.history[0].content, if kept { "compacted context" } else { "original context" });
            assert!(app.mid_turn_report.as_ref().unwrap().lock().unwrap().is_none());
            let label = if kept { "Session compacted" } else { "Session compaction failed" };
            assert!(app.chat.render(120).iter().any(|(_, row)| row.contains(label)));
        }
    }

    #[test]
    fn a_cloud_listing_still_fixes_the_window_for_the_model_in_use() {
        // Reported live: compaction began at 131k on a model with 1M, because
        // the 128k fallback was only corrected when the server named an active
        // model, and a cloud list never does.
        let listed = flashagent_llm::DiscoveredModel {
            persistent: None,
            tool_progress: false,
            id: "stealth/space-bunny-alpha".into(),
            display_name: None,
            is_loaded: false,
            context_length: Some(1_000_000),
            max_context_length: None,
            thinking: flashagent_llm::ThinkingProfile::unreported(),
            supports_tools: true,
            supports_vision: false,
            limits: Default::default(),
        };
        let cloud = flashagent_llm::ServerDiscovery {
            base_url: "https://openrouter.ai/api/v1".into(),
            models: vec![listed.clone()],
            active_model: None,
            kind: Default::default(),
            reachable_without_listing: true,
        };
        let got = App::resolve_discovered_model(&cloud, "stealth/space-bunny-alpha").expect("the model in use was never resolved");
        assert_eq!(got.context_length, Some(1_000_000), "the window stays 128k without this");

        // A listing that names the prompt budget apart from the window: the
        // gauge, the compaction and the label count what one request may carry.
        let capped = flashagent_llm::DiscoveredModel {
            limits: flashagent_llm::ModelLimits { prompt: Some(272_000), ..Default::default() },
            ..listed.clone()
        };
        assert_eq!(capped.prompt_budget(), Some(272_000));
        assert_eq!(capped.context_display().as_deref(), Some("272k ctx"));

        // A local server still speaks for itself first.
        let mut local = cloud.clone();
        local.active_model = Some(listed.clone());
        assert!(App::resolve_discovered_model(&local, "whatever").is_some());

        // A model the listing does not name is not guessed at.
        assert!(App::resolve_discovered_model(&cloud, "some-other-model").is_none());
    }

    #[test]
    fn a_slow_server_is_not_called_down_until_a_look_gets_no_answer() {
        use std::time::Duration;
        let secs = Duration::from_secs;
        assert_eq!(server_mood(false, false, false, secs(8)), MascotMood::Checking, "a slow cloud list is still coming");
        assert_eq!(server_mood(false, false, true, secs(8)), MascotMood::Offline);
        assert_eq!(server_mood(false, false, true, secs(1)), MascotMood::Checking, "no flash before the first frame settles");
        assert_eq!(server_mood(false, false, false, secs(31)), MascotMood::Offline, "nothing for half a minute");
        assert_eq!(server_mood(false, true, true, secs(40)), MascotMood::Happy);
        assert_eq!(server_mood(true, false, true, secs(40)), MascotMood::Checking);
    }

    #[test]
    fn a_wheel_throw_comes_to_a_stop_instead_of_gliding_for_ever() {
        // Losing a third of the rest is only a decay if a third of one is not
        // zero. Integer division made a single notch decay to itself, and the
        // view then scrolled by itself until it ran out of conversation.
        for start in 1..=24i32 {
            let mut m = start;
            let mut frames = 0;
            while m != 0 {
                m = decayed(m);
                frames += 1;
                assert!(frames < 200, "a throw of {start} never came to rest");
            }
            assert!(frames <= 12, "a throw of {start} took {frames} frames to fade");
        }
    }

    #[test]
    fn a_throw_fades_towards_zero_and_never_changes_its_direction() {
        // 24 -> 16 -> 11 -> 8 -> 6 -> 4 -> 3 -> 2 -> 1 -> 0.
        assert_eq!(decayed(24), 16);
        assert_eq!(decayed(16), 11);
        assert_eq!(decayed(3), 2);
        assert_eq!(decayed(2), 1);
        assert_eq!(decayed(1), 0);
        // A scroll back does not start scrolling forward, or the view would
        // jitter at the end of a throw.
        assert_eq!(decayed(-1), 0);
        assert_eq!(decayed(-24), -16);
        assert_eq!(decayed(0), 0);
    }
}

