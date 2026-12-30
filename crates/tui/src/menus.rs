use super::*;

pub(crate) struct ThemePicker {
    pub menu: SelectMenu<String>,
    pub preview: AppConfig,
    pub return_to: Option<Box<SettingsView>>,
    original: (flashagent_core::ColorTheme, Option<String>),
}

impl ThemePicker {
    pub fn new(config: &AppConfig, return_to: Option<Box<SettingsView>>) -> Self {
        let mut menu = SelectMenu::new(
            tr("Color theme · preview"),
            flashagent_tui::autocomplete::theme_entries(config).into_iter().map(|(name, label)| {
                SelectItem::new(label, name.clone()).with_search_text(name)
            }).collect(),
        ).with_noun(flashagent_tui::select::Noun::OPTIONS);
        menu.select_by_value(&config.theme_name().to_string());
        Self {
            menu,
            preview: config.clone(),
            return_to,
            original: (config.color_theme, config.active_theme_palette.clone()),
        }
    }

    pub fn refresh_preview(&mut self) {
        self.preview.color_theme = self.original.0;
        self.preview.active_theme_palette = self.original.1.clone();
        if !self.menu.filtered_indices().is_empty() {
            if let Some(name) = self.menu.selected_value() {
                self.preview.select_theme(name);
            }
        }
    }
}

#[cfg(test)]
mod theme_picker_tests {
    use super::*;

    #[test]
    fn builtin_identifiers_are_searchable_alongside_translated_labels() {
        let config = AppConfig::default();
        for theme in flashagent_core::ColorTheme::all() {
            let mut picker = ThemePicker::new(&config, None);
            for item in &mut picker.menu.items {
                item.label = flashagent_tui::i18n::translate(flashagent_tui::i18n::Lang::Russian, &item.label).to_string();
            }
            theme.id().chars().for_each(|c| picker.menu.push_filter_char(c));
            assert!(!picker.menu.filtered_indices().is_empty(), "{} must match in either language", theme.id());
            assert_eq!(picker.menu.selected_value().map(String::as_str), Some(theme.id()));
            picker.refresh_preview();
            assert_eq!(picker.preview.theme_name(), theme.id());
        }
    }

    #[test]
    fn the_picker_keeps_builtin_and_custom_themes_and_previews_without_mutating_config() {
        let (config, rejected) = AppConfig::from_json_str(r##"{
            "color_theme":"midnight",
            "active_theme_palette":"aurora",
            "theme_palettes":{"aurora":{"base":"midnight","colors":{"accent":"#abcdef"}}}
        }"##);
        assert!(rejected.is_empty());
        let mut picker = ThemePicker::new(&config, None);
        assert_eq!(picker.menu.items.len(), flashagent_core::ColorTheme::all().len() + 1);
        assert_eq!(picker.menu.selected_value().map(String::as_str), Some("aurora"));
        picker.menu.select_by_value(&"light".to_string());
        picker.refresh_preview();
        assert_eq!(picker.preview.theme_name(), "light");
        assert_eq!(config.theme_name(), "aurora");
        picker.menu.push_filter_char('!');
        picker.refresh_preview();
        assert_eq!(picker.preview.theme_name(), "aurora", "an empty search cannot preview a hidden item");
    }
}

/// Titled with the provider, so a switch shows whose models these are.
pub(crate) fn build_model_menu(source: &BackendSource, provider: &str) -> SelectMenu<String> {
    let title = flashagent_tui::i18n::tr("Select model · {provider}").replace("{provider}", provider);
    let Some(disc) = source.discovery().filter(|d| !d.models.is_empty()) else {
        return SelectMenu::new(title, Vec::new()).with_noun(flashagent_tui::select::Noun::MODELS).with_custom_entry();
    };
    let is_lm_studio = disc.kind == flashagent_llm::thinking::ServerKind::LmStudio;
    let has_loaded = disc.models.iter().any(|m| m.is_loaded);
    let models: Vec<_> = if is_lm_studio && has_loaded {
        disc.models.iter().filter(|m| m.is_loaded).collect()
    } else {
        disc.models.iter().collect()
    };

    let mut items = Vec::new();
    for m in models {
        use flashagent_tui::i18n::tr;
        let label = flashagent_tui::providers::model_display_name(m)
            .map(str::to_owned)
            .unwrap_or_else(|| flashagent_tui::prettify_model_id(&m.id));
        let mut tags = vec![tr(if m.is_loaded { "● loaded" } else { "○ available" }).to_owned()];
        if m.limits.openrouter_estimate {
            tags.push("OpenRouter".to_owned());
        }
        if let Some(tokens) = m.prompt_budget() {
            let label = flashagent_llm::thinking::token_count_label(tokens);
            let estimated = m.limits.openrouter_estimate && m.limits.prompt.is_none();
            tags.push(if estimated { format!("~{label}") } else { label });
        }
        if m.supports_tools {
            tags.push(tr("tools").to_owned());
        }
        if m.supports_vision {
            tags.push(tr("vision").to_owned());
        }
        if m.thinking.supported {
            tags.push(tr("reasoning").to_owned());
        }
        // The exact wire ID stays searchable and is shown for the selected
        // row without displacing capabilities in the other rows.
        items.push(SelectItem::with_description(label, tags.join(" · "), m.id.clone()).with_search_text(m.id.clone()));
    }
    SelectMenu::new(title, items).with_noun(flashagent_tui::select::Noun::MODELS).with_custom_entry()
}

pub(crate) fn build_model_menu_with_orchestrators(source: &BackendSource, config: &AppConfig) -> SelectMenu<String> {
    let mut menu = build_model_menu(source, &config.active_profile().name);
    if config.orchestrator.presets.is_empty() {
        return menu;
    }
    let title = flashagent_tui::i18n::tr("Select model · {provider}").replace("{provider}", &config.active_profile().name);
    let mut items = Vec::with_capacity(menu.items.len() + config.orchestrator.presets.len());
    for preset in &config.orchestrator.presets {
        let p_name = if preset.planner.model.trim().is_empty() { preset.planner.provider.as_str() } else { preset.planner.model.as_str() };
        let e_name = if preset.executor.model.trim().is_empty() { preset.executor.provider.as_str() } else { preset.executor.model.as_str() };
        let desc = format!(
            "{} \u{b7} {p_name} \u{2192} {e_name} \u{b7} {}",
            flashagent_tui::i18n::tr("Orchestrator"),
            preset.default_mode
        );
        items.push(SelectItem::with_description(
            format!("orchestrator:{}", preset.name),
            desc,
            format!("orchestrator:{}", preset.name),
        ));
    }
    items.append(&mut menu.items);
    SelectMenu::new(title, items).with_noun(flashagent_tui::select::Noun::MODELS).with_custom_entry()
}

/// Every effort worth choosing from for the model in use, in the order the
/// model offers them, plus the two the app adds: `auto`, which learns, and
/// `default`, the server's own.
///
/// A discovered profile can come from the gateway or a marked public
/// catalog match. Without either, only auto and off are offered.
pub(crate) fn effort_choices(source: &BackendSource) -> Vec<String> {
    if persistent::hosted(source) {
        return persistent::LEVELS.into_iter().map(str::to_owned).collect();
    }
    let mut out: Vec<String> = Vec::new();
    let mut push = |value: &str| {
        if !out.iter().any(|seen| seen.eq_ignore_ascii_case(value)) {
            out.push(value.to_string());
        }
    };
    push("auto");
    match source.profile() {
        Some(prof) if prof.supported && !prof.presets.is_empty() => {
            if prof.default_preset.is_some() {
                push("default");
            }
            for preset in &prof.presets {
                push(preset);
            }
        }
        // The server lists no settings: off is the only honest choice, because a
        // level it never named is one it would refuse.
        Some(_) => push("off"),
        // Nothing discovered yet, or the endpoint cannot reason.
        None => {
            push("off");
            push("low");
            push("medium");
            push("high");
        }
    }
    out
}

pub(crate) fn build_effort_menu(
    source: &BackendSource,
    memory: &flashagent_core::EffortMemory,
    model: &str,
) -> SelectMenu<String> {
    let mut items = Vec::new();
    if persistent::hosted(source) {
        use flashagent_tui::i18n::tr;
        for (slug, summary) in [
            ("low", tr("Native Low · no looping")),
            ("high", tr("Native High · adaptive looping")),
            ("xhigh", tr("Native XHigh · adaptive looping")),
            ("max", tr("Persistent · model picks Low, High or XHigh each step")),
        ] {
            items.push(SelectItem::with_description(persistent::title(slug), summary, slug.to_owned()));
        }
        return SelectMenu::new(tr("Thinking effort"), items).with_noun(flashagent_tui::select::Noun::OPTIONS);
    }
    // Auto changes behind the user's back, so it says what it decided. An empty
    // profile means "cannot reason" or "not discovered yet"; only discovery can
    // tell them apart, and only the server saying so counts as "cannot".
    let can_think = match source.profile() {
        Some(p) => p.supported || p.is_unreported(),
        None => source
            .discovery()
            .and_then(|d| d.model(model).map(|m| m.thinking.supported || m.thinking.is_unreported()))
            .unwrap_or(true),
    };
    let auto_desc = if !can_think {
        // The setting is kept, but it is not in force.
        flashagent_tui::i18n::tr("Auto (this model does not reason; kept for the next one)").to_string()
    } else {
        match memory.explain(model) {
            Some(learned) => flashagent_tui::i18n::tr("Auto (per turn; learned {learned})").replace("{learned}", &learned),
            None => flashagent_tui::i18n::tr("Auto (dynamically adjusts thinking per turn)").to_string(),
        }
    };
    items.push(SelectItem::with_description(
        "auto",
        &auto_desc,
        "auto".to_string(),
    ));
    if let Some(prof) = source.profile() {
        if prof.supported && !prof.presets.is_empty() {
            for p in &prof.presets {
                let desc = match p.to_lowercase().as_str() {
                    "off" | "disabled" | "none" | "false" | "0" => flashagent_tui::i18n::tr("Disable internal reasoning"),
                    "low" | "minimal" | "min" | "fast" => flashagent_tui::i18n::tr("Fast response, low thinking budget"),
                    "medium" | "standard" => flashagent_tui::i18n::tr("Balanced reasoning depth and speed"),
                    "high" | "deep" => flashagent_tui::i18n::tr("Full reasoning exploration"),
                    "xhigh" | "extra-high" => flashagent_tui::i18n::tr("Maximum thinking budget for difficult tasks"),
                    "max" => flashagent_tui::i18n::tr("The most thinking the model will do"),
                    "on" | "enabled" | "true" | "1" => flashagent_tui::i18n::tr("Enable internal reasoning"),
                    _ => flashagent_tui::i18n::tr("API model preset"),
                };
                items.push(SelectItem::with_description(p.clone(), desc, p.clone()));
            }
        } else if prof.is_unreported() {
            // The server lists no settings: off is the only honest option besides default.
            items.push(SelectItem::with_description("off", flashagent_tui::i18n::tr("Disable reasoning (the server lists no other settings)"), "off".to_string()));
        } else if !prof.supported {
            items.push(SelectItem::with_description("off", flashagent_tui::i18n::tr("Reasoning unsupported by this endpoint"), "off".to_string()));
        }
    }
    if items.len() == 1 {
        items.push(SelectItem::with_description("off", flashagent_tui::i18n::tr("Disable reasoning"), "off".to_string()));
        items.push(SelectItem::with_description("low", flashagent_tui::i18n::tr("Minimal reasoning budget"), "low".to_string()));
        items.push(SelectItem::with_description("medium", flashagent_tui::i18n::tr("Balanced reasoning depth"), "medium".to_string()));
        items.push(SelectItem::with_description("high", flashagent_tui::i18n::tr("Deep reasoning exploration"), "high".to_string()));
        // The two levels above high: the models with an effort ladder have them.
        items.push(SelectItem::with_description("xhigh", flashagent_tui::i18n::tr("Maximum thinking budget for difficult tasks"), "xhigh".to_string()));
        items.push(SelectItem::with_description("max", flashagent_tui::i18n::tr("The most thinking the model will do"), "max".to_string()));
    }
    let mut title = flashagent_tui::i18n::tr("Thinking effort").to_owned();
    if source.discovery().and_then(|d| d.model(model).map(|m| m.limits.openrouter_estimate)).unwrap_or(false) {
        title.push_str(" · OpenRouter");
    }
    SelectMenu::new(title, items).with_noun(flashagent_tui::select::Noun::OPTIONS)
}

pub(crate) fn thinking_summary_str(source: &BackendSource, current_effort: &str) -> String {
    if let Some(ref p) = source.profile() {
        if p.supported && !p.presets.is_empty() {
            format!("{} [{}]", current_effort, p.presets.join(", "))
        } else if !p.supported && !p.is_unreported() {
            flashagent_tui::i18n::tr("disabled (unsupported)").to_string()
        } else {
            current_effort.to_string()
        }
    } else {
        current_effort.to_string()
    }
}

/// The live session state (mode, effort, model), not the stored defaults.
pub(crate) fn settings_for_runtime(
    config: &AppConfig,
    mode: PermissionMode,
    effort: &str,
    model: &str,
    models: &[String],
    context_capacity: usize,
    effort_choices: Vec<String>,
) -> SettingsView {
    let mut cfg = config.clone();
    cfg.permission_mode = mode;
    cfg.thinking_effort = effort.to_string();
    if !model.is_empty() {
        cfg.active_profile_mut().model = model.to_string();
    }
    let mut view = SettingsView::new(cfg, models.to_vec());
    view.context_capacity = context_capacity;
    view.effort_choices = effort_choices;
    view
}

/// Live mode and effort become defaults only if changed here: opening Settings
/// mid-session (or during /goal's Accept All) must not change the next launch.
pub(crate) fn persisted_from_view(view: &AppConfig, persisted: &AppConfig, shown_mode: PermissionMode, shown_effort: &str) -> AppConfig {
    let mut cfg = view.clone();
    if cfg.permission_mode == shown_mode {
        cfg.permission_mode = persisted.permission_mode;
    }
    if cfg.thinking_effort == shown_effort {
        cfg.thinking_effort = persisted.thinking_effort.clone();
    }
    cfg
}

/// Labelled relative to the project, so the card does not need the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RewindFileRow {
    pub display: String,
    pub added: usize,
    pub removed: usize,
    pub will_delete: bool,
    pub too_large: bool,
}

impl From<(&flashagent_core::SnapshotStore, flashagent_core::FilePreview)> for RewindFileRow {
    fn from((store, f): (&flashagent_core::SnapshotStore, flashagent_core::FilePreview)) -> Self {
        RewindFileRow {
            display: store.display_path(&f.path),
            added: f.added,
            removed: f.removed,
            will_delete: f.will_delete,
            too_large: f.too_large,
        }
    }
}

/// Taking turns back never happens on a keystroke alone.
pub(crate) struct RewindConfirm {
    pub target: flashagent_core::Rewindable,
    pub prompt_label: String,
    pub files: Vec<RewindFileRow>,
    /// `true` selects "Yes, rewind".
    pub confirm: bool,
}

impl RewindConfirm {
    pub fn toggle(&mut self) {
        self.confirm = !self.confirm;
    }

    /// A press on one of the two answers, counted from the card's last row:
    /// the hint and the border sit under them, so a card that grew by a file
    /// row still answers where the eye sees it.
    pub fn click(&self, line: usize, width: usize) -> Option<bool> {
        let total = self.render(width).len();
        if line + 4 == total {
            Some(true)
        } else if line + 3 == total {
            Some(false)
        } else {
            None
        }
    }

    pub fn render(&self, width: usize) -> Vec<RenderLine> {
        let card_w = width.clamp(36, 90);
        let inner_w = card_w.saturating_sub(2);
        let border_color = "\x1b[38;2;95;90;85m";
        let reset = "\x1b[0m";

        let pad_row = |content: &str| -> String {
            let vis = visible_width(content);
            let clipped = if vis > inner_w { clip_ansi(content, inner_w) } else { content.to_string() };
            let clipped_vis = visible_width(&clipped);
            let pad = inner_w.saturating_sub(clipped_vis);
            format!("{border_color}│{reset}{clipped}{}{border_color}│{reset}", " ".repeat(pad))
        };

        let mut lines = Vec::new();
        let title_styled = format!(" \x1b[1;38;2;225;175;95m{}\x1b[0m ", flashagent_tui::i18n::tr("Confirm Rewind"));
        let title_vis = visible_width(&title_styled);
        let border_dashes = inner_w.saturating_sub(title_vis);
        lines.push((
            LineKind::System,
            format!("{border_color}╭─{title_styled}{border_color}{}╮{reset}", "─".repeat(border_dashes.saturating_sub(1))),
        ));

        lines.push((
            LineKind::System,
            pad_row(&format!(
                "  \x1b[38;2;160;155;145m{}\x1b[0m",
                flashagent_tui::i18n::tr("Rewinding to before: \"{}\"").replace("{}", &self.prompt_label)
            )),
        ));
        lines.push((LineKind::System, pad_row("")));

        if self.files.is_empty() {
            lines.push((
                LineKind::System,
                pad_row(&format!("  \x1b[38;2;135;130;125m{}\x1b[0m", flashagent_tui::i18n::tr("This will not change any files."))),
            ));
        } else {
            for f in &self.files {
                let stat = if f.too_large {
                    "\x1b[38;2;135;130;125m(no copy was kept; left as it is)\x1b[0m".to_string()
                } else if f.will_delete {
                    format!("\x1b[38;2;230;110;95m-{} (removed)\x1b[0m", f.removed)
                } else {
                    format!("\x1b[38;2;145;205;140m+{}\x1b[0m \x1b[38;2;230;110;95m-{}\x1b[0m", f.added, f.removed)
                };
                lines.push((
                    LineKind::System,
                    pad_row(&format!("  \x1b[38;2;225;230;240m{}\x1b[0m  {stat}", f.display)),
                ));
            }
        }
        lines.push((LineKind::System, pad_row("")));

        for (label, is_yes) in [(flashagent_tui::i18n::tr("Yes, rewind"), true), (flashagent_tui::i18n::tr("No, cancel"), false)] {
            let is_cur = self.confirm == is_yes;
            let (cursor, label_styled) = if is_cur {
                (" \x1b[1;38;2;225;175;95m›\x1b[0m", format!("\x1b[1;38;2;232;227;218m{label}\x1b[0m"))
            } else {
                ("  ", format!("\x1b[38;2;160;155;145m{label}\x1b[0m"))
            };
            lines.push((LineKind::System, pad_row(&format!("{cursor} {label_styled}"))));
        }

        lines.push((LineKind::System, format!("{border_color}╰{}╯{reset}", "─".repeat(inner_w))));
        lines.push((
            LineKind::System,
            format!("  \x1b[38;2;135;130;125m{}\x1b[0m", flashagent_tui::i18n::tr("↑/↓ — choose · enter — confirm · esc — cancel")),
        ));
        lines
    }
}

#[cfg(test)]
mod rewind_confirm_tests {
    use super::*;

    fn row(display: &str, added: usize, removed: usize) -> RewindFileRow {
        RewindFileRow { display: display.to_string(), added, removed, will_delete: false, too_large: false }
    }

    #[test]
    fn toggle_switches_between_yes_and_no() {
        let mut rc = RewindConfirm {
            target: flashagent_core::Rewindable { user_index: 0, turn: 0, files: 1 },
            prompt_label: "change the notes".to_string(),
            files: vec![row("notes.txt", 1, 1)],
            confirm: true,
        };
        rc.toggle();
        assert!(!rc.confirm);
        rc.toggle();
        assert!(rc.confirm);
    }

    #[test]
    fn the_two_answers_answer_a_press_where_they_are_drawn() {
        let rc = RewindConfirm {
            target: flashagent_core::Rewindable { user_index: 0, turn: 0, files: 1 },
            prompt_label: "change the notes".to_string(),
            files: vec![row("notes.txt", 1, 1)],
            confirm: true,
        };
        let total = rc.render(60).len();
        assert_eq!(rc.click(total - 4, 60), Some(true), "the first answer sits under the blank above it");
        assert_eq!(rc.click(total - 3, 60), Some(false));
        assert_eq!(rc.click(total - 5, 60), None, "the blank row above the answers is not an answer");
        assert_eq!(rc.click(0, 60), None, "the title confirms nothing");
    }

    #[test]
    fn the_card_shows_the_prompt_the_files_and_both_choices() {
        let rc = RewindConfirm {
            target: flashagent_core::Rewindable { user_index: 0, turn: 0, files: 1 },
            prompt_label: "change the notes".to_string(),
            files: vec![row("notes.txt", 1, 3)],
            confirm: true,
        };
        let lines: Vec<String> = rc.render(80).into_iter().map(|(_, t)| t).collect();
        let joined = lines.join("\n");
        assert!(joined.contains("Confirm Rewind"));
        assert!(joined.contains("change the notes"));
        assert!(joined.contains("notes.txt"));
        assert!(joined.contains("+1"));
        assert!(joined.contains("-3"));
        assert!(joined.contains("Yes, rewind"));
        assert!(joined.contains("No, cancel"));
    }

    #[test]
    fn no_file_changes_says_so_plainly() {
        let rc = RewindConfirm {
            target: flashagent_core::Rewindable { user_index: 0, turn: 0, files: 0 },
            prompt_label: "just a question".to_string(),
            files: vec![],
            confirm: true,
        };
        let joined: String = rc.render(80).into_iter().map(|(_, t)| t).collect::<Vec<_>>().join("\n");
        assert!(joined.contains("will not change any files"));
    }
}

#[cfg(test)]
mod catalog_tests {
    use super::*;
    use flashagent_llm::{Client, DiscoveredModel, Endpoint, ModelLimits, ServerDiscovery, ThinkingProfile};

    #[test]
    fn model_and_effort_picker_follow_the_catalog_source_across_switches() {
        let source = BackendSource(Client::new(Endpoint::detect("https://gateway.example/v1", None), "listed"));
        let listed = DiscoveredModel {
            id: "listed".into(),
            context_length: Some(1_000_000),
            limits: ModelLimits { openrouter_estimate: true, ..Default::default() },
            thinking: ThinkingProfile {
                presets: vec!["low".into(), "high".into(), "max".into()],
                ..Default::default()
            },
            ..Default::default()
        };
        let unknown = DiscoveredModel {
            id: "unknown".into(), thinking: ThinkingProfile::unreported(), ..Default::default()
        };
        source.0.adopt_discovery(&ServerDiscovery { models: vec![listed, unknown], ..Default::default() });
        let menu = build_model_menu(&source, "test");
        assert!(menu.items[0].description.as_deref().unwrap().contains("OpenRouter · ~1M"));
        assert!(!menu.items[1].description.as_deref().unwrap().contains("OpenRouter"));
        let memory = flashagent_core::EffortMemory::default();
        let levels = build_effort_menu(&source, &memory, "listed");
        assert!(levels.title.contains("OpenRouter"));
        assert_eq!(effort_choices(&source), ["auto", "low", "high", "max"]);
        assert_eq!(levels.items.iter().map(|i| &i.value).collect::<Vec<_>>(), effort_choices(&source).iter().collect::<Vec<_>>());
        source.set_model("unknown");
        assert!(!build_effort_menu(&source, &memory, "unknown").title.contains("OpenRouter"));
        assert_eq!(effort_choices(&source), ["auto", "off"]);
    }
}
