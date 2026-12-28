//! First-run setup wizard: provider, API key, model, behaviour, sampling. Run
//! again, it adds a provider or updates the one for the same server.

use flashagent_core::config::{KeySource, ProviderProfile};
use flashagent_core::{AppConfig, BackendPreset, PermissionMode};
use flashagent_llm::ApiProtocol;
use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers};

/// First characters and the last 4, when long enough.
pub fn mask_api_key(key: &str) -> String {
    if key.is_empty() {
        return String::new();
    }
    // By characters: a key typed on a Russian layout is not ASCII.
    let chars: Vec<char> = key.chars().collect();
    if chars.len() <= 6 {
        return "•".repeat(chars.len());
    }
    let prefix_len = if key.starts_with("sk-or-") {
        6
    } else if key.starts_with("sk-") {
        3
    } else {
        4
    };
    let prefix: String = chars[..prefix_len].iter().collect();
    let suffix: String = if chars.len() >= prefix_len + 4 { chars[chars.len() - 4..].iter().collect() } else { String::new() };
    format!("{prefix}••••••••{suffix}")
}

/// Preset rows shown at once; the list scrolls past them.
const PRESET_WINDOW: usize = 10;

pub struct SetupWizard {
    pub config: AppConfig,
    /// The provider being set up. Saved into `config` when the wizard ends,
    /// over the one for the same server if there is one.
    pub profile: ProviderProfile,
    pub step: usize, // 0: Provider, 1: API Key, 2: Model, 3: Permissions, 4: Sampling & Finish
    /// Only the provider's steps: permissions and sampling are left as they are.
    pub provider_only: bool,
    pub preset_idx: usize,
    pub custom_url: String,
    pub custom_cursor: usize,
    /// Tab on the custom row; `None` reads it from the address.
    pub custom_protocol: Option<ApiProtocol>,
    pub api_key_input: String,
    pub api_key_cursor: usize,
    pub model_idx: usize,
    pub model_search: String,
    pub available_models: Vec<String>,
    pub discovered_models: Vec<flashagent_llm::DiscoveredModel>,
    pub connection_status: Option<String>,
    pub sampling: crate::sampling::SamplingView,
    /// Offered by the standalone wizard only, never persisted as a preference.
    startup: bool,
    probe_tools: bool,
    connecting: bool,
    /// `None` until discovery has run, which is not "not LM Studio". Once it
    /// answers, its word beats the URL guess in `is_lm_studio`, even for "Other".
    discovered_kind: Option<flashagent_llm::thinking::ServerKind>,
}

impl SetupWizard {
    /// Opens on the provider in use, its key and model filled in.
    pub fn new(config: AppConfig) -> Self {
        let profile = config.active_profile().clone();
        let presets = BackendPreset::all();
        let preset_row = presets.iter().position(|p| ProviderProfile::from_preset(p).same_server(&profile));
        let (preset_idx, custom_url, custom_protocol) = match preset_row {
            Some(idx) => (idx, String::new(), None),
            None => {
                let protocol = (profile.protocol != ApiProtocol::detect(&profile.url)).then_some(profile.protocol);
                (Self::custom_idx(), profile.url.clone(), protocol)
            }
        };
        let custom_cursor = custom_url.len();
        let api_key_input = profile.api_key.clone().unwrap_or_default();
        let api_key_cursor = api_key_input.len();
        let sampling = crate::sampling::SamplingView::new(&config);

        Self {
            config,
            profile,
            step: 0,
            provider_only: false,
            preset_idx,
            custom_url,
            custom_cursor,
            custom_protocol,
            api_key_input,
            api_key_cursor,
            model_idx: 0,
            model_search: String::new(),
            available_models: Vec::new(),
            discovered_models: Vec::new(),
            connection_status: None,
            sampling,
            startup: false,
            probe_tools: true,
            connecting: false,
            discovered_kind: None,
        }
    }

    /// Another provider beside the saved ones: server, key and model only.
    pub fn adding(config: AppConfig) -> Self {
        let mut wizard = Self::new(config);
        wizard.provider_only = true;
        wizard.custom_url.clear();
        wizard.custom_protocol = None;
        wizard.select_row(0);
        wizard
    }

    /// Custom is the row after the presets, however many there are.
    fn custom_idx() -> usize {
        BackendPreset::all().len()
    }

    fn is_custom(&self) -> bool {
        self.preset_idx == Self::custom_idx()
    }

    fn preset(&self) -> Option<&'static BackendPreset> {
        BackendPreset::all().get(self.preset_idx)
    }

    /// The key that picks a row: 1–9, then 0, and c for Custom.
    fn row_key(i: usize) -> Option<char> {
        match i {
            _ if i == Self::custom_idx() => Some('c'),
            0..=8 => char::from_digit(i as u32 + 1, 10),
            9 => Some('0'),
            _ => None,
        }
    }

    /// Where the typed address goes, and how it is spoken to.
    fn custom_profile(&self) -> ProviderProfile {
        let mut profile = ProviderProfile::from_url(&self.custom_url);
        if let Some(protocol) = self.custom_protocol {
            profile.protocol = protocol;
        }
        profile
    }

    /// The provider a row stands for: the one saved for that server, with its
    /// key and model, or a new one.
    fn select_row(&mut self, row: usize) {
        self.preset_idx = row.min(Self::custom_idx());
        // A preset starts at its own protocol; a Tab forced on another preset
        // says nothing about this one.
        if !self.is_custom() {
            self.custom_protocol = None;
        }
        let fresh = match self.preset() {
            Some(p) => ProviderProfile::from_preset(p),
            None => {
                self.custom_cursor = self.custom_url.len();
                self.custom_profile()
            }
        };
        self.profile = self.config.providers.iter().find(|p| p.same_server(&fresh)).cloned().unwrap_or(fresh);
        self.api_key_input = self.profile.api_key.clone().unwrap_or_default();
        self.api_key_cursor = self.api_key_input.len();
    }

    /// An address typed to a saved server brings that provider's key; typed
    /// on past it, the key is dropped rather than sent to another server.
    fn sync_custom(&mut self) {
        let typed = self.custom_profile();
        match self.config.providers.iter().find(|p| p.same_server(&typed)).cloned() {
            Some(saved) => {
                self.api_key_input = saved.api_key.clone().unwrap_or_default();
                self.api_key_cursor = self.api_key_input.len();
                self.profile = saved;
            }
            None => {
                if self.is_saved(&self.profile) {
                    self.api_key_input.clear();
                    self.api_key_cursor = 0;
                }
                self.profile = typed;
                self.sync_api_key();
            }
        }
    }

    /// The steps this run shows, in order: no key for a server on this
    /// computer, no permissions or sampling when only adding a provider.
    fn shown_steps(&self) -> Vec<usize> {
        let mut steps = vec![0];
        if self.needs_key_step() {
            steps.push(1);
        }
        steps.push(2);
        if !self.provider_only {
            steps.extend([3, 4]);
        }
        steps
    }

    /// 1-based, as shown.
    fn step_number(&self, step: usize) -> usize {
        let steps = self.shown_steps();
        steps.iter().position(|s| *s == step).map_or(step + 1, |i| i + 1)
    }

    pub fn total_steps(&self) -> usize {
        self.shown_steps().len()
    }

    /// A preset for a server on this computer needs no key and skips the
    /// step; an address typed by hand may still want one.
    pub fn needs_key_step(&self) -> bool {
        self.preset().is_none_or(|p| !p.is_local())
    }

    /// A cloud preset, or a typed address reached over https: a cloud API is
    /// never plain http, and a server on this computer or network rarely https.
    pub fn is_cloud_backend(&self) -> bool {
        match self.preset() {
            Some(p) => !p.is_local(),
            None => self.profile.url.to_lowercase().starts_with("https://"),
        }
    }

    /// Only a cloud preset cannot go on without a key: a typed address may be a
    /// server that takes none, wherever it is.
    fn key_required(&self) -> bool {
        self.preset().is_some_and(|p| !p.is_local())
    }

    /// The environment variable a key would be read from if none is typed.
    pub fn env_key(&self) -> Option<&'static str> {
        let mut keyless = self.profile.clone();
        keyless.api_key = None;
        match keyless.key_source() {
            KeySource::Env(var) => Some(var),
            _ => None,
        }
    }

    /// A cloud provider with no key typed and none in the environment.
    fn key_missing(&self) -> bool {
        self.key_required() && self.api_key_input.trim().is_empty() && self.env_key().is_none()
    }

    /// The server's own answer once discovery has run; before that, a guess from
    /// the URL for choosing defaults.
    pub fn is_lm_studio(&self) -> bool {
        if let Some(kind) = self.discovered_kind {
            return kind == flashagent_llm::thinking::ServerKind::LmStudio;
        }
        let url = self.profile.url.to_lowercase();
        self.preset_idx == 0 || url.contains("1234") || url.contains("lmstudio")
    }

    /// Keeps only loaded models when the server is LM Studio. The model saved
    /// for this provider stays chosen when the server has it.
    pub fn apply_discovered_models(&mut self, disc: flashagent_llm::ServerDiscovery) {
        self.discovered_kind = Some(disc.kind);
        let models = disc.models;
        let is_lm = self.is_lm_studio();
        let has_loaded = models.iter().any(|m| m.is_loaded);

        let filtered_models: Vec<flashagent_llm::DiscoveredModel> = if is_lm && has_loaded {
            models.into_iter().filter(|m| m.is_loaded).collect()
        } else {
            models
        };

        self.discovered_models = filtered_models.clone();
        self.available_models = filtered_models.iter().map(|m| m.id.clone()).collect();
        let loaded_count = self.discovered_models.iter().filter(|m| m.is_loaded).count();
        let status = if is_lm && loaded_count > 0 {
            crate::i18n::tr("Connected ({loaded_count} loaded {models} in LM Studio)").replace("{loaded_count}", &loaded_count.to_string()).replace("{models}", crate::i18n::tr(if loaded_count == 1 { "model" } else { "models" }))
        } else {
            let n = self.available_models.len();
            crate::i18n::tr("Connected ({n} {models} found)").replace("{n}", &n.to_string()).replace("{models}", crate::i18n::tr(if n == 1 { "model" } else { "models" }))
        };
        self.connection_status = Some(status);
        let saved = self.available_models.iter().position(|m| *m == self.profile.model);
        if let Some(idx) = saved.or((!self.available_models.is_empty()).then_some(0)) {
            self.model_idx = idx;
            self.profile.model = self.available_models[idx].clone();
        }
    }

    /// Matching `model_search`.
    pub fn filtered_indices(&self) -> Vec<usize> {
        if self.model_search.is_empty() {
            return (0..self.available_models.len()).collect();
        }
        self.available_models
            .iter()
            .enumerate()
            .filter(|(idx, m)| {
                let summary = self.discovered_models.get(*idx).map(|dm| dm.capabilities_summary()).unwrap_or_default();
                crate::matches_words(&format!("{m}\n{summary}"), &self.model_search)
            })
            .map(|(idx, _)| idx)
            .collect()
    }

    fn insert_custom_char(&mut self, c: char) {
        if !self.custom_url.is_char_boundary(self.custom_cursor) {
            self.custom_cursor = self.custom_url.len();
        }
        self.custom_url.insert(self.custom_cursor, c);
        self.custom_cursor += c.len_utf8();
        self.sync_custom();
    }

    fn backspace_custom_char(&mut self) {
        if self.custom_cursor > 0 {
            let prev_boundary = self.custom_url[..self.custom_cursor]
                .char_indices()
                .last()
                .map(|(idx, _)| idx)
                .unwrap_or(0);
            self.custom_url.drain(prev_boundary..self.custom_cursor);
            self.custom_cursor = prev_boundary;
            self.sync_custom();
        }
    }

    fn delete_custom_char(&mut self) {
        if self.custom_cursor < self.custom_url.len() {
            let next_boundary = self.custom_url[self.custom_cursor..]
                .chars()
                .next()
                .map(|c| self.custom_cursor + c.len_utf8())
                .unwrap_or(self.custom_url.len());
            self.custom_url.drain(self.custom_cursor..next_boundary);
            self.sync_custom();
        }
    }

    fn move_cursor_left(&mut self) {
        if self.custom_cursor > 0 {
            self.custom_cursor = self.custom_url[..self.custom_cursor]
                .char_indices()
                .last()
                .map(|(idx, _)| idx)
                .unwrap_or(0);
        }
    }

    fn move_cursor_right(&mut self) {
        if self.custom_cursor < self.custom_url.len() {
            let next_len = self.custom_url[self.custom_cursor..]
                .chars()
                .next()
                .map(|c| c.len_utf8())
                .unwrap_or(0);
            self.custom_cursor += next_len;
        }
    }

    fn sync_api_key(&mut self) {
        let trimmed = self.api_key_input.trim().to_string();
        self.profile.api_key = if trimmed.is_empty() { None } else { Some(trimmed) };
    }

    fn insert_api_key_char(&mut self, c: char) {
        if !self.api_key_input.is_char_boundary(self.api_key_cursor) {
            self.api_key_cursor = self.api_key_input.len();
        }
        self.api_key_input.insert(self.api_key_cursor, c);
        self.api_key_cursor += c.len_utf8();
        self.sync_api_key();
    }

    fn backspace_api_key_char(&mut self) {
        if self.api_key_cursor > 0 {
            let prev_boundary = self.api_key_input[..self.api_key_cursor]
                .char_indices()
                .last()
                .map(|(idx, _)| idx)
                .unwrap_or(0);
            self.api_key_input.drain(prev_boundary..self.api_key_cursor);
            self.api_key_cursor = prev_boundary;
            self.sync_api_key();
        }
    }

    fn delete_api_key_char(&mut self) {
        if self.api_key_cursor < self.api_key_input.len() {
            let next_boundary = self.api_key_input[self.api_key_cursor..]
                .chars()
                .next()
                .map(|c| self.api_key_cursor + c.len_utf8())
                .unwrap_or(self.api_key_input.len());
            self.api_key_input.drain(self.api_key_cursor..next_boundary);
            self.sync_api_key();
        }
    }

    /// Into the active text field: custom URL, API key or model search.
    pub fn handle_paste(&mut self, text: &str) {
        for c in text.chars() {
            // A key copied from a web page often brings a space or line break with it.
            if c == '\r' || c == '\n' || (self.step == 1 && c.is_whitespace()) {
                continue;
            }
            match self.step {
                0 if self.is_custom() => {
                    self.insert_custom_char(c);
                }
                1 => {
                    self.insert_api_key_char(c);
                }
                2 => {
                    self.model_search.push(c);
                    let new_filtered = self.filtered_indices();
                    if !new_filtered.is_empty() && !new_filtered.contains(&self.model_idx) {
                        let chosen_idx = new_filtered[0];
                        self.model_idx = chosen_idx;
                        self.profile.model = self.available_models[chosen_idx].clone();
                    }
                }
                _ => {}
            }
        }
    }

    /// Past the provider's row: to the key, or straight to its models.
    fn leave_provider_step(&mut self) {
        self.connection_status = None;
        self.step = if self.needs_key_step() { 1 } else { 2 };
    }

    /// The setup is saved: the provider over the one for its server or beside
    /// the others, and made the one in use.
    fn finish(&mut self) -> Option<bool> {
        self.config.save_provider(self.profile.clone());
        if !self.provider_only {
            self.sampling.apply_to_config(&mut self.config);
            self.config.setup_completed = true;
        }
        let _ = self.config.save();
        Some(true)
    }

    fn choose_model(&mut self, idx: usize) {
        self.model_idx = idx;
        self.profile.model = self.available_models[idx].clone();
    }

    pub fn handle_key(&mut self, code: KeyCode, mods: KeyModifiers) -> Option<bool> {
        if code == KeyCode::Char('c') && mods.contains(KeyModifiers::CONTROL) {
            return Some(false); // cancelled
        }

        if self.startup && self.step == 0 && code == KeyCode::F(2) {
            use crate::i18n::{self, Lang};
            let lang = match Lang::from_code(&self.config.interface_language) {
                Lang::Russian => Lang::English,
                Lang::English => Lang::Russian,
            };
            self.config.interface_language = lang.code().to_owned();
            i18n::set(lang);
            return None;
        }

        // Ctrl+V (the `m` key on a Russian layout) and Shift+Insert read the
        // clipboard here: the classic Windows console hands them over as keys
        // instead of pasting, so the API key could not be pasted at all.
        let paste_key = (mods.contains(KeyModifiers::CONTROL)
            && matches!(code, KeyCode::Char('v' | 'V' | '\u{043c}' | '\u{041c}')))
            || (code == KeyCode::Insert && mods.contains(KeyModifiers::SHIFT));
        if paste_key {
            let takes_text = matches!(self.step, 1 | 2) || (self.step == 0 && self.is_custom());
            if takes_text {
                match crate::clipboard::get_clipboard_text() {
                    Some(text) => self.handle_paste(&text),
                    None => self.connection_status = Some(crate::i18n::tr("The clipboard has no text to paste").to_string()),
                }
            }
            return None;
        }

        if code == KeyCode::Esc {
            match self.step {
                0 => {
                    if self.is_custom() && !self.custom_url.is_empty() {
                        self.custom_url.clear();
                        self.custom_cursor = 0;
                        self.sync_custom();
                        self.connection_status = None;
                        return None;
                    }
                    return Some(false); // abort wizard and exit
                }
                1 => {
                    if !self.api_key_input.is_empty() {
                        self.api_key_input.clear();
                        self.api_key_cursor = 0;
                        self.sync_api_key();
                        self.connection_status = None;
                        return None;
                    }
                    self.step = 0;
                    self.connection_status = None;
                    return None;
                }
                2 => {
                    if !self.model_search.is_empty() {
                        self.model_search.clear();
                        return None;
                    }
                    self.step = if self.needs_key_step() { 1 } else { 0 };
                    return None;
                }
                3 => {
                    self.step = 2;
                    return None;
                }
                4 => {
                    self.step = 3;
                    return None;
                }
                _ => {
                    if self.step > 0 {
                        self.step -= 1;
                        return None;
                    } else {
                        return Some(false);
                    }
                }
            }
        }

        // Step 0 with a preset selected: Tab rewires which protocol it speaks
        // (AgentRouter speaks Anthropic's shape to Claude models as well).
        if self.step == 0 && !self.is_custom() {
            if let KeyCode::Tab | KeyCode::BackTab = code {
                let all = ApiProtocol::ALL;
                let current = all.iter().position(|p| *p == self.profile.protocol).unwrap_or(0);
                let next = if code == KeyCode::Tab { (current + 1) % all.len() } else { (current + all.len() - 1) % all.len() };
                self.custom_protocol = Some(all[next]);
                self.profile.protocol = all[next];
                return None;
            }
        }
        // Step 0 with Custom selected: typing edits the URL, Tab the protocol.
        if self.step == 0 && self.is_custom() {
            match code {
                KeyCode::Enter => {
                    let mut trimmed = self.custom_url.trim().to_string();
                    if trimmed.is_empty() {
                        self.connection_status = Some(crate::i18n::tr("Please enter an endpoint URL before continuing").to_string());
                        return None;
                    }
                    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
                        trimmed = format!("http://{trimmed}");
                    }
                    self.custom_url = trimmed;
                    self.custom_cursor = self.custom_url.len();
                    self.sync_custom();
                    self.leave_provider_step();
                    return None;
                }
                KeyCode::Tab | KeyCode::BackTab => {
                    let all = ApiProtocol::ALL;
                    let current = all.iter().position(|p| *p == self.custom_profile().protocol).unwrap_or(0);
                    let next = if code == KeyCode::Tab { (current + 1) % all.len() } else { (current + all.len() - 1) % all.len() };
                    self.custom_protocol = Some(all[next]);
                    self.sync_custom();
                    return None;
                }
                KeyCode::Up => {
                    self.select_row(Self::custom_idx() - 1);
                    return None;
                }
                KeyCode::Down => {
                    self.select_row(0);
                    return None;
                }
                KeyCode::Left => {
                    self.move_cursor_left();
                    return None;
                }
                KeyCode::Right => {
                    self.move_cursor_right();
                    return None;
                }
                KeyCode::Home => {
                    self.custom_cursor = 0;
                    return None;
                }
                KeyCode::End => {
                    self.custom_cursor = self.custom_url.len();
                    return None;
                }
                KeyCode::Backspace => {
                    self.backspace_custom_char();
                    return None;
                }
                KeyCode::Delete => {
                    self.delete_custom_char();
                    return None;
                }
                KeyCode::Char(c) if !mods.contains(KeyModifiers::CONTROL) && !mods.contains(KeyModifiers::ALT) => {
                    self.insert_custom_char(c);
                    return None;
                }
                _ => return None,
            }
        }

        // Step 1: API key.
        if self.step == 1 {
            match code {
                KeyCode::Enter => {
                    if self.key_missing() {
                        self.connection_status = Some(crate::i18n::tr("API key is required for cloud providers. Please paste your key.").to_string());
                        return None;
                    }
                    self.sync_api_key();
                    self.connection_status = None;
                    self.step = 2; // Move to Model selection
                    return None;
                }
                KeyCode::Backspace => {
                    self.backspace_api_key_char();
                    return None;
                }
                KeyCode::Delete => {
                    self.delete_api_key_char();
                    return None;
                }
                KeyCode::Left => {
                    if self.api_key_cursor > 0 {
                        self.api_key_cursor = self.api_key_input[..self.api_key_cursor]
                            .char_indices()
                            .last()
                            .map(|(idx, _)| idx)
                            .unwrap_or(0);
                    }
                    return None;
                }
                KeyCode::Right => {
                    if self.api_key_cursor < self.api_key_input.len() {
                        let next_len = self.api_key_input[self.api_key_cursor..]
                            .chars()
                            .next()
                            .map(|c| c.len_utf8())
                            .unwrap_or(0);
                        self.api_key_cursor += next_len;
                    }
                    return None;
                }
                KeyCode::Char(c) if !mods.contains(KeyModifiers::CONTROL) && !mods.contains(KeyModifiers::ALT) => {
                    self.insert_api_key_char(c);
                    return None;
                }
                KeyCode::Up => {
                    self.step = 0;
                    return None;
                }
                _ => return None,
            }
        }

        // Step 2: model, a 10-item window with live search.
        if self.step == 2 {
            let filtered = self.filtered_indices();
            let pos = filtered.iter().position(|&idx| idx == self.model_idx).unwrap_or(0);
            match code {
                KeyCode::Enter => {
                    // A filter that matches nothing picks nothing: going on saved
                    // whichever model it had matched a few letters earlier.
                    if filtered.is_empty() && !self.available_models.is_empty() {
                        return None;
                    }
                    if !filtered.is_empty() {
                        self.choose_model(filtered[pos]);
                    } else if !self.model_search.trim().is_empty() {
                        // Not listed, or the server did not answer: what is typed is the id.
                        self.profile.model = self.model_search.trim().to_string();
                    }
                    // A model is the one thing the app cannot run without. The
                    // step used to advance with an empty id, save a provider
                    // with no model and mark setup complete, and every later
                    // launch died in `prepare_backend` with no way back into
                    // the wizard except `--setup`.
                    if self.profile.model.trim().is_empty() {
                        self.connection_status = Some(crate::i18n::tr(
                            "A model is needed: start the server, or type the model id",
                        ).to_string());
                        return None;
                    }
                    if self.provider_only {
                        return self.finish();
                    }
                    self.step = 3; // Move to Permissions
                    return None;
                }
                KeyCode::Up if !filtered.is_empty() => {
                    self.choose_model(filtered[if pos == 0 { filtered.len() - 1 } else { pos - 1 }]);
                }
                KeyCode::Down if !filtered.is_empty() => self.choose_model(filtered[(pos + 1) % filtered.len()]),
                KeyCode::PageUp if !filtered.is_empty() => self.choose_model(filtered[pos.saturating_sub(10)]),
                KeyCode::PageDown if !filtered.is_empty() => self.choose_model(filtered[(pos + 10).min(filtered.len() - 1)]),
                KeyCode::Backspace | KeyCode::Char(_) => {
                    match code {
                        KeyCode::Char(c) if !mods.contains(KeyModifiers::CONTROL) && !mods.contains(KeyModifiers::ALT) => {
                            self.model_search.push(c)
                        }
                        KeyCode::Backspace => {
                            self.model_search.pop();
                        }
                        _ => return None,
                    }
                    let new_filtered = self.filtered_indices();
                    if !new_filtered.is_empty() && !new_filtered.contains(&self.model_idx) {
                        self.choose_model(new_filtered[0]);
                    }
                }
                KeyCode::Left => self.step = if self.needs_key_step() { 1 } else { 0 },
                _ => {}
            }
            return None;
        }

        // Step 4: a sampling preset and launch. The numbers behind a preset are for
        // those who look for them, in Settings → Reasoning → Sampling (advanced).
        if self.step == 4 {
            match code {
                KeyCode::Esc => self.step = 3,
                KeyCode::Enter => return self.finish(),
                KeyCode::Char(' ') if self.startup && !self.is_cloud_backend() => self.probe_tools = !self.probe_tools,
                KeyCode::Left | KeyCode::Right => {
                    self.sampling.selected_index = 0;
                    let _ = self.sampling.handle_key(code, mods);
                }
                _ => {}
            }
            return None;
        }

        // Step 0 (presets) and step 3 (behaviour).
        match code {
            KeyCode::Enter => {
                match self.step {
                    0 => self.leave_provider_step(),
                    3 => self.step = 4,
                    _ => {}
                }
                None
            }
            KeyCode::Left | KeyCode::Up | KeyCode::Char('k') | KeyCode::Char('h') => {
                self.prev_option();
                None
            }
            KeyCode::Right | KeyCode::Down | KeyCode::Char('j') | KeyCode::Char('l') => {
                self.next_option();
                None
            }
            // The cloud providers are past the ten with a key of their own.
            KeyCode::Home if self.step == 0 => {
                self.select_row(0);
                None
            }
            KeyCode::End if self.step == 0 => {
                self.select_row(Self::custom_idx());
                None
            }
            KeyCode::PageUp if self.step == 0 => {
                self.select_row(self.preset_idx.saturating_sub(8));
                None
            }
            KeyCode::PageDown if self.step == 0 => {
                self.select_row((self.preset_idx + 8).min(Self::custom_idx()));
                None
            }
            KeyCode::Char(c) => {
                self.pick_key(c);
                None
            }
            _ => None,
        }
    }

    fn next_option(&mut self) {
        match self.step {
            0 => self.select_row((self.preset_idx + 1) % (Self::custom_idx() + 1)),
            3 => self.config.permission_mode = self.config.permission_mode.next(),
            _ => {}
        }
    }

    fn prev_option(&mut self) {
        match self.step {
            0 => self.select_row((self.preset_idx + Self::custom_idx()) % (Self::custom_idx() + 1)),
            3 => self.config.permission_mode = self.config.permission_mode.prev(),
            _ => {}
        }
    }

    fn pick_key(&mut self, key: char) {
        if self.step == 0 {
            if let Some(row) = (0..=Self::custom_idx()).find(|&i| Self::row_key(i) == Some(key.to_ascii_lowercase())) {
                self.select_row(row);
            }
        } else if self.step == 3 {
            match key {
                '1' => self.config.permission_mode = PermissionMode::Planning,
                '2' => self.config.permission_mode = PermissionMode::Manual,
                '3' => self.config.permission_mode = PermissionMode::AcceptEdits,
                '4' => self.config.permission_mode = PermissionMode::Bypass,
                _ => {}
            }
        }
    }

    /// A row stands for a provider already saved for that server.
    fn is_saved(&self, profile: &ProviderProfile) -> bool {
        self.config.providers.iter().any(|p| p.same_server(profile))
    }

    pub fn render(&self, width: usize) -> Vec<String> {
        self.render_in(width, usize::MAX)
    }

    /// Within `height` rows where it can be: the server and model lists give
    /// up rows first, so the hints, the border and the selected row stay.
    pub fn render_in(&self, width: usize, height: usize) -> Vec<String> {
        let model_page = if self.discovered_models.is_empty() { 10 } else { 5 };
        let lines = self.render_page(width, PRESET_WINDOW, model_page);
        // paint_page leaves the last row for the cursor.
        let room = height.saturating_sub(1);
        if lines.len() <= room {
            return lines;
        }
        // Shrunk a row at a time: a shorter window adds its "more" rows.
        let (mut presets, mut models) = (PRESET_WINDOW, model_page);
        let mut lines = lines;
        while lines.len() > room && (presets > 1 || models > 1) {
            presets = presets.saturating_sub(1).max(1);
            models = models.saturating_sub(1).max(1);
            lines = self.render_page(width, presets, models);
        }
        // Both windows are at their floor of one and the page still does not
        // fit: one more preset on the list pushed the floor itself past the
        // terminal. The blank separators give their rows up next. The hints,
        // the border and the selected row were never on the table.
        let blank = |row: &str| crate::strip_ansi(row).chars().all(|c| c.is_whitespace() || c == '│');
        while lines.len() > room {
            let Some(at) = lines.iter().rposition(|row| blank(row)) else { break };
            lines.remove(at);
        }
        // On a split terminal prefer the selection, the live input and
        // permission text over the general introduction. Leave the title,
        // navigation hints and border in place.
        while lines.len() > room && lines.len() > 5 {
            let end = lines.len() - 2;
            let remove = (2..end).find(|&idx| {
                let row = &lines[idx];
                !row.contains('›') && !row.contains('▸') && !row.contains("\x1b[7m")
                    && (self.step != 3 || idx < self.permission_rows_start(&lines))
            });
            if let Some(at) = remove {
                lines.remove(at);
            } else {
                break;
            }
        }
        lines
    }

    fn permission_rows_start(&self, rows: &[String]) -> usize {
        rows.iter().position(|row| row.contains(crate::i18n::tr("1. Planning"))).unwrap_or(rows.len())
    }

    fn render_page(&self, width: usize, preset_window: usize, model_page: usize) -> Vec<String> {
        let mut lines = Vec::new();
        let panel = crate::panel::Panel::new(width, 96);
        let inner_w = panel.inner + 2;

        let what = if self.provider_only { crate::i18n::tr("Add a provider") } else { crate::i18n::tr("FlashAgent setup") };
        let step = crate::i18n::tr("step {n} of {total}").replace("{n}", &self.step_number(self.step).to_string()).replace("{total}", &self.total_steps().to_string());
        let language = if self.startup && self.step == 0 {
            let other = match crate::i18n::current() {
                crate::i18n::Lang::Russian => crate::i18n::Lang::English,
                crate::i18n::Lang::English => crate::i18n::Lang::Russian,
            };
            format!("   F2 {}", other.label())
        } else {
            String::new()
        };
        let full = format!("{what} · {step}{language}");
        let title = if crate::visible_width(&full) <= panel.inner.saturating_sub(3) {
            full
        } else {
            format!("{step}{language}")
        };
        lines.push(panel.top(&title).1);
        let pad_row = |content: &str| panel.row(content).1;
        let heading = |step: usize, text: &str| format!("\x1b[1;38;2;232;227;218m{} {}: {text}\x1b[0m", crate::i18n::tr("Step"), self.step_number(step));
        // A sentence goes on to the next row rather than lose its end.
        let prose = |lines: &mut Vec<String>, indent: &str, color: &str, text: &str| {
            for row in crate::wrap_styled(text, inner_w.saturating_sub(2 + indent.len())) {
                lines.push(pad_row(&format!("{indent}{color}{row}\x1b[0m")));
            }
        };

        match self.step {
            0 => {
                lines.push(pad_row(&heading(0, crate::i18n::tr("Choose your model server"))));
                prose(&mut lines, "", "\x1b[38;2;160;155;145m", crate::i18n::tr("Where does your model run? A local server needs no key."));
                lines.push(pad_row(""));

                let presets = BackendPreset::all();
                let rows = presets.len() + 1;
                let start = (self.preset_idx + 1).saturating_sub(preset_window).min(rows.saturating_sub(preset_window + 1));
                let end = (start + preset_window).min(presets.len());
                if start > 0 {
                    lines.push(pad_row(&format!("  \x1b[38;2;135;130;125m{}\x1b[0m", crate::i18n::tr_fill("▲ {n} more above", &[("n", &start.to_string())]))));
                }
                // Names in one column when the window has room for the longest; the
                // address gives way, from its middle, to the "saved" mark.
                let longest = presets.iter().map(|p| p.name.chars().count()).max().unwrap_or(12);
                let name_w = if inner_w >= 60 { longest } else { 12 };
                for (i, p) in presets.iter().enumerate().take(end).skip(start) {
                    let is_sel = i == self.preset_idx;
                    let ptr = if is_sel { "\x1b[1;38;2;225;175;95m›\x1b[0m" } else { " " };
                    let key = Self::row_key(i).map_or_else(|| "  ".to_string(), |k| format!("{k}."));
                    let is_saved = self.is_saved(&ProviderProfile::from_preset(p));
                    let saved = if is_saved { format!("  \x1b[38;2;135;130;125m{}\x1b[0m", crate::i18n::tr("saved")) } else { String::new() };
                    let url_room = inner_w
                        .saturating_sub(2 + 5 + name_w.max(p.name.chars().count()) + 1 + crate::visible_width(&saved))
                        .max(12);
                    let url = crate::truncate_middle(p.url, url_room);
                    let row = if is_sel {
                        format!("{ptr} \x1b[1;38;2;232;227;218m{key} {:<name_w$}\x1b[0m \x1b[38;2;225;175;95m{url}\x1b[0m{saved}", p.name)
                    } else {
                        format!("{ptr} \x1b[38;2;160;155;145m{key} {:<name_w$}\x1b[0m \x1b[38;2;135;130;125m{url}\x1b[0m{saved}", p.name)
                    };
                    lines.push(pad_row(&row));
                }
                if end < presets.len() {
                    lines.push(pad_row(&format!("  \x1b[38;2;135;130;125m{}\x1b[0m", crate::i18n::tr_fill("▼ {n} more below", &[("n", &(presets.len() - end).to_string())]))));
                }

                // Custom backend, with an editable field and a dim placeholder.
                let is_custom_sel = self.is_custom();
                let ptr = if is_custom_sel { "\x1b[1;38;2;225;175;95m›\x1b[0m" } else { " " };
                let placeholder_color = "\x1b[38;2;68;65;62m";
                let placeholder_text = crate::i18n::tr("type its URL");
                let custom_row = if self.custom_url.is_empty() {
                    if is_custom_sel {
                        format!("{ptr} \x1b[1;38;2;232;227;218mc. {:<name_w$}\x1b[0m \x1b[7m \x1b[27m{placeholder_color}{placeholder_text}\x1b[0m", crate::i18n::tr("Custom"))
                    } else {
                        format!("{ptr} \x1b[38;2;160;155;145mc. {:<name_w$}\x1b[0m {placeholder_color}{placeholder_text}\x1b[0m", crate::i18n::tr("Custom"))
                    }
                } else if is_custom_sel {
                    let name = crate::i18n::tr("Custom");
                    let field = if panel.inner < 56 {
                        format!("{ptr} c. {name}  ")
                    } else {
                        format!("{ptr} \x1b[1;38;2;232;227;218mc. {name:<name_w$}\x1b[0m ")
                    };
                    let room = panel.inner.saturating_sub(crate::visible_width(&field));
                    let address = crate::panel::input_view(&self.custom_url, self.custom_cursor, room);
                    format!("{field}\x1b[1;38;2;225;175;95m{address}\x1b[0m")
                } else {
                    format!("{ptr} \x1b[38;2;160;155;145mc. {:<name_w$}\x1b[0m \x1b[38;2;135;130;125m{}\x1b[0m", crate::i18n::tr("Custom"), self.custom_url)
                };
                lines.push(pad_row(&custom_row));
                lines.push(pad_row(""));
                // What the chosen row is, and how it will be spoken to.
                let about = match self.preset() {
                    // The protocol the preset speaks now: Tab rewires it.
                    Some(p) => format!("{} \u{b7} {}", crate::i18n::tr(p.description), self.profile.protocol.label()),
                    None if self.custom_url.is_empty() => crate::i18n::tr("Any server's address, e.g. http://localhost:8080/v1").to_string(),
                    None => crate::i18n::tr("Spoken to as {protocol} \u{b7} Tab changes it").replace("{protocol}", self.profile.protocol.label()),
                };
                for row in crate::wrap_styled(&format!("\x1b[38;2;135;130;125m{about}\x1b[0m"), inner_w.saturating_sub(6).max(1)) {
                    lines.push(pad_row(&format!("  {row}")));
                }

                if let Some(ref st) = self.connection_status {
                    lines.push(pad_row(""));
                    lines.push(pad_row(&format!("{} {st}", crate::i18n::tr("Status:"))));
                }
            }
            1 => {
                lines.push(pad_row(&heading(1, crate::i18n::tr("API key"))));
                let env_key = self.env_key();
                if let Some(var) = env_key {
                    lines.push(pad_row(&format!("\x1b[38;2;145;205;140m{}\x1b[0m", crate::i18n::tr_fill("Found {var} in your environment.", &[("var", var)]))));
                    lines.push(pad_row(""));
                    prose(&mut lines, "  ", "\x1b[38;2;160;155;145m", crate::i18n::tr("Press Enter to use it, or paste a key to save one for this provider."));
                } else if self.key_required() {
                    lines.push(pad_row(&format!("\x1b[38;2;225;175;95m{}\x1b[0m", crate::i18n::tr("This provider needs an API key."))));
                    lines.push(pad_row(""));
                    lines.push(pad_row(&format!("  \x1b[38;2;160;155;145m{}\x1b[0m", crate::i18n::tr("How to get your API key:"))));
                    if self.profile.url.contains("openrouter.ai") {
                        lines.push(pad_row(&format!("    {} \x1b[1;38;2;145;205;140mhttps://openrouter.ai/keys\x1b[0m {}", crate::i18n::tr("1. Open"), crate::i18n::tr("in your browser"))));
                        lines.push(pad_row(&format!("    {} ({}: \x1b[38;2;160;155;145msk-or-v1-...\x1b[0m)", crate::i18n::tr("2. Create a key and copy it"), crate::i18n::tr("format"))));
                        lines.push(pad_row(crate::i18n::tr("3. Paste or type your key below:")));
                    } else {
                        lines.push(pad_row(crate::i18n::tr("1. Open your provider account / API dashboard")));
                        lines.push(pad_row(crate::i18n::tr("2. Copy your Secret / Bearer API token")));
                        lines.push(pad_row(&format!("    {}", crate::i18n::tr("3. Paste or type your key below:"))));
                    }
                    if let Some(var) = self.profile.key_env().first() {
                        lines.push(pad_row(&format!("  \x1b[38;2;135;130;125m{}\x1b[0m", crate::i18n::tr("Or set {var}: FlashAgent reads it when no key is saved.").replace("{var}", var))));
                    }
                } else if self.is_cloud_backend() {
                    lines.push(pad_row(&format!("\x1b[38;2;225;175;95m{}\x1b[0m", crate::i18n::tr("A server on the internet usually wants a key."))));
                    lines.push(pad_row(""));
                    prose(&mut lines, "  ", "\x1b[38;2;160;155;145m", crate::i18n::tr("Paste it below, or press Enter if this one takes none."));
                } else {
                    lines.push(pad_row(&format!("\x1b[38;2;145;205;140m{}\x1b[0m", crate::i18n::tr("A server on your network usually needs no key."))));
                    lines.push(pad_row(""));
                    prose(&mut lines, "  ", "\x1b[38;2;160;155;145m", crate::i18n::tr("If your server uses Bearer auth, enter it below."));
                    prose(&mut lines, "  ", "\x1b[38;2;135;130;125m", crate::i18n::tr("Otherwise, leave empty and press Enter to continue."));
                }
                lines.push(pad_row(""));

                let placeholder_color = "\x1b[38;2;68;65;62m";
                let key_display = if self.api_key_input.is_empty() {
                    let placeholder = if env_key.is_some() {
                        crate::i18n::tr("Enter uses the environment's key")
                    } else if self.key_required() {
                        crate::i18n::tr("Paste API key here")
                    } else {
                        crate::i18n::tr("Enter API key here (Enter to skip)")
                    };
                    format!("\x1b[7m \x1b[27m{placeholder_color}{placeholder}\x1b[0m")
                } else {
                    // The length shows that a paste landed, and whether it landed twice.
                    let masked = mask_api_key(&self.api_key_input);
                    let count = crate::text::plural(self.api_key_input.chars().count(), "character", "characters");
                    format!("\x1b[1;38;2;225;175;95m{masked}\x1b[7m \x1b[27m\x1b[0m \x1b[38;2;135;130;125m({count})\x1b[0m")
                };
                lines.push(pad_row(&format!("  \x1b[1;38;2;232;227;218m{}\x1b[0m {key_display}", crate::i18n::tr("API Key:"))));

                if let Some(ref st) = self.connection_status {
                    lines.push(pad_row(""));
                    lines.push(pad_row(&format!("  \x1b[38;2;225;110;110m{st}\x1b[0m")));
                }
            }
            2 => {
                let filtered = self.filtered_indices();
                let total_models = self.available_models.len();
                let total_matches = filtered.len();

                lines.push(pad_row(&heading(2, crate::i18n::tr("Choose the model"))));
                let count_info = if self.model_search.is_empty() && self.is_lm_studio() && self.discovered_models.iter().any(|m| m.is_loaded) {
                    crate::i18n::tr("({total_models} loaded in LM Studio)").replace("{total_models}", &total_models.to_string())
                } else if self.model_search.is_empty() {
                    crate::i18n::tr("({total_models} on the server)").replace("{total_models}", &total_models.to_string())
                } else {
                    format!("({total_matches}/{total_models} · {} \"{}\")", crate::i18n::tr("filter:"), self.model_search)
                };
                lines.push(pad_row(&format!(
                    "\x1b[38;2;160;155;145m{} \x1b[38;2;160;155;145m{count_info}\x1b[0m:\x1b[0m",
                    crate::i18n::tr("Choose model")
                )));
                lines.push(pad_row(""));

                if self.available_models.is_empty() {
                    // Said plainly: a missing server is the usual first-run problem.
                    let url = self.profile.url.trim_end_matches('/');
                    let (said, next) = match self.connection_status.as_deref() {
                        Some(status) if self.connecting => (status.to_string(), String::new()),
                        Some(_) if self.discovered_kind.is_none() && self.is_cloud_backend() => (
                            crate::i18n::tr("Could not get the model list from {url}.").replace("{url}", url),
                            crate::i18n::tr("Esc tries again. Or type a model id and press Enter, or Enter alone to pick one later with F3.").to_string(),
                        ),
                        Some(_) if self.discovered_kind.is_none() => (
                            crate::i18n::tr("No server answered at {url}.").replace("{url}", url),
                            crate::i18n::tr("Start it and press Esc to try again, or Enter to go on and pick a model later with F3.").to_string(),
                        ),
                        _ => (
                            crate::i18n::tr("{url} lists no models.").replace("{url}", url),
                            crate::i18n::tr("Load one in your server and press Esc to look again, or Enter to go on.").to_string(),
                        ),
                    };
                    lines.push(pad_row(&format!("  \x1b[38;2;225;175;95m{said}\x1b[0m")));
                    for row in crate::wrap_styled(&next, inner_w.saturating_sub(6)) {
                        lines.push(pad_row(&format!("  \x1b[38;2;160;155;145m{row}\x1b[0m")));
                    }
                    if !self.model_search.trim().is_empty() {
                        lines.push(pad_row(""));
                        lines.push(pad_row(&format!("  \x1b[38;2;160;155;145m{}\x1b[0m \x1b[1;38;2;232;227;218m{}\x1b[0m", crate::i18n::tr("Model id:"), self.model_search.trim())));
                    }
                } else if filtered.is_empty() {
                    lines.push(pad_row(&format!("  \x1b[38;2;135;130;125m{}\x1b[0m", crate::i18n::tr("(No models matching search filter)"))));
                } else {
                    let cur_pos = filtered.iter().position(|&idx| idx == self.model_idx).unwrap_or(0);
                    let has_metadata = !self.discovered_models.is_empty();
                    let page_size = if has_metadata { model_page.min(5) } else { model_page };
                    let start = if cur_pos < page_size { 0 } else { (cur_pos + 1).saturating_sub(page_size) };
                    let end = (start + page_size).min(total_matches);

                    if start > 0 {
                        lines.push(pad_row(&format!("  \x1b[38;2;135;130;125m{}\x1b[0m", crate::i18n::tr_fill("▲ {n} more above", &[("n", &start.to_string())]))));
                    }

                    for &orig_idx in &filtered[start..end] {
                        let m_raw = &self.available_models[orig_idx];
                        let max_m_len = inner_w.saturating_sub(6);
                        let m = crate::truncate_middle(m_raw, max_m_len);
                        let is_sel = orig_idx == self.model_idx;
                        let ptr = if is_sel { "\x1b[1;38;2;225;175;95m›\x1b[0m" } else { " " };
                        let styled = if is_sel {
                            format!("{ptr} \x1b[1;38;2;232;227;218m{m}\x1b[0m")
                        } else {
                            format!("{ptr} \x1b[38;2;160;155;145m{m}\x1b[0m")
                        };
                        lines.push(pad_row(&styled));

                        if let Some(dm) = self.discovered_models.iter().find(|d| d.id == *m_raw) {
                            // The name the server gave the model comes first:
                            // it is what the server calls the model, and the
                            // list of models is where the owner sees it.
                            let summary = crate::providers::model_detail(dm);
                            let load_tag = if dm.is_loaded {
                                format!("\x1b[1;38;2;145;205;140m{}\x1b[0m", crate::i18n::tr("● loaded"))
                            } else {
                                format!("\x1b[38;2;135;130;125m{}\x1b[0m", crate::i18n::tr("○ available"))
                            };
                            let meta_line = format!("    {load_tag} \x1b[38;2;135;130;125m·\x1b[0m \x1b[38;2;165;175;190m{summary}\x1b[0m");
                            lines.push(pad_row(&meta_line));
                        }
                    }

                    if end < total_matches {
                        lines.push(pad_row(&format!("  \x1b[38;2;135;130;125m{}\x1b[0m", crate::i18n::tr_fill("▼ {n} more below", &[("n", &(total_matches - end).to_string())]))));
                    }
                }
            }
            3 => {
                lines.push(pad_row(&heading(3, crate::i18n::tr("Permissions"))));
                prose(&mut lines, "", "\x1b[38;2;160;155;145m", crate::i18n::tr("What may the agent do without asking? Shift+Tab changes it any time."));
                lines.push(pad_row(""));
                let modes = [
                    (PermissionMode::Planning, crate::i18n::tr("1. Planning"), crate::i18n::tr("only reads and plans; changes nothing")),
                    (PermissionMode::Manual, crate::i18n::tr("2. Manual"), crate::i18n::tr("asks before every edit and command")),
                    (PermissionMode::AcceptEdits, crate::i18n::tr("3. Accept Edits"), crate::i18n::tr("edits files, asks before commands (default)")),
                    (PermissionMode::Bypass, crate::i18n::tr("4. Accept All"), crate::i18n::tr("edits and runs commands without asking")),
                ];
                let stacked = modes.iter().any(|(_, label, desc)| crate::visible_width(label).max(16) + 3 + crate::visible_width(desc) > panel.inner);
                let mut selected_help = "";
                for (m, label, desc) in modes {
                    let is_sel = self.config.permission_mode == m;
                    if is_sel { selected_help = desc; }
                    let desc = if stacked { "" } else { desc };
                    let ptr = if is_sel { "\x1b[1;38;2;225;175;95m›\x1b[0m" } else { " " };
                    let styled = if is_sel {
                        format!("{ptr} \x1b[1;38;2;232;227;218m{:<16}\x1b[0m \x1b[38;2;225;175;95m{desc}\x1b[0m", label)
                    } else {
                        format!("{ptr} \x1b[38;2;160;155;145m{:<16}\x1b[0m \x1b[38;2;135;130;125m{desc}\x1b[0m", label)
                    };
                    lines.push(pad_row(&styled));
                }
                if stacked {
                    prose(&mut lines, "  ", "\x1b[38;2;225;175;95m", selected_help);
                }
            }
            4 => {
                lines.push(pad_row(&heading(4, crate::i18n::tr("Sampling and launch"))));
                prose(&mut lines, "", "\x1b[38;2;160;155;145m", crate::i18n::tr("How the model samples. The preset suits most models; its numbers are in /sampling."));
                lines.push(pad_row(""));

                let preset_val = format!("[ {} ]", self.sampling.preset.label());
                lines.push(pad_row(&format!(
                    "\x1b[1;38;2;225;175;95m\u{25b8}\x1b[0m \x1b[1;38;2;232;227;218m{:<10}\x1b[0m \x1b[1;38;2;225;175;95m{}\x1b[0m",
                    crate::i18n::tr("Preset"),
                    preset_val
                )));

                lines.push(pad_row(""));
                if self.startup && !self.is_cloud_backend() {
                    let enabled = crate::i18n::tr(if self.probe_tools { "On" } else { "Off" });
                    lines.push(pad_row(&format!("  {} \x1b[38;2;138;180;248m{enabled}\x1b[0m · {}", crate::i18n::tr("Quick tool check"), crate::i18n::tr("Space to toggle"))));
                }
                lines.push(pad_row(&format!(" \x1b[1;38;2;145;205;140mEnter  {}\x1b[0m", crate::i18n::tr("Save and launch"))));
            }
            _ => {}
        }

        lines.push(pad_row(""));
        let hint_w = inner_w.saturating_sub(2);
        let model_enter = if self.provider_only { "save" } else { "choose" };
        let hints: Vec<(&str, &str)> = match self.step {
            0 if self.is_custom() => vec![(crate::i18n::tr("type"), "the URL"), ("Tab", "protocol"), ("\u{2191}/\u{2193}", "presets"), ("Enter", "next"), ("Esc", if self.provider_only { "clear or close" } else { "clear or quit" })],
            0 => vec![("\u{2191}/\u{2193}", "move"), ("0-9 c", "pick"), ("Tab", "protocol"), ("Enter", "next"), ("Esc", if self.provider_only { "close" } else { "quit" })],
            1 if self.key_required() => vec![(crate::i18n::tr("paste"), "the key"), ("Enter", "check it"), ("Esc", "clear or back")],
            1 => vec![("Enter", "skip"), ("Esc", "back")],
            2 => vec![("\u{2191}/\u{2193}", "move"), (crate::i18n::tr("type"), "to filter"), ("Enter", model_enter), ("Esc", "clear or back")],
            3 => vec![("\u{2191}/\u{2193}", "move"), ("1-4", "pick"), ("Enter", "next"), ("Esc", "back")],
            4 => vec![("\u{2190}/\u{2192}", "preset"), ("Enter", "launch"), ("Esc", "back")],
            _ => Vec::new(),
        };
        let hints = if hint_w < 59 {
            match self.step {
                0 => vec![("Enter", "next"), ("Tab", "protocol"), ("Esc", if self.provider_only { "close" } else { "quit" })],
                1 if self.key_required() => vec![("Enter", "check it"), ("Esc", "back")],
                2 => vec![("Enter", model_enter), ("↑/↓", "move"), ("Esc", "back")],
                3 => vec![("Enter", "next"), ("↑/↓", "move"), ("Esc", "back")],
                _ => hints,
            }
        } else {
            hints
        };
        if !hints.is_empty() {
            lines.push(pad_row(&crate::key_hints(&hints, hint_w)));
        }

        lines.push(panel.bottom().1);
        lines
    }
}

fn paint_wizard(painter: &mut crate::screen::Screen, wizard: &SetupWizard) {
    let (width, height) = crossterm::terminal::size().unwrap_or((80, 24));
    let mut rows = wizard.render_in(width as usize, height as usize);
    let pad = (height as usize).saturating_sub(rows.len()) / 2;
    rows.splice(..0, std::iter::repeat_n(String::new(), pad));
    crate::screen::paint_page(painter, &rows, false);
}

/// Discovery with the provider as set up so far: its address, protocol and
/// key, typed or from the environment.
async fn probe_server(wizard: &mut SetupWizard) {
    let backend = flashagent_llm::Client::new(wizard.profile.endpoint(), "");
    if let Some(disc) = backend.discover_server().await {
        wizard.apply_discovered_models(disc);
    } else {
        wizard.available_models.clear();
        wizard.discovered_models.clear();
        wizard.connection_status = Some(crate::i18n::tr("No server answered").to_string());
    }
}

/// On arriving at the model step from before it: the server is asked with
/// what the steps before gave.
async fn after_key(wizard: &mut SetupWizard, prev_step: usize, painter: &mut crate::screen::Screen) {
    if prev_step < 2 && wizard.step == 2 {
        wizard.available_models.clear();
        wizard.discovered_models.clear();
        wizard.discovered_kind = None;
        wizard.connecting = true;
        wizard.connection_status = Some(crate::i18n::tr("Connecting to {url}\u{2026}").replace("{url}", wizard.profile.url.trim_end_matches('/')));
        paint_wizard(painter, wizard);
        probe_server(wizard).await;
        wizard.connecting = false;
    }
}

/// Inside the running app: reads keys from the event channel, so it does not
/// compete with the main reader for stdin. Everything else on `rx` (turn
/// events, discovery, recap) goes into `deferred` in order; dropping it left a
/// turn that finished meanwhile running forever. `adding` asks only for a
/// provider, beside the saved ones.
pub async fn run_wizard_channel(
    config: &mut AppConfig,
    adding: bool,
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<crate::UiEvent>,
    deferred: &mut Vec<crate::UiEvent>,
) -> anyhow::Result<bool> {
    use crossterm::{cursor, execute};

    // Already on the alternate screen: entering and leaving again would drop the
    // app onto the main screen.
    let mut stdout = std::io::stdout();
    let _ = execute!(stdout, cursor::Hide);

    let mut wizard = if adding { SetupWizard::adding(config.clone()) } else { SetupWizard::new(config.clone()) };
    let mut painter = crate::screen::Screen::new();
    let completed = loop {
        paint_wizard(&mut painter, &wizard);

        tokio::select! {
            Some(ev) = rx.recv() => {
                match ev {
                    crate::UiEvent::Key(code, mods) => {
                        let prev_step = wizard.step;
                        if let Some(finished) = wizard.handle_key(code, mods) {
                            break finished;
                        }
                        after_key(&mut wizard, prev_step, &mut painter).await;
                    }
                    crate::UiEvent::Paste(text) => {
                        wizard.handle_paste(&text);
                    }
                    crate::UiEvent::Resize(_, _) | crate::UiEvent::Mouse(_) => {}
                    other => deferred.push(other),
                }
            }
        }
    };

    if completed {
        *config = wizard.config;
    }

    // The app repaints every row over what is left; raw mode stays on, run_app
    // is still active.
    let _ = execute!(stdout, cursor::Show);
    Ok(completed)
}

/// For the standalone startup flow.
pub async fn run_wizard(config: &mut AppConfig) -> anyhow::Result<bool> {
    Ok(run_startup_wizard(config).await?.is_some())
}

/// None cancels. A successful result carries the one-time local probe choice.
pub async fn run_startup_wizard(config: &mut AppConfig) -> anyhow::Result<Option<bool>> {
    use crossterm::{
        cursor,
        execute,
        terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
    };

    enable_raw_mode()?;
    let mut stdout = std::io::stdout();
    let _ = execute!(stdout, EnterAlternateScreen, crossterm::event::EnableBracketedPaste, cursor::Hide);
    struct RestoreTerminal;
    impl Drop for RestoreTerminal {
        fn drop(&mut self) {
            let _ = execute!(std::io::stdout(), cursor::Show, crossterm::event::DisableBracketedPaste, LeaveAlternateScreen);
            let _ = disable_raw_mode();
        }
    }
    let _restore = RestoreTerminal;

    let mut wizard = SetupWizard::new(config.clone());
    wizard.startup = true;
    // No network activity until the user has chosen a server and a key.
    let mut painter = crate::screen::Screen::new();
    let completed = loop {
        paint_wizard(&mut painter, &wizard);

        if crossterm::event::poll(std::time::Duration::from_millis(50))? {
            match crossterm::event::read()? {
                Event::Key(key) if key.kind != KeyEventKind::Release => {
                    let prev_step = wizard.step;
                    if let Some(finished) = wizard.handle_key(key.code, key.modifiers) {
                        break finished;
                    }
                    after_key(&mut wizard, prev_step, &mut painter).await;
                }
                Event::Paste(text) => {
                    wizard.handle_paste(&text);
                }
                _ => {}
            }
        }
    };

    if completed {
        let probe = wizard.probe_tools && !wizard.is_cloud_backend();
        *config = wizard.config;
        Ok(Some(probe))
    } else {
        crate::i18n::set(crate::i18n::Lang::from_code(&config.interface_language));
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_provider(url: &str) -> AppConfig {
        let mut cfg = AppConfig::default();
        cfg.save_provider(ProviderProfile::from_url(url));
        cfg
    }

    fn preset_row(name: &str) -> usize {
        BackendPreset::all().iter().position(|p| p.name == name).unwrap()
    }

    #[test]
    fn test_wizard_steps_and_navigation() {
        let cfg = AppConfig::default();
        let mut wizard = SetupWizard::new(cfg);
        assert_eq!(wizard.step, 0);

        wizard.next_option();
        assert_eq!(wizard.preset_idx, 1);

        // Ollama runs on this computer: no key to ask for.
        wizard.handle_key(KeyCode::Enter, KeyModifiers::empty());
        assert_eq!(wizard.step, 2);
        assert!(wizard.render(80).join("\n").contains("Step 2: Choose the model"));
        assert_eq!(wizard.total_steps(), 4);

        // The step does not go on without a model: see
        // `a_machine_without_a_model_cannot_finish_setup`. A listed one is
        // picked here, as it is on a working machine.
        wizard.available_models = vec!["qwen3.8".into()];
        wizard.handle_key(KeyCode::Enter, KeyModifiers::empty());
        assert_eq!(wizard.step, 3);
        assert_eq!(wizard.config.permission_mode, PermissionMode::AcceptEdits);
        wizard.pick_key('1');
        assert_eq!(wizard.config.permission_mode, PermissionMode::Planning);
        wizard.pick_key('3');
        assert_eq!(wizard.config.permission_mode, PermissionMode::AcceptEdits);

        wizard.handle_key(KeyCode::Enter, KeyModifiers::empty());
        assert_eq!(wizard.step, 4);

        wizard.handle_key(KeyCode::Esc, KeyModifiers::empty());
        assert_eq!(wizard.step, 3);

        wizard.handle_key(KeyCode::Esc, KeyModifiers::empty());
        assert_eq!(wizard.step, 2);

        wizard.handle_key(KeyCode::Esc, KeyModifiers::empty());
        assert_eq!(wizard.step, 0, "back past the key step it never showed");

        // On step 0, Esc exits.
        let res = wizard.handle_key(KeyCode::Esc, KeyModifiers::empty());
        assert_eq!(res, Some(false));
    }

    #[test]
    fn the_wizard_fits_a_short_terminal_and_keeps_its_selection() {
        let mut wizard = SetupWizard::new(AppConfig::default());
        for _ in 0..12 {
            wizard.next_option();
        }
        let selected = BackendPreset::all()[wizard.preset_idx].name;
        for (w, h) in [(80, 20), (50, 15)] {
            let page = wizard.render_in(w, h);
            assert!(page.len() < h, "{w}x{h}: {} rows", page.len());
            let text = crate::strip_ansi(&page.join("\n"));
            assert!(text.contains("Esc quit") || text.contains("Esc"), "{w}x{h}: the hints fell off:\n{text}");
            assert!(page.last().unwrap().contains('╰'), "{w}x{h}: no bottom border:\n{text}");
            assert!(text.lines().any(|l| l.contains('›') && l.contains(&selected[..selected.len().min(6)])), "{w}x{h}: the selection is off screen:\n{text}");
        }
        // With room, nothing changes.
        assert_eq!(wizard.render_in(100, 200), wizard.render(100));
    }

    #[test]
    fn a_sentence_in_the_wizard_wraps_instead_of_losing_its_end() {
        let mut wizard = SetupWizard::new(AppConfig::default());
        let text = crate::strip_ansi(&wizard.render_in(50, 60).join("\n"));
        assert!(text.contains("needs no key."), "{text}");
        wizard.step = 4;
        let text = crate::strip_ansi(&wizard.render_in(80, 60).join("\n"));
        assert!(text.contains("/sampling."), "{text}");
    }

    #[test]
    fn enter_on_a_filter_that_matches_nothing_picks_nothing() {
        let mut wizard = SetupWizard::new(AppConfig::default());
        wizard.step = 2;
        wizard.available_models = vec!["z-ai/glm-5.3-prime".into(), "qwen/qwen3.8".into()];
        for c in "zzqq".chars() {
            wizard.handle_key(KeyCode::Char(c), KeyModifiers::empty());
        }
        wizard.handle_key(KeyCode::Enter, KeyModifiers::empty());
        assert_eq!(wizard.step, 2, "went on with a model the user never saw: {}", wizard.profile.model);
        // Nothing listed at all: the step stays until a model is named, then
        // goes on.
        wizard.available_models.clear();
        wizard.model_search.clear();
        wizard.handle_key(KeyCode::Enter, KeyModifiers::empty());
        assert_eq!(wizard.step, 2, "went on with no model at all");
        wizard.model_search = "qwen3.8".into();
        wizard.handle_key(KeyCode::Enter, KeyModifiers::empty());
        assert_eq!(wizard.step, 3);
    }

    #[test]
    fn a_model_id_typed_where_the_server_listed_nothing_is_the_model() {
        // OpenRouter's list did not arrive: the id can still be typed.
        let mut wizard = SetupWizard::new(with_provider("https://openrouter.ai/api/v1"));
        wizard.step = 2;
        wizard.connection_status = Some("No server answered".to_string());
        for c in "stealth/space-bunny-alpha".chars() {
            wizard.handle_key(KeyCode::Char(c), KeyModifiers::empty());
        }
        let text = crate::strip_ansi(&wizard.render(100).join("\n"));
        assert!(text.contains("Could not get the model list") && text.contains("Model id: stealth/space-bunny-alpha"), "{text}");
        wizard.handle_key(KeyCode::Enter, KeyModifiers::empty());
        assert_eq!(wizard.step, 3);
        assert_eq!(wizard.profile.model, "stealth/space-bunny-alpha");
    }

    #[test]
    fn adding_a_provider_says_esc_closes_it() {
        let mut wizard = SetupWizard::new(AppConfig::default());
        wizard.provider_only = true;
        let text = crate::strip_ansi(&wizard.render(80).join("\n"));
        assert!(text.contains("Esc close") && !text.contains("Esc quit"), "{text}");
    }

    #[test]
    fn test_wizard_cloud_mandatory_api_key() {
        let mut wizard = SetupWizard::new(with_provider("https://openrouter.ai/api/v1"));
        wizard.step = 1; // On API key step

        assert!(wizard.is_cloud_backend());

        // An empty key must not advance, unless the environment has one.
        wizard.handle_key(KeyCode::Enter, KeyModifiers::empty());
        if wizard.env_key().is_none() {
            assert_eq!(wizard.step, 1);
            assert!(wizard.connection_status.as_ref().unwrap().contains("API key is required"));
        }
        wizard.step = 1;

        for c in "sk-or-v1-abcdef123456".chars() {
            wizard.handle_key(KeyCode::Char(c), KeyModifiers::empty());
        }
        assert_eq!(wizard.api_key_input, "sk-or-v1-abcdef123456");

        let rendered = wizard.render(80).join("\n");
        assert!(rendered.contains("sk-or-••••••••3456"));
        assert!(!rendered.contains("abcdef"), "the key is masked");

        wizard.handle_key(KeyCode::Enter, KeyModifiers::empty());
        assert_eq!(wizard.step, 2);
        assert_eq!(wizard.profile.api_key.as_deref(), Some("sk-or-v1-abcdef123456"));
    }

    #[test]
    fn test_wizard_model_scrolling_and_live_search() {
        let cfg = AppConfig::default();
        let mut wizard = SetupWizard::new(cfg);
        wizard.step = 2;
        wizard.available_models = (0..430)
            .map(|i| format!("provider/model-variant-{i:03}"))
        .collect();

        let rendered = wizard.render(80).join("\n");
        assert!(rendered.contains("430 on the server"));
        assert!(rendered.contains("▼ 420 more below"));

        for c in "variant-04".chars() {
            wizard.handle_key(KeyCode::Char(c), KeyModifiers::empty());
        }
        assert_eq!(wizard.model_search, "variant-04");
        let search_rendered = wizard.render(80).join("\n");
        assert!(search_rendered.contains("filter: \"variant-04\""));

        wizard.handle_key(KeyCode::PageDown, KeyModifiers::empty());

        while !wizard.model_search.is_empty() {
            wizard.handle_key(KeyCode::Backspace, KeyModifiers::empty());
        }
        assert_eq!(wizard.model_search, "");
    }

    #[test]
    fn test_wizard_custom_backend_selection_and_typing() {
        let cfg = AppConfig::default();
        let mut wizard = SetupWizard::new(cfg);

        assert_eq!(wizard.custom_url, "");
        let initial_render = wizard.render(80).join("\n");
        assert!(initial_render.contains("type its URL"));

        wizard.handle_key(KeyCode::Char('c'), KeyModifiers::empty());
        assert!(wizard.is_custom());
        let selected_render = wizard.render(80).join("\n");
        assert!(selected_render.contains("type its URL"));
        assert!(selected_render.contains("Any server's address"));

        // Enter on an empty URL does not advance and shows a warning.
        wizard.handle_key(KeyCode::Enter, KeyModifiers::empty());
        assert_eq!(wizard.step, 0);
        assert!(wizard.connection_status.as_ref().unwrap().contains("Please enter an endpoint URL"));

        wizard.handle_key(KeyCode::Char('h'), KeyModifiers::empty());
        assert_eq!(wizard.custom_url, "h");
        let typed_render = wizard.render(80).join("\n");
        assert!(!typed_render.contains("type its URL"));
        assert!(typed_render.contains("h"));

        for c in "ttp://192.168.1.50:5000/v1".chars() {
            wizard.handle_key(KeyCode::Char(c), KeyModifiers::empty());
        }
        assert_eq!(wizard.custom_url, "http://192.168.1.50:5000/v1");
        assert_eq!(wizard.profile.url, "http://192.168.1.50:5000/v1");

        while !wizard.custom_url.is_empty() {
            wizard.handle_key(KeyCode::Backspace, KeyModifiers::empty());
        }
        assert_eq!(wizard.custom_url, "");
        let emptied_render = wizard.render(80).join("\n");
        assert!(emptied_render.contains("type its URL"));

        for c in "http://192.168.1.50:5000/v1".chars() {
            wizard.handle_key(KeyCode::Char(c), KeyModifiers::empty());
        }
        wizard.handle_key(KeyCode::Enter, KeyModifiers::empty());
        assert_eq!(wizard.step, 1, "an address typed by hand may still want a key");
        assert_eq!(wizard.profile.url, "http://192.168.1.50:5000/v1");
        assert_eq!(wizard.profile.name, "192.168.1.50:5000");
    }

    #[test]
    fn a_typed_address_never_insists_on_a_key() {
        for url in ["http://192.168.1.50:8000/v1", "https://llm.example.org/v1"] {
            let mut wizard = SetupWizard::new(AppConfig::default());
            wizard.handle_key(KeyCode::Char('c'), KeyModifiers::empty());
            wizard.handle_paste(url);
            wizard.handle_key(KeyCode::Enter, KeyModifiers::empty());
            assert_eq!(wizard.step, 1, "{url}");
            wizard.handle_key(KeyCode::Enter, KeyModifiers::empty());
            assert_eq!(wizard.step, 2, "{url}: an empty key was refused");
        }
        let mut wizard = SetupWizard::new(AppConfig::default());
        wizard.handle_key(KeyCode::Char('c'), KeyModifiers::empty());
        wizard.handle_paste("http://192.168.1.50:8000/v1");
        assert!(!wizard.is_cloud_backend(), "plain http is a server on the network");
    }

    #[test]
    fn a_preset_s_protocol_changes_with_tab_and_the_next_preset_starts_fresh() {
        // AgentRouter speaks Anthropic's shape to Claude models as well as
        // OpenAI's, and there is no way to say which from a preset alone.
        let mut wizard = SetupWizard::new(AppConfig::default());
        wizard.select_row(preset_row("AgentRouter"));
        assert_eq!(wizard.profile.protocol, ApiProtocol::OpenAi);
        assert_eq!(wizard.profile.user_agent.as_deref(), Some("opencode/1.0.0"), "the preset presents itself");
        wizard.handle_key(KeyCode::Tab, KeyModifiers::empty());
        assert_eq!(wizard.profile.protocol, ApiProtocol::Anthropic);
        // The shown protocol follows.
        let shown = crate::strip_ansi(&wizard.render(100).join("\n"));
        assert!(shown.contains("Anthropic"), "{shown}");
        // Another preset starts at its own protocol again.
        wizard.select_row(preset_row("Anthropic"));
        assert_eq!(wizard.profile.protocol, ApiProtocol::Anthropic);
        wizard.select_row(preset_row("OpenCode Go"));
        assert_eq!(wizard.profile.protocol, ApiProtocol::OpenAi, "no forced protocol carries over");
    }

    #[test]
    fn a_custom_address_takes_the_protocol_it_implies_and_tab_changes_it() {
        let mut wizard = SetupWizard::new(AppConfig::default());
        wizard.handle_key(KeyCode::Char('c'), KeyModifiers::empty());
        wizard.handle_paste("http://gpu-box:11434");
        assert_eq!(wizard.profile.protocol, ApiProtocol::Ollama, "read from the address");
        assert!(crate::strip_ansi(&wizard.render(100).join("\n")).contains("Spoken to as Ollama \u{b7} Tab changes it"));
        wizard.handle_key(KeyCode::Tab, KeyModifiers::empty());
        assert_eq!(wizard.profile.protocol, ApiProtocol::OpenAi, "Tab goes round to the first");
        wizard.handle_key(KeyCode::Tab, KeyModifiers::empty());
        assert_eq!(wizard.profile.protocol, ApiProtocol::Anthropic);
        wizard.handle_key(KeyCode::Char('/'), KeyModifiers::empty());
        assert_eq!(wizard.profile.protocol, ApiProtocol::Anthropic, "typing keeps the chosen protocol");
        wizard.handle_key(KeyCode::Enter, KeyModifiers::empty());
        assert_eq!(wizard.step, 1);
        assert_eq!(wizard.profile.url, "http://gpu-box:11434");
    }

    #[test]
    fn test_wizard_custom_navigation_and_arrows() {
        let cfg = AppConfig::default();
        let mut wizard = SetupWizard::new(cfg);

        wizard.handle_key(KeyCode::Char('c'), KeyModifiers::empty());
        assert!(wizard.is_custom());

        let presets = BackendPreset::all();
        wizard.handle_key(KeyCode::Up, KeyModifiers::empty());
        assert_eq!(wizard.preset_idx, presets.len() - 1);
        assert_eq!(wizard.profile.url, presets[presets.len() - 1].url);

        wizard.handle_key(KeyCode::Down, KeyModifiers::empty());
        assert!(wizard.is_custom());
    }

    #[test]
    fn every_preset_can_be_reached_and_none_is_mistaken_for_custom() {
        let presets = BackendPreset::all();
        let mut wizard = SetupWizard::new(AppConfig::default());
        // The first ten have a key of their own.
        for (i, preset) in presets.iter().enumerate().take(10) {
            let key = SetupWizard::row_key(i).expect("the first ten have a key");
            wizard.handle_key(KeyCode::Char(key), KeyModifiers::empty());
            assert_eq!(wizard.preset_idx, i, "{}", preset.name);
            assert!(!wizard.is_custom());
            assert_eq!((wizard.profile.url.as_str(), wizard.profile.protocol), (preset.url, preset.protocol));
        }
        // The arrows reach every row, show it, and come back round.
        let mut wizard = SetupWizard::new(AppConfig::default());
        for preset in presets.iter().skip(1) {
            wizard.handle_key(KeyCode::Down, KeyModifiers::empty());
            assert_eq!(wizard.profile.name, preset.name);
            let shown = crate::strip_ansi(&wizard.render(100).join("\n"));
            assert!(shown.contains(preset.url), "{} is selected but not shown:\n{shown}", preset.name);
        }
        wizard.handle_key(KeyCode::Down, KeyModifiers::empty());
        assert!(wizard.is_custom());
        wizard.handle_key(KeyCode::Down, KeyModifiers::empty());
        assert_eq!(wizard.preset_idx, 0);
        // A saved cloud preset opens on its own row.
        let last = presets.len() - 1;
        let saved = with_provider(presets[last].url);
        assert_eq!(SetupWizard::new(saved).preset_idx, last);
        let rendered = SetupWizard::new(AppConfig::default()).render(100).join("\n");
        assert_eq!(rendered.matches("c. Custom").count(), 1, "{rendered}");
        // The tenth row answers to the 0 key, and OpenCode Go, the first
        // cloud preset, answers to 9.
        assert!(rendered.contains("9. OpenCode Go"), "{rendered}");
        assert!(rendered.contains("0. AgentRouter"), "{rendered}");
        assert!(rendered.contains("more below"), "{rendered}");
    }

    #[test]
    fn the_preset_list_fits_a_small_terminal() {
        for row in [0, 9, 14, BackendPreset::all().len()] {
            let mut wizard = SetupWizard::new(AppConfig::default());
            wizard.select_row(row);
            let rows = wizard.render(80);
            assert!(rows.len() < 24, "{} rows and the blank one above them at 80x24 with row {row} chosen", rows.len());
            assert!(rows.iter().all(|r| crate::visible_width(r) <= 80));
        }
    }

    #[test]
    fn a_local_preset_skips_the_key_and_a_cloud_one_notices_its_environment_variable() {
        let mut wizard = SetupWizard::new(AppConfig::default());
        wizard.select_row(preset_row("llama.cpp"));
        assert!(!wizard.needs_key_step());
        wizard.select_row(preset_row("Anthropic"));
        assert!(wizard.needs_key_step());
        assert_eq!(wizard.total_steps(), 5);
        wizard.handle_key(KeyCode::Enter, KeyModifiers::empty());
        assert_eq!(wizard.step, 1);
        let shown = crate::strip_ansi(&wizard.render(100).join("\n"));
        match wizard.env_key() {
            Some(var) => assert!(shown.contains(&format!("Found {var} in your environment.")), "{shown}"),
            None => assert!(shown.contains("Or set ANTHROPIC_API_KEY: FlashAgent reads it when no key is saved."), "{shown}"),
        }
    }

    #[test]
    fn running_again_adds_a_provider_and_keeps_the_saved_ones() {
        let mut cfg = with_provider("http://localhost:1234/v1");
        cfg.active_profile_mut().model = "local-model".into();
        cfg.setup_completed = true;

        let mut wizard = SetupWizard::adding(cfg.clone());
        assert_eq!(wizard.total_steps(), 2, "a local server: server and model");
        wizard.select_row(preset_row("vLLM"));
        wizard.handle_key(KeyCode::Enter, KeyModifiers::empty());
        wizard.available_models = vec!["served-model".into()];
        assert_eq!(wizard.handle_key(KeyCode::Enter, KeyModifiers::empty()), Some(true), "the model step ends it");
        let names: Vec<&str> = wizard.config.providers.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["LM Studio", "vLLM"]);
        assert_eq!(wizard.config.active_profile().name, "vLLM");
        assert_eq!(wizard.config.active_profile().model, "served-model");

        // The same server again updates it instead of adding a twin, and keeps its key.
        let mut again = SetupWizard::adding(wizard.config.clone());
        again.select_row(0);
        assert_eq!(again.profile.model, "local-model", "the saved provider for that row is loaded");
        again.handle_key(KeyCode::Enter, KeyModifiers::empty());
        again.handle_key(KeyCode::Enter, KeyModifiers::empty());
        assert_eq!(again.config.providers.len(), 2);
        assert_eq!(again.config.active_profile().name, "LM Studio");
        assert!(crate::strip_ansi(&SetupWizard::adding(again.config.clone()).render(100).join("\n")).contains("saved"));
    }

    #[test]
    fn a_pasted_key_loses_the_whitespace_it_was_copied_with_and_shows_its_length() {
        let mut wizard = SetupWizard::new(AppConfig::default());
        wizard.step = 1;
        wizard.handle_paste(" sk-or-v1-abc def\r\n");
        assert_eq!(wizard.api_key_input, "sk-or-v1-abcdef");
        let shown = crate::strip_ansi(&wizard.render(100).join("\n"));
        assert!(shown.contains("(15 characters)"), "{shown}");
    }

    #[test]
    fn a_key_that_is_not_ascii_is_masked_without_a_panic() {
        assert_eq!(mask_api_key("ыл-а1а"), "••••••");
        let masked = mask_api_key("sk-abcdeабвгд1234");
        assert!(masked.starts_with("sk-") && masked.ends_with("1234"), "{masked}");
        assert_eq!(mask_api_key("ключ-длинный-ключ"), "ключ••••••••ключ");
    }

    #[test]
    fn test_wizard_custom_auto_prefix_http() {
        let cfg = AppConfig::default();
        let mut wizard = SetupWizard::new(cfg);

        wizard.handle_key(KeyCode::Char('c'), KeyModifiers::empty());

        // Without http://
        for c in "localhost:8000/v1".chars() {
            wizard.handle_key(KeyCode::Char(c), KeyModifiers::empty());
        }

        wizard.handle_key(KeyCode::Enter, KeyModifiers::empty());
        assert_eq!(wizard.step, 1);
        assert_eq!(wizard.profile.url, "http://localhost:8000/v1");
        assert_eq!(wizard.profile.name, "vLLM", "named after the server at that address");
    }

    #[test]
    fn test_wizard_preserves_existing_custom_url() {
        let wizard = SetupWizard::new(with_provider("http://10.0.0.5:1234/v1"));
        assert!(wizard.is_custom());
        assert_eq!(wizard.custom_url, "http://10.0.0.5:1234/v1");
        assert_eq!(wizard.custom_cursor, "http://10.0.0.5:1234/v1".len());
        let rendered = wizard.render(80).join("\n");
        assert!(rendered.contains("http://10.0.0.5:1234/v1"));
        assert!(!rendered.contains("type its URL"));
    }

    #[test]
    fn test_wizard_lm_studio_loaded_models_filtering_and_capabilities() {
        let mut wizard = SetupWizard::new(with_provider("http://127.0.0.1:1234/v1"));
        assert!(wizard.is_lm_studio());

        let models = vec![
            flashagent_llm::DiscoveredModel {
                persistent: None,
                tool_progress: false,
                id: "qwen2.5-7b-instruct".to_string(),
                display_name: None,
                is_loaded: false,
                context_length: Some(32768),
                max_context_length: Some(32768),
                thinking: flashagent_llm::ThinkingProfile::unsupported(),
                supports_tools: true,
                supports_vision: false,
                limits: Default::default(),
            },
            flashagent_llm::DiscoveredModel {
                persistent: None,
                tool_progress: false,
                id: "deepseek-r1-distill-qwen-14b".to_string(),
                display_name: None,
                is_loaded: true,
                context_length: Some(131072),
                max_context_length: Some(131072),
                thinking: flashagent_llm::ThinkingProfile {
                    presets: vec!["off".to_string(), "on".to_string()],
                    protocol: flashagent_llm::ThinkingProtocol::LmStudio,
                    supported: true,
                    default_preset: Some("on".to_string()),
                },
                supports_tools: true,
                supports_vision: false,
                limits: Default::default(),
            },
            flashagent_llm::DiscoveredModel {
                persistent: None,
                tool_progress: false,
                id: "llama-3.2-3b-instruct".to_string(),
                display_name: None,
                is_loaded: false,
                context_length: Some(8192),
                max_context_length: Some(8192),
                thinking: flashagent_llm::ThinkingProfile::unsupported(),
                supports_tools: false,
                supports_vision: true,
                limits: Default::default(),
            },
        ];

        wizard.apply_discovered_models(flashagent_llm::ServerDiscovery {
            base_url: wizard.profile.url.clone(),
            models,
            active_model: None,
            kind: flashagent_llm::thinking::ServerKind::LmStudio,
            reachable_without_listing: false,
        });

        // Only the loaded model is kept.
        assert_eq!(wizard.available_models.len(), 1);
        assert_eq!(wizard.available_models[0], "deepseek-r1-distill-qwen-14b");
        assert_eq!(wizard.profile.model, "deepseek-r1-distill-qwen-14b");

        wizard.step = 2;
        let rendered = wizard.render(80).join("\n");
        assert!(rendered.contains("(1 loaded in LM Studio)"));
        assert!(rendered.contains("deepseek-r1-distill-qwen-14b"));
        assert!(rendered.contains("131k ctx · tools · thinking: on [off,on]"));
    }

    #[test]
    fn the_model_list_shows_the_name_the_server_gave_the_model() {
        let mut wizard = SetupWizard::new(with_provider("http://127.0.0.1:1234/v1"));
        wizard.apply_discovered_models(flashagent_llm::ServerDiscovery {
            base_url: wizard.profile.url.clone(),
            models: vec![flashagent_llm::DiscoveredModel {
                persistent: None,
                tool_progress: false,
                id: "models/gemini-3-flash".to_string(),
                display_name: Some("Gemini 3 Flash".to_string()),
                is_loaded: true,
                context_length: Some(1_048_576),
                max_context_length: None,
                thinking: flashagent_llm::ThinkingProfile::unsupported(),
                supports_tools: true,
                supports_vision: false,
                limits: Default::default(),
            }],
            active_model: None,
            kind: flashagent_llm::thinking::ServerKind::LmStudio,
            reachable_without_listing: false,
        });

        wizard.step = 2;
        let rendered = wizard.render(80).join("\n");
        assert!(rendered.contains("Gemini 3 Flash"), "the name the server gave is shown: {rendered}");
        assert!(rendered.contains("models/gemini-3-flash"), "the id is shown as well: {rendered}");
        assert_eq!(rendered.matches("Gemini 3 Flash").count(), 1, "the name is said once: {rendered}");
    }

    #[test]
    fn a_machine_without_a_model_cannot_finish_setup() {
        // A machine whose server is not started yet opens the wizard with an
        // empty model list. Enter used to advance anyway, save a provider with
        // no model and mark setup complete: every later launch died in
        // `prepare_backend`, and the wizard never opened again.
        let mut wizard = SetupWizard::new(AppConfig::default());
        wizard.step = 2;
        wizard.available_models.clear();
        wizard.model_search.clear();
        wizard.profile.model.clear();
        wizard.handle_key(KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(wizard.step, 2, "the step advanced without a model");
        assert!(wizard.connection_status.is_some(), "nothing said what was missing");
        assert!(!wizard.config.setup_completed, "setup was marked done with no model");
        // A typed id is a model, and the step goes on.
        wizard.model_search = "llama-3.1-8b".into();
        wizard.handle_key(KeyCode::Enter, KeyModifiers::NONE);
        assert_ne!(wizard.step, 2, "a typed model did not move the wizard on");
        assert_eq!(wizard.profile.model, "llama-3.1-8b");
    }

    #[test]
    fn test_wizard_handle_paste_instantly_updates_fields() {
        let mut wizard = SetupWizard::new(AppConfig::default());
        wizard.select_row(SetupWizard::custom_idx());

        wizard.handle_paste("http://192.168.1.50:8000/v1\r\n");
        assert_eq!(wizard.custom_url, "http://192.168.1.50:8000/v1");
        assert_eq!(wizard.profile.url, "http://192.168.1.50:8000/v1");

        wizard.step = 1;
        wizard.handle_paste("sk-paste-token-xyz");
        assert_eq!(wizard.api_key_input, "sk-paste-token-xyz");
        assert_eq!(wizard.profile.api_key.as_deref(), Some("sk-paste-token-xyz"));

        wizard.step = 2;
        wizard.available_models = vec![
            "llama-3.1-8b-instruct".to_string(),
            "deepseek-coder-v2".to_string(),
            "qwen2.5-coder-7b".to_string(),
        ];
        wizard.handle_paste("coder");
        assert_eq!(wizard.model_search, "coder");
        assert_eq!(wizard.profile.model, "deepseek-coder-v2");
    }
}
