use super::*;
use crate::turns::OfferedTools;
use flashagent_tui::i18n::{tr, tr_fill};

/// Latin or Cyrillic.
fn is_yes(code: KeyCode) -> bool {
    matches!(
        code,
        KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Char('\u{043d}') | KeyCode::Char('\u{041d}') | KeyCode::Enter
    )
}

/// Latin or Cyrillic layout.
pub(crate) fn is_ctrl_c(code: KeyCode, mods: KeyModifiers) -> bool {
    matches!(code, KeyCode::Char('c') | KeyCode::Char('C') | KeyCode::Char('\u{0441}') | KeyCode::Char('\u{0421}'))
        && mods.contains(KeyModifiers::CONTROL)
}

impl App {
    /// Cards are asked in drawing order, so the key goes to the one on top: an
    /// approval over open settings takes Enter. `Flow::Next` means none claimed it.
    pub(crate) async fn handle_overlay_key(&mut self, cx: &mut LoopCtx<'_>, code: KeyCode, mods: KeyModifiers) -> Flow {
        if cx.gate.pending().is_some() {
            // Full review scrolls independently of the conversation.
            if self.approval_review.navigate(code) {
                self.renderer.mark_dirty();
                return Flow::Continue;
            }
            if matches!(code, KeyCode::PageUp | KeyCode::PageDown | KeyCode::Home | KeyCode::End) {
                self.scroll_key(code, mods);
            } else {
                self.approval_key(cx, code, mods);
            }
            self.renderer.mark_dirty();
            return Flow::Continue;
        }

        // Yes closes the app; the uninstaller then runs in the restored terminal.
        // A destructive answer needs the letter itself: Enter keeps FlashAgent.
        if self.uninstall_confirm {
            self.uninstall_confirm = false;
            if matches!(code, KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Char('\u{043d}') | KeyCode::Char('\u{041d}')) {
                UNINSTALL_AFTER_EXIT.store(true, Ordering::SeqCst);
                return Flow::Quit;
            }
            self.renderer.mark_dirty();
            return Flow::Continue;
        }

        // Owns the keyboard: typing past a yes-or-no about replacing the binary would
        // leave the answer ambiguous.
        if let Some(sw) = self.channel_switch.take() {
            self.channel_switch_key(cx, sw, code);
            self.renderer.mark_dirty();
            return Flow::Continue;
        }

        if let Some(req) = cx.question_gate.pending() {
            self.question_key(cx, &req, code, mods);
            self.renderer.mark_dirty();
            return Flow::Continue;
        }

        // Taken out while its key is handled, put back unless the key closed it or
        // opened another.
        if let Some(overlay) = self.overlay.take() {
            match overlay {
                Overlay::Help(mut menu) => {
                    match code {
                        KeyCode::Esc => {}
                        KeyCode::Char('g' | 'G' | 'п' | 'П') if mods.contains(KeyModifiers::CONTROL) => self.park_prompt(),
                        _ if is_ctrl_c(code, mods) => {}
                        KeyCode::Tab | KeyCode::BackTab => {
                            let keys = menu.shortcuts.unwrap_or(0);
                            menu.filter.clear();
                            menu.selected = if menu.selected >= keys { 0 } else { keys };
                            self.overlay = Some(Overlay::Help(menu));
                        }
                        _ => {
                            navigate_menu(&mut menu, code, mods);
                            self.overlay = Some(Overlay::Help(menu));
                        }
                    }
                }
                Overlay::Settings(view) => self.settings_key(cx, view, code, mods).await,
                Overlay::Sampling(view) => self.sampling_key(cx, view, code, mods),
                Overlay::Memory(modal) => self.memory_key(cx, modal, code, mods),
                Overlay::Agents(view) => self.agents_key(cx, view, code, mods),
                Overlay::Context(mut modal) => {
                    if !matches!(code, KeyCode::F(1) | KeyCode::Enter | KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('Q')) {
                        modal.handle_key(code);
                        self.overlay = Some(Overlay::Context(modal));
                    }
                }
                Overlay::Mcp(modal) => self.mcp_key(cx, modal, code, mods).await,
                Overlay::Tasks(modal) => self.tasks_key(cx, modal, code, mods),
                Overlay::Sessions(menu) => self.session_menu_key(menu, code, mods),
                Overlay::Model(menu) => self.model_menu_key(cx, menu, code, mods),
                Overlay::Provider(menu) => self.provider_menu_key(cx, menu, code, mods).await,
                Overlay::Providers(view) => self.providers_key(cx, view, code, mods).await,
                Overlay::Orchestrator(view) => self.orchestrator_key(cx, view, code, mods),
                Overlay::Subagents(view) => self.subagents_key(cx, view, code, mods),
                Overlay::Rewind(card) => self.rewind_key(cx, card, code),
                Overlay::Effort(menu) => self.effort_menu_key(cx, menu, code, mods),
                Overlay::Theme(picker) => self.theme_menu_key(picker, code, mods),
                Overlay::Tools(view) => self.tools_key(cx, view, code, mods),
                Overlay::Usage(view) => self.usage_key(cx, view, code, mods),
                Overlay::Notices(mut view) => {
                    use flashagent_tui::notice_log::NoticeAction;
                    if view.handle_key(code, mods) == NoticeAction::Close {
                        self.renderer.mark_dirty();
                        return Flow::Continue;
                    }
                    self.overlay = Some(Overlay::Notices(view));
                }
                Overlay::Rules(mut view) => {
                    use flashagent_tui::rules_view::RulesAction;
                    match view.handle_key(code, mods) {
                        RulesAction::Close => {
                            self.renderer.mark_dirty();
                            return Flow::Continue;
                        }
                        RulesAction::Remove(idx) => self.remove_rule(cx, &mut view, idx),
                        RulesAction::ClearAll => self.clear_rules(cx, &mut view),
                        RulesAction::None => {}
                    }
                    self.overlay = Some(Overlay::Rules(view));
                }
                Overlay::Palette(menu) => {
                    let flow = self.palette_key(cx, menu, code, mods).await;
                    self.renderer.mark_dirty();
                    return flow;
                }
            }
            self.renderer.mark_dirty();
            return Flow::Continue;
        }

        self.scroll_key(code, mods)
    }

    pub(crate) fn approval_key(&mut self, cx: &LoopCtx<'_>, code: KeyCode, mods: KeyModifiers) {
        let Some(id) = self.approval_review.id.filter(|id| Some(*id) == cx.gate.pending_id()) else { return };
        match code {
            // Ctrl+C refuses the call and interrupts the turn.
            _ if is_ctrl_c(code, mods) => {
                cx.gate.respond_to(id, Decision::Deny);
                self.confirm_select = ConfirmSelect::new();
                self.interrupt(cx);
            }
            KeyCode::Esc | KeyCode::Char('d') | KeyCode::Char('D') | KeyCode::Char('\u{0432}') | KeyCode::Char('\u{0412}') => {
                cx.gate.respond_to(id, Decision::Deny);
                self.confirm_select = ConfirmSelect::new();
            }
            KeyCode::Char('a') | KeyCode::Char('A') | KeyCode::Char('\u{0444}') | KeyCode::Char('\u{0424}') => {
                self.allow_always(cx, id);
            }
            KeyCode::Char('v') | KeyCode::Char('V') | KeyCode::Char('\u{043c}') | KeyCode::Char('\u{041c}') => self.approval_review.toggle(),
            KeyCode::Enter if self.confirm_select.choice() == ConfirmChoice::Always => self.allow_always(cx, id),
            KeyCode::Enter => {
                cx.gate.respond_to(id, self.confirm_select.decision());
                self.confirm_select = ConfirmSelect::new();
            }
            KeyCode::Left => self.confirm_select.left(),
            KeyCode::Right => self.confirm_select.right(),
            KeyCode::Tab | KeyCode::Up | KeyCode::Down => self.confirm_select.toggle(),
            _ => {}
        }
    }

    fn allow_always(&mut self, cx: &LoopCtx<'_>, id: u64) {
        if let Some(req) = cx.gate.pending().filter(|_| cx.gate.pending_id() == Some(id)) {
            let rules = cx.perm.state().allow_always(&req);
            if rules.is_empty() {
                self.say(BackgroundNotice::fading(tr("Allowed once · this command is too broad to allow always").to_owned(), 6));
            } else {
                // The rule is kept between the runs, not only until the app
                // closes: a permission the owner gave was given on purpose,
                // and making it again every morning is the price of a rule
                // that lives in memory. `/rules` shows what there is and
                // takes it back.
                self.remember_rules(cx);
                // The next model delta replaces the input placeholder. Keep this
                // permission change visible through a fast tool result.
                self.say(BackgroundNotice::fading(tr_fill("Always allowed: {rules}", &[("rules", &rules.join(", "))]), 6));
            }
        }
        cx.gate.respond_to(id, Decision::Allow);
        self.confirm_select = ConfirmSelect::new();
    }

    pub(crate) fn channel_switch_key(&mut self, cx: &LoopCtx<'_>, sw: ChannelSwitch, code: KeyCode) {
        if is_yes(code) {
            self.config.update_channel = sw.to;
            self.save_config();
            if cx.channel_watch_tx.receiver_count() > 0 {
                let _ = cx.channel_watch_tx.send(sw.to);
            }
            if let Some(view) = self.settings_view_mut() {
                view.config.update_channel = sw.to;
            }
            self.say(BackgroundNotice::sticky(tr_fill(
                "Release channel is now {channel} \u{b7} /update moves to it",
                &[("channel", sw.to.label())],
            )));
        } else {
            // Other changes stay applied; only this one is put back.
            if let Some(view) = self.settings_view_mut() {
                view.config.update_channel = sw.from;
            }
            self.say(BackgroundNotice::fading(tr_fill("Still on the {channel} channel", &[("channel", sw.from.label())]), 5));
        }
    }

    pub(crate) fn question_key(&mut self, cx: &LoopCtx<'_>, req: &flashagent_tui::QuestionRequest, code: KeyCode, mods: KeyModifiers) {
        if is_ctrl_c(code, mods) {
            self.question_ui_state = QuestionUiState::default();
            cx.question_gate.cancel();
            self.interrupt(cx);
            return;
        }
        let state = &mut self.question_ui_state;
        match code {
            KeyCode::Esc => {
                if req.options.is_some() && state.is_writing {
                    state.is_writing = false;
                } else {
                    *state = QuestionUiState::default();
                    cx.question_gate.cancel();
                }
            }
            KeyCode::Enter => match &req.options {
                Some(opts) => {
                    let total_choices = opts.len();
                    if state.is_writing {
                        let answer = state.write_in_text.take();
                        let trimmed = answer.trim().to_string();
                        if !trimmed.is_empty() {
                            let mut chosen: Vec<String> = if req.multi_select {
                                state.selected_indices.iter().filter_map(|&i| opts.get(i).cloned()).collect()
                            } else {
                                Vec::new()
                            };
                            chosen.push(trimmed);
                            *state = QuestionUiState::default();
                            cx.question_gate.respond(chosen.join(", "), true);
                        }
                    } else if state.selected_index == total_choices {
                        state.is_writing = true;
                        state.write_in_text.clear();
                    } else if req.multi_select {
                        let mut chosen: Vec<String> =
                            state.selected_indices.iter().filter_map(|&i| opts.get(i).cloned()).collect();
                        if chosen.is_empty() && state.selected_index < total_choices {
                            chosen.push(opts[state.selected_index].clone());
                        }
                        *state = QuestionUiState::default();
                        cx.question_gate.respond(chosen.join(", "), false);
                    } else if state.selected_index < total_choices {
                        let chosen = opts[state.selected_index].clone();
                        *state = QuestionUiState::default();
                        cx.question_gate.respond(chosen, false);
                    }
                }
                None => {
                    let answer = state.write_in_text.take();
                    *state = QuestionUiState::default();
                    cx.question_gate.respond(answer.trim().to_string(), true);
                }
            },
            KeyCode::Up => {
                if let (false, Some(opts)) = (state.is_writing, &req.options) {
                    let total = opts.len() + 1;
                    state.selected_index = state.selected_index.checked_sub(1).unwrap_or(total - 1);
                }
            }
            KeyCode::Down => {
                if let (false, Some(opts)) = (state.is_writing, &req.options) {
                    state.selected_index = (state.selected_index + 1) % (opts.len() + 1);
                }
            }
            // Moves and deletes anywhere in the answer, as in the prompt.
            _ if (state.is_writing || req.options.is_none()) && state.write_in_text.edit_key(code, mods) => {}
            KeyCode::Char(' ') if req.multi_select && !state.is_writing => {
                if let Some(opts) = &req.options {
                    let idx = state.selected_index;
                    if idx < opts.len() {
                        if !state.selected_indices.remove(&idx) {
                            state.selected_indices.insert(idx);
                        }
                    } else {
                        state.is_writing = true;
                        state.write_in_text.clear();
                    }
                }
            }
            KeyCode::Char(c) if !mods.contains(KeyModifiers::CONTROL) && !mods.contains(KeyModifiers::ALT) => {
                if state.is_writing || req.options.is_none() {
                    state.write_in_text.insert_char(c);
                } else if let (Some(opts), false) = (&req.options, c.is_ascii_digit() || c.is_whitespace()) {
                    // Typing starts an answer of one's own, with no key to open it first. A
                    // path pasted into the card (keys, in a Windows console) is typed too,
                    // so the digits in it no longer pick options.
                    state.selected_index = opts.len();
                    state.is_writing = true;
                    state.write_in_text.set(c.to_string());
                } else if let (Some(opts), Some(d)) = (&req.options, c.to_digit(10)) {
                    let idx = (d as usize).saturating_sub(1);
                    if idx < opts.len() {
                        if req.multi_select && !state.selected_indices.remove(&idx) {
                            state.selected_indices.insert(idx);
                        }
                        state.selected_index = idx;
                    } else if idx == opts.len() {
                        state.selected_index = idx;
                        state.is_writing = true;
                        state.write_in_text.clear();
                    }
                }
            }
            _ => {}
        }
    }

    async fn settings_key(&mut self, cx: &mut LoopCtx<'_>, mut settings: Box<SettingsView>, code: KeyCode, mods: KeyModifiers) {
        // Live session values.
        let shown_mode = self.goal_state.as_ref().map_or(cx.perm.state().mode(), |g| g.mode);
        let shown_effort = self.goal_state.as_ref().map_or(self.current_effort.clone(), |g| g.effort.clone());
        let action = settings.handle_key(code, mods);
        self.process_settings_action(cx, settings, action, shown_mode, &shown_effort).await;
    }

    /// What a settings action starts. The mouse sends its clicks here as the
    /// keys send theirs: one path, so a row clicked and a row keyed cannot
    /// grow into two different apps.
    pub(crate) async fn process_settings_action(
        &mut self,
        cx: &mut LoopCtx<'_>,
        mut settings: Box<SettingsView>,
        action: SettingsAction,
        shown_mode: PermissionMode,
        shown_effort: &str,
    ) {
        match action {
            SettingsAction::Close => self.close_settings(cx, settings, shown_mode, shown_effort),
            SettingsAction::OpenTools => {
                // Settings closes and Tools opens in its place, the same handoff
                // `/mcp` uses.
                self.keep_settings(cx, &settings.config, shown_mode, shown_effort);
                self.tools_command(cx, "");
            }
            SettingsAction::OpenProviders => {
                self.keep_settings(cx, &settings.config, shown_mode, shown_effort);
                self.open_providers_view();
            }
            SettingsAction::OpenOrchestrator => {
                self.keep_settings(cx, &settings.config, shown_mode, shown_effort);
                self.open_orchestrator_view(cx);
            }
            SettingsAction::OpenSubagents => {
                self.keep_settings(cx, &settings.config, shown_mode, shown_effort);
                self.open_subagents_view(cx);
            }
            SettingsAction::RunToolTest => {
                settings.tool_test_status = Some(format!("Probing {}…", self.current_model));
                let source_bg = cx.source.clone();
                let tx_bg = cx.tx.clone();
                tokio::spawn(async move {
                    let verdict = run_tool_call_probe(&source_bg).await;
                    let _ = tx_bg.send(UiEvent::ToolTestResult(verdict));
                });
                self.overlay = Some(Overlay::Settings(settings));
            }
            SettingsAction::OpenModelMenu => {
                self.keep_settings(cx, &settings.config, shown_mode, shown_effort);
                self.open_model_menu(cx.source);
            }
            SettingsAction::OpenEffortMenu => {
                self.keep_settings(cx, &settings.config, shown_mode, shown_effort);
                self.open_effort_menu(cx.source);
            }
            SettingsAction::OpenThemeMenu => self.open_theme_menu(Some(settings)),
            SettingsAction::OpenWizard => {
                self.keep_settings(cx, &settings.config, shown_mode, shown_effort);
                self.run_setup_in_app(cx, false).await;
            }
            SettingsAction::OpenSamplingMenu => {
                self.keep_settings(cx, &settings.config, shown_mode, shown_effort);
                self.overlay = Some(Overlay::Sampling(SamplingView::new(&self.config)));
            }
            SettingsAction::CheckUpdatesNow => {
                if flashagent_svc::updater::is_dev_mode() {
                    settings.update_check_status = Some(flashagent_tui::i18n::tr("Dev mode: updates disabled (source build)").into());
                } else {
                    settings.update_check_status = Some(flashagent_tui::i18n::tr("Checking GitHub releases…").into());
                    let ch = settings.config.update_channel;
                    let update_tx = cx.update_tx.clone();
                    tokio::spawn(async move {
                        use flashagent_svc::updater::{check_for_updates, UpdateStatus, DEFAULT_RELEASES_API};
                        let notice = match check_for_updates(ch, DEFAULT_RELEASES_API).await {
                            Ok(UpdateStatus::UpdateAvailable { target, asset_name, download_url, checksums_url, .. }) => {
                                UpdateNotice::Available { version: target, asset_name, download_url, checksums_url }
                            }
                            Ok(UpdateStatus::UpToDate { current, .. }) => UpdateNotice::UpToDate { version: current },
                            Err(e) => UpdateNotice::Failed { error: e.to_string() },
                        };
                        let _ = update_tx.send(notice);
                    });
                }
                self.overlay = Some(Overlay::Settings(settings));
            }
            SettingsAction::OpenMcpMenu => {
                self.keep_settings(cx, &settings.config, shown_mode, shown_effort);
                self.open_mcp(cx, McpViewTab::Overview).await;
            }
            SettingsAction::None => self.overlay = Some(Overlay::Settings(settings)),
        }
    }

    /// Settings left for one of its sub-screens: what was changed is kept.
    fn keep_settings(&mut self, cx: &LoopCtx<'_>, view: &AppConfig, shown_mode: PermissionMode, shown_effort: &str) {
        let mut applied = persisted_from_view(view, &self.config, shown_mode, shown_effort);
        let switching = self.provider_picked(&applied);
        let orch_changed = applied.active_orchestrator != self.config.active_orchestrator
            || applied.orchestrator != self.config.orchestrator;
        if switching && self.running {
            self.keep_provider(&mut applied);
        }
        self.config = applied;
        self.save_config();
        if orch_changed && !self.running {
            let active_orch = self.config.active_orchestrator.clone();
            if let Some(name) = active_orch {
                self.activate_orchestrator(cx, Some(&name));
            } else {
                self.activate_orchestrator(cx, None);
            }
        } else if switching && !self.running {
            self.connect_active(cx);
        }
        self.sync_subagents(cx);
    }

    /// Settings picked another provider than the one in use.
    fn provider_picked(&self, applied: &AppConfig) -> bool {
        applied.active_profile().name != self.config.active_profile().name || (applied.run_provider.is_none() && self.config.run_provider.is_some())
    }

    /// A switch waits for the running answer; the rest of what was changed stays.
    fn keep_provider(&mut self, applied: &mut AppConfig) {
        applied.active_provider = self.config.active_provider.clone();
        applied.run_provider = self.config.run_provider.clone();
        self.refuse_switch_while_busy();
    }

    fn close_settings(&mut self, cx: &LoopCtx<'_>, settings: Box<SettingsView>, shown_mode: PermissionMode, shown_effort: &str) {
        let chosen_mode = settings.config.permission_mode;
        let chosen_effort = settings.config.thinking_effort.clone();
        let mut changes = Vec::new();
        let switching = self.provider_picked(&settings.config);
        if chosen_mode != shown_mode {
            changes.push(format!("mode ({})", chosen_mode.label()));
        }
        if switching {
            changes.push(format!("provider ({})", settings.config.active_profile().name));
        } else if settings.config.active_profile().model != self.current_model {
            changes.push(format!("model ({})", settings.config.active_profile().model));
        }
        if chosen_effort != shown_effort {
            changes.push(format!("thinking ({chosen_effort})"));
        }
        if changes.len() == 1 && chosen_mode != shown_mode {
            self.custom_placeholder = Some(tr_fill("{label} {mode}", &[("label", tr("Permission mode set to:")), ("mode", tr(chosen_mode.label()))]));
        } else if !changes.is_empty() {
            self.custom_placeholder = Some(tr_fill("Settings updated: {changes}", &[("changes", &changes.join(", "))]));
        }
        self.suggested_prompt = None;

        // The channel waits for an answer, so declining costs nothing else.
        let wanted_channel = settings.config.update_channel;
        let mut applied = persisted_from_view(&settings.config, &self.config, shown_mode, shown_effort);
        let orch_changed = applied.active_orchestrator != self.config.active_orchestrator
            || applied.orchestrator != self.config.orchestrator;
        // Other changes still get a word, replacing any older notice.
        let personality_changed = applied.personality != self.config.personality;
        if personality_changed {
            changes.push(format!("style ({})", applied.personality.summary()));
            self.custom_placeholder = Some(tr_fill("Settings updated: {changes}", &[("changes", &changes.join(", "))]));
        }
        if changes.is_empty() && applied != self.config {
            self.custom_placeholder = Some(tr("Settings saved").to_string());
        }
        if wanted_channel != self.config.update_channel {
            applied.update_channel = self.config.update_channel;
            self.custom_placeholder = None;
            self.ask_channel_switch(cx, wanted_channel);
        }
        if switching && self.running {
            self.keep_provider(&mut applied);
        }
        self.config = applied;
        if personality_changed {
            self.apply_personality();
        }
        // The safe mode and the tools the owner switched off: both are in the
        // config now, and both have to reach the running conversation.
        self.apply_disabled_tools(cx);
        // The warm-up was just turned on: the prefix is cached now, not at the
        // next server poll. Turned off, the running warm-up is dropped.
        self.warm_prompt_cache(cx.source, cx.perm);
        // Also during /goal, where it is the mode the run hands back.
        self.config.permission_mode = chosen_mode;
        self.save_config();
        cx.tools_arc.set_web_enabled(self.config.web_tools);
        cx.source.0.set_max_retries(self.config.network_retries);
        cx.source.0.set_user_sampling(self.config.sampling_preset == flashagent_core::config::SamplingPreset::Custom);
        if orch_changed && !self.running {
            let active_orch = self.config.active_orchestrator.clone();
            if let Some(name) = active_orch {
                self.activate_orchestrator(cx, Some(&name));
            } else {
                self.activate_orchestrator(cx, None);
            }
        } else if switching && !self.running {
            self.connect_active(cx);
        } else if !switching && !self.config.active_profile().model.is_empty() && self.config.active_profile().model != self.current_model {
            let model = self.config.active_profile().model.clone();
            self.switch_model(cx, &model);
        }
        self.sync_subagents(cx);
        // During /goal the live mode/effort are the goal's; edits apply to what the
        // goal restores afterwards.
        match self.goal_state.as_mut() {
            Some(g) => {
                g.mode = chosen_mode;
                g.effort = chosen_effort;
            }
            None => {
                let previous_effort = self.current_effort.clone();
                cx.perm.state().set_mode(chosen_mode);
                self.current_effort = chosen_effort;
                self.save_live_effort();
                if previous_effort != self.current_effort {
                    self.remember_effort_switch();
                }
            }
        }
        self.refresh_welcome_state(cx.source, cx.mascot_mood);
    }

    /// Looks up what the channel would install while the card is up.
    pub(crate) fn ask_channel_switch(&mut self, cx: &LoopCtx<'_>, to: flashagent_core::config::UpdateChannel) {
        self.channel_switch = Some(ChannelSwitch { from: self.config.update_channel, to, target: ChannelTarget::Checking });
        let tx_ch = cx.channel_probe_tx.clone();
        tokio::spawn(async move {
            let target = match flashagent_svc::updater::newest_on_channel(to, flashagent_svc::updater::DEFAULT_RELEASES_API).await {
                Ok(Some(version)) => ChannelTarget::Version(version),
                Ok(None) => ChannelTarget::Empty,
                Err(_) => ChannelTarget::Unknown,
            };
            let _ = tx_ch.send(target);
        });
        self.renderer.mark_dirty();
    }

    fn sampling_key(&mut self, cx: &LoopCtx<'_>, mut view: SamplingView, code: KeyCode, mods: KeyModifiers) {
        match view.handle_key(code, mods) {
            SamplingAction::Close => {}
            SamplingAction::SaveAndClose => {
                view.apply_to_config(&mut self.config);
                self.save_config();
                // The presets are tuned for local models, and the client drops
                // them for Anthropic and Gemini unless they were set by hand.
                // Without this the choice was saved and never sent.
                cx.source.0.set_user_sampling(
                    self.config.sampling_preset == flashagent_core::config::SamplingPreset::Custom,
                );
                self.notice(tr("Sampling parameters updated"));
            }
            SamplingAction::None => self.overlay = Some(Overlay::Sampling(view)),
        }
    }

    /// The `/agents` panel: a list of children and the selected one's own
    /// transcript. Letters in the message field belong to the field.
    fn agents_key(
        &mut self,
        cx: &LoopCtx<'_>,
        mut view: flashagent_tui::agents_view::AgentsView,
        code: KeyCode,
        mods: KeyModifiers,
    ) {
        use flashagent_tui::agents_view::AgentsClick;
        let width = self.last_term_size.0 as usize;
        if let Some(message) = view.message.as_mut() {
            match code {
                KeyCode::Esc => view.message = None,
                KeyCode::Backspace => {
                    message.pop();
                }
                KeyCode::Enter => {
                    let text = std::mem::take(message).trim().to_string();
                    view.message = None;
                    if let Some(row) = view.current() {
                        if !text.is_empty() {
                            match cx.agent_control.message(&row.id, &text) {
                                Ok(_) => self.notice(tr_fill("Sent to {id}", &[("id", &row.id)])),
                                Err(why) => self.notice(why),
                            }
                        }
                    }
                }
                KeyCode::Char(c) if !mods.contains(KeyModifiers::CONTROL) => message.push(c),
                _ => {}
            }
            view.refresh(&self.agents, width);
            self.overlay = Some(Overlay::Agents(view));
            self.renderer.mark_dirty();
            return;
        }

        match code {
            KeyCode::Esc | KeyCode::Char('q') => {}
            KeyCode::Up | KeyCode::Char('k') => {
                view.move_by(-1, &self.agents, width);
                self.overlay = Some(Overlay::Agents(view));
            }
            KeyCode::Down | KeyCode::Char('j') => {
                view.move_by(1, &self.agents, width);
                self.overlay = Some(Overlay::Agents(view));
            }
            KeyCode::PageUp => {
                view.scroll_by(10);
                self.overlay = Some(Overlay::Agents(view));
            }
            KeyCode::PageDown => {
                view.scroll_by(-10);
                self.overlay = Some(Overlay::Agents(view));
            }
            KeyCode::Home => {
                view.scroll = view.transcript_len();
                self.overlay = Some(Overlay::Agents(view));
            }
            KeyCode::End => {
                view.scroll = 0;
                self.overlay = Some(Overlay::Agents(view));
            }
            KeyCode::Char('m') => self.agents_perform(cx, view, AgentsClick::Message, width),
            KeyCode::Char('x') => self.agents_perform(cx, view, AgentsClick::Stop, width),
            KeyCode::Char('c') => self.agents_perform(cx, view, AgentsClick::Copy, width),
            KeyCode::Char('o') | KeyCode::Enter => self.agents_perform(cx, view, AgentsClick::Report, width),
            _ => self.overlay = Some(Overlay::Agents(view)),
        }
        self.renderer.mark_dirty();
    }

    /// A press on the panel: the click already picked what it reached.
    pub(crate) fn agents_click(
        &mut self,
        cx: &LoopCtx<'_>,
        mut view: flashagent_tui::agents_view::AgentsView,
        line: usize,
        column: usize,
    ) {
        let width = self.last_term_size.0 as usize;
        match view.click(line, column, &self.agents, width) {
            flashagent_tui::agents_view::AgentsClick::None => self.overlay = Some(Overlay::Agents(view)),
            // The row the press landed on is selected in the view; nothing to
            // act on beyond showing it.
            flashagent_tui::agents_view::AgentsClick::Select(_) => self.overlay = Some(Overlay::Agents(view)),
            act => self.agents_perform(cx, view, act, width),
        }
        self.renderer.mark_dirty();
    }

    /// What message/stop/copy/report do to the selected child: one body for
    /// the keys and their click targets, so the two cannot answer differently.
    /// `Report` on a child with an answer closes the panel — the report goes
    /// into the conversation; everything else puts the panel back.
    fn agents_perform(
        &mut self,
        cx: &LoopCtx<'_>,
        mut view: flashagent_tui::agents_view::AgentsView,
        act: flashagent_tui::agents_view::AgentsClick,
        width: usize,
    ) {
        use flashagent_tui::agents_view::AgentsClick;
        match act {
            AgentsClick::Message => {
                if view.current().is_some_and(|row| row.done.is_none()) {
                    view.message = Some(String::new());
                } else {
                    self.notice(tr("That subagent has finished; there is nobody to message"));
                }
                self.overlay = Some(Overlay::Agents(view));
            }
            AgentsClick::Stop => {
                if let Some(row) = view.current() {
                    if row.done.is_none() {
                        if cx.agent_control.stop(&row.id) {
                            self.notice(tr_fill("Stopped {id}", &[("id", &row.id)]));
                        } else {
                            self.notice(tr_fill("{id} had already finished", &[("id", &row.id)]));
                        }
                    } else {
                        self.notice(tr("That subagent has already finished"));
                    }
                }
                view.refresh(&self.agents, width);
                self.overlay = Some(Overlay::Agents(view));
            }
            AgentsClick::Copy => {
                if let Some(row) = view.current() {
                    match row.answer.as_deref().filter(|a| !a.trim().is_empty()) {
                        Some(answer) => {
                            let copied = flashagent_tui::clipboard::set_clipboard_text(answer);
                            self.notice(tr(if copied { "Copied the report" } else { "Clipboard copy failed" }));
                        }
                        None => self.notice(tr("That subagent has no report yet")),
                    }
                }
                self.overlay = Some(Overlay::Agents(view));
            }
            AgentsClick::Report => {
                if let Some(row) = view.current().cloned() {
                    if let Some(answer) = row.answer.clone().filter(|a| !a.trim().is_empty()) {
                        let finished = flashagent_core::SubagentFinished {
                            id: row.id.clone(),
                            role: row.role.clone(),
                            answer,
                            done: row.done.unwrap_or(flashagent_core::DoneReason::Completed),
                            usage: row.usage,
                        };
                        self.chat.push_subagent_answer(&finished, &row.role, row.seconds);
                        self.renderer.mark_dirty();
                    } else {
                        self.notice(tr("That subagent has no report yet"));
                        self.overlay = Some(Overlay::Agents(view));
                    }
                }
            }
            AgentsClick::None | AgentsClick::Select(_) => self.overlay = Some(Overlay::Agents(view)),
        }
        self.renderer.mark_dirty();
    }

    /// Owns every key: 'd' and 'e' are list commands and letters in a note.
    fn memory_key(
        &mut self,
        cx: &LoopCtx<'_>,
        mut modal: flashagent_tui::memory_view::MemoryModal,
        code: KeyCode,
        mods: KeyModifiers,
    ) {
        let action = modal.handle_key(code, mods);
        self.memory_apply(cx, modal, action);
    }

    /// A press on the memory screen: the row a click reached selects, and a
    /// hint word acts as its key. Forgettable stays with the keyboard.
    pub(crate) fn memory_click(
        &mut self,
        cx: &LoopCtx<'_>,
        mut modal: flashagent_tui::memory_view::MemoryModal,
        line: usize,
        column: usize,
    ) {
        let action = modal.click(line, column);
        self.memory_apply(cx, modal, action);
    }

    /// What a memory action starts: the keys' and the clicks' one path.
    fn memory_apply(
        &mut self,
        cx: &LoopCtx<'_>,
        modal: flashagent_tui::memory_view::MemoryModal,
        action: flashagent_tui::memory_view::MemoryAction,
    ) {
        use flashagent_tui::memory_view::MemoryAction;
        match action {
            MemoryAction::None => self.overlay = Some(Overlay::Memory(modal)),
            MemoryAction::Close => {}
            MemoryAction::Forget { name, scope } => {
                let cwd = std::env::current_dir().unwrap_or_default();
                let removed = flashagent_core::MemoryStore::for_scope(scope, &cwd)
                    .map(|store| store.delete(&name).unwrap_or(false))
                    .unwrap_or(false);
                self.notice(if removed {
                    tr_fill("Forgot \"{name}\"", &[("name", &name)])
                } else {
                    tr_fill("Could not forget \"{name}\"", &[("name", &name)])
                });
                self.overlay = Some(Overlay::Memory(open_memory_modal()));
            }
            MemoryAction::Summarize { .. } => {
                spawn_summary(cx.source.clone(), modal.rows.clone(), cx.tx.clone());
                self.overlay = Some(Overlay::Memory(modal));
            }
            MemoryAction::Edit { path } => {
                match crate::edit_file_externally(&path, &self.config.external_editor) {
                    Ok(()) => self.notice(tr_fill("Edited {path}", &[("path", &path.display().to_string())])),
                    Err(err) => self.notice(tr_fill("Failed to launch external editor: {err}", &[("err", &err.to_string())])),
                }
                self.renderer.request_reprint();
                self.overlay = Some(Overlay::Memory(open_memory_modal()));
            }
            MemoryAction::Tell { message } => {
                // An ordinary turn: the model decides what to change and says so.
                self.input.set(message);
                let _ = cx.tx.send(UiEvent::Key(KeyCode::Enter, KeyModifiers::NONE));
            }
        }
    }

    /// The list of tools: Space turns one on or off, and the switch takes
    /// effect in the conversation that is running.
    fn tools_key(&mut self, cx: &LoopCtx<'_>, mut view: flashagent_tui::tools_view::ToolsView, code: KeyCode, mods: KeyModifiers) {
        let action = view.handle_key(code, mods);
        self.tools_action(cx, view, action);
    }

    /// What a tools action starts: the keys' and the clicks' one path.
    pub(crate) fn tools_action(&mut self, cx: &LoopCtx<'_>, view: flashagent_tui::tools_view::ToolsView, action: flashagent_tui::tools_view::ToolsAction) {
        use flashagent_tui::tools_view::ToolsAction;
        match action {
            ToolsAction::Close => return,
            ToolsAction::Toggle(name, on) => {
                self.set_tool_switched(cx, &name, on);
            }
            ToolsAction::None => {}
        }
        self.overlay = Some(Overlay::Tools(view));
    }

    /// One standing permission is taken back. The rule goes from the
    /// permission layer, from the config and from the disk at once, and the
    /// owner is told, because a rule that is gone should not be a surprise
    /// the next time the call is asked about.
    fn remove_rule(&mut self, cx: &LoopCtx<'_>, view: &mut flashagent_tui::rules_view::RulesView, idx: usize) {
        let Some(row) = view.rows.get(idx).cloned() else { return };
        if !cx.perm.remove_rule(row.kind, &row.text) {
            return;
        }
        self.remember_rules(cx);
        view.refresh(&cx.perm.rules());
        self.notice(flashagent_tui::i18n::tr_fill("Rule taken back: {rule}", &[("rule", &row.text)]));
    }

    /// Every standing permission is taken back.
    fn clear_rules(&mut self, cx: &LoopCtx<'_>, view: &mut flashagent_tui::rules_view::RulesView) {
        if cx.perm.rules().all().is_empty() {
            return;
        }
        cx.perm.clear_rules();
        self.remember_rules(cx);
        view.refresh(&cx.perm.rules());
        self.notice(flashagent_tui::i18n::tr("Every standing permission is gone"));
    }

    /// The rules as they stand now go into the config and onto the disk, so
    /// they are there in the next run.
    pub(crate) fn remember_rules(&mut self, cx: &LoopCtx<'_>) {
        self.config.always_rules = cx.perm.rules();
        self.save_config();
    }

    /// One tool was turned on or off: the schemas the model reads and the
    /// calls it may make both follow at once.
    pub(crate) fn set_tool_switched(&mut self, cx: &LoopCtx<'_>, name: &str, on: bool) {
        self.config.disabled_tools.retain(|n| n != name);
        if !on {
            self.config.disabled_tools.push(name.to_string());
        }
        self.save_config();
        self.apply_disabled_tools(cx);
    }

    /// The tools that are off right now: the ones the owner switched off, and
    /// the ones the safe mode takes away.
    pub(crate) fn effective_disabled_tools(&self) -> Vec<String> {
        let mut off = self.config.disabled_tools.clone();
        if self.config.safe_mode {
            for name in flashagent_tui::tools_view::SAFE_MODE_TOOLS {
                if !off.iter().any(|n| n == name) {
                    off.push(name.to_string());
                }
            }
        }
        off
    }

    /// Puts the tools that are off into the two places that keep them.
    pub(crate) fn apply_disabled_tools(&mut self, cx: &LoopCtx<'_>) {
        let off = self.effective_disabled_tools();
        cx.tools_arc.set_disabled_tools(off.clone());
        cx.perm.set_disabled_tools(off);
        // The prompt describes the tools that are on offer. A tool the owner
        // has just switched off must go out of the prompt with it, or the
        // model is told to call something it cannot call.
        self.sync_system_prompt(OfferedTools::from_specs(&cx.perm.specs()));
    }

    async fn mcp_key(&mut self, cx: &LoopCtx<'_>, mut modal: McpModal, code: KeyCode, mods: KeyModifiers) {
        match modal.handle_key(code, mods) {
            McpModalAction::Close => return,
            McpModalAction::Reload => {
                let mgr = cx.tools_arc.mcp_manager();
                let _ = mgr.reload().await;
                modal.servers = mgr.server_status_list().await;
                modal.status_message = Some(tr("Reloaded MCP configurations").to_string());
            }
            McpModalAction::TestServer(name) => {
                let mgr = cx.tools_arc.mcp_manager();
                modal.status_message = Some(match mgr.test_server(&name).await {
                    Ok(report) => {
                        let ver = report.server_version.as_deref().unwrap_or("1.0.0");
                        let lat = format!("{:.1}ms", report.latency.as_secs_f64() * 1000.0);
                        tr_fill(
                            "√ {name} connected (v{version}, {latency}, {tools})",
                            &[
                                ("name", &name),
                                ("version", ver),
                                ("latency", &lat),
                                (
                                    "tools",
                                    &flashagent_tui::text::plural(report.tools.len(), "tool", "tools"),
                                ),
                            ],
                        )
                    }
                    Err(e) => tr_fill("× {name} failed: {e}", &[("name", &name), ("e", &e.to_string())]),
                });
                modal.servers = mgr.server_status_list().await;
            }
            McpModalAction::InstallMarketplace(id) => {
                if let Some(item) = flashagent_tools::mcp::find_marketplace_item(&id) {
                    let cfg = flashagent_tools::mcp::scaffold_config(item);
                    match flashagent_tools::mcp::save_server_to_project(std::path::Path::new("."), item.id, cfg) {
                        Ok(path) => {
                            modal.status_message = Some(tr_fill(
                                "√ Added {name} to {path}",
                                &[("name", item.name), ("path", &path.display().to_string())],
                            ));
                            let mgr = cx.tools_arc.mcp_manager();
                            let server_id = item.id.to_string();
                            tokio::spawn(async move {
                                // Installing it from this panel is the yes: without
                                // it the new server waits for a trust screen that
                                // belongs to the next launch, and stayed stopped.
                                mgr.allow(&server_id);
                                let _ = mgr.reload().await;
                                let _ = mgr.start_server(&server_id).await;
                            });
                        }
                        Err(e) => modal.status_message = Some(tr_fill(
                            "× Failed to install {id}: {e}",
                            &[("id", &id), ("e", &e.to_string())],
                        )),
                    }
                }
            }
            // The trust of the server is taken back. The server stays in its
            // config file and asks again the next time it starts.
            McpModalAction::ForgetServer(name) => {
                let forgotten = self.config.forget_mcp_server(cx.cwd, &name);
                if forgotten {
                    self.save_config();
                }
                modal.trusted.retain(|t| t.name != name);
                modal.status_message = Some(
                    if forgotten {
                        tr("The trust of this server is taken back")
                    } else {
                        tr("There was nothing to take back")
                    }
                    .to_string(),
                );
            }
            McpModalAction::None => {}
        }
        self.overlay = Some(Overlay::Mcp(modal));
    }

    /// Enter only records the pick; the switch happens at the top of the next loop
    /// turn, which owns the session id and snapshot store.
    fn session_menu_key(&mut self, mut menu: SelectMenu<String>, code: KeyCode, mods: KeyModifiers) {
        match code {
            KeyCode::Enter => {
                // What the list shows is what Enter opens. A filter that matched
                // nothing opens nothing: the row that was selected before the
                // filter is still in the list, and opening it would hand the
                // owner a session they did not pick.
                let matches = menu.filtered_indices();
                let Some(&idx) = matches.iter().find(|&&i| i == menu.selected).or_else(|| matches.first()) else {
                    self.overlay = Some(Overlay::Sessions(menu));
                    return;
                };
                self.pending_resume = menu.items.get(idx).map(|item| item.value.clone());
            }
            KeyCode::Esc => {}
            _ => {
                navigate_menu(&mut menu, code, mods);
                self.overlay = Some(Overlay::Sessions(menu));
            }
        }
    }

    /// Everything that follows the model, at once: the next prompt may go out
    /// before the idle poll catches up (it never runs during a turn), and a
    /// 128K budget on an 8K model overflows the server. The new prefix is
    /// warmed while the user types.
    pub(crate) fn switch_model(&mut self, cx: &LoopCtx<'_>, model: &str) {
        let previous_model = self.current_model.clone();
        let previous_effort = self.current_effort.clone();
        self.current_model = model.to_string();
        self.context_usage.invalidate_server();
        self.token_tracker.on_identity_change();
        cx.source.set_model(&self.current_model);
        cx.source.set_effort_bias(self.effort_memory.steps(&self.current_model));
        cx.tools_arc.set_vision_supported(model_sees_images(cx.source, &self.current_model));
        if let Some(m) = cx.source.discovery().and_then(|d| d.models.into_iter().find(|m| m.id == self.current_model)) {
            self.current_context = m.context_display();
            if let Some(len) = m.prompt_budget() {
                self.context_usage.total_capacity = len;
            }
            // The picked effort survives the switch only where the new model
            // has that level. Carrying `xhigh` to a model listing
            // [high, low, none] left the card claiming a depth the request
            // never asked for.
            self.current_effort = flashagent_tui::effort_for_model(&self.current_effort, cx.source.profile().as_ref());
            if self.current_effort.is_empty() {
                self.current_effort = "auto".to_string();
            }
            if self.config.thinking_effort != self.current_effort {
                self.config.thinking_effort = self.current_effort.clone();
                self.save_config();
            }
            // A listed model that names no window keeps the fallback, not the
            // window of the model just left: 1M on an 8k model overflows.
            if m.prompt_budget().is_none() {
                self.context_usage.total_capacity = self.config.active_profile().context_window.unwrap_or(crate::provider_switch::UNKNOWN_CONTEXT);
            }
        } else {
            // The listing does not name it: its window is unknown, and the
            // previous model's is not this one's.
            self.context_usage.total_capacity = crate::provider_switch::UNKNOWN_CONTEXT;
        }
        if !self.running {
            self.sync_system_prompt(OfferedTools::from_specs(&cx.perm.specs()));
            cx.tools_arc.set_model_name(&self.current_model);
            cx.tools_arc.set_prompt_tokens(self.prompt_tokens);
        }
        update_context_usage(&self.current_model, &mut self.context_usage, &self.history, &self.memory_block, &self.chat, cx.perm);
        self.warm_prompt_cache(cx.source, cx.perm);
        // The rule waits for the message that first uses the new model: a menu
        // pick alone must not write above a chat with nothing in it yet.
        if previous_model != self.current_model && !self.current_model.is_empty() {
            self.remember_switch(None, true, false);
        } else if previous_effort != self.current_effort {
            self.remember_switch(None, false, true);
        }
        // The card at the top says what runs now, not what ran at the start.
        self.refresh_welcome_state(cx.source, cx.mascot_mood);
    }

    fn model_menu_key(&mut self, cx: &LoopCtx<'_>, mut menu: SelectMenu<String>, code: KeyCode, mods: KeyModifiers) {
        match code {
            KeyCode::Enter => {
                // Typed text that matches nothing is a model id the server did not list.
                let typed = menu.custom_choice().map(str::to_string);
                let matching = !menu.filtered_indices().is_empty();
                let Some(val) = typed.or_else(|| matching.then(|| menu.selected_value().cloned()).flatten()) else {
                    self.overlay = Some(Overlay::Model(menu));
                    return;
                };
                if let Some(name) = val.strip_prefix("orchestrator:") {
                    self.activate_orchestrator(cx, Some(name));
                    return;
                }
                if self.config.orchestrator_preset(&val).is_some() {
                    self.activate_orchestrator(cx, Some(&val));
                    return;
                }
                if self.config.active_orchestrator.is_some() {
                    self.config.active_orchestrator = None;
                    self.orchestrator_executor = None;
                    self.executor_context = None;
                    self.sync_subagents(cx);
                }
                // The menu lists the connected server's models; during a switch they
                // are not the active provider's.
                if self.on_active_provider(cx.source) && self.provider_switch.is_none() {
                    self.config.active_profile_mut().model = val.clone();
                    self.save_config();
                }
                self.switch_model(cx, &val);
                self.refresh_welcome(cx.source, cx.mascot_mood);
            }
            KeyCode::Esc => {}
            _ => {
                navigate_menu(&mut menu, code, mods);
                self.overlay = Some(Overlay::Model(menu));
            }
        }
    }

    /// Only Enter on "Yes, rewind" touches a file.
    fn rewind_key(&mut self, cx: &mut LoopCtx<'_>, mut card: RewindConfirm, code: KeyCode) {
        match code {
            KeyCode::Up | KeyCode::Down | KeyCode::Tab | KeyCode::Left | KeyCode::Right => {
                card.toggle();
                self.overlay = Some(Overlay::Rewind(card));
            }
            KeyCode::Enter if card.confirm => self.commit_rewind(cx, card.target),
            _ => {}
        }
    }

    fn effort_menu_key(&mut self, cx: &LoopCtx<'_>, mut menu: SelectMenu<String>, code: KeyCode, mods: KeyModifiers) {
        match code {
            KeyCode::Up => menu.up(),
            KeyCode::Down => menu.down(),
            KeyCode::Enter if menu.selected_value().is_none() => {}
            KeyCode::Enter => {
                if let Some(val) = menu.selected_value().cloned() {
                    let changed = self.current_effort != val;
                    self.current_effort = val;
                    // Saved, not just held: a level chosen in F4 that died with
                    // the session was the one thing that made this feel broken.
                    self.save_selected_effort(cx.source);
                    self.refresh_welcome(cx.source, cx.mascot_mood);
                    if changed {
                        self.remember_effort_switch();
                    }
                }
                return;
            }
            KeyCode::Esc => return,
            // The hint under this menu says "type to filter": the menu is the
            // same one the other pickers use, and it did nothing here.
            _ => navigate_menu(&mut menu, code, mods),
        }
        self.overlay = Some(Overlay::Effort(menu));
    }

    /// Typing narrows, Enter runs the command; one that needs an argument is put
    /// in the prompt to be finished. A draft in the prompt survives.
    async fn palette_key(&mut self, cx: &mut LoopCtx<'_>, mut menu: SelectMenu<String>, code: KeyCode, mods: KeyModifiers) -> Flow {
        let ctrl = mods.contains(KeyModifiers::CONTROL);
        match code {
            KeyCode::Esc => return Flow::Continue,
            KeyCode::Char(c) if ctrl && matches!(c, 'k' | 'K' | '\u{043b}' | '\u{041b}') => return Flow::Continue,
            KeyCode::Char('u' | 'U' | 'г' | 'Г') if ctrl => {
                menu.filter.clear();
                menu.selected = 0;
            }
            KeyCode::Tab => menu.down(),
            KeyCode::BackTab => menu.up(),
            KeyCode::Enter => {
                let Some(command) = menu.selected_value().cloned().filter(|_| !menu.filtered_indices().is_empty()) else {
                    self.overlay = Some(Overlay::Palette(menu));
                    return Flow::Continue;
                };
                if command.ends_with(' ') {
                    if !self.input.is_empty() {
                        if self.parked_prompt.is_some() {
                            self.say(BackgroundNotice::fading(flashagent_tui::i18n::tr("Finish this draft first. Ctrl+G swaps it with the parked one."), 6).warning());
                            return Flow::Continue;
                        }
                        self.parked_prompt = Some(self.input.take());
                        self.say(BackgroundNotice::fading(flashagent_tui::i18n::tr("Draft parked · Ctrl+G brings it back"), 6));
                    }
                    self.input.set(command);
                    return Flow::Continue;
                }
                let draft = self.input.to_string();
                self.input.set(command);
                let flow = self.submit_input(cx).await;
                // The command took the prompt; what was being written comes back.
                if self.input.is_empty() {
                    self.input.set(draft);
                }
                return flow;
            }
            _ => navigate_menu(&mut menu, code, mods),
        }
        self.overlay = Some(Overlay::Palette(menu));
        Flow::Continue
    }

    /// Once scrolled back, plain arrows scroll too. The composer stays on screen,
    /// so typing keeps the place; sending returns to the bottom.
    fn scroll_key(&mut self, code: KeyCode, mods: KeyModifiers) -> Flow {
        let (_, height) = crossterm::terminal::size().unwrap_or((100, 24));
        let page = (height as usize / 2).max(5);
        let scrolled = self.renderer.scroll_offset > 0;
        let modified = mods.intersects(KeyModifiers::SHIFT | KeyModifiers::CONTROL | KeyModifiers::ALT);
        match code {
            KeyCode::PageUp => self.renderer.scroll_up(page),
            KeyCode::PageDown => self.renderer.scroll_down(page),
            KeyCode::Home if scrolled => self.renderer.scroll_to_top(),
            KeyCode::End if scrolled => self.renderer.scroll_to_bottom(),
            // Esc keeps its own jobs while a turn runs or the composer holds
            // text: returning to the bottom is what it does only when it has
            // nothing else to do. Stealing the interrupt made a scrolled-back
            // user press it twice, and the turn outlived the first press.
            KeyCode::Esc if scrolled && !self.running && self.input.is_empty() => self.renderer.scroll_to_bottom(),
            KeyCode::Up if modified || scrolled => self.renderer.scroll_up(2),
            KeyCode::Down if modified || scrolled => self.renderer.scroll_down(2),
            KeyCode::Enter => {
                self.renderer.scroll_to_bottom();
                return Flow::Next;
            }
            _ => return Flow::Next,
        }
        Flow::Continue
    }

    pub(crate) fn open_model_menu(&mut self, source: &BackendSource) {
        if let Some(switch) = &self.provider_switch {
            let name = switch.name.clone();
            self.notice(tr_fill(
                "Still connecting to {name}; its models are listed once it answers",
                &[("name", &name)],
            ));
            return;
        }
        let mut menu = build_model_menu_with_orchestrators(source, &self.config);
        if let Some(preset) = self.config.active_orchestrator_preset() {
            menu.select_by_value(&format!("orchestrator:{}", preset.name));
        } else {
            menu.select_by_value(&self.current_model);
        }
        self.open_overlay(Overlay::Model(menu));
    }

    pub(crate) fn open_theme_menu(&mut self, settings: Option<Box<SettingsView>>) {
        let config = settings.as_ref().map_or(&self.config, |view| &view.config).clone();
        self.open_overlay(Overlay::Theme(Box::new(ThemePicker::new(&config, settings))));
    }

    fn theme_menu_key(&mut self, mut picker: Box<ThemePicker>, code: KeyCode, mods: KeyModifiers) {
        match code {
            KeyCode::Esc => {
                self.overlay = picker.return_to.map(Overlay::Settings);
                return;
            }
            KeyCode::Enter if !picker.menu.filtered_indices().is_empty() => {
                picker.refresh_preview();
                self.config.color_theme = picker.preview.color_theme;
                self.config.active_theme_palette = picker.preview.active_theme_palette.clone();
                self.save_config();
                let theme = picker.preview.color_theme;
                let palette = picker.preview.active_theme_palette.clone();
                self.overlay = picker.return_to.map(|mut settings| {
                    settings.config.color_theme = theme;
                    settings.config.active_theme_palette = palette;
                    Overlay::Settings(settings)
                });
                return;
            }
            KeyCode::Tab => picker.menu.down(),
            _ => navigate_menu(&mut picker.menu, code, mods),
        }
        picker.refresh_preview();
        self.overlay = Some(Overlay::Theme(picker));
    }

    pub(crate) fn open_effort_menu(&mut self, source: &BackendSource) {
        if self.config.active_orchestrator_preset().is_some() {
            self.notice(tr("Effort is configured per role in /orchestrator (Settings \u{2192} 8 Orchestrator)"));
            return;
        }
        let mut menu = build_effort_menu(source, &self.effort_memory, &self.current_model);
        if persistent::hosted(source) && self.persistent_enabled(source) {
            menu.select_by_value(&"max".into());
        } else {
            menu.select_by_value(&self.current_effort);
        }
        self.open_overlay(Overlay::Effort(menu));
    }

    pub(crate) async fn open_mcp(&mut self, cx: &LoopCtx<'_>, tab: McpViewTab) {
        let mgr = cx.tools_arc.mcp_manager();
        let paths = mgr.loaded_paths();
        let statuses = mgr.server_status_list().await;
        let trusted = self.trusted_mcp_servers(cx);
        self.open_overlay(Overlay::Mcp(McpModal::new(paths, statuses, tab).with_trusted(trusted)));
    }

    /// The servers the owner allowed to run in this folder.
    ///
    /// The trust is what can be taken back: the server itself is written in a
    /// config file, and the permission to run it is kept beside it.
    pub(crate) fn trusted_mcp_servers(&self, cx: &LoopCtx<'_>) -> Vec<flashagent_tui::mcp_view::TrustedServer> {
        self.config
            .mcp_servers_trusted_in(cx.cwd)
            .into_iter()
            .map(|t| flashagent_tui::mcp_view::TrustedServer { name: t.name.clone(), command: t.command.clone() })
            .collect()
    }
}

pub(crate) fn navigate_menu(menu: &mut SelectMenu<String>, code: KeyCode, mods: KeyModifiers) {
    match code {
        KeyCode::Up => menu.up(),
        KeyCode::Down => menu.down(),
        KeyCode::Home => {
            if let Some(&idx) = menu.filtered_indices().first() { menu.selected = idx; }
        }
        KeyCode::End => {
            if let Some(&idx) = menu.filtered_indices().last() { menu.selected = idx; }
        }
        KeyCode::PageUp => menu.page_up(),
        KeyCode::PageDown => menu.page_down(),
        KeyCode::Backspace => menu.pop_filter_char(),
        KeyCode::Char(c) if !mods.contains(KeyModifiers::CONTROL) && !mods.contains(KeyModifiers::ALT) => {
            menu.push_filter_char(c);
        }
        _ => {}
    }
}

impl App {
    /// `/usage`: tabs, scrolling, close, and the limits refresh.
    pub(crate) fn usage_key(
        &mut self,
        cx: &LoopCtx<'_>,
        mut view: Box<flashagent_tui::usage_view::UsageView>,
        code: KeyCode,
        mods: KeyModifiers,
    ) {
        use flashagent_tui::usage_view::UsageAction;
        match view.handle_key(code, mods) {
            UsageAction::Close => {}
            UsageAction::RefreshLimits => {
                view.set_limits_loading(true);
                self.overlay = Some(Overlay::Usage(view));
                self.refresh_usage_limits(cx);
            }
            UsageAction::None => self.overlay = Some(Overlay::Usage(view)),
        }
    }
}
