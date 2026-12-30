//! Standalone FlashAgent Mobile native engine.
//! One request per Android socketpair connection. Closing the socket cancels the turn.
#![recursion_limit = "256"]
use async_trait::async_trait;
use flashagent_core::{
    loop_::SharedHistory, AgentLoop, DoneReason, LlmSource, LoopConfig, LoopError, LoopEvent,
    ToolExec, ToolOutput,
};
use flashagent_llm::{
    ChatMessage, Client, EventStream, LlmBackend, LlmError, ToolCall, ToolSpec, TurnOptions,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    io,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    time::timeout,
};

mod children;
mod compact;
mod context;
mod presets;
mod projection;
mod tools;

fn catalog() -> Value {
    let supported = [
        "/help",
        "/model",
        "/provider",
        "/effort",
        "/mode",
        "/sandbox",
        "/diff",
        "/commit",
        "/rewind",
        "/compact",
        "/skills",
        "/mcp",
        "/notices",
        "/editor",
        "/prompt",
        "/sampling",
        "/orchestrator",
        "/update",
        "/channel",
        "/memory",
        "/rules",
        "/export",
        "/tools",
        "/agents",
        "/context",
        "/usage",
        "/goal",
        "/safe",
        "/verbose",
        "/clear",
        "/resume",
        "/regenerate",
        "/settings",
        "/theme",
        "/whatsnew",
        "/exit",
    ];
    let commands: Vec<String> = flashagent_tui::autocomplete::builtin_commands()
        .into_iter()
        .map(|c| c.trigger)
        .filter(|name| supported.contains(&name.as_str()))
        .chain([
            "/sandbox".to_string(),
            "/adb".to_string(),
            "/sh".to_string(),
            "/terminal".to_string(),
            "/find".to_string(),
            "/doctor".to_string(),
            "/tool-test".to_string(),
        ])
        .collect();
    json!({
        "commands": commands,
        "efforts": flashagent_tui::settings::effort_choices_defaults(),
    })
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Input {
    Child(children::Command),
    Approval(tools::Answer),
    AdbResult {
        adb_result: u64,
        exit: i32,
        output: String,
    },
    Steering { steer: String },
}

#[derive(Clone, Deserialize)]
struct History {
    #[serde(default)]
    turn: String,
    prompt: String,
    answer: String,
}

#[derive(Clone, Deserialize)]
struct Request {
    op: String,
    update_channel: Option<String>,
    home: Option<PathBuf>,
    workspace: Option<PathBuf>,
    #[serde(default)]
    sandbox: presets::SandboxEnv,
    #[serde(default)]
    adb_bridge: bool,
    #[serde(default)]
    provider: String,
    #[serde(default)]
    protocol: String,
    #[serde(default)]
    url: String,
    key: Option<String>,
    #[serde(default)]
    user_agent: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    effort: String,
    #[serde(default)]
    prompt_tier: String,
    #[serde(default)]
    mode: String,
    #[serde(default)]
    safe: bool,
    yolo: Option<bool>,
    temperature: Option<f32>,
    #[serde(default)]
    goal: String,
    #[serde(default)]
    delegate: bool,
    #[serde(default)]
    history: Vec<History>,
    #[serde(default)]
    prompt: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    real_used: usize,
    #[serde(default)]
    session: String,
    #[serde(default)]
    turn: String,
    file: Option<String>,
    document: Option<String>,
    image: Option<String>,
    patch: Option<Value>,
}

struct Source(Client);

#[async_trait]
impl LlmSource for Source {
    fn token_model(&self) -> String {
        self.0.model()
    }
    async fn turn(&self, m: &[ChatMessage], t: &[ToolSpec]) -> Result<EventStream, LlmError> {
        self.0.stream(m, t).await
    }
    async fn turn_with_options(
        &self,
        m: &[ChatMessage],
        t: &[ToolSpec],
        opts: &TurnOptions,
    ) -> Result<EventStream, LlmError> {
        self.0.stream_with_options(m, t, opts).await
    }
}

fn messages(r: &Request) -> Result<Vec<ChatMessage>, &'static str> {
    if r.prompt.trim().is_empty() && r.image.is_none() && r.file.is_none() {
        return Err("empty");
    }
    let mut list = vec![ChatMessage::system(context::prompt(r))];
    context::append(r, &mut list);
    let mut msg = ChatMessage::user(&r.prompt);
    if let Some(file) = &r.file {
        let text = r.document.as_deref().ok_or("file")?;
        if text.len() > 256 * 1024 {
            return Err("size");
        }
        msg.content
            .push_str(&format!("\n\nAttached text file {file}:\n{text}"));
    }
    if let Some(image) = &r.image {
        if !image.starts_with("data:image/jpeg;base64,") {
            return Err("image");
        }
        msg.images.push(image.clone());
    }
    list.push(msg);
    Ok(list)
}

async fn emit(w: &mut (impl AsyncWrite + Unpin), value: Value) -> io::Result<()> {
    let mut data = serde_json::to_vec(&value)?;
    data.push(b'\n');
    w.write_all(&data).await
}

async fn run_diff(r: &Request) -> Value {
    let Some(root) = r.workspace.as_deref() else {
        return json!({"info": {"text": "No workspace selected."}});
    };
    let out = if r.sandbox.active() {
        let mut c = tokio::process::Command::new(&r.sandbox.proot);
        c.kill_on_drop(true);
        c.env("LD_LIBRARY_PATH", &r.sandbox.libdir);
        c.env(
            "PROOT_LOADER",
            std::path::Path::new(&r.sandbox.libdir).join("libproot_loader.so"),
        );
        if !r.sandbox.tmp.is_empty() {
            c.env("PROOT_TMP_DIR", &r.sandbox.tmp);
        }
        c.env("PROOT_NO_SECCOMP", "1");
        c.env("LANG", "C.UTF-8");
        c.env(
            "PATH",
            "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
        );
        let mut bind = std::ffi::OsString::from(root.as_os_str());
        bind.push(":/workspace");
        c.args(["-0", "--link2symlink", "-r", &r.sandbox.rootfs, "-b", "/dev", "-b", "/proc", "-b", "/sys", "-b"])
            .arg(bind)
            .args(["-w", "/workspace", "/bin/sh", "-c", "git status -sb && echo '' && git diff"]);
        timeout(Duration::from_secs(20), c.output()).await
    } else {
        let mut c = tokio::process::Command::new("sh");
        c.kill_on_drop(true)
            .args(["-c", "git status -sb && echo '' && git diff"])
            .current_dir(root);
        timeout(Duration::from_secs(20), c.output()).await
    };
    match out {
        Ok(Ok(o)) => {
            let stdout = String::from_utf8_lossy(&o.stdout);
            let stderr = String::from_utf8_lossy(&o.stderr);
            let combined = if stdout.trim().is_empty() {
                stderr.trim().to_string()
            } else {
                stdout.to_string()
            };
            let text: String = combined.chars().take(64_000).collect();
            json!({"info": {"text": if text.is_empty() { "No changes." } else { &text }}})
        }
        Ok(Err(_)) => json!({"info": {"text": "Git is unavailable. Install the Linux sandbox and git package."}}),
        Err(_) => json!({"info": {"text": "git diff timed out."}}),
    }
}

async fn reply(
    mut w: impl AsyncWrite + Unpin,
    mut r: Request,
    pending: Arc<tools::Pending>,
    control: Arc<children::Control>,
    steering: tokio::sync::mpsc::UnboundedReceiver<flashagent_core::Steer>,
) -> io::Result<()> {
    match r.op.as_str() {
        "info" => {
            return emit(
                &mut w,
                json!({
                    "info": {
                        "engine": "flashagent-core",
                        "version": flashagent_svc::updater::current_version(),
                        "crateVersion": env!("CARGO_PKG_VERSION"),
                        "sandbox": r.sandbox.active(),
                    }
                }),
            )
            .await;
        }
        "check_apk" => {
            use flashagent_svc::{Version, updater::{self, UpdateChannel}};
            let channel = match r.update_channel.as_deref() {
                Some(ch) if ch.eq_ignore_ascii_case("stable") => UpdateChannel::Stable,
                Some(ch) if ch.eq_ignore_ascii_case("beta") => UpdateChannel::Beta,
                _ => return emit(&mut w, json!({"error":"settings"})).await,
            };
            let current = Version::parse(updater::current_version());
            let result = match (current, updater::newest_apk(channel).await) {
                (Some(installed), Ok(Some(latest))) => json!({"info":{
                    "latest":latest.to_string(), "newer":latest > installed
                }}),
                (_, Ok(None)) => json!({"info":{}}),
                _ => json!({"error":"updates"}),
            };
            return emit(&mut w, result).await;
        }
        "catalog" => return emit(&mut w, json!({"info": catalog()})).await,
        "presets" => return emit(&mut w, presets::presets_json()).await,
        "discover" => {
            let ua = (!r.user_agent.is_empty()).then_some(r.user_agent.as_str());
            let resp = presets::discover_json(
                r.home.as_deref(),
                &r.provider,
                &r.protocol,
                &r.url,
                r.key.clone(),
                ua,
            )
            .await;
            return emit(&mut w, resp).await;
        }
        "efforts" => {
            let ua = (!r.user_agent.is_empty()).then_some(r.user_agent.as_str());
            let resp = presets::efforts_json(
                r.home.as_deref(),
                &r.protocol,
                &r.url,
                &r.model,
                r.key.clone(),
                ua,
            )
            .await;
            return emit(&mut w, resp).await;
        }
        "config_get" => {
            let cfg = presets::load_config(r.home.as_deref());
            return emit(&mut w, presets::config_to_json(&cfg)).await;
        }
        "config_save_provider" => {
            let Some(home) = r.home.as_deref() else {
                return emit(&mut w, json!({"error": "settings"})).await;
            };
            let ua = (!r.user_agent.is_empty()).then_some(r.user_agent.as_str());
            let resp = match presets::save_provider(
                home,
                &r.provider,
                &r.protocol,
                &r.url,
                &r.model,
                r.key.clone(),
                ua,
            ) {
                Ok(v) => v,
                Err(code) => json!({"error": code}),
            };
            return emit(&mut w, resp).await;
        }
        "config_delete_provider" => {
            let Some(home) = r.home.as_deref() else {
                return emit(&mut w, json!({"error": "settings"})).await;
            };
            let resp = match presets::delete_provider(home, &r.provider) {
                Ok(v) => v,
                Err(code) => json!({"error": code}),
            };
            return emit(&mut w, resp).await;
        }
        "config_set_active" => {
            let Some(home) = r.home.as_deref() else {
                return emit(&mut w, json!({"error": "settings"})).await;
            };
            let resp = match presets::set_active(
                home,
                (!r.provider.is_empty()).then_some(r.provider.as_str()),
                (!r.model.is_empty()).then_some(r.model.as_str()),
                (!r.effort.is_empty()).then_some(r.effort.as_str()),
                Some(r.safe),
                r.yolo,
                r.temperature,
            ) {
                Ok(v) => v,
                Err(code) => json!({"error": code}),
            };
            return emit(&mut w, resp).await;
        }
        "config_patch" => {
            let Some(home) = r.home.as_deref() else {
                return emit(&mut w, json!({"error": "settings"})).await;
            };
            let Some(patch) = r.patch.as_ref() else {
                return emit(&mut w, json!({"error": "request"})).await;
            };
            let resp = match presets::patch_config(home, patch) {
                Ok(v) => v,
                Err(code) => json!({"error": code}),
            };
            return emit(&mut w, resp).await;
        }
        "tool_test" => {
            let resp = presets::run_tool_test(r.home.as_deref()).await;
            return emit(&mut w, resp).await;
        }
        "memory_get" => {
            let text = presets::read_memory(r.home.as_deref());
            return emit(&mut w, json!({"info": {"text": text}})).await;
        }
        "memory_save" => {
            let resp = match r.home.as_deref() {
                Some(h) => presets::save_memory(h, &r.prompt)
                    .map(|_| json!({"info": {"saved": true}}))
                    .unwrap_or_else(|e| json!({"error": e})),
                None => json!({"error": "settings"}),
            };
            return emit(&mut w, resp).await;
        }
        "rules" => {
            let text = presets::read_rules(r.workspace.as_deref());
            return emit(&mut w, json!({"info": {"text": text}})).await;
        }
        "agents" => return emit(&mut w, json!({"info": children::info(r.safe)})).await,
        "prompt" => return emit(&mut w, json!({"info": {"text": context::prompt(&r)}})).await,
        "compact" => return compact::run_compact(&r, &mut w).await,
        "diff" => return emit(&mut w, run_diff(&r).await).await,
        "mcp_probe" => {
            if let Some(home) = r.home.as_deref() {
                std::env::set_var("HOME", home);
            }
            r.sandbox.apply_env();
            let ws = r
                .workspace
                .clone()
                .unwrap_or_else(|| PathBuf::from("."));
            let mgr = flashagent_tools::mcp::McpManager::new(ws);
            let name = r.prompt.trim();
            let resp = match mgr.test_server(name).await {
                Ok(report) => json!({
                    "info": {
                        "ok": true,
                        "latencyMs": report.latency.as_millis() as u64,
                        "tools": report.tools.iter().map(|(n, _, _)| n.clone()).collect::<Vec<_>>(),
                        "serverVersion": report.server_version.unwrap_or_default(),
                    }
                }),
                Err(err) => json!({
                    "info": {
                        "ok": false,
                        "error": err,
                    }
                }),
            };
            return emit(&mut w, resp).await;
        }
        "tools" => {
            let (tx, _) = tokio::sync::mpsc::unbounded_channel();
            let tools = match tools::MobileTools::new(&r, tx, pending) {
                Ok(t) => t,
                Err(_) => return emit(&mut w, json!({"error": "settings"})).await,
            };
            let mut names: Vec<String> = tools.specs().into_iter().map(|spec| spec.name).collect();
            if r.delegate {
                names.extend(children::names(r.safe));
            }
            return emit(&mut w, json!({"info": {"tools": names}})).await;
        }
        "chat" => {}
        _ => return emit(&mut w, json!({"error": "request"})).await,
    }

    // Configure Linux sandbox environment for shell_command in flashagent-tools
    if let Some(home) = r.home.as_deref() {
        std::env::set_var("HOME", home);
    }
    r.sandbox.apply_env();

    let cfg = presets::load_config(r.home.as_deref());
    let active = cfg.active_profile();
    let url = if !r.url.trim().is_empty() {
        r.url.clone()
    } else {
        active.url.clone()
    };
    let model = if !r.model.trim().is_empty() {
        r.model.clone()
    } else {
        active.model.clone()
    };
    let protocol = if !r.protocol.trim().is_empty() {
        r.protocol.clone()
    } else {
        presets::protocol_name(active.protocol).to_string()
    };
    let key = r
        .key
        .clone()
        .filter(|k| !k.trim().is_empty())
        .or_else(|| active.api_key.clone());
    let ua = if !r.user_agent.trim().is_empty() {
        Some(r.user_agent.as_str())
    } else {
        active.user_agent.as_deref()
    };

    let Some(endpoint) = presets::make_endpoint(&protocol, &url, key, ua) else {
        return emit(&mut w, json!({"error": "settings"})).await;
    };
    if model.trim().is_empty() {
        return emit(&mut w, json!({"error": "settings"})).await;
    }

    r.url = url.clone();
    r.model = model.clone();
    r.protocol = protocol.clone();

    let list = match messages(&r) {
        Ok(m) => m,
        Err(code) => return emit(&mut w, json!({"error": code})).await,
    };
    let start = list.len();
    let history = SharedHistory::new(list);

    let source = Arc::new(Source(Client::new(endpoint, model)));
    source.0.set_max_retries(cfg.network_retries);
    if !r.session.is_empty() {
        source.0.set_session_id(&r.session);
    }

    let mut options = flashagent_core::config::build_turn_options(
        &cfg,
        if r.effort.is_empty() {
            &cfg.thinking_effort
        } else {
            &r.effort
        },
    );
    if let Some(t) = r.temperature {
        options.temperature = Some(t.clamp(0.0, 2.0));
    }

    let max_steps = if !r.goal.is_empty() {
        match cfg.goal_max_steps {
            Some(n) if n > 0 => Some(n),
            _ => Some(100),
        }
    } else {
        Some(48)
    };
    let time_budget = if !r.goal.is_empty() {
        cfg.goal_max_minutes
            .filter(|&m| m > 0)
            .map(|m| Duration::from_secs(u64::from(m) * 60))
    } else {
        None
    };
    let max_output_tokens = if !r.goal.is_empty() {
        cfg.goal_max_output_tokens.filter(|&t| t > 0).map(|t| t as i64)
    } else {
        None
    };

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut mobile_tools = match tools::MobileTools::new(&r, tx.clone(), pending) {
        Ok(t) => t,
        Err(_) => return emit(&mut w, json!({"error": "settings"})).await,
    };
    mobile_tools.attach_mcp(r.safe).await;
    let tools = Arc::new(children::wrap(
        mobile_tools,
        r.safe,
        source.clone(),
        tx.clone(),
        control,
        r.delegate,
        None,
    ));

    let orch_preset = cfg.active_orchestrator.as_deref().and_then(|name| {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            None
        } else {
            cfg.orchestrator
                .presets
                .iter()
                .find(|p| p.name.eq_ignore_ascii_case(trimmed))
                .cloned()
        }
    });

    let make_role_source = |prov_name: &str, model_id: &str| -> Option<Arc<dyn LlmSource>> {
        let trimmed = prov_name.trim();
        let prof = if trimmed.is_empty() {
            active
        } else {
            cfg.providers
                .iter()
                .find(|p| p.name.eq_ignore_ascii_case(trimmed))?
        };
        let ep = presets::make_endpoint(
            presets::protocol_name(prof.protocol),
            &prof.url,
            prof.api_key.clone(),
            prof.user_agent.as_deref(),
        )?;
        let c = Client::new(ep, model_id.to_string());
        c.set_max_retries(cfg.network_retries);
        if !r.session.is_empty() {
            c.set_session_id(&r.session);
        }
        Some(Arc::new(Source(c)))
    };

    let events = tx.clone();
    let in_executor = Arc::new(AtomicBool::new(false));
    let orch_tool_ids: Arc<Mutex<std::collections::HashMap<String, u64>>> =
        Arc::new(Mutex::new(std::collections::HashMap::new()));
    let next_orch_tool_id = Arc::new(std::sync::atomic::AtomicU64::new(900_000_000));
    let forward_event = Arc::new(move |event: LoopEvent| match event {
        LoopEvent::TurnDelta(text) if !text.is_empty() => {
            // Hidden working Executor (AGY style): Executor prose stays inside the collapsible
            // work block instead of duplicating a user-facing answer ahead of Planner.
            if in_executor.load(Ordering::Acquire) {
                let _ = events.send(json!({"thinking": text}));
            } else {
                let _ = events.send(json!({"delta": text}));
            }
        }
        LoopEvent::ReasoningDelta(text) if !text.is_empty() => {
            let _ = events.send(json!({"thinking": text}));
        }
        LoopEvent::StepStarted { step, .. } => {
            let _ = events.send(json!({"step": step}));
        }
        LoopEvent::ToolStarted { id, name, args_json }
            if name == flashagent_core::DELEGATE_EXECUTION_TOOL
                || name == flashagent_core::ESCALATE_TO_PLANNER_TOOL =>
        {
            let synth_id = next_orch_tool_id.fetch_add(1, Ordering::Relaxed);
            if let Ok(mut map) = orch_tool_ids.lock() {
                map.insert(id.clone(), synth_id);
            }
            let parsed: serde_json::Value =
                serde_json::from_str(args_json.trim()).unwrap_or_else(|_| json!({}));
            let (header, details) = if name == flashagent_core::DELEGATE_EXECUTION_TOOL {
                let brief = parsed
                    .get("brief")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                let mode = parsed
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("isolated")
                    .trim();
                let first_line = brief.lines().next().unwrap_or("").trim();
                let short = if first_line.chars().count() > 72 {
                    format!("{}…", first_line.chars().take(71).collect::<String>())
                } else {
                    first_line.to_string()
                };
                let hdr = if short.is_empty() {
                    format!("Делегирование ({mode})")
                } else {
                    short
                };
                (hdr, brief.to_string())
            } else {
                let reason = parsed
                    .get("reason")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                let hdr = if reason.is_empty() {
                    "Эскалация Планнеру".to_string()
                } else {
                    reason.lines().next().unwrap_or(reason).chars().take(72).collect()
                };
                (hdr, reason.to_string())
            };
            let _ = events.send(json!({
                "tool": name,
                "id": synth_id,
                "call": id,
                "header": header,
                "details": details,
                "cwd": "",
            }));
        }
        LoopEvent::ToolFinished { id, name, is_error, result, .. }
            if name == flashagent_core::DELEGATE_EXECUTION_TOOL
                || name == flashagent_core::ESCALATE_TO_PLANNER_TOOL =>
        {
            let synth_id = orch_tool_ids
                .lock()
                .ok()
                .and_then(|mut map| map.remove(&id));
            if let Some(synth_id) = synth_id {
                let out = result.unwrap_or_default();
                let trimmed = if out.chars().count() > 1200 {
                    format!("{}…", out.chars().take(1200).collect::<String>())
                } else {
                    out
                };
                let _ = events.send(json!({
                    "finished": synth_id,
                    "error": is_error,
                    "output": trimmed,
                    "unchanged": false,
                }));
            }
        }
        LoopEvent::Usage(u) => {
            let role = if in_executor.load(Ordering::Acquire) {
                "executor"
            } else {
                "planner"
            };
            let _ = events.send(json!({
                "usage": {
                    "prompt": u.prompt,
                    "completion": u.completion,
                    "cacheRead": u.cached,
                    "cacheWrite": u.cache_written,
                    "role": role,
                }
            }));
        }
        LoopEvent::SteeringInjected(text) => {
            let _ = events.send(json!({"steered": text}));
        }
        LoopEvent::RoleSwitched { role, provider, model, effort } => {
            in_executor.store(role.eq_ignore_ascii_case("executor"), Ordering::Release);
            let _ = events.send(json!({
                "role_switch": {
                    "role": role,
                    "provider": provider,
                    "model": model,
                    "effort": effort,
                }
            }));
        }
        _ => {}
    });

    let cancel = Arc::new(AtomicBool::new(false));
    let future = async {
        if let Some(preset) = orch_preset {
            if let (Some(p_src), Some(e_src)) = (
                make_role_source(&preset.planner.provider, &preset.planner.model),
                make_role_source(&preset.executor.provider, &preset.executor.model),
            ) {
                let cwd_str = r
                    .workspace
                    .as_deref()
                    .unwrap_or_else(|| std::path::Path::new("."))
                    .display()
                    .to_string();
                let platform = context::platform_label(&r);
                let local = flashagent_core::url_host(&r.url)
                    .is_some_and(|s| flashagent_core::is_local_host(&s));
                let detail = match r.prompt_tier.trim().to_lowercase().as_str() {
                    "compact" => flashagent_core::PromptDetail::Compact,
                    "standard" => flashagent_core::PromptDetail::Standard,
                    "full" => flashagent_core::PromptDetail::Full,
                    _ => flashagent_core::PromptDetail::auto(local, 0, "auto"),
                };
                let mut base_prompt_cfg = flashagent_core::SystemPromptConfig::new()
                    .with_cwd(cwd_str)
                    .with_platform(platform)
                    .with_local(local)
                    .with_detail(detail)
                    .with_personality(&cfg.personality);
                base_prompt_cfg.plan_available = false;
                base_prompt_cfg.room_directive = Some(context::mobile_session_directive(&r));
                let p_effort = if !preset.planner.thinking_effort.trim().is_empty() {
                    preset.planner.thinking_effort.trim().to_string()
                } else if !r.effort.is_empty() {
                    r.effort.clone()
                } else {
                    cfg.thinking_effort.clone()
                };
                let e_effort = if !preset.executor.thinking_effort.trim().is_empty() {
                    preset.executor.thinking_effort.trim().to_string()
                } else if !r.effort.is_empty() {
                    r.effort.clone()
                } else {
                    cfg.thinking_effort.clone()
                };
                let mut p_opts = flashagent_core::config::build_turn_options(&cfg, &p_effort);
                let mut e_opts = flashagent_core::config::build_turn_options(&cfg, &e_effort);
                if let Some(t) = r.temperature {
                    p_opts.temperature = Some(t.clamp(0.0, 2.0));
                    e_opts.temperature = Some(t.clamp(0.0, 2.0));
                }
                let orch_max_steps = if !r.goal.is_empty() {
                    max_steps
                } else {
                    Some(64)
                };
                let default_mode = if preset.default_mode.trim().is_empty() {
                    "isolated".to_string()
                } else {
                    preset.default_mode.trim().to_string()
                };
                let orch_cfg = flashagent_core::OrchestratorConfig {
                    planner: flashagent_core::OrchestratorRoleConfig {
                        source: p_src,
                        provider: preset.planner.provider.clone(),
                        model: preset.planner.model.clone(),
                        effort: p_effort.clone(),
                        context_capacity: preset.planner.context_window.unwrap_or(128_000),
                        supports_vision: true,
                        prompt_config: base_prompt_cfg
                            .clone()
                            .with_model(&preset.planner.model)
                            .with_effort(&p_effort),
                        turn_options: p_opts,
                        compactor: None,
                    },
                    executor: flashagent_core::OrchestratorRoleConfig {
                        source: e_src,
                        provider: preset.executor.provider.clone(),
                        model: preset.executor.model.clone(),
                        effort: e_effort.clone(),
                        context_capacity: preset.executor.context_window.unwrap_or(128_000),
                        supports_vision: true,
                        prompt_config: base_prompt_cfg
                            .with_model(&preset.executor.model)
                            .with_effort(&e_effort),
                        turn_options: e_opts,
                        compactor: None,
                    },
                    default_mode,
                    // Give Executor real autonomy to debug & fix routine compile/test failures
                    // and always hand LLM/network errors back to Planner for seamless recovery.
                    escalation_error_threshold: cfg.orchestrator.escalation_error_threshold.max(5),
                    fallback_to_planner_on_executor_error: true,
                    goal_max_planner_handoffs: cfg.orchestrator.goal_max_planner_handoffs,
                    max_steps: orch_max_steps,
                    max_tokens: None,
                    max_output_tokens,
                    time_budget,
                };
                let runner = flashagent_core::OrchestratorRunner::new(orch_cfg)
                    .with_planner_delegate_only(true);
                return runner
                    .run(
                        tools.clone(),
                        history.clone(),
                        cancel.clone(),
                        Some(steering),
                        forward_event.clone(),
                    )
                    .await;
            }
        }
        let agent = AgentLoop::with_steering(
            LoopConfig {
                max_steps,
                progress_recap_every: cfg
                    .personality
                    .progress_recaps
                    .then_some(flashagent_core::PROGRESS_RECAP_INTERVAL),
                max_output_tokens,
                time_budget,
                base_turn_options: options,
                ..Default::default()
            },
            cancel.clone(),
            steering,
        );
        agent
            .run(&*source, &*tools, history.clone(), move |ev| forward_event(ev))
            .await
    };

    tokio::pin!(future);
    let mut got_output = false;
    let result = loop {
        tokio::select! {
            result = &mut future => break result,
            Some(event) = rx.recv() => {
                got_output |= event.get("delta").is_some() || event.get("tool").is_some();
                emit(&mut w, event).await?;
            }
        }
    };
    while let Ok(event) = rx.try_recv() {
        got_output |= event.get("delta").is_some() || event.get("tool").is_some();
        emit(&mut w, event).await?;
    }

    if matches!(result, Ok((_, DoneReason::Completed))) {
        context::remember(&r, &history, start);
    }

    let end = match result {
        Ok((_, DoneReason::Completed)) if got_output => json!({"done": true}),
        Ok((_, DoneReason::StepLimit | DoneReason::TimeLimit | DoneReason::TokenBudget))
            if got_output =>
        {
            json!({"done": true})
        }
        Ok(_) => json!({"error": "incomplete"}),
        Err(LoopError::Llm {
            source: LlmError::Status { status, .. },
            ..
        }) => json!({"error": "http", "status": status}),
        Err(LoopError::Llm {
            source: LlmError::Stream { .. },
            ..
        }) => json!({"error": "incomplete"}),
        Err(_) => json!({"error": "provider"}),
    };
    emit(&mut w, end).await
}

pub async fn serve(mut stream: impl AsyncRead + AsyncWrite + Unpin) -> io::Result<()> {
    let raw = timeout(Duration::from_secs(15), async {
        let n = stream.read_u32().await? as usize;
        if n == 0 || n > 6 * 1024 * 1024 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut raw = vec![0; n];
        stream.read_exact(&mut raw).await?;
        Ok::<_, io::Error>(raw)
    })
    .await??;

    let req: Request = serde_json::from_slice(&raw)?;
    let (read, mut write) = tokio::io::split(stream);
    let pending = Arc::new(tools::Pending::default());
    let control = Arc::new(children::Control::default());
    let (steer_tx, steer_rx) = tokio::sync::mpsc::unbounded_channel();

    let incoming = {
        let pending = pending.clone();
        let control = control.clone();
        async move {
            let mut lines = BufReader::new(read).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Ok(input) = serde_json::from_str::<Input>(&line) {
                    match input {
                        Input::Approval(ans) => {
                            let _ = pending.resolve(ans);
                        }
                        Input::AdbResult { adb_result, exit, output } => {
                            let _ = pending.resolve_adb(adb_result, exit, output);
                        }
                        Input::Child(cmd) => control.send(cmd),
                        Input::Steering { steer } if !steer.trim().is_empty() => {
                            let _ = steer_tx.send(flashagent_core::Steer::text(steer));
                        }
                        _ => {}
                    }
                }
            }
        }
    };

    let serve_timeout_secs = if req.op == "chat" && !req.goal.trim().is_empty() {
        14_400
    } else if req.op == "chat" {
        7_200
    } else {
        360
    };
    let result = {
        let reply_fut = timeout(
            Duration::from_secs(serve_timeout_secs),
            reply(&mut write, req, pending, control, steer_rx),
        );
        tokio::pin!(reply_fut);
        tokio::pin!(incoming);
        let mut incoming_done = false;
        loop {
            tokio::select! {
                r = &mut reply_fut => break r,
                _ = &mut incoming, if !incoming_done => {
                    incoming_done = true;
                }
            }
        }
    };
    match result {
        Ok(r) => r,
        Err(_) => emit(&mut write, json!({"error": "timeout"})).await,
    }
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_dev_flashagent_mobile_NativeAgent_start(
    _env: *mut std::ffi::c_void,
    _this: *mut std::ffi::c_void,
    fd: i32,
) {
    use std::{
        os::{fd::FromRawFd, unix::net::UnixStream},
        sync::OnceLock,
    };
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    // SAFETY: Kotlin transfers sole ownership with ParcelFileDescriptor.detachFd().
    let stream = unsafe { UnixStream::from_raw_fd(fd) };
    if stream.set_nonblocking(true).is_err() {
        return;
    }
    let runtime = RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("mobile runtime")
    });
    runtime.spawn(async move {
        if let Ok(socket) = tokio::net::UnixStream::from_std(stream) {
            let _ = serve(socket).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_expose_all_flashagent_backends() {
        let v = presets::presets_json();
        let list = v["info"]["presets"].as_array().unwrap();
        assert!(list.len() >= 20);
        assert!(list.iter().any(|p| p["name"] == "LM Studio" && p["local"] == true));
        assert!(list.iter().any(|p| p["name"] == "Ollama" && p["protocol"] == "ollama"));
        assert!(list.iter().any(|p| p["name"] == "Anthropic" && p["protocol"] == "anthropic"));
        assert!(list.iter().any(|p| p["name"] == "Gemini" && p["protocol"] == "gemini"));
        assert!(list.iter().any(|p| p["name"] == "OpenCode Go"));
    }

    #[test]
    fn config_round_trip_saves_and_switches_providers() {
        let dir = tempfile::tempdir().unwrap();
        let saved = presets::save_provider(
            dir.path(),
            "Ollama",
            "ollama",
            "http://192.168.1.5:11434",
            "qwen3.6",
            None,
            None,
        )
        .unwrap();
        assert_eq!(saved["info"]["setupCompleted"], true);
        assert_eq!(saved["info"]["activeProvider"], "Ollama");
        assert_eq!(saved["info"]["activeModel"], "qwen3.6");

        let updated = presets::set_active(
            dir.path(),
            None,
            Some("gemma4"),
            Some("high"),
            Some(true),
            Some(true),
            Some(0.4),
        )
        .unwrap();
        assert_eq!(updated["info"]["activeModel"], "gemma4");
        assert_eq!(updated["info"]["effort"], "high");
        assert_eq!(updated["info"]["safeMode"], true);
        assert_eq!(updated["info"]["yoloEnabled"], true);
    }

    #[test]
    fn saved_credentials_resolves_key_for_matching_provider_only() {
        let dir = tempfile::tempdir().unwrap();
        presets::save_provider(
            dir.path(),
            "OpenCode Go",
            "openai",
            "https://opencode.ai/inference/go/v1",
            "deepseek-v4.1-flash",
            Some("sk-secret-key".to_string()),
            Some("FlashAgent-Mobile"),
        )
        .unwrap();
        let cfg = presets::load_config(Some(dir.path()));
        let (k, ua) = presets::saved_credentials(
            &cfg,
            "OpenCode Go",
            "https://opencode.ai/inference/go/v1/",
        );
        assert_eq!(k.as_deref(), Some("sk-secret-key"));
        assert_eq!(ua, Some("FlashAgent-Mobile"));

        // Must never leak saved key to an unrelated domain.
        let (other_k, _) =
            presets::saved_credentials(&cfg, "OpenCode Go", "https://other.example.com/v1");
        assert_eq!(other_k, None);
    }

    #[tokio::test]
    async fn mobile_reports_its_real_build_and_rejects_unknown_channels_offline() {
        async fn request(value: Value) -> Value {
            let (mut client, server) = tokio::io::duplex(4096);
            let data = serde_json::to_vec(&value).unwrap();
            client.write_u32(data.len() as u32).await.unwrap();
            client.write_all(&data).await.unwrap();
            serve(server).await.unwrap();
            let mut reply = Vec::new();
            client.read_to_end(&mut reply).await.unwrap();
            serde_json::from_slice(&reply).unwrap()
        }
        let info = request(json!({"op":"info"})).await;
        assert_eq!(info["info"]["version"], flashagent_svc::updater::current_version());
        let bad = request(json!({"op":"check_apk", "update_channel":"preview"})).await;
        assert_eq!(bad["error"], "settings");
    }

    #[tokio::test]
    async fn bounds_request_before_allocation() {
        let (mut a, b) = tokio::io::duplex(64);
        a.write_u32(10 * 1024 * 1024).await.unwrap();
        drop(a);
        assert!(serve(b).await.is_err());
    }
}
