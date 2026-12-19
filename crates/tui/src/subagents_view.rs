//! Modal CRUD view for built-in and custom subagent profiles (Settings -> 9 Subagents).

use std::collections::HashMap;

use crossterm::event::{KeyCode, KeyModifiers};
use flashagent_core::subagents::{KNOWN_ROLES, READ_ONLY_TOOLS, RESEARCH_TOOLS};
use flashagent_core::{AppConfig, RoleModelSpec, SubagentModelTarget, SubagentProfile};

use crate::{LineKind, RenderLine};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubagentsAction {
    None,
    Close,
    Save { original: String, profile: Box<SubagentProfile> },
    Delete(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Name,
    Description,
    ModelTarget,
    CustomProvider,
    CustomModel,
    CustomEffort,
    Tools,
    MaxSteps,
    TimeoutSecs,
    SystemPrompt,
    Save,
}

const LIST_WINDOW: usize = 6;
const MODEL_PICKER_WINDOW: usize = 8;
const EFFORTS: &[&str] = &["auto", "default", "off", "minimal", "low", "medium", "high", "xhigh", "max"];

struct ModelPicker {
    provider: String,
    filter: crate::Composer,
    selected: usize,
}

struct Entry {
    profile: SubagentProfile,
    is_builtin: bool,
    overridden: bool,
}

struct Form {
    original: String,
    is_builtin: bool,
    draft: SubagentProfile,
    row: usize,
    typing: Option<crate::Composer>,
    picker: Option<ModelPicker>,
}

pub struct SubagentsView {
    entries: Vec<Entry>,
    providers: Vec<(String, String)>,
    active_provider_name: String,
    models_by_provider: HashMap<String, Vec<String>>,
    pub selected: usize,
    form: Option<Form>,
    confirm_delete: bool,
    pub status: Option<String>,
}

impl SubagentsView {
    pub fn new(config: &AppConfig) -> Self {
        let mut view = Self {
            entries: Vec::new(),
            providers: Vec::new(),
            active_provider_name: String::new(),
            models_by_provider: HashMap::new(),
            selected: 0,
            form: None,
            confirm_delete: false,
            status: None,
        };
        view.refresh(config);
        view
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

    pub fn refresh(&mut self, config: &AppConfig) {
        let selected_name = self.entries.get(self.selected).map(|e| e.profile.name.clone());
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

        let mut entries = Vec::new();
        for &builtin in KNOWN_ROLES {
            if let Some(custom) = config.subagent_profile(builtin) {
                entries.push(Entry {
                    profile: custom.clone(),
                    is_builtin: true,
                    overridden: true,
                });
            } else {
                entries.push(Entry {
                    profile: default_builtin_profile(builtin),
                    is_builtin: true,
                    overridden: false,
                });
            }
        }
        for profile in &config.subagents {
            if !KNOWN_ROLES.iter().any(|b| b.eq_ignore_ascii_case(&profile.name)) {
                entries.push(Entry {
                    profile: profile.clone(),
                    is_builtin: false,
                    overridden: false,
                });
            }
        }
        self.entries = entries;
        self.selected = selected_name
            .and_then(|name| self.entries.iter().position(|e| e.profile.name.eq_ignore_ascii_case(&name)))
            .unwrap_or_else(|| self.selected.min(self.entries.len()));
    }

    pub fn saved(&mut self, config: &AppConfig, name: &str) {
        self.form = None;
        self.confirm_delete = false;
        self.refresh(config);
        self.selected = self
            .entries
            .iter()
            .position(|e| e.profile.name.eq_ignore_ascii_case(name))
            .unwrap_or(self.selected);
        self.status = Some(crate::i18n::tr_fill("Saved {name}", &[("name", name)]));
    }

    pub fn refused(&mut self, why: impl Into<String>) {
        self.status = Some(why.into());
    }

    pub fn is_editing(&self) -> bool {
        self.form.is_some()
    }

    fn selected_entry(&self) -> Option<&Entry> {
        self.entries.get(self.selected)
    }

    pub fn handle_paste(&mut self, text: &str) {
        let cleaned: String = text.chars().filter(|c| !c.is_control()).collect();
        if let Some(picker) = self.form.as_mut().and_then(|f| f.picker.as_mut()) {
            picker.filter.insert_str(cleaned.trim());
            picker.selected = 0;
            return;
        }
        if let Some(typing) = self.form.as_mut().and_then(|f| f.typing.as_mut()) {
            typing.insert_str(&cleaned);
        }
    }

    pub fn wheel(&mut self, dir: i32) -> bool {
        if let Some(form) = self.form.as_mut() {
            if let Some(picker) = form.picker.as_mut() {
                let current = match &form.draft.model_target {
                    SubagentModelTarget::Custom(spec) => spec.model.as_str(),
                    _ => "",
                };
                let all = subagent_models_for(
                    &self.providers,
                    &self.models_by_provider,
                    &self.active_provider_name,
                    &picker.provider,
                    current,
                );
                let ql = picker.filter.text().trim().to_ascii_lowercase();
                let count = if ql.is_empty() {
                    all.len()
                } else {
                    all.iter().filter(|m| m.to_ascii_lowercase().contains(&ql)).count()
                };
                if count == 0 {
                    return false;
                }
                let was = picker.selected;
                picker.selected = (picker.selected as isize + dir as isize).clamp(0, count as isize - 1) as usize;
                return picker.selected != was;
            }
            return false;
        }
        if self.confirm_delete || self.entries.is_empty() {
            return false;
        }
        let rows = self.entries.len() + 1;
        let was = self.selected;
        self.selected = (self.selected as isize + dir as isize).clamp(0, rows as isize - 1) as usize;
        self.selected != was
    }

    pub fn handle_key(&mut self, code: KeyCode, mods: KeyModifiers) -> SubagentsAction {
        if self.form.is_some() {
            return self.form_key(code, mods);
        }
        if self.confirm_delete {
            self.confirm_delete = false;
            self.status = None;
            return match (code, self.selected_entry()) {
                (KeyCode::Enter | KeyCode::Char('y' | 'Y' | '\u{043d}'), Some(entry)) => {
                    SubagentsAction::Delete(entry.profile.name.clone())
                }
                _ => SubagentsAction::None,
            };
        }
        let rows = self.entries.len() + 1;
        let plain = !mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        match code {
            KeyCode::Esc => return SubagentsAction::Close,
            KeyCode::Up | KeyCode::Char('k') if plain || code == KeyCode::Up => {
                self.selected = (self.selected + rows - 1) % rows;
            }
            KeyCode::Down | KeyCode::Tab | KeyCode::Char('j') if plain || matches!(code, KeyCode::Down | KeyCode::Tab) => {
                self.selected = (self.selected + 1) % rows;
            }
            KeyCode::Enter | KeyCode::Char('e' | 'E' | '\u{0443}') if plain || code == KeyCode::Enter => {
                let next_form = self.selected_entry().map(|entry| Form {
                    original: entry.profile.name.clone(),
                    is_builtin: entry.is_builtin,
                    draft: entry.profile.clone(),
                    row: 0,
                    typing: None,
                    picker: None,
                });
                if let Some(form) = next_form {
                    self.status = None;
                    self.form = Some(form);
                } else {
                    self.start_add();
                }
            }
            KeyCode::Char('a' | 'A' | '\u{0444}') if plain => self.start_add(),
            KeyCode::Delete => self.ask_delete(),
            KeyCode::Char('d' | 'D' | '\u{0432}') if plain => self.ask_delete(),
            _ => {}
        }
        SubagentsAction::None
    }

    fn picker_key(&mut self, code: KeyCode, mods: KeyModifiers) -> SubagentsAction {
        let Some(form) = self.form.as_mut() else { return SubagentsAction::None };
        let Some(picker) = form.picker.as_mut() else { return SubagentsAction::None };
        let current = match &form.draft.model_target {
            SubagentModelTarget::Custom(spec) => spec.model.as_str(),
            _ => "",
        };
        let all = subagent_models_for(
            &self.providers,
            &self.models_by_provider,
            &self.active_provider_name,
            &picker.provider,
            current,
        );
        let q = picker.filter.text();
        let ql = q.trim().to_ascii_lowercase();
        let filtered: Vec<String> = if ql.is_empty() {
            all
        } else {
            all.into_iter().filter(|m| m.to_ascii_lowercase().contains(&ql)).collect()
        };
        match code {
            KeyCode::Esc => form.picker = None,
            KeyCode::Up if !filtered.is_empty() => {
                picker.selected = (picker.selected + filtered.len() - 1) % filtered.len();
            }
            KeyCode::Down | KeyCode::Tab if !filtered.is_empty() => {
                picker.selected = (picker.selected + 1) % filtered.len();
            }
            KeyCode::PageUp => picker.selected = picker.selected.saturating_sub(MODEL_PICKER_WINDOW),
            KeyCode::PageDown if !filtered.is_empty() => {
                picker.selected = (picker.selected + MODEL_PICKER_WINDOW).min(filtered.len() - 1);
            }
            KeyCode::Enter => {
                let chosen = filtered.get(picker.selected).cloned().or_else(|| {
                    let t = q.trim();
                    (!t.is_empty()).then(|| t.to_string())
                });
                if let (Some(model), SubagentModelTarget::Custom(ref mut spec)) = (chosen, &mut form.draft.model_target) {
                    spec.model = model;
                }
                form.picker = None;
            }
            _ if picker.filter.edit_key(code, mods) => picker.selected = 0,
            KeyCode::Char(c) if !mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
                picker.filter.insert_char(c);
                picker.selected = 0;
            }
            _ => {}
        }
        SubagentsAction::None
    }

    fn start_add(&mut self) {
        self.status = None;
        self.confirm_delete = false;
        let mut name = "explorer".to_string();
        let mut idx = 2usize;
        while self.entries.iter().any(|e| e.profile.name.eq_ignore_ascii_case(&name)) {
            name = format!("explorer-{idx}");
            idx += 1;
        }
        let draft = SubagentProfile {
            name,
            description: crate::i18n::tr("Fast codebase explorer").to_string(),
            model_target: SubagentModelTarget::Executor,
            tools: RESEARCH_TOOLS.iter().map(|s| (*s).to_string()).collect(),
            max_steps: Some(8),
            timeout_secs: None,
            system_prompt: "Search the codebase quickly and report exact file paths and symbols.".to_string(),
        };
        self.form = Some(Form {
            original: String::new(),
            is_builtin: false,
            draft,
            row: 0,
            typing: None,
            picker: None,
        });
    }

    fn ask_delete(&mut self) {
        let Some(entry) = self.selected_entry() else { return };
        if entry.is_builtin && !entry.overridden {
            self.status = Some(crate::i18n::tr("Built-in role has no override to reset").to_string());
            return;
        }
        self.status = Some(crate::i18n::tr_fill(
            "Delete {name}? Enter deletes it, any other key keeps it",
            &[("name", &entry.profile.name)],
        ));
        self.confirm_delete = true;
    }

    fn form_key(&mut self, code: KeyCode, mods: KeyModifiers) -> SubagentsAction {
        let Some(form) = self.form.as_mut() else { return SubagentsAction::None };
        if form.picker.is_some() {
            return self.picker_key(code, mods);
        }
        let fields = form_fields(&form.draft, form.is_builtin);
        let field = fields[form.row.min(fields.len() - 1)];
        if let Some(typing) = form.typing.as_mut() {
            match code {
                KeyCode::Esc => form.typing = None,
                KeyCode::Enter => {
                    let text = typing.text().trim().to_string();
                    match field {
                        Field::Name if !text.is_empty() && !form.is_builtin => form.draft.name = text,
                        Field::Description => form.draft.description = text,
                        Field::CustomProvider => {
                            if let SubagentModelTarget::Custom(ref mut spec) = form.draft.model_target {
                                spec.provider = text;
                            }
                        }
                        Field::CustomModel => {
                            if let SubagentModelTarget::Custom(ref mut spec) = form.draft.model_target {
                                spec.model = text;
                            }
                        }
                        Field::Tools => {
                            form.draft.tools = text
                                .split(',')
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string)
                                .collect();
                        }
                        Field::MaxSteps => {
                            form.draft.max_steps = text.parse::<u32>().ok().filter(|n| *n > 0);
                        }
                        Field::TimeoutSecs => {
                            form.draft.timeout_secs = text.parse::<u64>().ok().filter(|n| *n > 0);
                        }
                        Field::SystemPrompt => form.draft.system_prompt = text,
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
            return SubagentsAction::None;
        }
        match code {
            KeyCode::Esc => {
                self.form = None;
                self.status = None;
            }
            KeyCode::Up => {
                form.row = (form.row + fields.len() - 1) % fields.len();
            }
            KeyCode::Down | KeyCode::Tab => {
                form.row = (form.row + 1) % fields.len();
            }
            KeyCode::Left | KeyCode::Right => {
                let forward = code == KeyCode::Right;
                match field {
                    Field::ModelTarget => cycle_model_target(&self.providers, &mut form.draft.model_target, forward),
                    Field::CustomProvider => {
                        if let SubagentModelTarget::Custom(ref mut spec) = form.draft.model_target {
                            cycle_custom_provider(
                                &self.providers,
                                &self.models_by_provider,
                                &self.active_provider_name,
                                spec,
                                forward,
                            );
                        }
                    }
                    Field::CustomModel => {
                        if let SubagentModelTarget::Custom(ref mut spec) = form.draft.model_target {
                            let models = subagent_models_for(
                                &self.providers,
                                &self.models_by_provider,
                                &self.active_provider_name,
                                &spec.provider,
                                &spec.model,
                            );
                            if !models.is_empty() {
                                let idx = models
                                    .iter()
                                    .position(|m| m.eq_ignore_ascii_case(&spec.model))
                                    .map(|i| if forward { (i + 1) % models.len() } else { (i + models.len() - 1) % models.len() })
                                    .unwrap_or(0);
                                spec.model = models[idx].clone();
                            }
                        }
                    }
                    Field::CustomEffort => {
                        if let SubagentModelTarget::Custom(ref mut spec) = form.draft.model_target {
                            cycle_effort(&mut spec.thinking_effort, forward);
                        }
                    }
                    _ => {}
                }
                let updated = form_fields(&form.draft, form.is_builtin);
                form.row = form.row.min(updated.len() - 1);
            }
            KeyCode::Enter => match field {
                Field::Save => {
                    return SubagentsAction::Save {
                        original: form.original.clone(),
                        profile: Box::new(form.draft.clone()),
                    };
                }
                Field::Name if !form.is_builtin => form.typing = Some(crate::Composer::from(form.draft.name.as_str())),
                Field::Description => form.typing = Some(crate::Composer::from(form.draft.description.as_str())),
                Field::ModelTarget => {
                    cycle_model_target(&self.providers, &mut form.draft.model_target, true);
                    let updated = form_fields(&form.draft, form.is_builtin);
                    form.row = form.row.min(updated.len() - 1);
                }
                Field::CustomProvider => {
                    if let SubagentModelTarget::Custom(ref mut spec) = form.draft.model_target {
                        if self.providers.is_empty() {
                            form.typing = Some(crate::Composer::from(spec.provider.as_str()));
                        } else {
                            cycle_custom_provider(
                                &self.providers,
                                &self.models_by_provider,
                                &self.active_provider_name,
                                spec,
                                true,
                            );
                        }
                    }
                }
                Field::CustomModel => {
                    if let SubagentModelTarget::Custom(ref spec) = form.draft.model_target {
                        let models = subagent_models_for(
                            &self.providers,
                            &self.models_by_provider,
                            &self.active_provider_name,
                            &spec.provider,
                            &spec.model,
                        );
                        if models.len() > 1 {
                            let sel = models
                                .iter()
                                .position(|m| m.eq_ignore_ascii_case(&spec.model))
                                .unwrap_or(0);
                            form.picker = Some(ModelPicker {
                                provider: spec.provider.clone(),
                                filter: crate::Composer::new(),
                                selected: sel,
                            });
                        } else {
                            form.typing = Some(crate::Composer::from(spec.model.as_str()));
                        }
                    }
                }
                Field::CustomEffort => {
                    if let SubagentModelTarget::Custom(ref mut spec) = form.draft.model_target {
                        cycle_effort(&mut spec.thinking_effort, true);
                    }
                }
                Field::Tools => form.typing = Some(crate::Composer::from(form.draft.tools.join(", "))),
                Field::MaxSteps => {
                    form.typing = Some(crate::Composer::from(form.draft.max_steps.map(|n| n.to_string()).unwrap_or_default()));
                }
                Field::TimeoutSecs => {
                    form.typing = Some(crate::Composer::from(form.draft.timeout_secs.map(|n| n.to_string()).unwrap_or_default()));
                }
                Field::SystemPrompt => form.typing = Some(crate::Composer::from(form.draft.system_prompt.as_str())),
                _ => {}
            },
            _ => {}
        }
        SubagentsAction::None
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
            Some(f) if f.original.is_empty() => format!(" {GOLD}{}{OFF} ", crate::i18n::tr("New subagent profile")),
            Some(f) => format!(" {GOLD}{}{OFF} {DIM}{}{OFF} ", crate::i18n::tr("Edit subagent profile"), f.original),
            None => format!(" {GOLD}{}{OFF} {DIM}({}){OFF} ", crate::i18n::tr("Subagent profiles"), self.entries.len()),
        };
        let title = crate::tool_views::clip_ellipsis(&title, box_w.saturating_sub(2));
        let dashes = box_w.saturating_sub(crate::visible_width(&title) + 1);
        let mut lines = vec![(LineKind::System, format!("  {border}\u{256d}\u{2500}{title}{border}{}\u{256e}{OFF}", "\u{2500}".repeat(dashes)))];
        let mut push = |row: String| lines.push((LineKind::System, row));

        let hints: Vec<(&str, &str)> = match &self.form {
            Some(form) if form.picker.is_some() => {
                let picker = form.picker.as_ref().unwrap();
                let current_model = match &form.draft.model_target {
                    SubagentModelTarget::Custom(spec) => spec.model.as_str(),
                    _ => "",
                };
                let all = subagent_models_for(
                    &self.providers,
                    &self.models_by_provider,
                    &self.active_provider_name,
                    &picker.provider,
                    current_model,
                );
                let q = picker.filter.text();
                let ql = q.trim().to_ascii_lowercase();
                let filtered: Vec<String> = if ql.is_empty() {
                    all.clone()
                } else {
                    all.iter().filter(|m| m.to_ascii_lowercase().contains(&ql)).cloned().collect()
                };
                let prov_hdr = if picker.provider.trim().is_empty() {
                    self.active_provider_name.as_str()
                } else {
                    picker.provider.as_str()
                };
                push(pad_row(&format!("{BRIGHT}{}{OFF}  {DIM}{prov_hdr} ({}/{}){OFF}", field_label(Field::CustomModel), filtered.len(), all.len())));
                let filter_view = if q.is_empty() {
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
                    for (idx, model_id) in filtered.iter().enumerate().skip(start).take(MODEL_PICKER_WINDOW) {
                        let is_sel = idx == sel;
                        let is_cur = model_id.eq_ignore_ascii_case(current_model);
                        let ptr = if is_sel { format!("{GOLD}\u{25b8}{OFF}") } else { " ".to_string() };
                        let mark = if is_cur { format!("{GOLD}\u{25cf}{OFF}") } else { format!("{DIM}\u{25cb}{OFF}") };
                        let style = if is_sel { BRIGHT } else { TEXT };
                        push(pad_row(&format!("{ptr} {mark} {style}{model_id}{OFF}")));
                    }
                }
                vec![("\u{2191}/\u{2193}", "move"), ("Enter", "select"), ("Esc", "cancel")]
            }
            Some(form) => {
                let fields = form_fields(&form.draft, form.is_builtin);
                let label_w = fields
                    .iter()
                    .filter(|f| **f != Field::Save)
                    .map(|f| crate::visible_width(field_label(*f)))
                    .max()
                    .unwrap_or(14);
                for (i, field) in fields.iter().enumerate() {
                    let current = i == form.row;
                    let ptr = if current { format!("{GOLD}\u{25b8}{OFF}") } else { " ".to_string() };
                    let typed = form.typing.as_ref().filter(|_| current);
                    let value = match (field, typed) {
                        (_, Some(t)) => format!("{GOLD}{}{OFF}", t.field_view(box_w.saturating_sub(label_w + 8), str::to_string)),
                        (Field::Name, None) => form.draft.name.clone(),
                        (Field::Description, None) => {
                            if form.draft.description.is_empty() {
                                format!("{DIM}{}{OFF}", crate::i18n::tr("short summary"))
                            } else {
                                form.draft.description.clone()
                            }
                        }
                        (Field::ModelTarget, None) => format!("{}  {DIM}\u{2190}/\u{2192}{OFF}", model_target_label(&form.draft.model_target)),
                        (Field::CustomProvider, None) => match &form.draft.model_target {
                            SubagentModelTarget::Custom(spec) => {
                                let label = if spec.provider.is_empty() { crate::i18n::tr("active provider").to_string() } else { spec.provider.clone() };
                                if self.providers.is_empty() { label } else { format!("{label}  {DIM}\u{2190}/\u{2192}{OFF}") }
                            }
                            _ => String::new(),
                        },
                        (Field::CustomModel, None) => match &form.draft.model_target {
                            SubagentModelTarget::Custom(spec) => {
                                let models = subagent_models_for(
                                    &self.providers,
                                    &self.models_by_provider,
                                    &self.active_provider_name,
                                    &spec.provider,
                                    &spec.model,
                                );
                                let base = if spec.model.is_empty() {
                                    format!("{DIM}{}{OFF}", crate::i18n::tr("provider default model"))
                                } else {
                                    spec.model.clone()
                                };
                                if models.len() > 1 {
                                    let pos = models
                                        .iter()
                                        .position(|m| m.eq_ignore_ascii_case(&spec.model))
                                        .map(|i| format!(" ({}/{})", i + 1, models.len()))
                                        .unwrap_or_else(|| format!(" ({})", models.len()));
                                    format!("{base}  {DIM}\u{2190}/\u{2192}{pos}{OFF}")
                                } else {
                                    base
                                }
                            }
                            _ => format!("{DIM}{}{OFF}", crate::i18n::tr("provider default model")),
                        },
                        (Field::CustomEffort, None) => match &form.draft.model_target {
                            SubagentModelTarget::Custom(spec) => format!("{}  {DIM}\u{2190}/\u{2192}{OFF}", spec.thinking_effort),
                            _ => String::new(),
                        },
                        (Field::Tools, None) => {
                            if form.draft.tools.is_empty() {
                                format!("{DIM}{}{OFF}", crate::i18n::tr("all workspace tools"))
                            } else {
                                form.draft.tools.join(", ")
                            }
                        }
                        (Field::MaxSteps, None) => match form.draft.max_steps {
                            Some(n) => n.to_string(),
                            None => format!("{DIM}{}{OFF}", crate::i18n::tr("default")),
                        },
                        (Field::TimeoutSecs, None) => match form.draft.timeout_secs {
                            Some(s) => format!("{s}s"),
                            None => format!("{DIM}{}{OFF}", crate::i18n::tr("default")),
                        },
                        (Field::SystemPrompt, None) => {
                            if form.draft.system_prompt.is_empty() {
                                format!("{DIM}{}{OFF}", crate::i18n::tr("none"))
                            } else {
                                crate::truncate_middle(&form.draft.system_prompt, box_w.saturating_sub(label_w + 10))
                            }
                        }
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
                let rows = self.entries.len() + 1;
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
                    match self.entries.get(i) {
                        Some(entry) => {
                            let name_style = if current { BRIGHT } else { TEXT };
                            let kind = if entry.overridden {
                                crate::i18n::tr("built-in · custom")
                            } else if entry.is_builtin {
                                crate::i18n::tr("built-in")
                            } else {
                                crate::i18n::tr("custom")
                            };
                            let target = model_target_label(&entry.profile.model_target);
                            push(pad_row(&format!("{cursor} {name_style}{}{OFF}  {DIM}{kind} \u{b7} {target}{OFF}", entry.profile.name)));
                            let tools_str = if entry.profile.tools.is_empty() {
                                crate::i18n::tr("all workspace tools").to_string()
                            } else {
                                entry.profile.tools.join(", ")
                            };
                            push(pad_row(&format!("    {DIM}{}{OFF}", tools_str)));
                        }
                        None => {
                            let style = if current { BRIGHT } else { TEXT };
                            push(pad_row(&format!("{cursor} {style}{}{OFF}", crate::i18n::tr("+ Add subagent profile"))));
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
                    vec![("\u{2191}/\u{2193}", "move"), ("Enter", "edit"), ("d", "delete"), ("a", "add"), ("Esc", "close")]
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

fn default_builtin_profile(role: &str) -> SubagentProfile {
    let tools: Vec<String> = match role {
        "researcher" => RESEARCH_TOOLS.iter().map(|s| (*s).to_string()).collect(),
        "coder" => Vec::new(),
        _ => READ_ONLY_TOOLS.iter().map(|s| (*s).to_string()).collect(),
    };
    SubagentProfile {
        name: role.to_string(),
        description: crate::i18n::tr(match role {
            "researcher" => "Reads and searches codebase and web",
            "coder" => "Writes code and runs tests",
            "reviewer" => "Reviews code and reports issues",
            "planner" => "Designs step-by-step plans",
            _ => "Subagent",
        })
        .to_string(),
        model_target: SubagentModelTarget::Inherit,
        tools,
        max_steps: None,
        timeout_secs: None,
        system_prompt: String::new(),
    }
}

fn form_fields(draft: &SubagentProfile, is_builtin: bool) -> Vec<Field> {
    let mut out = Vec::new();
    if !is_builtin {
        out.push(Field::Name);
    }
    out.push(Field::Description);
    out.push(Field::ModelTarget);
    if matches!(draft.model_target, SubagentModelTarget::Custom(_)) {
        out.push(Field::CustomProvider);
        out.push(Field::CustomModel);
        out.push(Field::CustomEffort);
    }
    out.push(Field::Tools);
    out.push(Field::MaxSteps);
    out.push(Field::TimeoutSecs);
    out.push(Field::SystemPrompt);
    out.push(Field::Save);
    out
}

fn cycle_model_target(providers: &[(String, String)], target: &mut SubagentModelTarget, forward: bool) {
    let first = providers.first().cloned().unwrap_or_default();
    let make_custom = || SubagentModelTarget::Custom(RoleModelSpec {
        provider: first.0.clone(),
        model: first.1.clone(),
        thinking_effort: "auto".to_string(),
        context_window: None,
    });
    *target = match (&*target, forward) {
        (SubagentModelTarget::Inherit, true) => SubagentModelTarget::Planner,
        (SubagentModelTarget::Planner, true) => SubagentModelTarget::Executor,
        (SubagentModelTarget::Executor, true) => make_custom(),
        (SubagentModelTarget::Custom(_), true) => SubagentModelTarget::Inherit,
        (SubagentModelTarget::Inherit, false) => make_custom(),
        (SubagentModelTarget::Planner, false) => SubagentModelTarget::Inherit,
        (SubagentModelTarget::Executor, false) => SubagentModelTarget::Planner,
        (SubagentModelTarget::Custom(_), false) => SubagentModelTarget::Executor,
    };
}

fn cycle_custom_provider(
    providers: &[(String, String)],
    models_by_provider: &HashMap<String, Vec<String>>,
    active_provider_name: &str,
    spec: &mut RoleModelSpec,
    forward: bool,
) {
    if providers.is_empty() {
        return;
    }
    let resolved_prev = if spec.provider.trim().is_empty() {
        active_provider_name
    } else {
        spec.provider.trim()
    };
    let n = providers.len();
    let idx = providers
        .iter()
        .position(|(name, _)| name.eq_ignore_ascii_case(resolved_prev))
        .map(|i| if forward { (i + 1) % n } else { (i + n - 1) % n })
        .unwrap_or(0);
    let prev_key = resolved_prev.to_ascii_lowercase();
    let prev_default = providers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(resolved_prev))
        .map(|(_, model)| model.as_str());
    let belonged_to_prev = prev_default == Some(spec.model.as_str())
        || models_by_provider
            .get(&prev_key)
            .is_some_and(|list| list.iter().any(|m| m.eq_ignore_ascii_case(&spec.model)));
    spec.provider = providers[idx].0.clone();
    if spec.model.trim().is_empty() || belonged_to_prev {
        let next_key = spec.provider.trim().to_ascii_lowercase();
        spec.model = if !providers[idx].1.is_empty() {
            providers[idx].1.clone()
        } else {
            models_by_provider
                .get(&next_key)
                .and_then(|v| v.first().cloned())
                .unwrap_or_default()
        };
    }
}

fn subagent_models_for(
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

fn cycle_effort(current: &mut String, forward: bool) {
    let n = EFFORTS.len();
    let idx = EFFORTS
        .iter()
        .position(|e| e.eq_ignore_ascii_case(current))
        .map(|i| if forward { (i + 1) % n } else { (i + n - 1) % n })
        .unwrap_or(0);
    *current = EFFORTS[idx].to_string();
}

fn model_target_label(target: &SubagentModelTarget) -> String {
    match target {
        SubagentModelTarget::Inherit => crate::i18n::tr("inherit").to_string(),
        SubagentModelTarget::Planner => "planner".to_string(),
        SubagentModelTarget::Executor => "executor".to_string(),
        SubagentModelTarget::Custom(spec) => {
            if spec.provider.trim().is_empty() && spec.model.trim().is_empty() {
                crate::i18n::tr("custom").to_string()
            } else {
                format!("{}/{}", spec.provider, spec.model)
            }
        }
    }
}

fn field_label(field: Field) -> &'static str {
    match field {
        Field::Name => crate::i18n::tr("Profile name"),
        Field::Description => crate::i18n::tr("Description"),
        Field::ModelTarget => crate::i18n::tr("Model target"),
        Field::CustomProvider => crate::i18n::tr("Provider"),
        Field::CustomModel => crate::i18n::tr("Model"),
        Field::CustomEffort => crate::i18n::tr("Thinking effort"),
        Field::Tools => crate::i18n::tr("Tools"),
        Field::MaxSteps => crate::i18n::tr("Max steps"),
        Field::TimeoutSecs => crate::i18n::tr("Timeout (secs)"),
        Field::SystemPrompt => crate::i18n::tr("System prompt"),
        Field::Save => crate::i18n::tr("Save"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_builtins_custom_profiles_and_renders_within_width() {
        let mut cfg = AppConfig::default();
        cfg.save_subagent_profile(SubagentProfile {
            name: "explorer".into(),
            description: "Fast finder".into(),
            model_target: SubagentModelTarget::Executor,
            tools: vec!["read".into(), "search".into()],
            max_steps: Some(6),
            timeout_secs: None,
            system_prompt: "Find files fast".into(),
        });
        let mut view = SubagentsView::new(&cfg);
        for width in [44, 60, 100] {
            let lines = view.render(width);
            let expected = crate::visible_width(&lines[0].1);
            assert!(expected <= width);
            for (_, line) in &lines {
                assert_eq!(crate::visible_width(line), expected);
            }
        }
        view.handle_key(KeyCode::Char('a'), KeyModifiers::NONE);
        assert!(view.is_editing());
        assert_eq!(view.handle_key(KeyCode::Esc, KeyModifiers::NONE), SubagentsAction::None);
        assert!(!view.is_editing());
    }
}
