//! Modal CRUD view for Orchestrator presets (`/orchestrator`, Settings -> 8 Orchestrator).

use crossterm::event::{KeyCode, KeyModifiers};
use flashagent_core::{AppConfig, OrchestratorPreset, RoleModelSpec};

use crate::{LineKind, RenderLine};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OrchestratorAction {
    None,
    Close,
    Activate(Option<String>),
    Save { original: String, preset: Box<OrchestratorPreset> },
    Delete(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Name,
    PlannerProvider,
    PlannerModel,
    PlannerEffort,
    ExecutorProvider,
    ExecutorModel,
    ExecutorEffort,
    DefaultMode,
    Save,
}

const FIELDS: &[Field] = &[
    Field::Name,
    Field::PlannerProvider,
    Field::PlannerModel,
    Field::PlannerEffort,
    Field::ExecutorProvider,
    Field::ExecutorModel,
    Field::ExecutorEffort,
    Field::DefaultMode,
    Field::Save,
];

const EFFORTS: &[&str] = &["auto", "default", "off", "low", "medium", "high"];
const LIST_WINDOW: usize = 6;

struct Form {
    original: String,
    draft: OrchestratorPreset,
    row: usize,
    typing: Option<crate::Composer>,
}

pub struct OrchestratorView {
    pub presets: Vec<OrchestratorPreset>,
    pub active: Option<String>,
    pub providers: Vec<(String, String)>,
    pub selected: usize,
    form: Option<Form>,
    confirm_delete: bool,
    pub status: Option<String>,
}

impl OrchestratorView {
    pub fn new(config: &AppConfig) -> Self {
        let mut view = Self {
            presets: Vec::new(),
            active: None,
            providers: Vec::new(),
            selected: 0,
            form: None,
            confirm_delete: false,
            status: None,
        };
        view.refresh(config);
        if let Some(active) = &view.active {
            if let Some(idx) = view.presets.iter().position(|p| p.name.eq_ignore_ascii_case(active)) {
                view.selected = idx;
            }
        }
        view
    }

    pub fn refresh(&mut self, config: &AppConfig) {
        let selected_name = self.presets.get(self.selected).map(|p| p.name.clone());
        self.presets = config.orchestrator.presets.clone();
        self.active = config.active_orchestrator.clone();
        self.providers = config
            .providers
            .iter()
            .map(|p| (p.name.clone(), p.model.clone()))
            .collect();
        self.selected = selected_name
            .and_then(|name| self.presets.iter().position(|p| p.name == name))
            .unwrap_or_else(|| self.selected.min(self.presets.len()));
    }

    pub fn saved(&mut self, config: &AppConfig, name: &str) {
        self.form = None;
        self.confirm_delete = false;
        self.refresh(config);
        self.selected = self
            .presets
            .iter()
            .position(|p| p.name.eq_ignore_ascii_case(name))
            .unwrap_or(self.selected);
        self.status = Some(crate::i18n::tr_fill("Saved {name}", &[("name", name)]));
    }

    pub fn refused(&mut self, why: impl Into<String>) {
        self.status = Some(why.into());
    }

    pub fn is_editing(&self) -> bool {
        self.form.is_some()
    }

    pub fn start_add(&mut self, config: &AppConfig) {
        self.refresh(config);
        self.status = None;
        self.confirm_delete = false;
        let first_provider = self.providers.first().cloned().unwrap_or_default();
        let second_provider = self.providers.get(1).cloned().unwrap_or_else(|| first_provider.clone());
        let mut base = "Orchestrator".to_string();
        let mut idx = 2usize;
        while self.presets.iter().any(|p| p.name.eq_ignore_ascii_case(&base)) {
            base = format!("Orchestrator {idx}");
            idx += 1;
        }
        let draft = OrchestratorPreset {
            name: base,
            planner: RoleModelSpec {
                provider: first_provider.0,
                model: first_provider.1,
                thinking_effort: "high".to_string(),
                context_window: None,
            },
            executor: RoleModelSpec {
                provider: second_provider.0,
                model: second_provider.1,
                thinking_effort: "auto".to_string(),
                context_window: None,
            },
            default_mode: "isolated".to_string(),
        };
        self.form = Some(Form {
            original: String::new(),
            draft,
            row: 0,
            typing: None,
        });
    }

    fn start_edit(&mut self) {
        let Some(p) = self.presets.get(self.selected).cloned() else { return };
        self.status = None;
        self.confirm_delete = false;
        self.form = Some(Form {
            original: p.name.clone(),
            draft: p,
            row: 0,
            typing: None,
        });
    }

    fn selected_preset(&self) -> Option<&OrchestratorPreset> {
        self.presets.get(self.selected)
    }

    pub fn handle_paste(&mut self, text: &str) {
        if let Some(typing) = self.form.as_mut().and_then(|f| f.typing.as_mut()) {
            let cleaned: String = text.chars().filter(|c| !c.is_control()).collect();
            typing.insert_str(cleaned.trim());
        }
    }

    pub fn wheel(&mut self, dir: i32) -> bool {
        if self.form.is_some() || self.confirm_delete || self.presets.is_empty() {
            return false;
        }
        let rows = self.presets.len() + 1;
        let was = self.selected;
        self.selected = (self.selected as isize + dir as isize).clamp(0, rows as isize - 1) as usize;
        self.selected != was
    }

    pub fn handle_key(&mut self, code: KeyCode, mods: KeyModifiers) -> OrchestratorAction {
        if self.form.is_some() {
            return self.form_key(code, mods);
        }
        if self.confirm_delete {
            self.confirm_delete = false;
            self.status = None;
            return match (code, self.selected_preset()) {
                (KeyCode::Enter | KeyCode::Char('y' | 'Y' | '\u{043d}'), Some(p)) => {
                    OrchestratorAction::Delete(p.name.clone())
                }
                _ => OrchestratorAction::None,
            };
        }
        let rows = self.presets.len() + 1;
        let plain = !mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        match code {
            KeyCode::Esc => return OrchestratorAction::Close,
            KeyCode::Up | KeyCode::Char('k') if plain || code == KeyCode::Up => {
                self.selected = (self.selected + rows - 1) % rows;
            }
            KeyCode::Down | KeyCode::Tab | KeyCode::Char('j') if plain || matches!(code, KeyCode::Down | KeyCode::Tab) => {
                self.selected = (self.selected + 1) % rows;
            }
            KeyCode::Enter => {
                if let Some(p) = self.selected_preset() {
                    let is_active = self.active.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(&p.name));
                    return OrchestratorAction::Activate(if is_active { None } else { Some(p.name.clone()) });
                }
                let default_prov = self.providers.first().cloned().unwrap_or_default();
                let draft = OrchestratorPreset {
                    name: next_preset_name(&self.presets),
                    planner: RoleModelSpec {
                        provider: default_prov.0.clone(),
                        model: default_prov.1.clone(),
                        thinking_effort: "high".to_string(),
                        context_window: None,
                    },
                    executor: RoleModelSpec {
                        provider: default_prov.0,
                        model: default_prov.1,
                        thinking_effort: "auto".to_string(),
                        context_window: None,
                    },
                    default_mode: "isolated".to_string(),
                };
                self.form = Some(Form {
                    original: String::new(),
                    draft,
                    row: 0,
                    typing: None,
                });
            }
            KeyCode::Char('a' | 'A' | '\u{0444}') if plain => {
                let first = self.providers.first().cloned().unwrap_or_default();
                let draft = OrchestratorPreset {
                    name: next_preset_name(&self.presets),
                    planner: RoleModelSpec {
                        provider: first.0.clone(),
                        model: first.1.clone(),
                        thinking_effort: "high".to_string(),
                        context_window: None,
                    },
                    executor: RoleModelSpec {
                        provider: first.0,
                        model: first.1,
                        thinking_effort: "auto".to_string(),
                        context_window: None,
                    },
                    default_mode: "isolated".to_string(),
                };
                self.form = Some(Form {
                    original: String::new(),
                    draft,
                    row: 0,
                    typing: None,
                });
            }
            KeyCode::Char('e' | 'E' | '\u{0443}') if plain => self.start_edit(),
            KeyCode::Delete => self.ask_delete(),
            KeyCode::Char('d' | 'D' | '\u{0432}') if plain => self.ask_delete(),
            KeyCode::Char('o' | 'O' | '\u{0449}') if plain && self.active.is_some() => {
                return OrchestratorAction::Activate(None);
            }
            _ => {}
        }
        OrchestratorAction::None
    }

    fn ask_delete(&mut self) {
        let Some(p) = self.selected_preset() else { return };
        self.status = Some(crate::i18n::tr_fill(
            "Delete {name}? Enter deletes it, any other key keeps it",
            &[("name", &p.name)],
        ));
        self.confirm_delete = true;
    }

    fn form_key(&mut self, code: KeyCode, mods: KeyModifiers) -> OrchestratorAction {
        let Some(form) = self.form.as_mut() else { return OrchestratorAction::None };
        let field = FIELDS[form.row];
        if let Some(typing) = form.typing.as_mut() {
            match code {
                KeyCode::Esc => form.typing = None,
                KeyCode::Enter => {
                    let text = typing.text().trim().to_string();
                    match field {
                        Field::Name if !text.is_empty() => form.draft.name = text,
                        Field::PlannerProvider => form.draft.planner.provider = text,
                        Field::PlannerModel => form.draft.planner.model = text,
                        Field::ExecutorProvider => form.draft.executor.provider = text,
                        Field::ExecutorModel => form.draft.executor.model = text,
                        _ => {}
                    }
                    form.typing = None;
                }
                _ if typing.edit_key(code, mods) => {}
                KeyCode::Char(c) if !mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
                    typing.insert_char(c);
                }
                _ => {}
            }
            return OrchestratorAction::None;
        }
        match code {
            KeyCode::Esc => {
                self.form = None;
                self.status = None;
            }
            KeyCode::Up => {
                form.row = (form.row + FIELDS.len() - 1) % FIELDS.len();
            }
            KeyCode::Down | KeyCode::Tab => {
                form.row = (form.row + 1) % FIELDS.len();
            }
            KeyCode::Left | KeyCode::Right => {
                let forward = code == KeyCode::Right;
                match field {
                    Field::PlannerProvider => cycle_role_provider(&self.providers, &mut form.draft.planner, forward),
                    Field::PlannerEffort => cycle_effort(&mut form.draft.planner.thinking_effort, forward),
                    Field::ExecutorProvider => cycle_role_provider(&self.providers, &mut form.draft.executor, forward),
                    Field::ExecutorEffort => cycle_effort(&mut form.draft.executor.thinking_effort, forward),
                    Field::DefaultMode => {
                        form.draft.default_mode = if form.draft.default_mode == "inline" {
                            "isolated".to_string()
                        } else {
                            "inline".to_string()
                        };
                    }
                    _ => {}
                }
            }
            KeyCode::Enter => match field {
                Field::Save => {
                    return OrchestratorAction::Save {
                        original: form.original.clone(),
                        preset: Box::new(form.draft.clone()),
                    };
                }
                Field::Name => form.typing = Some(crate::Composer::from(form.draft.name.as_str())),
                Field::PlannerProvider => {
                    if self.providers.is_empty() {
                        form.typing = Some(crate::Composer::from(form.draft.planner.provider.as_str()));
                    } else {
                        cycle_role_provider(&self.providers, &mut form.draft.planner, true);
                    }
                }
                Field::PlannerModel => form.typing = Some(crate::Composer::from(form.draft.planner.model.as_str())),
                Field::PlannerEffort => cycle_effort(&mut form.draft.planner.thinking_effort, true),
                Field::ExecutorProvider => {
                    if self.providers.is_empty() {
                        form.typing = Some(crate::Composer::from(form.draft.executor.provider.as_str()));
                    } else {
                        cycle_role_provider(&self.providers, &mut form.draft.executor, true);
                    }
                }
                Field::ExecutorModel => form.typing = Some(crate::Composer::from(form.draft.executor.model.as_str())),
                Field::ExecutorEffort => cycle_effort(&mut form.draft.executor.thinking_effort, true),
                Field::DefaultMode => {
                    form.draft.default_mode = if form.draft.default_mode == "inline" {
                        "isolated".to_string()
                    } else {
                        "inline".to_string()
                    };
                }
            },
            _ => {}
        }
        OrchestratorAction::None
    }

    pub fn render(&self, width: usize) -> Vec<RenderLine> {
        const GOLD: &str = "\x1b[1;38;2;225;175;95m";
        const BRIGHT: &str = "\x1b[1;38;2;232;227;218m";
        const TEXT: &str = "\x1b[38;2;232;227;218m";
        const DIM: &str = "\x1b[38;2;135;130;125m";
        const AMBER: &str = "\x1b[38;2;225;175;95m";
        const OFF: &str = "\x1b[0m";
        let border = "\x1b[38;2;160;155;145m";
        let box_w = width.saturating_sub(6).min(100);
        let inner_w = box_w.saturating_sub(2);
        let pad_row = |content: &str| -> String {
            let clipped = crate::tool_views::clip_ellipsis(content, inner_w);
            let pad = " ".repeat(inner_w.saturating_sub(crate::visible_width(&clipped)));
            format!("  {border}\u{2502}{OFF} {clipped}{pad} {border}\u{2502}{OFF}")
        };
        let title = match &self.form {
            Some(f) if f.original.is_empty() => format!(" {GOLD}{}{OFF} ", crate::i18n::tr("New orchestrator preset")),
            Some(f) => format!(" {GOLD}{}{OFF} {DIM}{}{OFF} ", crate::i18n::tr("Edit orchestrator preset"), f.original),
            None => format!(" {GOLD}{}{OFF} {DIM}({}){OFF} ", crate::i18n::tr("Orchestrator presets"), self.presets.len()),
        };
        let title = crate::tool_views::clip_ellipsis(&title, box_w.saturating_sub(2));
        let dashes = box_w.saturating_sub(crate::visible_width(&title) + 1);
        let mut lines = vec![(LineKind::System, format!("  {border}\u{256d}\u{2500}{title}{border}{}\u{256e}{OFF}", "\u{2500}".repeat(dashes)))];
        let mut push = |row: String| lines.push((LineKind::System, row));

        let hints: Vec<(&str, &str)> = match &self.form {
            Some(form) => {
                let label_w = FIELDS
                    .iter()
                    .filter(|f| **f != Field::Save)
                    .map(|f| crate::visible_width(field_label(*f)))
                    .max()
                    .unwrap_or(16);
                for (i, field) in FIELDS.iter().enumerate() {
                    let current = i == form.row;
                    let ptr = if current { format!("{GOLD}\u{25b8}{OFF}") } else { " ".to_string() };
                    let typed = form.typing.as_ref().filter(|_| current);
                    let value = match (field, typed) {
                        (_, Some(t)) => format!("{GOLD}{}{OFF}", t.field_view(box_w.saturating_sub(label_w + 8), str::to_string)),
                        (Field::Name, None) => form.draft.name.clone(),
                        (Field::PlannerProvider, None) => show_provider(&form.draft.planner.provider, !self.providers.is_empty()),
                        (Field::PlannerModel, None) => show_model(&form.draft.planner.model),
                        (Field::PlannerEffort, None) => format!("{}  {DIM}\u{2190}/\u{2192}{OFF}", form.draft.planner.thinking_effort),
                        (Field::ExecutorProvider, None) => show_provider(&form.draft.executor.provider, !self.providers.is_empty()),
                        (Field::ExecutorModel, None) => show_model(&form.draft.executor.model),
                        (Field::ExecutorEffort, None) => format!("{}  {DIM}\u{2190}/\u{2192}{OFF}", form.draft.executor.thinking_effort),
                        (Field::DefaultMode, None) => format!("{}  {DIM}\u{2190}/\u{2192}{OFF}", form.draft.default_mode),
                        (Field::Save, _) => String::new(),
                    };
                    let row = match field {
                        Field::Save => {
                            push(pad_row(""));
                            let style = if current { GOLD } else { TEXT };
                            format!("{ptr} {style}[ {} ]{OFF}", crate::i18n::tr("Save"))
                        }
                        _ => {
                            let label = field_label(*field);
                            let label_style = if current { BRIGHT } else { DIM };
                            let pad = " ".repeat(label_w.saturating_sub(crate::visible_width(label)));
                            format!("{ptr} {label_style}{label}{pad}{OFF} {TEXT}{value}{OFF}")
                        }
                    };
                    push(pad_row(&row));
                }
                if form.typing.is_some() {
                    vec![("Enter", "keep it"), ("Esc", "cancel")]
                } else {
                    vec![("\u{2191}/\u{2193}", "move"), ("Enter", "change"), ("Esc", "back without saving")]
                }
            }
            None => {
                let rows = self.presets.len() + 1;
                let start = (self.selected + 1).saturating_sub(LIST_WINDOW).min(rows.saturating_sub(LIST_WINDOW));
                if start > 0 {
                    push(pad_row(&format!(
                        "  {DIM}\u{25b2} {}{OFF}",
                        crate::i18n::tr_fill("{n} more above", &[("n", &start.to_string())])
                    )));
                }
                for i in start..(start + LIST_WINDOW).min(rows) {
                    let current = i == self.selected;
                    let cursor = if current { format!("{GOLD}\u{203a}{OFF}") } else { " ".to_string() };
                    match self.presets.get(i) {
                        Some(p) => {
                            let in_use = self.active.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(&p.name));
                            let mark = if in_use { format!("{GOLD}\u{25cf}{OFF}") } else { format!("{DIM}\u{25cb}{OFF}") };
                            let name_style = if current { BRIGHT } else { TEXT };
                            let tag = if in_use {
                                format!("  {DIM}{} \u{b7} {}{OFF}", crate::i18n::tr("active"), p.default_mode)
                            } else {
                                format!("  {DIM}{}{OFF}", p.default_mode)
                            };
                            push(pad_row(&format!("{cursor} {mark} {name_style}{}{OFF}{tag}", p.name)));
                            push(pad_row(&format!(
                                "      {DIM}P: {} ({}) \u{2192} E: {} ({}){OFF}",
                                role_label(&p.planner),
                                p.planner.thinking_effort,
                                role_label(&p.executor),
                                p.executor.thinking_effort,
                            )));
                        }
                        None => {
                            let style = if current { BRIGHT } else { TEXT };
                            push(pad_row(&format!("{cursor} {style}{}{OFF}", crate::i18n::tr("+ Add orchestrator preset"))));
                        }
                    }
                }
                if start + LIST_WINDOW < rows {
                    push(pad_row(&format!(
                        "  {DIM}\u{25bc} {}{OFF}",
                        crate::i18n::tr_fill("{n} more below", &[("n", &(rows - start - LIST_WINDOW).to_string())])
                    )));
                }
                if self.confirm_delete {
                    vec![("Enter", "delete"), ("Esc", "keep it")]
                } else {
                    vec![("\u{2191}/\u{2193}", "move"), ("Enter", "toggle"), ("e", "edit"), ("d", "delete"), ("a", "add"), ("Esc", "close")]
                }
            }
        };
        push(pad_row(""));
        if let Some(status) = &self.status {
            for row in crate::wrap_styled(&format!("{AMBER}{status}{OFF}"), inner_w.max(1)) {
                push(pad_row(&row));
            }
        }
        push(pad_row(&crate::key_hints(&hints, inner_w.saturating_sub(1))));
        lines.push((LineKind::System, format!("  {border}\u{2570}{}\u{256f}{OFF}", "\u{2500}".repeat(box_w))));
        lines
    }
}

fn next_preset_name(existing: &[OrchestratorPreset]) -> String {
    let mut base = "Orchestrator".to_string();
    let mut idx = 2usize;
    while existing.iter().any(|p| p.name.eq_ignore_ascii_case(&base)) {
        base = format!("Orchestrator {idx}");
        idx += 1;
    }
    base
}

fn cycle_role_provider(providers: &[(String, String)], spec: &mut RoleModelSpec, forward: bool) {
    if providers.is_empty() {
        return;
    }
    let n = providers.len();
    let idx = providers
        .iter()
        .position(|(name, _)| name.eq_ignore_ascii_case(&spec.provider))
        .map(|i| if forward { (i + 1) % n } else { (i + n - 1) % n })
        .unwrap_or(0);
    let prev_default = providers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(&spec.provider))
        .map(|(_, model)| model.as_str());
    spec.provider = providers[idx].0.clone();
    if spec.model.trim().is_empty() || prev_default == Some(spec.model.as_str()) {
        spec.model = providers[idx].1.clone();
    }
}

fn cycle_effort(current: &mut String, forward: bool) {
    let n = EFFORTS.len();
    let idx = EFFORTS
        .iter()
        .position(|e| e.eq_ignore_ascii_case(current))
        .map(|i| if forward { (i + 1) % n } else { (i + n - 1) % n })
        .unwrap_or(0);
    *current = EFFORTS[idx].to_string();
}

fn role_label(spec: &RoleModelSpec) -> String {
    let prov = if spec.provider.trim().is_empty() {
        crate::i18n::tr("active provider").to_string()
    } else {
        spec.provider.clone()
    };
    let model = if spec.model.trim().is_empty() {
        crate::i18n::tr("provider model").to_string()
    } else {
        spec.model.clone()
    };
    format!("{prov}/{model}")
}

fn show_provider(provider: &str, can_cycle: bool) -> String {
    let label = if provider.trim().is_empty() {
        crate::i18n::tr("active provider").to_string()
    } else {
        provider.to_string()
    };
    if can_cycle {
        format!("{label}  \x1b[38;2;135;130;125m\u{2190}/\u{2192}\x1b[0m")
    } else {
        label
    }
}

fn show_model(model: &str) -> String {
    if model.trim().is_empty() {
        format!("\x1b[38;2;135;130;125m{}\x1b[0m", crate::i18n::tr("provider default model"))
    } else {
        model.to_string()
    }
}

fn field_label(field: Field) -> &'static str {
    match field {
        Field::Name => crate::i18n::tr("Preset name"),
        Field::PlannerProvider => crate::i18n::tr("Planner provider"),
        Field::PlannerModel => crate::i18n::tr("Planner model"),
        Field::PlannerEffort => crate::i18n::tr("Planner effort"),
        Field::ExecutorProvider => crate::i18n::tr("Executor provider"),
        Field::ExecutorModel => crate::i18n::tr("Executor model"),
        Field::ExecutorEffort => crate::i18n::tr("Executor effort"),
        Field::DefaultMode => crate::i18n::tr("Default mode"),
        Field::Save => crate::i18n::tr("Save"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flashagent_core::config::ProviderProfile;
    use flashagent_llm::ApiProtocol;

    fn sample_config() -> AppConfig {
        let mut cfg = AppConfig::default();
        let mut cloud = ProviderProfile::new("Claude", ApiProtocol::Anthropic, "https://api.anthropic.com");
        cloud.model = "claude-opus-4-6".into();
        let mut local = ProviderProfile::new("Local", ApiProtocol::OpenAi, "http://127.0.0.1:1234/v1");
        local.model = "qwen3-coder".into();
        cfg.save_provider(cloud);
        cfg.save_provider(local);
        cfg.save_orchestrator_preset(OrchestratorPreset {
            name: "Balanced".into(),
            planner: RoleModelSpec {
                provider: "Claude".into(),
                model: "claude-opus-4-6".into(),
                thinking_effort: "high".into(),
                context_window: None,
            },
            executor: RoleModelSpec {
                provider: "Local".into(),
                model: "qwen3-coder".into(),
                thinking_effort: "low".into(),
                context_window: Some(65536),
            },
            default_mode: "isolated".into(),
        });
        cfg.active_orchestrator = Some("Balanced".into());
        cfg
    }

    #[test]
    fn renders_within_terminal_width_and_supports_crud_keys() {
        let cfg = sample_config();
        let mut view = OrchestratorView::new(&cfg);
        for width in [44, 60, 100] {
            let lines = view.render(width);
            let expected = crate::visible_width(&lines[0].1);
            assert!(expected <= width);
            for (_, line) in &lines {
                assert_eq!(crate::visible_width(line), expected);
            }
        }
        assert_eq!(view.handle_key(KeyCode::Enter, KeyModifiers::NONE), OrchestratorAction::Activate(None));
        view.handle_key(KeyCode::Char('a'), KeyModifiers::NONE);
        assert!(view.is_editing());
        for _ in 0..FIELDS.len() - 1 {
            view.handle_key(KeyCode::Down, KeyModifiers::NONE);
        }
        match view.handle_key(KeyCode::Enter, KeyModifiers::NONE) {
            OrchestratorAction::Save { preset, .. } => assert_eq!(preset.default_mode, "isolated"),
            other => panic!("expected Save, got {other:?}"),
        }
    }
}
