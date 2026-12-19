//! Switching provider while the app runs. The client is pointed at the new
//! server and asks it what it runs; the model, its window, its thinking
//! settings and the warm prompt cache follow. The conversation stays: the
//! history is the same whatever protocol carries it.

use super::*;
use flashagent_core::config::normalize_url;
use flashagent_tui::i18n::tr_fill;
use flashagent_tui::providers::{self, ProviderArg, ProvidersAction};
use flashagent_tui::{OrchestratorAction, OrchestratorView, ProvidersView, SubagentsAction, SubagentsView};

/// A switch whose server has not answered yet.
pub(crate) struct ProviderSwitch {
    pub(crate) name: String,
    /// As the client has it; `ProviderReady` names it back.
    pub(crate) url: String,
}

/// The window assumed for a model no server has described.
pub(crate) const UNKNOWN_CONTEXT: usize = 0;

/// Counts switches, so only the latest one reports its server's answer.
static SWITCHES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

impl App {
    /// The client talks to the provider the config calls active.
    pub(crate) fn on_active_provider(&self, source: &BackendSource) -> bool {
        let active = self.config.active_profile();
        normalize_url(&active.url) == normalize_url(&source.0.base_url()) && active.protocol == source.0.protocol()
    }

    /// On the line under the prompt, which shows while a turn runs and while
    /// something is typed.
    pub(crate) fn refuse_switch_while_busy(&mut self) {
        self.say(BackgroundNotice::fading(providers::busy().to_string(), 6).warning());
        self.renderer.request_reprint();
    }

    /// `/provider [name]`.
    pub(crate) fn provider_command(&mut self, cx: &LoopCtx<'_>, arg: &str) {
        match providers::provider_arg(&self.config, arg) {
            ProviderArg::Switch(name) => self.switch_provider(cx, &name),
            ProviderArg::Menu(filter) => {
                let mut menu = providers::provider_menu(&self.config);
                filter.chars().for_each(|c| menu.push_filter_char(c));
                self.open_overlay(Overlay::Provider(menu));
            }
        }
    }

    pub(crate) fn open_providers_view(&mut self) {
        self.open_overlay(Overlay::Providers(Box::new(ProvidersView::new(&self.config))));
    }

    /// To a saved provider, by name; it becomes the one to start with next time.
    pub(crate) fn switch_provider(&mut self, cx: &LoopCtx<'_>, name: &str) {
        if self.running {
            self.refuse_switch_while_busy();
            return;
        }
        let already = self.config.active_orchestrator.is_none()
            && self.config.run_provider.is_none()
            && self.config.active_profile().name == name
            && self.provider_switch.is_none()
            && self.on_active_provider(cx.source);
        if already {
            self.notice(format!("Already on {name}"));
            return;
        }
        if !self.config.activate(name) {
            self.notice(format!("No provider called {name}"));
            return;
        }
        self.config.active_orchestrator = None;
        self.orchestrator_executor = None;
        self.executor_context = None;
        self.save_config();
        self.sync_subagents(cx);
        self.connect_active(cx);
    }

    fn discover_models_for_pickers(&self, cx: &LoopCtx<'_>) {
        let active_name = self.config.active_profile().name.clone();
        let retries = self.config.network_retries;
        for profile in self.config.providers.clone() {
            let is_active = profile.name.eq_ignore_ascii_case(&active_name);
            if is_active && !self.available_models.is_empty() {
                continue;
            }
            let tx_bg = cx.tx.clone();
            tokio::spawn(async move {
                let client = flashagent_llm::Client::new(profile.endpoint(), &profile.model);
                client.set_max_retries(retries.min(1));
                if let Some(disc) = client.discover_server().await {
                    let models = providers::offered_models(&disc);
                    if !models.is_empty() {
                        let _ = tx_bg.send(UiEvent::ProviderModelsLoaded {
                            provider: profile.name,
                            models,
                        });
                    }
                }
            });
        }
    }

    pub(crate) fn open_orchestrator_view(&mut self, cx: &LoopCtx<'_>) {
        let mut view = OrchestratorView::new(&self.config);
        let active_name = self.config.active_profile().name.clone();
        if !self.available_models.is_empty() {
            view.set_provider_models(&active_name, self.available_models.clone());
        }
        self.discover_models_for_pickers(cx);
        self.open_overlay(Overlay::Orchestrator(Box::new(view)));
    }

    pub(crate) fn open_subagents_view(&mut self, cx: &LoopCtx<'_>) {
        let mut view = SubagentsView::new(&self.config);
        let active_name = self.config.active_profile().name.clone();
        if !self.available_models.is_empty() {
            view.set_provider_models(&active_name, self.available_models.clone());
        }
        self.discover_models_for_pickers(cx);
        self.open_overlay(Overlay::Subagents(Box::new(view)));
    }

    pub(crate) fn orchestrator_command(&mut self, cx: &LoopCtx<'_>, arg: &str) {
        let trimmed = arg.trim();
        if trimmed.is_empty() {
            self.open_orchestrator_view(cx);
        } else if trimmed.eq_ignore_ascii_case("off") || trimmed.eq_ignore_ascii_case("none") {
            self.activate_orchestrator(cx, None);
        } else {
            self.activate_orchestrator(cx, Some(trimmed));
        }
    }

    pub(crate) fn activate_orchestrator(&mut self, cx: &LoopCtx<'_>, name: Option<&str>) {
        if self.running {
            self.refuse_switch_while_busy();
            return;
        }
        let Some(name) = name.map(str::trim).filter(|n| !n.is_empty()) else {
            self.config.active_orchestrator = None;
            self.orchestrator_executor = None;
            self.executor_context = None;
            self.save_config();
            self.sync_subagents(cx);
            self.refresh_welcome_state(cx.source, cx.mascot_mood);
            self.notice(flashagent_tui::i18n::tr("Orchestrator disabled · single-model mode"));
            return;
        };
        let Some(preset) = self.config.orchestrator_preset(name).cloned() else {
            self.notice(tr_fill("No orchestrator preset called {name}", &[("name", name)]));
            return;
        };
        let Some((planner_profile, planner_endpoint)) = self.config.endpoint_for_role(&preset.planner) else {
            self.notice(tr_fill(
                "Planner provider '{provider}' was not found",
                &[("provider", &preset.planner.provider)],
            ));
            return;
        };
        let Some((executor_profile, executor_endpoint)) = self.config.endpoint_for_role(&preset.executor) else {
            self.notice(tr_fill(
                "Executor provider '{provider}' was not found",
                &[("provider", &preset.executor.provider)],
            ));
            return;
        };

        self.config.active_orchestrator = Some(preset.name.clone());
        self.save_config();

        cx.source.0.set_endpoint(planner_endpoint.clone());
        cx.source.0.set_model(&planner_profile.model);
        cx.source.0.set_max_retries(self.config.network_retries);
        self.current_model = planner_profile.model.clone();
        self.current_effort = preset.planner.thinking_effort.clone();
        self.provider_switch = None;
        cx.tools_arc.set_model_name(&self.current_model);
        self.token_tracker.on_identity_change();
        let planner_cap = planner_profile.context_window.unwrap_or(self.context_usage.total_capacity);
        self.context_usage.total_capacity = planner_cap;
        self.context_usage.invalidate_server();

        let planner_bg = cx.source.clone();
        let tx_bg = cx.tx.clone();
        tokio::spawn(async move {
            if let Some(disc) = planner_bg.discover_server().await {
                let _ = tx_bg.send(UiEvent::ServerDiscovered(disc));
            }
        });

        let exec_client = flashagent_llm::Client::new(executor_endpoint, &executor_profile.model);
        exec_client.set_max_retries(self.config.network_retries);
        let exec_source = Arc::new(BackendSource(exec_client));
        let exec_bg = exec_source.clone();
        tokio::spawn(async move {
            let _ = exec_bg.discover_server().await;
        });
        self.orchestrator_executor = Some(exec_source);
        self.executor_context = Some(ExecutorContextState {
            used: 0,
            capacity: executor_profile.context_window.unwrap_or(0),
            mode: preset.default_mode.clone(),
            model: executor_profile.model.clone(),
        });

        self.sync_subagents(cx);
        self.remember_switch(Some(&format!("Orchestrator: {}", preset.name)), false, false);
        self.refresh_welcome_state(cx.source, cx.mascot_mood);
        self.notice(tr_fill(
            "Orchestrator active: {name} ({planner} → {executor})",
            &[
                ("name", &preset.name),
                ("planner", &planner_profile.model),
                ("executor", &executor_profile.model),
            ],
        ));
    }

    /// Points the client at the active provider and asks its server what it
    /// runs; `provider_ready` takes the answer.
    pub(crate) fn connect_active(&mut self, cx: &LoopCtx<'_>) {
        let profile = self.config.active_profile().clone();
        let endpoint = profile.endpoint();
        self.provider_switch = Some(ProviderSwitch { name: profile.name.clone(), url: endpoint.url.clone() });
        // A warm-up still reading the old server's prefix is no use to the new one.
        if let Some((_, task)) = self.warm_task.take() {
            task.abort();
        }
        self.cache_warm_key = None;
        // The old server's absence is not the new one's; the new one's is said anew.
        self.announced_mood = MascotMood::Checking;
        if self.background.as_ref().is_some_and(|b| b.text.starts_with(offline_notice())) {
            self.background = None;
        }
        self.notice(tr_fill("Connecting to {name} \u{b7} {url}\u{2026}", &[("name", &profile.name), ("url", &endpoint.url)]));
        // Here, not in the task, so quick switches reach the client in order. A
        // look at the old server still under way is dropped by the client.
        cx.source.0.set_endpoint(endpoint.clone());
        cx.source.0.set_model(&profile.model);
        let (source, tx, busy) = (cx.source.clone(), cx.tx.clone(), cx.is_discovering.clone());
        let this_switch = SWITCHES.fetch_add(1, Ordering::SeqCst) + 1;
        tokio::spawn(async move {
            busy.store(true, Ordering::SeqCst);
            let discovery = source.discover_server().await;
            busy.store(false, Ordering::SeqCst);
            if SWITCHES.load(Ordering::SeqCst) == this_switch {
                let _ = tx.send(UiEvent::ProviderReady { url: endpoint.url, discovery });
            }
        });
    }

    /// The new server answered, or did not. Its saved model is taken up if it
    /// has it, and saved as the provider's model if another had to be chosen.
    pub(crate) fn provider_ready(&mut self, cx: &LoopCtx<'_>, url: &str, discovery: Option<flashagent_llm::ServerDiscovery>) {
        if self.provider_switch.as_ref().is_none_or(|s| s.url != url) {
            // A later switch overtook this one.
            return;
        }
        let Some(switch) = self.provider_switch.take() else { return };
        let saved = self.config.active_profile().model.clone();
        let model = providers::model_after_switch(&saved, discovery.as_ref(), self.config.endpoint().api_key.is_some());
        self.available_models = discovery.as_ref().map(providers::offered_models).unwrap_or_default();
        // The old model's window says nothing about the new one.
        self.current_context = None;
        self.context_usage.total_capacity = UNKNOWN_CONTEXT;
        cx.tools_arc.set_model_name(&model);

        // The next turn's separator carries provider, model and effort. An
        // unavailable model list is not a failed connection: do not append a
        // second yellow announcement when a saved model can still answer.
        self.remember_switch(Some(&switch.name), false, false);

        self.switch_model(cx, &model);
        if !model.is_empty() && model != saved {
            self.config.active_profile_mut().model = model.clone();
            self.save_config();
        }
        self.refresh_welcome_state(cx.source, cx.mascot_mood);
        self.renderer.request_reprint();
    }

    /// `/provider`'s menu: a provider switches, the last two rows add or edit.
    pub(crate) async fn provider_menu_key(&mut self, cx: &mut LoopCtx<'_>, mut menu: SelectMenu<String>, code: KeyCode, mods: KeyModifiers) {
        match code {
            KeyCode::Enter => {
                let picked = menu.selected_value().cloned().filter(|_| !menu.filtered_indices().is_empty());
                match picked.as_deref() {
                    None => self.overlay = Some(Overlay::Provider(menu)),
                    Some(providers::ADD) => self.run_setup_in_app(cx, true).await,
                    Some(providers::MANAGE) => self.open_providers_view(),
                    Some(providers::THIS_RUN) => self.notice(tr_fill("Already on {name} for this run", &[("name", &self.config.active_profile().name)])),
                    Some(val) if val.starts_with(providers::ORCHESTRATOR_PREFIX) => {
                        if let Some(name) = val.strip_prefix(providers::ORCHESTRATOR_PREFIX) {
                            self.activate_orchestrator(cx, Some(name));
                        }
                    }
                    Some(name) => self.switch_provider(cx, name),
                }
            }
            KeyCode::Esc => {}
            _ => {
                navigate_menu(&mut menu, code, mods);
                self.overlay = Some(Overlay::Provider(menu));
            }
        }
    }

    /// Settings -> Providers.
    pub(crate) async fn providers_key(&mut self, cx: &mut LoopCtx<'_>, mut view: Box<ProvidersView>, code: KeyCode, mods: KeyModifiers) {
        match view.handle_key(code, mods) {
            ProvidersAction::None => {}
            ProvidersAction::Close => return,
            ProvidersAction::Switch(name) => return self.switch_provider(cx, &name),
            ProvidersAction::Add => return self.run_setup_in_app(cx, true).await,
            ProvidersAction::Save { original, profile } => self.save_edited_provider(cx, &mut view, &original, profile),
            ProvidersAction::Delete(name) => {
                if self.config.remove_provider(&name) {
                    self.save_config();
                    view.refresh(&self.config);
                    view.status = Some(format!("Deleted {name}"));
                }
            }
        }
        self.overlay = Some(Overlay::Providers(view));
    }

    pub(crate) fn orchestrator_key(&mut self, cx: &LoopCtx<'_>, mut view: Box<OrchestratorView>, code: KeyCode, mods: KeyModifiers) {
        match view.handle_key(code, mods) {
            OrchestratorAction::None => {}
            OrchestratorAction::Close => return,
            OrchestratorAction::Activate(target) => {
                self.activate_orchestrator(cx, target.as_deref());
                view.refresh(&self.config);
                if target.is_none() {
                    view.status = Some(flashagent_tui::i18n::tr("Orchestrator disabled").to_string());
                } else if let Some(name) = target {
                    view.status = Some(tr_fill("Activated {name}", &[("name", &name)]));
                }
            }
            OrchestratorAction::Save { original, preset } => {
                let name = preset.name.trim().to_string();
                if name.is_empty() {
                    view.refused(flashagent_tui::i18n::tr("Preset name cannot be empty"));
                } else {
                    if !original.is_empty() && !original.eq_ignore_ascii_case(&name) {
                        let was_active = self.config.active_orchestrator.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(&original));
                        self.config.delete_orchestrator_preset(&original);
                        if was_active {
                            self.config.active_orchestrator = Some(name.clone());
                        }
                    }
                    self.config.save_orchestrator_preset(*preset);
                    self.save_config();
                    view.saved(&self.config, &name);
                    if self.config.active_orchestrator.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(&name)) && !self.running {
                        self.activate_orchestrator(cx, Some(&name));
                    } else {
                        self.sync_subagents(cx);
                    }
                }
            }
            OrchestratorAction::Delete(name) => {
                if self.config.delete_orchestrator_preset(&name) {
                    if self.config.active_orchestrator.is_none() {
                        self.orchestrator_executor = None;
                        self.executor_context = None;
                    }
                    self.save_config();
                    self.sync_subagents(cx);
                    view.refresh(&self.config);
                    view.status = Some(tr_fill("Deleted {name}", &[("name", &name)]));
                }
            }
        }
        self.overlay = Some(Overlay::Orchestrator(view));
    }

    pub(crate) fn subagents_key(&mut self, cx: &LoopCtx<'_>, mut view: Box<SubagentsView>, code: KeyCode, mods: KeyModifiers) {
        match view.handle_key(code, mods) {
            SubagentsAction::None => {}
            SubagentsAction::Close => return,
            SubagentsAction::Save { original, profile } => {
                let name = profile.name.trim().to_string();
                if name.is_empty() {
                    view.refused(flashagent_tui::i18n::tr("Profile name cannot be empty"));
                } else {
                    if !original.is_empty() && !original.eq_ignore_ascii_case(&name) {
                        self.config.delete_subagent_profile(&original);
                    }
                    self.config.save_subagent_profile(*profile);
                    self.save_config();
                    self.sync_subagents(cx);
                    view.saved(&self.config, &name);
                }
            }
            SubagentsAction::Delete(name) => {
                if self.config.delete_subagent_profile(&name) {
                    self.save_config();
                    self.sync_subagents(cx);
                    view.refresh(&self.config);
                    view.status = Some(tr_fill("Deleted {name}", &[("name", &name)]));
                }
            }
        }
        self.overlay = Some(Overlay::Subagents(view));
    }

    /// An edit to the provider in use reconnects to it, which waits for a
    /// running answer to finish.
    fn save_edited_provider(&mut self, cx: &LoopCtx<'_>, view: &mut ProvidersView, original: &str, profile: flashagent_core::config::ProviderProfile) {
        let in_use = self.config.run_provider.is_none() && self.config.active_profile().name == original;
        let before = self.config.profile(original).cloned();
        let reconnect = in_use
            && before.is_some_and(|b| {
                b.url != profile.url
                    || b.protocol != profile.protocol
                    || b.api_key != profile.api_key
                    || b.model != profile.model
                    // A changed User-Agent is a changed client: the gateway
                    // reads it before the key.
                    || b.user_agent != profile.user_agent
                    || b.context_window != profile.context_window
            });
        if reconnect && self.running {
            view.refused(providers::busy());
            return;
        }
        let name = profile.name.trim().to_string();
        if let Err(why) = self.config.replace_provider(original, profile) {
            view.refused(why);
            return;
        }
        self.save_config();
        view.saved(&self.config, &name);
        if reconnect {
            self.connect_active(cx);
        } else {
            self.refresh_welcome(cx.source, cx.mascot_mood);
        }
    }

    /// The setup steps in the app, which has the whole screen meanwhile; what
    /// they save is connected to at once. `adding` asks only for a provider.
    pub(crate) async fn run_setup_in_app(&mut self, cx: &mut LoopCtx<'_>, adding: bool) {
        if self.running {
            self.refuse_switch_while_busy();
            return;
        }
        let mut deferred = Vec::new();
        let completed = flashagent_tui::run_wizard_channel(&mut self.config, adding, cx.rx, &mut deferred).await.unwrap_or(false);
        for ev in deferred {
            let _ = cx.tx.send(ev);
        }
        // The wizard had the whole screen.
        self.renderer.request_reprint();
        if completed {
            if !adding {
                self.current_effort = self.config.thinking_effort.clone();
                cx.perm.state().set_mode(self.config.permission_mode);
            }
            self.connect_active(cx);
        }
    }
}
