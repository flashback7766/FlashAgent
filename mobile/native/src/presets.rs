//! Real FlashAgent AppConfig, 21 backend presets, model discovery, and workspace git diff.
use flashagent_core::{AppConfig, BackendPreset, ProviderProfile};
use flashagent_llm::{ApiProtocol, Client, Endpoint};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Clone, Deserialize, Default)]
pub struct SandboxEnv {
    #[serde(default)]
    pub proot: String,
    #[serde(default)]
    pub rootfs: String,
    #[serde(default)]
    pub libdir: String,
    #[serde(default)]
    pub tmp: String,
    #[serde(default)]
    pub distro: String,
}

impl SandboxEnv {
    pub fn active(&self) -> bool {
        !self.proot.is_empty()
            && !self.rootfs.is_empty()
            && !self.libdir.is_empty()
            && Path::new(&self.proot).is_file()
            && Path::new(&self.rootfs).is_dir()
    }

    pub fn distro_label(&self) -> &str {
        if self.distro.trim().is_empty() {
            "Alpine Linux"
        } else {
            self.distro.trim()
        }
    }

    pub fn apply_env(&self) {
        if self.active() {
            std::env::set_var("FLASHAGENT_SANDBOX_PROOT", &self.proot);
            std::env::set_var("FLASHAGENT_SANDBOX_ROOTFS", &self.rootfs);
            std::env::set_var("FLASHAGENT_SANDBOX_LIBDIR", &self.libdir);
            std::env::set_var("FLASHAGENT_SANDBOX_DISTRO", self.distro_label());
            if !self.tmp.is_empty() {
                std::env::set_var("FLASHAGENT_SANDBOX_TMP", &self.tmp);
            } else {
                std::env::remove_var("FLASHAGENT_SANDBOX_TMP");
            }
        } else {
            std::env::remove_var("FLASHAGENT_SANDBOX_PROOT");
            std::env::remove_var("FLASHAGENT_SANDBOX_ROOTFS");
            std::env::remove_var("FLASHAGENT_SANDBOX_LIBDIR");
            std::env::remove_var("FLASHAGENT_SANDBOX_TMP");
            std::env::remove_var("FLASHAGENT_SANDBOX_DISTRO");
        }
    }
}

pub fn parse_protocol(s: &str, url: &str) -> ApiProtocol {
    match s.trim().to_ascii_lowercase().as_str() {
        "anthropic" => ApiProtocol::Anthropic,
        "gemini" | "google" => ApiProtocol::Gemini,
        "ollama" => ApiProtocol::Ollama,
        "openai" | "openai-compatible" | "openai_compatible" => ApiProtocol::OpenAi,
        _ => ApiProtocol::detect(url),
    }
}

pub fn protocol_name(p: ApiProtocol) -> &'static str {
    match p {
        ApiProtocol::OpenAi => "openai",
        ApiProtocol::Anthropic => "anthropic",
        ApiProtocol::Gemini => "gemini",
        ApiProtocol::Ollama => "ollama",
    }
}

pub fn valid_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return false;
    }
    trimmed.starts_with("https://") || trimmed.starts_with("http://")
}

pub fn make_endpoint(
    protocol: &str,
    url: &str,
    key: Option<String>,
    user_agent: Option<&str>,
) -> Option<Endpoint> {
    let trimmed = url.trim().trim_end_matches('/');
    if !valid_url(trimmed) {
        return None;
    }
    let proto = parse_protocol(protocol, trimmed);
    let clean_key = key.and_then(|k| {
        let t = k.trim();
        if t.is_empty() {
            None
        } else {
            Some(t.to_string())
        }
    });
    let mut ep = Endpoint::new(proto, trimmed.to_string(), clean_key);
    if let Some(ua) = user_agent.map(str::trim).filter(|s| !s.is_empty()) {
        ep.user_agent = Some(ua.to_string());
    }
    Some(ep)
}

pub fn presets_json() -> Value {
    let items: Vec<Value> = BackendPreset::all()
        .iter()
        .map(|p| {
            json!({
                "name": p.name,
                "protocol": protocol_name(p.protocol),
                "url": p.url,
                "description": p.description,
                "local": p.is_local(),
                "userAgent": p.user_agent.unwrap_or(""),
            })
        })
        .collect();
    json!({ "info": { "presets": items } })
}

fn model_display_label(m: &flashagent_llm::DiscoveredModel) -> String {
    m.display_name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| flashagent_tui::prettify_model_id(&m.id))
}

pub(crate) fn saved_credentials<'a>(
    cfg: &'a AppConfig,
    provider: &str,
    url: &str,
) -> (Option<String>, Option<&'a str>) {
    fn norm(s: &str) -> &str {
        s.trim().trim_end_matches('/')
    }
    let req_url = norm(url);
    let matched = cfg
        .providers
        .iter()
        .find(|p| {
            !provider.trim().is_empty()
                && p.name.eq_ignore_ascii_case(provider.trim())
                && (req_url.is_empty() || norm(&p.url).eq_ignore_ascii_case(req_url))
        })
        .or_else(|| {
            if req_url.is_empty() {
                None
            } else {
                cfg.providers
                    .iter()
                    .find(|p| norm(&p.url).eq_ignore_ascii_case(req_url))
            }
        });
    if let Some(p) = matched {
        (p.api_key.clone(), p.user_agent.as_deref())
    } else if req_url.is_empty() || norm(&cfg.active_profile().url).eq_ignore_ascii_case(req_url) {
        let a = cfg.active_profile();
        (a.api_key.clone(), a.user_agent.as_deref())
    } else {
        (None, None)
    }
}

pub async fn discover_json(
    home: Option<&Path>,
    provider: &str,
    protocol: &str,
    url: &str,
    key: Option<String>,
    user_agent: Option<&str>,
) -> Value {
    let cfg = load_config(home);
    let (saved_key, saved_ua) = saved_credentials(&cfg, provider, url);
    let eff_key = key
        .filter(|k| !k.trim().is_empty())
        .or(saved_key);
    let eff_ua = user_agent
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(saved_ua);
    let Some(ep) = make_endpoint(protocol, url, eff_key, eff_ua) else {
        return json!({ "error": "settings" });
    };
    let client = Client::new(ep, String::new());
    match client.discover_server().await {
        Some(found) => {
            let mut models: Vec<Value> = found
                .models
                .iter()
                .map(|m| {
                    json!({
                        "id": m.id,
                        "displayName": model_display_label(m),
                        "context": m.context_length.or(m.max_context_length).unwrap_or(0),
                        "efforts": m.thinking.presets,
                        "tools": m.supports_tools,
                        "vision": m.supports_vision,
                        "thinking": m.thinking.supported,
                        "loaded": m.is_loaded,
                    })
                })
                .collect();
            let active = found.active_model.as_ref().map(|m| m.id.clone()).unwrap_or_default();
            if !active.is_empty() && !found.models.iter().any(|m| m.id == active) {
                if let Some(am) = found.active_model.as_ref() {
                    models.insert(
                        0,
                        json!({
                            "id": active,
                            "displayName": model_display_label(am),
                            "context": am.context_length.or(am.max_context_length).unwrap_or(0),
                            "efforts": am.thinking.presets,
                            "tools": am.supports_tools,
                            "vision": am.supports_vision,
                            "thinking": am.thinking.supported,
                            "loaded": am.is_loaded,
                        }),
                    );
                }
            }
            json!({
                "info": {
                    "models": models,
                    "active": active,
                    "reachableWithoutListing": found.reachable_without_listing,
                }
            })
        }
        None => json!({ "error": "provider" }),
    }
}

pub async fn efforts_json(
    home: Option<&Path>,
    protocol: &str,
    url: &str,
    model: &str,
    key: Option<String>,
    user_agent: Option<&str>,
) -> Value {
    let cfg = load_config(home);
    let active = cfg.active_profile();
    let eff_url = if !url.trim().is_empty() { url } else { &active.url };
    let eff_proto = if !protocol.trim().is_empty() {
        protocol
    } else {
        protocol_name(active.protocol)
    };
    let eff_model = if !model.trim().is_empty() {
        model
    } else {
        &active.model
    };
    let eff_key = key
        .filter(|k| !k.trim().is_empty())
        .or_else(|| saved_credentials(&cfg, "", eff_url).0);
    let eff_ua = user_agent
        .filter(|s| !s.trim().is_empty())
        .or(active.user_agent.as_deref());

    let fallback_name = flashagent_tui::prettify_model_id(eff_model);
    let Some(ep) = make_endpoint(eff_proto, eff_url, eff_key, eff_ua) else {
        return json!({
            "info": {
                "efforts": flashagent_tui::settings::effort_choices_defaults(),
                "displayName": fallback_name,
            }
        });
    };
    let client = Client::new(ep, eff_model.to_string());
    let (efforts, ctx_window, display_name) = match client.discover_server().await {
        Some(found) => {
            let model_info = found.model(eff_model);
            let ctx = model_info
                .and_then(|m| m.context_length.or(m.max_context_length))
                .unwrap_or(0);
            let pretty = model_info
                .map(model_display_label)
                .unwrap_or_else(|| fallback_name.clone());
            let list = match model_info {
                Some(m) if m.thinking.supported && !m.thinking.presets.is_empty() => {
                    let mut list = vec!["auto".to_string()];
                    for p in &m.thinking.presets {
                        if !list.iter().any(|x| x.eq_ignore_ascii_case(p)) {
                            list.push(p.clone());
                        }
                    }
                    list
                }
                Some(m) if !m.thinking.supported && !m.thinking.is_unreported() => {
                    vec!["auto".to_string()]
                }
                _ => flashagent_tui::settings::effort_choices_defaults(),
            };
            (list, ctx, pretty)
        }
        None => (flashagent_tui::settings::effort_choices_defaults(), 0, fallback_name),
    };
    json!({
        "info": {
            "efforts": efforts,
            "context": ctx_window,
            "displayName": display_name,
        }
    })
}

fn config_path(home: &Path) -> PathBuf {
    home.join(".flashagent").join("config.json")
}

pub fn load_config(home: Option<&Path>) -> AppConfig {
    let Some(h) = home else {
        return AppConfig::default();
    };
    let path = config_path(h);
    if path.is_file() {
        AppConfig::load_from(&path).unwrap_or_default()
    } else {
        AppConfig::default()
    }
}

pub fn config_to_json(cfg: &AppConfig) -> Value {
    let active = cfg.active_profile();
    let providers: Vec<Value> = cfg
        .providers
        .iter()
        .map(|p| {
            json!({
                "name": p.name,
                "protocol": protocol_name(p.protocol),
                "url": p.url,
                "model": p.model,
                "hasKey": p.api_key.as_deref().is_some_and(|k| !k.trim().is_empty()),
                "userAgent": p.user_agent.as_deref().unwrap_or(""),
                "active": p.name == cfg.active_provider,
            })
        })
        .collect();
    let orch_presets: Vec<Value> = cfg
        .orchestrator
        .presets
        .iter()
        .map(|p| {
            json!({
                "name": p.name,
                "plannerProvider": p.planner.provider,
                "plannerModel": p.planner.model,
                "executorProvider": p.executor.provider,
                "executorModel": p.executor.model,
            })
        })
        .collect();
    let subagents: Vec<String> = flashagent_core::subagents::KNOWN_ROLES
        .iter()
        .map(|r| (*r).to_string())
        .chain(cfg.subagents.iter().map(|s| s.name.clone()))
        .collect();
    json!({
        "info": {
            "setupCompleted": cfg.setup_completed && !active.model.trim().is_empty(),
            "activeProvider": cfg.active_provider,
            "activeModel": active.model,
            "activeUrl": active.url,
            "activeProtocol": protocol_name(active.protocol),
            "effort": cfg.thinking_effort,
            "safeMode": cfg.safe_mode,
            "yoloEnabled": cfg.yolo_mode,
            "crashReports": cfg.crash_reports,
            "autoSaveSessions": cfg.auto_save_sessions,
            "interfaceLanguage": cfg.interface_language,
            "autoCheckUpdates": cfg.auto_check_updates,
            "updateChannel": match cfg.update_channel {
                flashagent_core::UpdateChannel::Beta => "Beta",
                flashagent_core::UpdateChannel::Stable => "Stable",
            },
            "showMascot": cfg.show_mascot,
            "showTips": cfg.show_tips,
            "showTtft": cfg.show_ttft,
            "showTokens": cfg.show_tokens,
            "showToasts": cfg.show_toasts,
            "animations": cfg.animations,
            "contextWarnThreshold": cfg.context_warn_threshold,
            "autoCompactContext": cfg.auto_compact_context,
            "contextCompactThreshold": cfg.context_compact_threshold,
            "autoWarmPromptCache": cfg.auto_warm_prompt_cache,
            "webTools": cfg.web_tools,
            "networkRetries": cfg.network_retries,
            "samplingPreset": format!("{:?}", cfg.sampling_preset),
            "temperature": cfg.temperature,
            "goalMaxSteps": cfg.goal_max_steps.unwrap_or(0),
            "goalMaxMinutes": cfg.goal_max_minutes.unwrap_or(0),
            "goalMaxOutputTokens": cfg.goal_max_output_tokens.unwrap_or(0),
            "disabledTools": cfg.disabled_tools,
            "baseStyle": format!("{:?}", cfg.personality.base),
            "traitWarm": format!("{:?}", cfg.personality.warm),
            "traitEnthusiastic": format!("{:?}", cfg.personality.enthusiastic),
            "traitHeadersLists": format!("{:?}", cfg.personality.headers_lists),
            "traitEmoji": format!("{:?}", cfg.personality.emoji),
            "progressRecaps": cfg.personality.progress_recaps,
            "activeOrchestrator": cfg.active_orchestrator.as_deref().unwrap_or(""),
            "escalationErrorThreshold": cfg.orchestrator.escalation_error_threshold,
            "fallbackToPlanner": cfg.orchestrator.fallback_to_planner_on_executor_error,
            "goalMaxPlannerHandoffs": cfg.orchestrator.goal_max_planner_handoffs.unwrap_or(0),
            "orchestratorPresets": orch_presets,
            "subagentRoles": subagents,
            "providers": providers,
        }
    })
}

fn parse_level(s: &str) -> flashagent_core::personality::Level {
    match s {
        "Less" => flashagent_core::personality::Level::Less,
        "More" => flashagent_core::personality::Level::More,
        _ => flashagent_core::personality::Level::Default,
    }
}

fn parse_base_style(s: &str) -> flashagent_core::personality::BaseStyle {
    use flashagent_core::personality::BaseStyle;
    match s {
        "Professional" => BaseStyle::Professional,
        "Friendly" => BaseStyle::Friendly,
        "Candid" => BaseStyle::Candid,
        "Quirky" => BaseStyle::Quirky,
        "Efficient" => BaseStyle::Efficient,
        "Cynical" => BaseStyle::Cynical,
        "Cybersecurity" => BaseStyle::Cybersecurity,
        "Tsundere" => BaseStyle::Tsundere,
        _ => BaseStyle::Default,
    }
}

fn parse_sampling_preset(s: &str) -> flashagent_core::SamplingPreset {
    use flashagent_core::SamplingPreset;
    match s {
        "Coding" => SamplingPreset::Coding,
        "MtpCoding" => SamplingPreset::MtpCoding,
        "Mtp" => SamplingPreset::Mtp,
        "Chatting" => SamplingPreset::Chatting,
        "MtpChatting" => SamplingPreset::MtpChatting,
        "Precise" => SamplingPreset::Precise,
        "Gemma" => SamplingPreset::Gemma,
        _ => SamplingPreset::Custom,
    }
}

pub fn patch_config(home: &Path, patch: &Value) -> Result<Value, &'static str> {
    let mut cfg = load_config(Some(home));
    if let Some(v) = patch.get("safeMode").and_then(Value::as_bool) {
        cfg.safe_mode = v;
    }
    if let Some(v) = patch.get("yoloEnabled").and_then(Value::as_bool) {
        cfg.yolo_mode = v;
    }
    if let Some(v) = patch.get("crashReports").and_then(Value::as_bool) {
        cfg.crash_reports = v;
    }
    if let Some(v) = patch.get("autoSaveSessions").and_then(Value::as_bool) {
        cfg.auto_save_sessions = v;
    }
    if let Some(v) = patch.get("interfaceLanguage").and_then(Value::as_str) {
        cfg.interface_language = v.to_string();
    }
    if let Some(v) = patch.get("autoCheckUpdates").and_then(Value::as_bool) {
        cfg.auto_check_updates = v;
    }
    if let Some(v) = patch.get("updateChannel").and_then(Value::as_str) {
        cfg.update_channel = if v.eq_ignore_ascii_case("stable") {
            flashagent_core::UpdateChannel::Stable
        } else {
            flashagent_core::UpdateChannel::Beta
        };
    }
    if let Some(v) = patch.get("showMascot").and_then(Value::as_bool) {
        cfg.show_mascot = v;
    }
    if let Some(v) = patch.get("showTips").and_then(Value::as_bool) {
        cfg.show_tips = v;
    }
    if let Some(v) = patch.get("showTtft").and_then(Value::as_bool) {
        cfg.show_ttft = v;
    }
    if let Some(v) = patch.get("showTokens").and_then(Value::as_bool) {
        cfg.show_tokens = v;
    }
    if let Some(v) = patch.get("showToasts").and_then(Value::as_bool) {
        cfg.show_toasts = v;
    }
    if let Some(v) = patch.get("animations").and_then(Value::as_bool) {
        cfg.animations = v;
    }
    if let Some(v) = patch.get("effort").and_then(Value::as_str) {
        cfg.thinking_effort = v.to_string();
    }
    if let Some(v) = patch.get("contextWarnThreshold").and_then(Value::as_u64) {
        cfg.context_warn_threshold = (v as usize).min(99);
    }
    if let Some(v) = patch.get("autoCompactContext").and_then(Value::as_bool) {
        cfg.auto_compact_context = v;
    }
    if let Some(v) = patch.get("contextCompactThreshold").and_then(Value::as_u64) {
        cfg.context_compact_threshold = (v as usize).min(99);
    }
    if let Some(v) = patch.get("autoWarmPromptCache").and_then(Value::as_bool) {
        cfg.auto_warm_prompt_cache = v;
    }
    if let Some(v) = patch.get("webTools").and_then(Value::as_bool) {
        cfg.web_tools = v;
    }
    if let Some(v) = patch.get("networkRetries").and_then(Value::as_u64) {
        cfg.network_retries = (v as usize).min(10);
    }
    if let Some(v) = patch.get("samplingPreset").and_then(Value::as_str) {
        let preset = parse_sampling_preset(v);
        preset.apply_to_config(&mut cfg);
    }
    if let Some(v) = patch.get("temperature").and_then(Value::as_f64) {
        cfg.temperature = (v as f32).clamp(0.0, 2.0);
        cfg.sampling_preset = flashagent_core::SamplingPreset::Custom;
    }
    if let Some(v) = patch.get("goalMaxSteps").and_then(Value::as_u64) {
        cfg.goal_max_steps = if v == 0 { None } else { Some(v as u32) };
    }
    if let Some(v) = patch.get("goalMaxMinutes").and_then(Value::as_u64) {
        cfg.goal_max_minutes = if v == 0 { None } else { Some(v as u32) };
    }
    if let Some(v) = patch.get("goalMaxOutputTokens").and_then(Value::as_i64) {
        cfg.goal_max_output_tokens = if v <= 0 { None } else { Some(v) };
    }
    if let Some(arr) = patch.get("disabledTools").and_then(Value::as_array) {
        cfg.disabled_tools = arr
            .iter()
            .filter_map(Value::as_str)
            .map(String::from)
            .collect();
    }
    if let Some(v) = patch.get("baseStyle").and_then(Value::as_str) {
        cfg.personality.base = parse_base_style(v);
    }
    if let Some(v) = patch.get("traitWarm").and_then(Value::as_str) {
        cfg.personality.warm = parse_level(v);
    }
    if let Some(v) = patch.get("traitEnthusiastic").and_then(Value::as_str) {
        cfg.personality.enthusiastic = parse_level(v);
    }
    if let Some(v) = patch.get("traitHeadersLists").and_then(Value::as_str) {
        cfg.personality.headers_lists = parse_level(v);
    }
    if let Some(v) = patch.get("traitEmoji").and_then(Value::as_str) {
        cfg.personality.emoji = parse_level(v);
    }
    if let Some(v) = patch.get("progressRecaps").and_then(Value::as_bool) {
        cfg.personality.progress_recaps = v;
    }
    if let Some(v) = patch.get("activeOrchestrator").and_then(Value::as_str) {
        cfg.active_orchestrator = if v.trim().is_empty() {
            None
        } else {
            Some(v.trim().to_string())
        };
    }
    if let Some(v) = patch.get("escalationErrorThreshold").and_then(Value::as_u64) {
        cfg.orchestrator.escalation_error_threshold = (v as u32).clamp(1, 10);
    }
    if let Some(v) = patch.get("fallbackToPlanner").and_then(Value::as_bool) {
        cfg.orchestrator.fallback_to_planner_on_executor_error = v;
    }
    if let Some(v) = patch.get("goalMaxPlannerHandoffs").and_then(Value::as_u64) {
        cfg.orchestrator.goal_max_planner_handoffs = if v == 0 { None } else { Some(v as u32) };
    }
    if let Some(add) = patch.get("addOrchestratorPreset").and_then(Value::as_object) {
        let name = add.get("name").and_then(Value::as_str).unwrap_or("").trim();
        let pp = add.get("plannerProvider").and_then(Value::as_str).unwrap_or("").trim();
        let pm = add.get("plannerModel").and_then(Value::as_str).unwrap_or("").trim();
        let ep = add.get("executorProvider").and_then(Value::as_str).unwrap_or("").trim();
        let em = add.get("executorModel").and_then(Value::as_str).unwrap_or("").trim();
        if !name.is_empty() && !pm.is_empty() && !em.is_empty() {
            let preset = flashagent_core::OrchestratorPreset {
                name: name.to_string(),
                planner: flashagent_core::RoleModelSpec {
                    provider: pp.to_string(),
                    model: pm.to_string(),
                    thinking_effort: "auto".to_string(),
                    context_window: None,
                },
                executor: flashagent_core::RoleModelSpec {
                    provider: ep.to_string(),
                    model: em.to_string(),
                    thinking_effort: "auto".to_string(),
                    context_window: None,
                },
                default_mode: "isolated".to_string(),
            };
            cfg.save_orchestrator_preset(preset);
        }
    }
    if let Some(del) = patch.get("deleteOrchestratorPreset").and_then(Value::as_str) {
        cfg.orchestrator
            .presets
            .retain(|p| !p.name.eq_ignore_ascii_case(del));
        if cfg
            .active_orchestrator
            .as_deref()
            .is_some_and(|a| a.eq_ignore_ascii_case(del))
        {
            cfg.active_orchestrator = None;
        }
    }
    let path = config_path(home);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    cfg.save_to(&path).map_err(|_| "io")?;
    Ok(config_to_json(&cfg))
}

pub fn read_memory(home: Option<&Path>) -> String {
    let Some(h) = home else {
        return String::new();
    };
    let path = h.join(".flashagent").join("memory").join("MEMORY.md");
    std::fs::read_to_string(path).unwrap_or_default()
}

pub fn save_memory(home: &Path, text: &str) -> Result<(), &'static str> {
    let path = home.join(".flashagent").join("memory").join("MEMORY.md");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|_| "io")?;
    }
    std::fs::write(path, text).map_err(|_| "io")
}

pub fn read_rules(workspace: Option<&Path>) -> String {
    let Some(root) = workspace else {
        return "No workspace selected.".into();
    };
    let candidates = [
        "AGENTS.md",
        "CLAUDE.md",
        ".flashagent/rules.md",
        ".flashagent/AGENTS.md",
    ];
    let mut found = Vec::new();
    for rel in candidates {
        let full = root.join(rel);
        if let Ok(content) = std::fs::read_to_string(&full) {
            if !content.trim().is_empty() {
                found.push(format!("### {rel}\n\n{}", content.trim()));
            }
        }
    }
    if found.is_empty() {
        "No project rules found (AGENTS.md, CLAUDE.md, .flashagent/rules.md).".into()
    } else {
        found.join("\n\n---\n\n")
    }
}

pub async fn run_tool_test(home: Option<&Path>) -> Value {
    use flashagent_llm::LlmBackend;
    use futures::StreamExt;
    let cfg = load_config(home);
    let active = cfg.active_profile();
    let Some(ep) = make_endpoint(
        protocol_name(active.protocol),
        &active.url,
        active.api_key.clone(),
        active.user_agent.as_deref(),
    ) else {
        return json!({ "info": { "ok": false, "summary": "Provider is not configured." } });
    };
    if active.model.trim().is_empty() {
        return json!({ "info": { "ok": false, "summary": "No model selected." } });
    }
    let client = Client::new(ep, active.model.clone());
    client.set_max_retries(cfg.network_retries);
    let spec = flashagent_llm::ToolSpec {
        name: "ping_tool".into(),
        description: "Verify function calling support. Return the token.".into(),
        parameters_json: json!({
            "type": "object",
            "properties": { "token": { "type": "string" } },
            "required": ["token"]
        })
        .to_string(),
    };
    let msgs = vec![
        flashagent_llm::ChatMessage::system(
            "You are being tested for tool calling. Call ping_tool with token=\"ok\" immediately.",
        ),
        flashagent_llm::ChatMessage::user("Call ping_tool with token=\"ok\"."),
    ];
    let started = std::time::Instant::now();
    match client.stream(&msgs, &[spec]).await {
        Ok(mut stream) => {
            let mut called = false;
            let mut call_name = String::new();
            let mut stream_err: Option<String> = None;
            while let Some(item) = stream.next().await {
                match item {
                    Ok(flashagent_llm::LlmEvent::ToolCallDelta { name: Some(n), .. })
                        if !n.is_empty() =>
                    {
                        called = true;
                        call_name = n;
                        break;
                    }
                    Err(e) => {
                        stream_err = Some(e.to_string());
                        break;
                    }
                    _ => {}
                }
            }
            let ms = started.elapsed().as_millis();
            if called {
                json!({
                    "info": {
                        "ok": true,
                        "summary": format!("OK · {} called {} in {} ms", active.model, call_name, ms)
                    }
                })
            } else if let Some(err) = stream_err {
                json!({
                    "info": {
                        "ok": false,
                        "summary": format!("Stream error: {err}")
                    }
                })
            } else {
                json!({
                    "info": {
                        "ok": false,
                        "summary": format!("Model {} replied with text and no tool call ({} ms)", active.model, ms)
                    }
                })
            }
        }
        Err(e) => json!({
            "info": {
                "ok": false,
                "summary": format!("Request error: {e}")
            }
        }),
    }
}

pub fn save_provider(
    home: &Path,
    name: &str,
    protocol: &str,
    url: &str,
    model: &str,
    key: Option<String>,
    user_agent: Option<&str>,
) -> Result<Value, &'static str> {
    if !valid_url(url) || model.trim().is_empty() {
        return Err("settings");
    }
    let mut cfg = load_config(Some(home));
    let mut profile = ProviderProfile::new(
        if name.trim().is_empty() {
            "Custom"
        } else {
            name.trim()
        },
        parse_protocol(protocol, url),
        url.trim().trim_end_matches('/'),
    );
    profile.model = model.trim().to_string();
    // Preserve existing key if caller passes empty and editing same provider
    let existing_key = cfg
        .providers
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case(&profile.name))
        .and_then(|p| p.api_key.clone());
    profile.api_key = match key {
        Some(k) if !k.trim().is_empty() => Some(k.trim().to_string()),
        _ => existing_key,
    };
    profile.user_agent = user_agent
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let saved_name = cfg.save_provider(profile);
    cfg.active_provider = saved_name;
    cfg.setup_completed = true;
    let path = config_path(home);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    cfg.save_to(&path).map_err(|_| "io")?;
    Ok(config_to_json(&cfg))
}

pub fn delete_provider(home: &Path, name: &str) -> Result<Value, &'static str> {
    let mut cfg = load_config(Some(home));
    if cfg.providers.len() <= 1 {
        return Err("last_provider");
    }
    cfg.providers.retain(|p| !p.name.eq_ignore_ascii_case(name));
    if !cfg
        .providers
        .iter()
        .any(|p| p.name == cfg.active_provider)
    {
        if let Some(first) = cfg.providers.first() {
            cfg.active_provider = first.name.clone();
        }
    }
    let path = config_path(home);
    cfg.save_to(&path).map_err(|_| "io")?;
    Ok(config_to_json(&cfg))
}

pub fn set_active(
    home: &Path,
    provider: Option<&str>,
    model: Option<&str>,
    effort: Option<&str>,
    safe_mode: Option<bool>,
    yolo_enabled: Option<bool>,
    temperature: Option<f32>,
) -> Result<Value, &'static str> {
    let mut cfg = load_config(Some(home));
    if let Some(name) = provider.filter(|s| !s.trim().is_empty()) {
        if let Some(found) = cfg.providers.iter().find(|p| p.name.eq_ignore_ascii_case(name.trim())) {
            cfg.active_provider = found.name.clone();
        }
    }
    if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
        cfg.active_profile_mut().model = m.trim().to_string();
    }
    if let Some(e) = effort.filter(|s| !s.trim().is_empty()) {
        cfg.thinking_effort = e.trim().to_string();
    }
    if let Some(s) = safe_mode {
        cfg.safe_mode = s;
    }
    if let Some(y) = yolo_enabled {
        cfg.yolo_mode = y;
    }
    if let Some(t) = temperature {
        cfg.temperature = t.clamp(0.0, 2.0);
        cfg.sampling_preset = flashagent_core::SamplingPreset::Custom;
    }
    let path = config_path(home);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    cfg.save_to(&path).map_err(|_| "io")?;
    Ok(config_to_json(&cfg))
}
