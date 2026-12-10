use super::*;
use flashagent_tui::i18n::{tr, tr_fill};

impl App {
    /// The next launch starts in the current mode. A `/goal` run's Accept All is
    /// never remembered.
    pub(crate) fn remember_mode(&mut self, mode: PermissionMode) {
        if self.goal_state.is_some() || self.config.permission_mode == mode || (mode.is_yolo() && !self.config.yolo_mode) {
            return;
        }
        self.config.permission_mode = mode;
        self.save_config();
    }

    /// A failure is shown: a setting that silently does not stick is found out
    /// only on the next launch.
    pub(crate) fn save_config(&mut self) {
        flashagent_tui::autocomplete::set_provider_names(flashagent_tui::providers::completion_entries(&self.config));
        flashagent_tui::autocomplete::set_theme_names(&self.config);
        if let Err(e) = self.config.save() {
            self.notice(flashagent_tui::i18n::tr_fill("Settings not saved: {e}", &[("e", &e.to_string())]));
        }
        // What the models were measured to be goes with it: a model that was
        // measured today is not measured again tomorrow, and the first
        // request of the next session is counted with what was learned here.
        if let Some(path) = flashagent_llm::measurements_path() {
            flashagent_llm::save_measurements(&path);
        }
    }

    /// Keeps the chosen effort across a restart. Without this the level lived
    /// only in the running session, and the next launch silently went back to
    /// whatever the config last held, which looked like the setting not
    /// applying at all.
    pub(crate) fn save_live_effort(&mut self) {
        if self.config.thinking_effort.eq_ignore_ascii_case(&self.current_effort) {
            return;
        }
        self.config.thinking_effort = self.current_effort.clone();
        self.save_config();
    }

    /// Remembers which thinking level the session runs on now. The rule is
    /// written with the next message that uses it; the menu closing is not a
    /// message.
    pub(crate) fn remember_effort_switch(&mut self) {
        self.remember_switch(None, false, true);
    }

    /// `/update: watch an update already under way in the background,
    /// or check, download and install in one go.
    /// /editor and Ctrl+X Ctrl+E.
    pub(crate) fn open_external_editor(&mut self) {
        match open_in_external_editor(&self.input, &self.config.external_editor) {
            Ok(edited) => {
                self.input.set(edited);
                // The edited text is not the history entry it came from: ↑/↓
                // used to replace it with a neighbour as if it were untouched.
                self.history_index = None;
                self.autocomplete_idx = 0;
            }
            Err(err) => self.notice(flashagent_tui::i18n::tr_fill("Failed to launch external editor: {err}", &[("err", &err.to_string())])),
        }
        self.renderer.request_reprint();
    }

    pub(crate) fn start_or_watch_update(&mut self, cx: &LoopCtx<'_>) {
        let action = update_key_action(
            flashagent_svc::updater::is_dev_mode(),
            self.update_progress.is_some(),
            cx.update_busy.load(Ordering::SeqCst),
            self.pending_update.is_some(),
        );
        self.renderer.request_reprint();
        let checking = |channel: flashagent_core::config::UpdateChannel| {
            BackgroundNotice::fading(format!("{UPDATE_LINE_PREFIX}\u{b7} {}", flashagent_tui::i18n::tr_fill("checking the {channel} channel\u{2026}", &[("channel", channel.label())])), 30)
        };
        match action {
            UpdateKeyAction::DevMode => {
                self.say(BackgroundNotice::fading(tr("Auto-updater is disabled in dev mode"), 6));
                return;
            }
            UpdateKeyAction::ShowProgress => {
                self.update_watched = true;
                if let Some((version, stage)) = &self.update_progress {
                    self.say(BackgroundNotice::sticky(update_progress_line(version, *stage)));
                }
                return;
            }
            UpdateKeyAction::WatchCheck => {
                self.update_watched = true;
                self.say(checking(self.config.update_channel));
                return;
            }
            UpdateKeyAction::InstallPending | UpdateKeyAction::CheckAndInstall => {}
        }
        // Claimed, not just read: the background updater may have started in between.
        if cx.update_busy.swap(true, Ordering::SeqCst) {
            self.update_watched = true;
            self.say(checking(self.config.update_channel));
            return;
        }
        self.update_watched = true;
        let update_tx = cx.update_tx.clone();
        let busy = cx.update_busy.clone();
        let pending = if action == UpdateKeyAction::InstallPending { self.pending_update.clone() } else { None };
        self.say(match &pending {
            Some((version, ..)) => BackgroundNotice::sticky(format!(
                "{UPDATE_LINE_PREFIX}{}",
                tr_fill("{version} \u{b7} starting the download\u{2026}", &[("version", version)])
            )),
            None => checking(self.config.update_channel),
        });
        let channel = self.config.update_channel;
        tokio::spawn(async move {
            let target = match pending {
                Some(found) => Ok(Some(found)),
                None => match flashagent_svc::updater::check_for_updates(channel, flashagent_svc::updater::DEFAULT_RELEASES_API).await {
                    Ok(flashagent_svc::updater::UpdateStatus::UpdateAvailable { target, asset_name, download_url, checksums_url, .. }) => {
                        Ok(Some((target, asset_name, download_url, checksums_url)))
                    }
                    Ok(flashagent_svc::updater::UpdateStatus::UpToDate { current, .. }) => Err(UpdateNotice::UpToDate { version: current }),
                    Err(e) => Err(UpdateNotice::Failed { error: e.to_string() }),
                },
            };
            let notice = match target {
                Ok(Some((version, asset_name, download_url, checksums_url))) => {
                    let progress_tx = update_tx.clone();
                    let for_progress = version.clone();
                    let result = flashagent_svc::updater::download_and_apply_with_progress(
                        &download_url,
                        &asset_name,
                        checksums_url.as_deref(),
                        move |stage| {
                            let _ = progress_tx.send(UpdateNotice::Progress { version: for_progress.clone(), stage });
                        },
                    )
                    .await;
                    match result {
                        Ok(_) => UpdateNotice::Ready { version },
                        Err(e) => UpdateNotice::Failed { error: e.to_string() },
                    }
                }
                Ok(None) => return,
                Err(notice) => notice,
            };
            busy.store(false, Ordering::SeqCst);
            let _ = update_tx.send(notice);
        });
    }

    /// The command popup the arrows move in: only while a command is being
    /// typed. A recalled prompt that starts with a path (`/home/me/shot.png
    /// what is this`) has none, and the arrows go on through the history.
    pub(crate) fn command_popup(&self) -> Option<AutocompletePopup> {
        if self.running || self.history_index.is_some() || !self.input.starts_with('/') || self.input.line_count() != 1 {
            return None;
        }
        AutocompletePopup::for_input(&self.input, std::path::Path::new("."), self.autocomplete_idx).filter(|ac| !ac.items.is_empty())
    }

    /// Ends the history walk; an emptied prompt offers the suggestion again.
    fn edited(&mut self) {
        self.history_index = None;
        self.autocomplete_idx = 0;
        if self.input.is_empty() && self.latest_suggestion.is_some() {
            self.suggested_prompt = self.latest_suggestion.clone();
        }
    }

    /// Typing narrows, Ctrl+F again goes further back, Enter or → takes the match,
    /// Esc restores the draft.
    pub(crate) fn history_search_key(&mut self, code: KeyCode, mods: KeyModifiers) {
        let Some(search) = self.history_search.as_mut() else { return };
        let ctrl = mods.contains(KeyModifiers::CONTROL);
        match code {
            KeyCode::Char(c) if ctrl && matches!(latin(c), 'f' | 'r') => search.older(&self.input_history),
            KeyCode::Char(c) if ctrl && latin(c) == 'g' => {
                let draft = std::mem::take(&mut search.draft);
                self.input.set(draft);
                self.history_search = None;
            }
            KeyCode::Char(c) if !ctrl && !mods.contains(KeyModifiers::ALT) => search.type_char(c),
            KeyCode::Backspace => search.backspace(),
            KeyCode::Esc => {
                let draft = std::mem::take(&mut search.draft);
                self.input.set(draft);
                self.history_search = None;
            }
            KeyCode::Enter | KeyCode::Right => {
                let found = search.found(&self.input_history).map(str::to_string);
                let draft = std::mem::take(&mut search.draft);
                self.input.set(found.unwrap_or(draft));
                self.history_search = None;
                self.history_index = None;
            }
            _ => {}
        }
        self.renderer.request_reprint();
    }

    /// Keys the overlays did not claim.
    pub(crate) async fn handle_key(&mut self, cx: &mut LoopCtx<'_>, code: KeyCode, mods: KeyModifiers) -> Flow {
        if self.history_search.is_some() {
            self.history_search_key(code, mods);
            return Flow::Next;
        }
        // Ctrl+X Ctrl+E, as in bash: the prompt in an external editor. Any other
        // key after Ctrl+X is itself.
        let after_ctrl_x = self.ctrl_x_at.take().is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(2));
        if mods.contains(KeyModifiers::CONTROL) {
            match latin_key(code) {
                Some('x') => {
                    self.ctrl_x_at = Some(std::time::Instant::now());
                    return Flow::Continue;
                }
                Some('e') if after_ctrl_x && !self.running => {
                    self.open_external_editor();
                    return Flow::Continue;
                }
                _ => {}
            }
        }
        if let Some(flow) = self.handle_view_key(cx, code, mods) { return flow; }
        if let Some(flow) = self.handle_clipboard_key(cx, code, mods) { return flow; }
        if let Some(flow) = self.handle_navigation_key(cx, code, mods) { return flow; }
        if let Some(flow) = self.handle_editing_key(cx, code, mods).await { return flow; }
        Flow::Next
    }

    fn handle_view_key(&mut self, cx: &mut LoopCtx<'_>, code: KeyCode, mods: KeyModifiers) -> Option<Flow> {
        match code {
            KeyCode::Esc => {
                if let Some(cancel) = &self.compaction_cancel {
                    cancel.store(true, Ordering::Relaxed);
                    self.renderer.request_reprint();
                    return Some(Flow::Next);
                }
                // A steering draft goes first: a turn stopped to clear two words is lost work.
                if self.running && self.input.is_empty() {
                    self.interrupt(cx);
                } else if !self.input.is_empty() {
                    self.input.clear();
                    self.autocomplete_idx = 0;
                    self.history_index = None;
                    if self.latest_suggestion.is_some() {
                        self.suggested_prompt = self.latest_suggestion.clone();
                    }
                    self.renderer.request_reprint();
                } else if !self.attachments.is_empty() {
                    self.attachments.clear();
                    self.say(BackgroundNotice::fading(tr("Attachments cleared").to_string(), 4));
                    self.renderer.request_reprint();
                } else if self.renderer.plan_zone.is_some() && !self.plan_hidden {
                    // The plan box is the next thing on the way out: a press
                    // sends it away until the plan changes again.
                    self.plan_hidden = true;
                    self.renderer.request_reprint();
                } else {
                    // Esc closes and cancels, and never quits: it is pressed twice to close a
                    // menu and then a card as often as to leave. Ctrl+D and Ctrl+C Ctrl+C quit.
                    self.suggested_prompt = None;
                    self.latest_suggestion = None;
                    self.renderer.request_reprint();
                }
            }
            KeyCode::F(1) => {
                self.open_overlay(Overlay::Context(ContextModal::new(self.context_usage.clone())));
            }
            KeyCode::Char('r') | KeyCode::Char('R') | KeyCode::Char('\u{043a}') | KeyCode::Char('\u{041a}')
                if mods.contains(KeyModifiers::CONTROL) =>
            {
                // It did nothing and said nothing while an answer was written.
                if self.running {
                    self.say(BackgroundNotice::fading(tr("Ctrl+R regenerates once the answer is done · Esc stops it now").to_string(), 4));
                    self.renderer.request_reprint();
                } else if cx.question_gate.pending().is_none()
                    && self.overlay.is_none()
                    && !self.regenerate(cx)
                {
                    let now = std::time::Instant::now();
                    self.copy_toast = Some((tr("No previous turn to regenerate").to_string(), now));
                    self.renderer.request_reprint();
                }
            }

            // F2 cycles none -> last -> all.
            KeyCode::F(2) => {
                self.cycle_verbose();
            }

            // Alt+O: all thinking blocks.
            KeyCode::Char('o') | KeyCode::Char('O') | KeyCode::Char('\u{0449}') | KeyCode::Char('\u{0429}')
                if mods.contains(KeyModifiers::ALT) =>
            {
                self.all_expanded = !self.all_expanded;
                if self.all_expanded {
                    self.last_expanded = false;
                }
                self.renderer.request_reprint();
            }

            // Ctrl+O: the last thinking block.
            KeyCode::Char('o') | KeyCode::Char('O') | KeyCode::Char('\u{0449}') | KeyCode::Char('\u{0429}')
                if mods.contains(KeyModifiers::CONTROL) =>
            {
                self.last_expanded = !self.last_expanded;
                if self.last_expanded {
                    self.all_expanded = false;
                }
                self.renderer.request_reprint();
            }

            // Ctrl+G: the prompt goes aside and comes back. A prompt written
            // and not yet sent has to survive the command typed over it, and
            // the command that asks for it is usually /compact.
            KeyCode::Char('g') | KeyCode::Char('G') | KeyCode::Char('\u{043f}') | KeyCode::Char('\u{041f}')
                if mods.contains(KeyModifiers::CONTROL) && self.overlay.is_none() && cx.question_gate.pending().is_none() =>
            {
                self.park_prompt();
            }

            KeyCode::F(4)
            | KeyCode::Char('t') | KeyCode::Char('T') | KeyCode::Char('\u{0435}') | KeyCode::Char('\u{0415}')
                if mods.contains(KeyModifiers::CONTROL) || mods.contains(KeyModifiers::ALT) || matches!(code, KeyCode::F(4)) =>
            {
                self.open_effort_menu(cx.source);
            }

            KeyCode::F(3)
            | KeyCode::Char('m') | KeyCode::Char('M') | KeyCode::Char('\u{044c}') | KeyCode::Char('\u{042c}')
                if mods.contains(KeyModifiers::CONTROL) || mods.contains(KeyModifiers::ALT) || matches!(code, KeyCode::F(3)) =>
            {
                self.open_model_menu(cx.source);
            }
            _ => return None,
        }
        Some(Flow::Next)
    }

    /// Ctrl+G: one key takes the prompt aside and one key brings it back. What
    /// is in the composer and what was parked swap places, so pressing it twice
    /// is where it started: the long prompt sits still while /compact is typed,
    /// and the empty prompt left behind is what the slot holds.
    pub(crate) fn park_prompt(&mut self) {
        let written = self.input.take();
        let parked = self.parked_prompt.take();
        let back = parked.as_deref().map(|text| text.chars().count()).unwrap_or(0);
        self.input.set(parked.unwrap_or_default());
        let kept = written.trim().chars().count();
        if kept > 0 {
            self.parked_prompt = Some(written);
        }
        let said = if back > 0 {
            tr_fill("Prompt back ({n} characters) \u{b7} Ctrl+G parks it again", &[("n", &back.to_string())])
        } else if kept > 0 {
            tr_fill("Prompt parked ({n} characters) \u{b7} Ctrl+G brings it back", &[("n", &kept.to_string())])
        } else {
            tr("There is no prompt to park").to_string()
        };
        if back > 0 {
            // A restored prompt fills the composer, so the line under it is the
            // only place left to say that it came back.
            self.say(BackgroundNotice::fading(said, 5));
        } else {
            self.notice(said);
        }
    }

    fn handle_clipboard_key(&mut self, cx: &mut LoopCtx<'_>, code: KeyCode, mods: KeyModifiers) -> Option<Flow> {
        match code {
            // Letter keys also match their Russian-layout counterparts.
            KeyCode::Char('c') | KeyCode::Char('C') | KeyCode::Char('\u{0441}') | KeyCode::Char('\u{0421}')
                if mods.contains(KeyModifiers::CONTROL) =>
            {
                if self.running {
                    self.interrupt(cx);
                } else {
                    let now = std::time::Instant::now();
                    let is_double_tap = self.last_ctrl_c.map(|t| now.duration_since(t).as_millis() < 1200).unwrap_or(false);
                    self.last_ctrl_c = Some(now);

                    if !self.input.is_empty() {
                        flashagent_tui::clipboard::set_clipboard_text(&self.input);
                        self.copy_toast = Some((tr("Copied input to clipboard").to_string(), now));
                        self.renderer.request_reprint();
                    } else if let Some(text) = self.chat.last_assistant_text() {
                        if is_double_tap {
                            return Some(Flow::Quit);
                        }
                        flashagent_tui::clipboard::set_clipboard_text(&text);
                        self.copy_toast = Some((tr("Copied assistant response (press Ctrl+C again to exit)").to_string(), now));
                        self.renderer.request_reprint();
                    } else if is_double_tap {
                        return Some(Flow::Quit);
                    } else {
                        // Twice, as /help says: once quit a new session at a stray press.
                        self.copy_toast =
                            Some((flashagent_tui::i18n::tr("Press Ctrl+C again to exit").to_string(), now));
                        self.renderer.request_reprint();
                    }
                }
            }

            KeyCode::Char('v') | KeyCode::Char('V') | KeyCode::Char('\u{043c}') | KeyCode::Char('\u{041c}')
                if mods.contains(KeyModifiers::CONTROL) =>
            {
                self.paste_clipboard(cx);
            }

            // Ctrl+Z: remove the last attached picture.
            KeyCode::Char('z') | KeyCode::Char('Z') | KeyCode::Char('\u{044f}') | KeyCode::Char('\u{042f}')
                if mods.contains(KeyModifiers::CONTROL) && !self.attachments.is_empty() =>
            {
                if let Some(removed) = self.attachments.pop() {
                    self.say(BackgroundNotice::fading(
                        flashagent_tui::i18n::tr_fill("{what} removed", &[("what", &removed.label())]),
                        5,
                    ));
                }
                self.renderer.request_reprint();
            }

            KeyCode::Char('d') | KeyCode::Char('D')
                if mods.contains(KeyModifiers::CONTROL) && self.input.is_empty() && !self.running =>
            {
                return Some(Flow::Quit);
            }
            _ => return None,
        }
        Some(Flow::Next)
    }

    /// Shift+Tab and a click on the mode label do the same thing.
    pub(crate) fn cycle_permission_mode(&mut self, cx: &mut LoopCtx<'_>) {
        let next_mode = cx.perm.state().mode().next_with_yolo(self.config.yolo_mode);
        cx.perm.state().set_mode(next_mode);
        self.remember_mode(next_mode);
        self.refresh_welcome(cx.source, cx.mascot_mood);
        self.custom_placeholder = Some(format!("{} {}", tr("Permission mode set to:"), tr(next_mode.label())));
        if next_mode.is_yolo() {
            self.say(BackgroundNotice::fading(
                tr("YOLO: no filters · any tool and any command runs without asking"),
                8,
            ));
        }
        self.suggested_prompt = None;
        self.renderer.request_reprint();
    }

    fn handle_navigation_key(&mut self, cx: &mut LoopCtx<'_>, code: KeyCode, mods: KeyModifiers) -> Option<Flow> {
        match code {
            // Shift+Tab arrives as BackTab or as Tab with Shift.
            KeyCode::BackTab | KeyCode::Tab if matches!(code, KeyCode::BackTab) || mods.contains(KeyModifiers::SHIFT) => {
                self.cycle_permission_mode(cx);
            }
            // While a card is up the keys go to it: `handle_overlay_key` claims
            // them before this runs, and the card's own handler answers them.
            KeyCode::Tab if self.input.is_empty() => {
                let view = self.runtime_settings(cx.perm.state().mode(), cx.source);
                self.open_overlay(Overlay::Settings(Box::new(view)));
            }
            KeyCode::Tab if self.input.starts_with('/') => {
                if let Some(ac) = AutocompletePopup::for_input(&self.input, std::path::Path::new("."), self.autocomplete_idx) {
                    self.input.set(ac.complete_input(&self.input));
                    self.autocomplete_idx = 0;
                }
            }
            KeyCode::Left => {
                if word_mods(mods) {
                    self.input.word_left();
                } else {
                    self.input.left();
                }
            }
            KeyCode::Right => {
                if !self.running && self.input.is_empty() {
                    if let Some(sug) = self.suggested_prompt.take() {
                        self.latest_suggestion = None;
                        self.input.set(sug);
                        self.renderer.request_reprint();
                    }
                } else if word_mods(mods) {
                    self.input.word_right();
                } else {
                    self.input.right();
                }
            }
            KeyCode::Home => self.input.home(),
            KeyCode::End => self.input.end(),
            KeyCode::Delete => {
                self.input.delete();
                self.edited();
            }
            KeyCode::Up => {
                if let Some(ac) = self.command_popup() {
                    if self.autocomplete_idx == 0 {
                        self.autocomplete_idx = ac.items.len().saturating_sub(1);
                    } else {
                        self.autocomplete_idx -= 1;
                    }
                } else if self.input.move_visual((self.last_term_size.0 as usize).saturating_sub(6), -1) {
                    // Moved within a multi-line text.
                } else if !self.running && !self.input_history.is_empty() {
                    match self.history_index {
                        None => {
                            self.current_draft = self.input.to_string();
                            let idx = self.input_history.len() - 1;
                            self.history_index = Some(idx);
                            self.input.set(self.input_history[idx].clone());
                        }
                        Some(idx) if idx > 0 => {
                            let new_idx = idx - 1;
                            self.history_index = Some(new_idx);
                            self.input.set(self.input_history[new_idx].clone());
                        }
                        _ => {}
                    }
                }
            }
            KeyCode::Down => {
                if let Some(ac) = self.command_popup() {
                    self.autocomplete_idx = (self.autocomplete_idx + 1) % ac.items.len();
                } else if self.input.move_visual((self.last_term_size.0 as usize).saturating_sub(6), 1) {
                    // Moved within a multi-line text.
                } else if !self.running {
                    if let Some(idx) = self.history_index {
                        if idx + 1 < self.input_history.len() {
                            let new_idx = idx + 1;
                            self.history_index = Some(new_idx);
                            self.input.set(self.input_history[new_idx].clone());
                        } else {
                            self.history_index = None;
                            self.input.set(std::mem::take(&mut self.current_draft));
                        }
                    }
                }
            }
            _ => return None,
        }
        Some(Flow::Next)
    }

    async fn handle_editing_key(&mut self, cx: &mut LoopCtx<'_>, code: KeyCode, mods: KeyModifiers) -> Option<Flow> {
        // A card that waits for an answer owns the keyboard: `handle_overlay_key`
        // claims every key while it is up, and its own handler answers them.
        // Nothing here has to ask a second time whether a card is waiting.
        match code {
            // Ctrl+Backspace arrives as Ctrl+H in many terminals, Alt+Backspace as
            // Backspace with Alt: both delete a word.
            KeyCode::Backspace if word_mods(mods) => {
                self.input.delete_word_before();
                self.edited();
            }
            KeyCode::Backspace => {
                self.input.backspace();
                self.edited();
            }
            // Newline instead of send: Alt+Enter, and Shift+Enter where the terminal
            // reports it; elsewhere `\` + Enter or Ctrl+J.
            KeyCode::Enter if mods.contains(KeyModifiers::ALT) || mods.contains(KeyModifiers::SHIFT) => {
                self.input.insert_char('\n');
                self.edited();
            }
            KeyCode::Enter if self.input[..self.input.cursor()].ends_with('\\') => {
                self.input.backspace();
                self.input.insert_char('\n');
                self.edited();
            }
            KeyCode::Enter => {
                self.custom_placeholder = None;
                self.suggested_prompt = None;
                self.latest_suggestion = None;
                let typed_provider = self.input.line_count() == 1
                    && matches!(self.input.split_whitespace().next(), Some("/provider" | "/providers"));
                if typed_provider && self.running {
                    // Not steering for the model: it stays typed for when the answer is done.
                    self.refuse_switch_while_busy();
                } else if let Some(switch) = self.provider_switch.as_ref().filter(|_| !self.input.starts_with('/') && !self.running) {
                    // It would go to whichever server the client has at that moment.
                    let name = switch.name.clone();
                    self.say(BackgroundNotice::fading(flashagent_tui::i18n::tr_fill("Still connecting to {name} \u{b7} send it once it answers", &[("name", &name)]), 5).warning());
                } else if self.running && matches!(self.input.trim(), "/tasks" | "/bg") {
                    // Not steering: a task may need stopping while the turn runs.
                    self.input.clear();
                    self.open_tasks(cx);
                } else if self.running && self.input.line_count() == 1 && self.input.starts_with('/') && self.steer_command(cx).await {
                    // A command, run, queued or refused: not guidance for the model.
                } else if (!self.input.is_empty() || !self.attachments.is_empty()) && self.running {
                    // A picture alone is a steer too: this branch used to ask for
                    // text, so pasting a screenshot mid-turn and pressing Enter
                    // matched neither branch and did nothing at all.
                    if let Some(steer_tx) = self.active_steer_tx.clone() {
                        let pictures = std::mem::take(&mut self.attachments);
                        let labels: Vec<String> = pictures.iter().map(|a| a.label()).collect();
                        let images: Vec<String> = pictures.iter().map(|a| a.data_url.clone()).collect();
                        let text = self.input.take();
                        self.remember_prompt(&text);
                        self.history_index = None;
                        self.current_draft.clear();
                        // What the pinned line shows is the text, or the picture
                        // that stands in for it.
                        let shown = match (text.trim().is_empty(), labels.is_empty()) {
                            (true, true) => String::new(),
                            (true, false) => format!("[{}]", labels.join(", ")),
                            (false, true) => text.clone(),
                            (false, false) => format!("{text}  [{}]", labels.join(", ")),
                        };
                        let _ = steer_tx.send(flashagent_core::Steer { text, images });
                        self.pending_steers.push((shown, pictures));
                        self.renderer.request_reprint();
                    }
                } else if (!self.input.is_empty() || !self.attachments.is_empty()) && !self.running {
                    // Enter takes what the popup highlights: "/he" and Enter is /help, as the
                    // arrows promised, not an unknown command.
                    if self.input.starts_with('/')
                        && self.input.line_count() == 1
                        && !flashagent_tui::autocomplete::is_exact_command(self.input.text())
                        && !flashagent_tui::autocomplete::is_complete_sub_command(self.input.text())
                    {
                        let picked = AutocompletePopup::for_input(&self.input, std::path::Path::new("."), self.autocomplete_idx)
                            .and_then(|ac| ac.current().map(|item| item.trigger.clone()));
                        if let Some(trigger) = picked.filter(|t| t.as_str() != self.input.trim()) {
                            self.autocomplete_idx = 0;
                            if flashagent_tui::autocomplete::needs_argument(&trigger) {
                                self.input.set(format!("{trigger} "));
                                return Some(Flow::Next);
                            }
                            self.input.set(trigger);
                        }
                    }
                    match self.submit_input(cx).await {
                        Flow::Continue => return Some(Flow::Continue),
                        Flow::Quit => return Some(Flow::Quit),
                        Flow::Next => {}
                    }
                }
            }
            KeyCode::Char(c)
                if !mods.contains(KeyModifiers::CONTROL)
                    && !mods.contains(KeyModifiers::ALT) =>
            {
                self.input.insert_char(c);
                self.history_index = None;
                self.autocomplete_idx = 0;
            }
            // Shell editing keys, on either layout.
            KeyCode::Char(c) if mods.contains(KeyModifiers::CONTROL) => match latin(c) {
                // The palette opens while a turn runs: a command that has to
                // wait is queued by the same submit path as a typed one, and
                // reading the list is no reason to type blind.
                'k' => self.open_palette(),
                // Claude Code's key: the running shell command goes on in the background.
                'b' if self.running => self.detach_shell(cx),
                // Readline's: Ctrl+A and Ctrl+E the line's ends, Ctrl+U back to its start.
                'a' => self.input.home(),
                'e' => self.input.end(),
                'u' => {
                    self.input.delete_to_line_start();
                    self.edited();
                }
                'j' => {
                    self.input.insert_char('\n');
                    self.edited();
                }
                'w' | 'h' => {
                    self.input.delete_word_before();
                    self.edited();
                }
                'f' if self.input_history.is_empty() => {
                    self.say(BackgroundNotice::fading(tr("No earlier prompts to search yet"), 4));
                    self.renderer.request_reprint();
                }
                'f' => {
                    self.history_search = Some(flashagent_tui::HistorySearch::start(self.input.to_string()));
                    self.renderer.request_reprint();
                }
                _ => {}
            },
            KeyCode::Char(c) if mods.contains(KeyModifiers::ALT) => match latin(c) {
                'b' => self.input.word_left(),
                'f' => self.input.word_right(),
                // Ctrl+K belongs to the command palette.
                'k' => {
                    self.input.delete_to_line_end();
                    self.edited();
                }
                _ => {}
            },
            _ => return None,
        }
        Some(Flow::Next)
    }
}

fn word_mods(mods: KeyModifiers) -> bool {
    mods.contains(KeyModifiers::CONTROL) || mods.contains(KeyModifiers::ALT)
}

/// `latin` of a character key.
fn latin_key(code: KeyCode) -> Option<char> {
    match code {
        KeyCode::Char(c) => Some(latin(c)),
        _ => None,
    }
}

/// The Russian layout: the letter on each key, and the letter on the same key
/// of the Latin layout.
///
/// One place for the whole interface. There were two tables for one job (one
/// for the letters, one for the keys with a sign), and a fix to one did not
/// reach the other. The letters are the ones that stay letters on both
/// layouts; the signs are the keys the Russian layout turned into letters.
const RU_LETTERS: &str = "йцукенгшщзфывапролдячсмить";
const LATIN_LETTERS: &str = "qwertyuiopasdfghjklzxcvbnm";
const RU_SIGNS: &str = "хъжэбюё";
const LATIN_SIGNS: &str = "[];',.`";

/// The Latin letter on the same key in the Russian layout, so Ctrl+W works
/// with the layout switched.
///
/// Only the letters: a letter of the Russian layout that shares its key with
/// a sign is left as it is. A shortcut never waits for it, and typing it is
/// the owner's own text.
fn latin(c: char) -> char {
    let c = c.to_lowercase().next().unwrap_or(c);
    latin_letter(c).unwrap_or(c)
}

/// The Latin letter on the same key of the Russian layout, if that key holds
/// a letter on both layouts.
pub(crate) fn latin_letter(c: char) -> Option<char> {
    lookup(RU_LETTERS, LATIN_LETTERS, c)
}

/// The character on the same key of the Russian layout, signs included: with
/// a Russian layout a shortcut arrives under the letter of that layout, and
/// it is read by the key pressed, not by the letter on it.
pub(crate) fn latin_key_char(c: char) -> Option<char> {
    latin_letter(c).or_else(|| lookup(RU_SIGNS, LATIN_SIGNS, c))
}

/// The pair of the two tables at the position of the character.
fn lookup(ru: &str, en: &str, c: char) -> Option<char> {
    ru.chars().position(|r| r == c).and_then(|i| en.chars().nth(i))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The typing table is the letter part of the shortcut table. They used to
    /// be two tables for one job, and a fix to one did not reach the other.
    #[test]
    fn the_typing_table_is_the_letter_part_of_the_shortcut_table() {
        for (ru, en) in RU_LETTERS.chars().zip(LATIN_LETTERS.chars()) {
            assert_eq!(latin_letter(ru), Some(en), "{ru}");
            assert_eq!(latin_key_char(ru), Some(en), "{ru}");
            assert_eq!(latin(ru), en, "{ru}");
        }
        for (ru, en) in RU_SIGNS.chars().zip(LATIN_SIGNS.chars()) {
            assert_eq!(latin_key_char(ru), Some(en), "{ru}");
            // Typing leaves a letter that shares its key with a sign as it
            // is: the person is typing Russian.
            assert_eq!(latin(ru), ru, "{ru}");
        }
    }

    /// Every letter of the Russian layout is on the table. The typing one did
    /// not know the seven letters that share their key with a sign.
    #[test]
    fn every_letter_of_the_russian_layout_is_known() {
        for c in "абвгдеёжзийклмнопрстуфхцчшщъыьэюя".chars() {
            assert!(latin_key_char(c).is_some(), "{c} is not on the table");
        }
    }

    /// A key of another layout is left alone.
    #[test]
    fn a_key_from_another_layout_is_left_alone() {
        assert_eq!(latin('q'), 'q');
        assert_eq!(latin_key_char('q'), None);
        assert_eq!(latin_key_char('7'), None);
    }

    /// Ctrl+G is what keeps a written prompt while /compact is typed over it:
    /// the first press frees the composer, the second puts the prompt back.
    #[test]
    fn ctrl_g_parks_the_prompt_and_brings_it_back() {
        let mut app = crate::tests::test_app();
        app.input.set("перепиши вот это всё");
        app.park_prompt();
        assert!(app.input.is_empty(), "the composer is free for the command");
        app.park_prompt();
        assert_eq!(app.input.text(), "перепиши вот это всё", "the prompt came back");
        assert!(app.parked_prompt.is_none(), "and the slot is empty again");
    }

    /// A prompt already parked is not thrown away by parking another: the two
    /// change places, so a second press is where the first one started.
    #[test]
    fn parking_another_prompt_swaps_the_two() {
        let mut app = crate::tests::test_app();
        app.input.set("first");
        app.park_prompt();
        app.input.set("second");
        app.park_prompt();
        assert_eq!(app.input.text(), "first");
        assert_eq!(app.parked_prompt.as_deref(), Some("second"));
    }
}
