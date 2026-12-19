//! Modal CRUD view for Orchestrator presets (`/orchestrator`, Settings -> 8 Orchestrator).

use std::collections::HashMap;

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

const EFFORTS: &[&str] = &["auto", "default", "off", "minimal", "low", "medium", "high", "xhigh", "max"];
const LIST_WINDOW: usize = 6;
const MODEL_PICKER_WINDOW: usize = 8;

struct ModelPicker {
    field: Field,
    provider: String,
    filter: crate::Composer,
    selected: usize,
}

struct Form {
    original: String,
    draft: OrchestratorPreset,
    row: usize,
    typing: Option<crate::Composer>,
    picker: Option<ModelPicker>,
}

pub struct OrchestratorView {
    pub presets: Vec<OrchestratorPreset>,
    pub active: Option<String>,
    pub providers: Vec<(String, String)>,
    pub active_provider_name: String,
    pub models_by_provider: HashMap<String, Vec<String>>,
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
            active_provider_name: String::new(),
            models_by_provider: HashMap::new(),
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
        self.active_provider_name = config.active_profile().name.clone();
        self.providers = config
            .providers
            .iter()
            .map(|p| (p.name.clone(), p.model.clone()))
            .collect();
        for (name, model) in &self.providers {
            if !model.trim().is_empty() {
                let key = name.trim().to_ascii_lowercase();
                let entry = self.models_by_provider.entry(key).or_default();
                if !entry.iter().any(|m| m.eq_ignore_ascii_case(model)) {
                    entry.push(model.clone());
                }
            }
        }
        self.selected = selected_name
            .and_then(|name| self.presets.iter().position(|p| p.name == name))
            .unwrap_or_else(|| self.selected.min(self.presets.len()));
    }

    pub fn set_provider_models(&mut self, provider: &str, models: Vec<String>) {
        let key = provider.trim().to_ascii_lowercase();
        if key.is_empty() {
            return;
        }
        let mut deduped: Vec<String> = Vec::new();
        for m in models {
            let trimmed = m.trim();
            if !trimmed.is_empty() && !deduped.iter().any(|x| x.eq_ignore_ascii_case(trimmed)) {
                deduped.push(trimmed.to_string());
            }
        }
        if let Some((_, def_model)) = self.providers.iter().find(|(n, _)| n.eq_ignore_ascii_case(provider)) {
            if !def_model.trim().is_empty() && !deduped.iter().any(|x| x.eq_ignore_ascii_case(def_model)) {
                deduped.push(def_model.clone());
            }
        }
        if !deduped.is_empty() {
            self.models_by_provider.insert(key, deduped);
        }
    }

    fn models_for(&self, provider: &str, current: &str) -> Vec<String> {
        models_for_provider(
            &self.providers,
            &self.models_by_provider,
            &self.active_provider_name,
            provider,
            current,
        )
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
            picker: None,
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
            picker: None,
        });
    }

    fn selected_preset(&self) -> Option<&OrchestratorPreset> {
        self.presets.get(self.selected)
    }

    pub fn handle_paste(&mut self, text: &str) {
        let cleaned: String = text.chars().filter(|c| !c.is_control()).collect();
        let trimmed = cleaned.trim();
        if let Some(picker) = self.form.as_mut().and_then(|f| f.picker.as_mut()) {
            picker.filter.insert_str(trimmed);
            picker.selected = 0;
            return;
        }
        if let Some(typing) = self.form.as_mut().and_then(|f| f.typing.as_mut()) {
            typing.insert_str(trimmed);
        }
    }

    pub fn wheel(&mut self, dir: i32) -> bool {
        if let Some(form) = self.form.as_mut() {
            if let Some(picker) = form.picker.as_mut() {
                let current = match picker.field {
                    Field::PlannerModel => form.draft.planner.model.as_str(),
                    Field::ExecutorModel => form.draft.executor.model.as_str(),
                    _ => "",
                };
                let all = models_for_provider(
                    &self.providers,
                    &self.models_by_provider,
                    &self.active_provider_name,
                    &picker.provider,
                    current,
                );
                let filtered = filter_models(&all, &picker.filter.text());
                if filtered.is_empty() {
                    return false;
                }
                let was = picker.selected;
                picker.selected = (picker.selected as isize + dir as isize).clamp(0, filtered.len() as isize - 1) as usize;
                return picker.selected != was;
            }
            if form.typing.is_some() {
                return false;
            }
            let was = form.row;
            form.row = (form.row as isize + dir as isize).clamp(0, FIELDS.len() as isize - 1) as usize;
            return form.row != was;
        }
        if self.confirm_delete || self.presets.is_empty() {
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
                    picker: None,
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
                    picker: None,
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
        if form.picker.is_some() {
            return self.picker_key(code, mods);
        }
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
        let planner_models = models_for_provider(
            &self.providers,
            &self.models_by_provider,
            &self.active_provider_name,
            &form.draft.planner.provider,
            &form.draft.planner.model,
        );
        let executor_models = models_for_provider(
            &self.providers,
            &self.models_by_provider,
            &self.active_provider_name,
            &form.draft.executor.provider,
            &form.draft.executor.model,
        );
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
                    Field::PlannerProvider => {
                        cycle_role_provider(&self.providers, &self.models_by_provider, &mut form.draft.planner, forward);
                    }
                    Field::PlannerModel => cycle_role_model(&planner_models, &mut form.draft.planner, forward),
                    Field::PlannerEffort => cycle_effort(&mut form.draft.planner.thinking_effort, forward),
                    Field::ExecutorProvider => {
                        cycle_role_provider(&self.providers, &self.models_by_provider, &mut form.draft.executor, forward);
                    }
                    Field::ExecutorModel => cycle_role_model(&executor_models, &mut form.draft.executor, forward),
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
                        cycle_role_provider(&self.providers, &self.models_by_provider, &mut form.draft.planner, true);
                    }
                }
                Field::PlannerModel => {
                    if planner_models.len() > 1 {
                        let sel = planner_models
                            .iter()
                            .position(|m| m.eq_ignore_ascii_case(&form.draft.planner.model))
                            .unwrap_or(0);
                        form.picker = Some(ModelPicker {
                            field: Field::PlannerModel,
                            provider: form.draft.planner.provider.clone(),
                            filter: crate::Composer::new(),
                            selected: sel,
                        });
                    } else {
                        form.typing = Some(crate::Composer::from(form.draft.planner.model.as_str()));
                    }
                }
                Field::PlannerEffort => cycle_effort(&mut form.draft.planner.thinking_effort, true),
                Field::ExecutorProvider => {
                    if self.providers.is_empty() {
                        form.typing = Some(crate::Composer::from(form.draft.executor.provider.as_str()));
                    } else {
                        cycle_role_provider(&self.providers, &self.models_by_provider, &mut form.draft.executor, true);
                    }
                }
                Field::ExecutorModel => {
                    if executor_models.len() > 1 {
                        let sel = executor_models
                            .iter()
                            .position(|m| m.eq_ignore_ascii_case(&form.draft.executor.model))
                            .unwrap_or(0);
                        form.picker = Some(ModelPicker {
                            field: Field::ExecutorModel,
                            provider: form.draft.executor.provider.clone(),
                            filter: crate::Composer::new(),
                            selected: sel,
                        });
                    } else {
                        form.typing = Some(crate::Composer::from(form.draft.executor.model.as_str()));
                    }
                }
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

    fn picker_key(&mut self, code: KeyCode, mods: KeyModifiers) -> OrchestratorAction {
        let (field, provider, current, query) = {
            let Some(form) = self.form.as_ref() else { return OrchestratorAction::None };
            let Some(picker) = form.picker.as_ref() else { return OrchestratorAction::None };
            let current = match picker.field {
                Field::PlannerModel => form.draft.planner.model.clone(),
                Field::ExecutorModel => form.draft.executor.model.clone(),
                _ => String::new(),
            };
            (picker.field, picker.provider.clone(), current, picker.filter.text())
        };
        let all = self.models_for(&provider, &current);
        let filtered = filter_models(&all, &query);
        let Some(form) = self.form.as_mut() else { return OrchestratorAction::None };
        let Some(picker) = form.picker.as_mut() else { return OrchestratorAction::None };
        match code {
            KeyCode::Esc => {
                form.picker = None;
            }
            KeyCode::Up => {
                if !filtered.is_empty() {
                    picker.selected = (picker.selected + filtered.len() - 1) % filtered.len();
                }
            }
            KeyCode::Down | KeyCode::Tab => {
                if !filtered.is_empty() {
                    picker.selected = (picker.selected + 1) % filtered.len();
                }
            }
            KeyCode::PageUp => {
                picker.selected = picker.selected.saturating_sub(MODEL_PICKER_WINDOW);
            }
            KeyCode::PageDown => {
                if !filtered.is_empty() {
                    picker.selected = (picker.selected + MODEL_PICKER_WINDOW).min(filtered.len() - 1);
                }
            }
            KeyCode::Enter => {
                let chosen = filtered
                    .get(picker.selected)
                    .cloned()
                    .or_else(|| {
                        let typed = picker.filter.text();
                        let trimmed = typed.trim();
                        if trimmed.is_empty() { None } else { Some(trimmed.to_string()) }
                    });
                if let Some(model) = chosen {
                    match field {
                        Field::PlannerModel => form.draft.planner.model = model,
                        Field::ExecutorModel => form.draft.executor.model = model,
                        _ => {}
                    }
                }
                form.picker = None;
            }
            _ if picker.filter.edit_key(code, mods) => {
                picker.selected = 0;
            }
            KeyCode::Char(c) if !mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
                picker.filter.insert_char(c);
                picker.selected = 0;
            }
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
            Some(form) if form.picker.is_some() => {
                let picker = form.picker.as_ref().unwrap();
                let current_model = match picker.field {
                    Field::PlannerModel => form.draft.planner.model.as_str(),
                    Field::ExecutorModel => form.draft.executor.model.as_str(),
                    _ => "",
                };
                let all = self.models_for(&picker.provider, current_model);
                let query = picker.filter.text();
                let filtered = filter_models(&all, &query);
                let role_hdr = field_label(picker.field);
                let prov_hdr = if picker.provider.trim().is_empty() {
                    self.active_provider_name.as_str()
                } else {
                    picker.provider.as_str()
                };
                push(pad_row(&format!("{BRIGHT}{role_hdr}{OFF}  {DIM}{prov_hdr} ({}/{}){OFF}", filtered.len(), all.len())));
                let filter_view = if query.is_empty() {
                    format!("{DIM}{}{OFF}", crate::i18n::tr("Type to filter models…"))
                } else {
                    format!("{GOLD}{}{OFF}", picker.filter.field_view(inner_w.saturating_sub(6), str::to_string))
                };
                push(pad_row(&format!("  {DIM}/{OFF} {filter_view}")));
                push(pad_row(""));
                if filtered.is_empty() {
                    push(pad_row(&format!("  {DIM}{}{OFF}", crate::i18n::tr("No matching models · Enter uses typed ID"))));
                } else {
                    let sel = picker.selected.min(filtered.len() - 1);
                    let start = (sel + 1)
                        .saturating_sub(MODEL_PICKER_WINDOW)
                        .min(filtered.len().saturating_sub(MODEL_PICKER_WINDOW));
                    if start > 0 {
                        push(pad_row(&format!(
                            "  {DIM}\u{25b2} {}{OFF}",
                            crate::i18n::tr_fill("{n} more above", &[("n", &start.to_string())])
                        )));
                    }
                    for (idx, model_id) in filtered.iter().enumerate().skip(start).take(MODEL_PICKER_WINDOW) {
                        let is_sel = idx == sel;
                        let is_cur = model_id.eq_ignore_ascii_case(current_model);
                        let ptr = if is_sel { format!("{GOLD}\u{25b8}{OFF}") } else { " ".to_string() };
                        let mark = if is_cur { format!("{GOLD}\u{25cf}{OFF}") } else { format!("{DIM}\u{25cb}{OFF}") };
                        let style = if is_sel { BRIGHT } else { TEXT };
                        push(pad_row(&format!("{ptr} {mark} {style}{model_id}{OFF}")));
                    }
                    if start + MODEL_PICKER_WINDOW < filtered.len() {
                        push(pad_row(&format!(
                            "  {DIM}\u{25bc} {}{OFF}",
                            crate::i18n::tr_fill(
                                "{n} more below",
                                &[("n", &(filtered.len() - start - MODEL_PICKER_WINDOW).to_string())],
                            )
                        )));
                    }
                }
                vec![("\u{2191}/\u{2193}", "move"), ("Enter", "select"), ("Esc", "cancel")]
            }
            Some(form) => {
                let planner_models = self.models_for(&form.draft.planner.provider, &form.draft.planner.model);
                let executor_models = self.models_for(&form.draft.executor.provider, &form.draft.executor.model);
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
                        (Field::PlannerModel, None) => show_model(&form.draft.planner.model, &planner_models),
                        (Field::PlannerEffort, None) => format!("{}  {DIM}\u{2190}/\u{2192}{OFF}", form.draft.planner.thinking_effort),
                        (Field::ExecutorProvider, None) => show_provider(&form.draft.executor.provider, !self.providers.is_empty()),
                        (Field::ExecutorModel, None) => show_model(&form.draft.executor.model, &executor_models),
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
                    vec![("\u{2191}/\u{2193}", "move"), ("\u{2190}/\u{2192}", "cycle"), ("Enter", "change"), ("Esc", "back without saving")]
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

fn cycle_role_provider(
    providers: &[(String, String)],
    models_by_provider: &HashMap<String, Vec<String>>,
    spec: &mut RoleModelSpec,
    forward: bool,
) {
    if providers.is_empty() {
        return;
    }
    let n = providers.len();
    let idx = providers
        .iter()
        .position(|(name, _)| name.eq_ignore_ascii_case(&spec.provider))
        .map(|i| if forward { (i + 1) % n } else { (i + n - 1) % n })
        .unwrap_or(0);
    let prev_key = spec.provider.trim().to_ascii_lowercase();
    let prev_default = providers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(&spec.provider))
        .map(|(_, model)| model.as_str());
    let belonged_to_prev = prev_default == Some(spec.model.as_str())
        || models_by_provider
            .get(&prev_key)
            .is_some_and(|list| list.iter().any(|m| m.eq_ignore_ascii_case(&spec.model)));
    spec.provider = providers[idx].0.clone();
    let next_key = spec.provider.trim().to_ascii_lowercase();
    if spec.model.trim().is_empty() || belonged_to_prev {
        let next_default = providers[idx].1.clone();
        spec.model = if !next_default.is_empty() {
            next_default
        } else {
            models_by_provider
                .get(&next_key)
                .and_then(|v| v.first().cloned())
                .unwrap_or_default()
        };
    }
}

fn models_for_provider(
    providers: &[(String, String)],
    models_by_provider: &HashMap<String, Vec<String>>,
    active_provider_name: &str,
    provider: &str,
    current: &str,
) -> Vec<String> {
    let resolved = if provider.trim().is_empty() {
        active_provider_name
    } else {
        provider.trim()
    };
    let key = resolved.to_ascii_lowercase();
    let mut out = models_by_provider.get(&key).cloned().unwrap_or_default();
    if let Some((_, def_model)) = providers.iter().find(|(n, _)| n.eq_ignore_ascii_case(resolved)) {
        if !def_model.trim().is_empty() && !out.iter().any(|m| m.eq_ignore_ascii_case(def_model)) {
            out.push(def_model.clone());
        }
    }
    if !current.trim().is_empty() && !out.iter().any(|m| m.eq_ignore_ascii_case(current.trim())) {
        out.insert(0, current.trim().to_string());
    }
    out
}

fn cycle_role_model(models: &[String], spec: &mut RoleModelSpec, forward: bool) {
    if models.is_empty() {
        return;
    }
    let n = models.len();
    let idx = models
        .iter()
        .position(|m| m.eq_ignore_ascii_case(&spec.model))
        .map(|i| if forward { (i + 1) % n } else { (i + n - 1) % n })
        .unwrap_or(0);
    spec.model = models[idx].clone();
}

fn filter_models(models: &[String], query: &str) -> Vec<String> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return models.to_vec();
    }
    models
        .iter()
        .filter(|m| m.to_ascii_lowercase().contains(&q))
        .cloned()
        .collect()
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

fn show_model(model: &str, models: &[String]) -> String {
    let base = if model.trim().is_empty() {
        format!("\x1b[38;2;135;130;125m{}\x1b[0m", crate::i18n::tr("provider default model"))
    } else {
        model.to_string()
    };
    if models.len() > 1 {
        let pos = models
            .iter()
            .position(|m| m.eq_ignore_ascii_case(model))
            .map(|i| format!(" ({}/{})", i + 1, models.len()))
            .unwrap_or_else(|| format!(" ({})", models.len()));
        format!("{base}  \x1b[38;2;135;130;125m\u{2190}/\u{2192}{pos}\x1b[0m")
    } else {
        base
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

    #[test]
    fn cycles_and_picks_models_in_orchestrator_form() {
        let cfg = sample_config();
        let mut view = OrchestratorView::new(&cfg);
        view.set_provider_models(
            "Claude",
            vec![
                "claude-opus-4-6".into(),
                "claude-sonnet-4-6".into(),
                "claude-haiku-4-5".into(),
            ],
        );
        view.set_provider_models(
            "Local",
            vec![
                "qwen3-coder".into(),
                "deepseek-v4.1-flash".into(),
                "gemma-4-27b".into(),
            ],
        );

        // Edit "Balanced" preset
        view.handle_key(KeyCode::Char('e'), KeyModifiers::NONE);
        assert!(view.is_editing());

        // Move to PlannerModel (row 2) and cycle right -> claude-sonnet-4-6
        view.handle_key(KeyCode::Down, KeyModifiers::NONE);
        view.handle_key(KeyCode::Down, KeyModifiers::NONE);
        view.handle_key(KeyCode::Right, KeyModifiers::NONE);
        assert_eq!(view.form.as_ref().unwrap().draft.planner.model, "claude-sonnet-4-6");

        // Cycle left -> back to claude-opus-4-6
        view.handle_key(KeyCode::Left, KeyModifiers::NONE);
        assert_eq!(view.form.as_ref().unwrap().draft.planner.model, "claude-opus-4-6");

        // Open scrollable/filterable ModelPicker on Enter, filter for "haiku", press Enter
        view.handle_key(KeyCode::Enter, KeyModifiers::NONE);
        assert!(view.form.as_ref().unwrap().picker.is_some());
        for c in "haiku".chars() {
            view.handle_key(KeyCode::Char(c), KeyModifiers::NONE);
        }
        view.handle_key(KeyCode::Enter, KeyModifiers::NONE);
        assert!(view.form.as_ref().unwrap().picker.is_none());
        assert_eq!(view.form.as_ref().unwrap().draft.planner.model, "claude-haiku-4-5");

        // Move to ExecutorModel (row 5), open picker, scroll down with Down + wheel, select deepseek-v4.1-flash
        for _ in 0..3 {
            view.handle_key(KeyCode::Down, KeyModifiers::NONE);
        }
        view.handle_key(KeyCode::Enter, KeyModifiers::NONE);
        assert!(view.wheel(1));
        let lines = view.render(80);
        assert!(lines.iter().any(|(_, l)| l.contains("deepseek-v4.1-flash")));
        view.handle_key(KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(view.form.as_ref().unwrap().draft.executor.model, "deepseek-v4.1-flash");
    }
}
