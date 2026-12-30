//! Terminal client: wires backend, loop, tools and permissions in-process and
//! renders through `flashagent_tui`.

use std::io::IsTerminal;
use std::sync::atomic::{AtomicBool, Ordering};
use futures::FutureExt;
use std::sync::Arc;

use anyhow::Result;
use crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event,
    KeyboardEnhancementFlags, KeyCode, KeyEventKind, KeyModifiers, MouseEventKind,
    PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen};
use flashagent_core::{
    build_system_prompt, AgentLoop, AppConfig, ContextUsage, Decision, DoneReason, LlmSource,
    LoopConfig, LoopEvent, PermissionMode, PermissionState, PermissionedTools, SystemPromptConfig, ToolExec,
};
use flashagent_llm::{ChatMessage, LlmBackend};
use flashagent_tools::{BuiltinTools, BuiltinToolsConfig};
use flashagent_tui::i18n::tr;
use flashagent_tui::goal::{commit_goal_milestone, format_plan, GoalBudgets, GoalLedger, MILESTONE_COMMIT_INTERVAL};
use flashagent_tui::MascotMood;
use flashagent_tui::{
    clip_ansi, pad_box_row, render_session_saved_card, restore_line_color,
    visible_width, welcome_card, AutocompletePopup, ChatView, CompactionResult, ConfirmChoice, ConfirmSelect,
    ContextModal, LineKind, McpModal, McpModalAction, McpViewTab, PrefillTracker, QuestionRequest, ReasoningExpansion,
    RenderLine, SamplingAction, SamplingView, SelectItem, SelectMenu, SettingsAction, SettingsView,
    TuiGate, TuiQuestionGate, UiEvent,
};

mod render;
mod serve;
mod tokens;
mod backend;
mod menus;
mod notices;
mod persistent;
mod attachments;
mod sessions;
mod prompt_history;
mod export;
mod recap;
mod compact;
mod cards;
mod toolcheck_cli;
mod submit;
mod overlay_keys;
mod keys;
mod turns;
mod overlay;
mod memory_summary;
mod warm;
mod provider_switch;
mod tasks;
mod events;
use render::*;
use overlay::Overlay;
use tokens::*;
use backend::*;
use menus::*;
use notices::*;
use attachments::*;
use sessions::*;
use recap::*;
use memory_summary::*;
use compact::*;
use cards::*;
use toolcheck_cli::*;
use provider_switch::ProviderSwitch;
use overlay_keys::navigate_menu;
// The card a finished child leaves in the transcript waits in `App`, so the
// type is named here as well as in the module that fills it.
use tasks::PendingSubagentCard;

#[derive(Default, Clone)]
struct QuestionUiState {
    selected_index: usize,
    write_in_text: flashagent_tui::Composer,
    is_writing: bool,
    selected_indices: std::collections::BTreeSet<usize>,
}

async fn cli_start(config: &mut AppConfig) -> Result<Option<(bool, bool, SessionStart, Option<String>)>> {
    let mut force_setup = false;
    let mut skip_trust = false;
    let mut session_start = SessionStart::New;
    let mut tool_test: Option<bool> = None;
let mut tool_test_scenario: Vec<String> = Vec::new();
let mut tool_test_json: Option<String> = None;
let mut tool_test_repeat: usize = 1;
    let (mut cli_url, mut cli_model) = (None, None);
    let mut cli_orchestrator: Option<String> = None;
    let mut cli_prompt: Option<String> = None;
    let mut args = std::env::args().skip(1).peekable();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--url" => cli_url = args.next(),
            "--model" => cli_model = args.next(),
            "--orchestrator" => cli_orchestrator = args.next(),
            "-p" | "--prompt" => cli_prompt = args.next(),
            "-v" | "--version" => {
                println!("FlashAgent {}", flashagent_svc::updater::current_version());
                return Ok(None);
            }
            "--licenses" => {
                // Standalone binaries and the updater can ship without a directory of notices.
                print!("{}\n{}\n{}",
                    include_str!("../../../LICENSE"),
                    include_str!("../../llm/src/tokenizer/README.md"),
                    include_str!("../../llm/src/tokenizer/LICENSE-APACHE"));
                return Ok(None);
            }
            "--resume" | "-r" => {
                // Without an id: pick from this folder's sessions.
                session_start = match args.next_if(|next| !next.starts_with('-')) {
                    Some(id) => SessionStart::Resume(id),
                    None => SessionStart::Pick,
                };
            }
            "--continue" | "-c" => session_start = SessionStart::Continue,
            "--uninstall" => {
                // `-y` anywhere takes every default, for scripts.
                let assume_yes = std::env::args().any(|a| a == "-y" || a == "--yes");
                if let Err(e) = flashagent_svc::uninstall::run_interactive(assume_yes) {
                    eprintln!("Uninstall stopped: {e}");
                    std::process::exit(1);
                }
                return Ok(None);
            }
            "--update" => {
                if flashagent_svc::updater::is_dev_mode() {
                    println!("In-app updater is disabled in development mode (running from source repository or cargo target build).");
                    println!("To update your dev build, pull latest git commits and run `cargo build --release`.");
                    return Ok(None);
                }
                println!("Checking for updates on {} channel...", config.update_channel.label());
                match flashagent_svc::updater::check_for_updates(config.update_channel, flashagent_svc::updater::DEFAULT_RELEASES_API).await {
                    Ok(flashagent_svc::updater::UpdateStatus::UpdateAvailable { target, asset_name, download_url, is_downgrade, checksums_url, .. }) => {
                        let op = if is_downgrade { "Downgrading" } else { "Updating" };
                        println!("{op} FlashAgent to {target} (downloading {asset_name})...");
                        let path = flashagent_svc::updater::download_and_apply(&download_url, &asset_name, checksums_url.as_deref()).await?;
                        println!("Update successfully installed to {}", path.display());
                    }
                    Ok(flashagent_svc::updater::UpdateStatus::UpToDate { current, channel }) => {
                        println!("FlashAgent {current} is already up to date on {} channel.", channel.label());
                    }
                    Err(e) => {
                        eprintln!("Update check failed: {e}");
                    }
                }
                return Ok(None);
            }
            "--channel" => {
                if let Some(val) = args.next() {
                    match val.to_lowercase().as_str() {
                        "stable" | "v" => config.update_channel = flashagent_core::config::UpdateChannel::Stable,
                        "beta" | "b" => config.update_channel = flashagent_core::config::UpdateChannel::Beta,
                        other => anyhow::bail!("invalid channel: {other} (use stable or beta)"),
                    }
                    let _ = config.save();
                    println!("Release channel set to {}", config.update_channel.label());
                    return Ok(None);
                } else {
                    println!("Current channel: {}", config.update_channel.label());
                    return Ok(None);
                }
            }
            "--tool-test" => tool_test = Some(false),
            "--all-models" => tool_test = Some(true),
            "--repeat" => {
                tool_test.get_or_insert(false);
                let Some(times) = args.next().and_then(|v| v.parse::<usize>().ok()) else {
                    anyhow::bail!("--repeat needs a number of runs, as in --repeat 3");
                };
                tool_test_repeat = times.clamp(1, 20);
            }
            "--scenario" => {
                tool_test.get_or_insert(false);
                let Some(key) = args.next() else { anyhow::bail!("--scenario needs a scenario key, as in --scenario long_stream") };
                tool_test_scenario.push(key.to_string());
            }
            "--json" => {
                tool_test.get_or_insert(false);
                let Some(path) = args.next() else { anyhow::bail!("--json needs a file to write the results to") };
                tool_test_json = Some(path.to_string());
            }
            "--setup" => force_setup = true,
            "-y" | "--yes" => skip_trust = true,
            "-h" | "--help" => {
                println!("FlashAgent TUI\n\nUsage: flashagent [OPTIONS]\n\nOptions:\n  -v, --version        Print version\n  --licenses           Print FlashAgent and Qwen4 vocabulary licenses\n  --update             Check and apply updates\n  --channel <name>     Switch release channel (stable, beta)\n  --model <name>       Model to use, or orchestrator:<preset>\n  --orchestrator <name>  Activate a saved dual-model orchestrator preset\n  -p, --prompt <text>  Run one non-interactive prompt to completion and print output\n  --url <endpoint>     Talk to this server for this run only (saved providers: /provider)\n  --setup              Run first-time setup wizard\n  --tool-test [--all-models]  Check whether the model can drive tools
      --scenario <key>  Check one scenario (repeatable)
      --json <file>      Write the full results as JSON to a file\n  -r, --resume [id]    Resume a saved session (without an id: pick one from this folder)\n  -c, --continue       Continue the latest session in this folder\n  -y, --yes            Skip directory trust confirmation\n  --uninstall [-y]     Remove FlashAgent; asks what data to delete (-y: take the defaults)\n  -h, --help           Show this help message");
                return Ok(None);
            }
            other => anyhow::bail!("usage: flashagent [-v] [--update] [--channel <stable|beta>] [--model <name>] [--orchestrator <name>] [-p|--prompt <text>] [--url http://host/v1] [--tool-test [--all-models] [--scenario <key>] [--json <file>]] [--setup] [-r|--resume [id]] [-c|--continue] [-y|--yes] (got {other})"),
        }
    }

    // After every flag is read, so their order does not matter: the model goes
    // to the server this run uses.
    if let Some(url) = cli_url {
        config.use_url_for_this_run(&url);
    }
    if let Some(model) = cli_model {
        if let Some(orch_name) = model.strip_prefix("orchestrator:") {
            let Some(preset) = config.orchestrator_preset(orch_name) else {
                anyhow::bail!("unknown orchestrator preset: {orch_name}");
            };
            config.active_orchestrator = Some(preset.name.clone());
        } else if cli_orchestrator.is_none() && config.run_provider.is_none() {
            if let Some(preset) = config.orchestrator_preset(&model) {
                config.active_orchestrator = Some(preset.name.clone());
            } else {
                config.active_orchestrator = None;
                config.active_profile_mut().model = model;
            }
        } else {
            config.active_profile_mut().model = model;
        }
    }
    if let Some(orch_name) = cli_orchestrator {
        let Some(preset) = config.orchestrator_preset(&orch_name) else {
            anyhow::bail!("unknown orchestrator preset: {orch_name}");
        };
        config.active_orchestrator = Some(preset.name.clone());
    }

    if let Some(all_models) = tool_test {
        let code = run_tool_check_cli(config, all_models, tool_test_scenario, tool_test_json, tool_test_repeat).await;
        std::process::exit(code);
    }

    Ok(Some((force_setup, skip_trust, session_start, cli_prompt)))
}

async fn startup_screens(config: &mut AppConfig, force_setup: bool) -> Option<bool> {
    // The screens before the chat (setup, release notes, trust) wear the chosen
    // look too.
    flashagent_tui::theme::set_config(config);
    flashagent_tui::anim::set_enabled(config.animations);
    // Carried into the first conversation: the screen it was printed on is about
    // to be cleared.
    let mut ran_setup = false;
    let mut probe_tools = false;
    // A run that already knows where to go does not get asked where that is.
    // `--url` and `--model` answer the wizard's questions before it opens, and
    // asking a person who has just typed both to type them again in a form is
    // the wizard being noticed rather than being needed.
    let already_answered = !force_setup && config.is_ready_to_run(|k| std::env::var(k).ok());
    if (!config.setup_completed || force_setup) && !already_answered && std::io::stdout().is_terminal() {
        probe_tools = flashagent_tui::wizard::run_startup_wizard(config).await.ok()??;
        // Nothing new to show: stamp the version so the next update has a baseline.
        config.last_seen_version = Some(flashagent_svc::updater::current_version().to_string());
        let _ = config.save();
        ran_setup = true;
    } else if already_answered && !config.setup_completed {
        // Skipped, so the next launch must not ask either.
        config.setup_completed = true;
        let _ = config.save();
    }

    // Once, after the binary moved forward, show what arrived. Never right after
    // the first setup: there is nothing new to someone who just arrived.
    if std::io::stdout().is_terminal() && !ran_setup {
        let now = flashagent_svc::updater::current_version();
        let news = match config.last_seen_version.as_deref() {
            Some(seen) => flashagent_tui::whatsnew::since(Some(seen), now),
            None if config.setup_completed => flashagent_tui::whatsnew::latest(1),
            None => Vec::new(),
        };
        if config.last_seen_version.as_deref() != Some(now) {
            config.last_seen_version = Some(now.to_string());
            let _ = config.save();
        }
        if !news.is_empty() {
            let _ = flashagent_tui::whatsnew::run(news, now).await;
        }
    }

    Some(probe_tools)
}

struct BackendStartup {
    source: Arc<BackendSource>,
    model: String,
    context_display: Option<String>,
    context_capacity: usize,
    cwd_display: String,
    cwd: std::path::PathBuf,
    /// The directory the app was started in is gone; the home folder stood in
    /// for it, and the user was told.
    cwd_missing: bool,
    initial_effort: String,
    available_models: Vec<String>,
    first_run_verdict: Option<String>,
    pending_discovery: Option<tokio::task::JoinHandle<Option<flashagent_llm::ServerDiscovery>>>,
}

/// The directory the app starts in. A directory that was deleted while the
/// terminal sat in it is not a reason to die: the home folder is, and the
/// trust screen still asks about it.
fn start_directory(current: std::io::Result<std::path::PathBuf>) -> (std::path::PathBuf, bool) {
    match current {
        Ok(dir) => (dir, false),
        Err(_) => {
            let home = std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(std::path::PathBuf::from)
                .filter(|p| p.is_dir())
                .unwrap_or_else(|| std::path::PathBuf::from("."));
            (home, true)
        }
    }
}

async fn prepare_backend(config: &mut AppConfig, mut skip_trust: bool, probe_tools: bool) -> Result<Option<BackendStartup>> {
    let mut first_run_verdict: Option<String> = None;
    let endpoint = config.endpoint();
    let url = endpoint.url.clone();
    let mut model = config.active_profile().model.clone();

    if std::env::var("FLASHAGENT_TRUST_DIR").is_ok() {
        skip_trust = true;
    }

    // Discovery starts now, so models, context window and presets are known by
    // the time the startup screen is done.
    let backend_initial = flashagent_llm::Client::new(endpoint.clone(), &model);
    // Half a second is right for a server on this machine, where the answer is
    // already in memory, and badly wrong for one across the internet:
    // OpenRouter lists hundreds of models and answers in about two seconds, so
    // the app used to give up, carry on knowing nothing ("Context: not known
    // yet") and leave the mascot saying the server was dead while it was
    // answering perfectly well. The wait is bounded by discovery's own timeout
    // either way, so a server that is truly gone still reaches the prompt.
    let remote =
        flashagent_core::url_host(&endpoint.url).is_some_and(|host| !flashagent_core::is_local_host(&host));
    let mut discovery_task = tokio::spawn(async move {
        backend_initial.discover_server().await
    });

    let (mut cwd, cwd_missing) = start_directory(std::env::current_dir());
    if config.is_directory_trusted(&cwd) {
        skip_trust = true;
    }

    if !skip_trust && std::io::stdout().is_terminal() {
        let action = flashagent_tui::startup::run_trust_screen(&mut cwd).await?;
        if action == flashagent_tui::StartupAction::Quit {
            discovery_task.abort();
            return Ok(None);
        }
        config.trust_directory(&cwd);
        let _ = config.save();
    }

    if probe_tools {
        // Whether the model can drive tools decides whether anything works. Asked
        // after the trust question, which is instant, so nobody waits for a check
        // before being asked where they are.
        first_run_verdict = first_run_tool_check(config).await;
    }

    // Leaked once so the spawned loop can hold &'static references; the process
    // is the session.
    let keyed = endpoint.api_key.is_some();
    let backend = flashagent_llm::Client::new(endpoint, &model);
    backend.set_max_retries(config.network_retries);
    flashagent_tui::autocomplete::set_provider_names(flashagent_tui::providers::completion_entries(config));
    flashagent_tui::autocomplete::set_theme_names(config);
    backend.set_user_sampling(config.sampling_preset == flashagent_core::config::SamplingPreset::Custom);

    // How long startup waits for the server to say what it runs. Half a second is
    // right for a server on this machine, where the answer is already in memory,
    // and badly wrong for one across the internet: OpenRouter lists hundreds of
    // models and answers in about two seconds, so the app used to give up, carry
    // on knowing nothing ("Context: not known yet") and leave the mascot saying
    // the server was dead while it was answering perfectly well. The wait is
    // bounded by discovery's own timeout either way, so a server that is truly
    // gone still gets to the prompt on its own.
    let startup_timeout = if remote {
        std::time::Duration::from_secs(15)
    } else if model.is_empty() {
        std::time::Duration::from_millis(2000)
    } else {
        std::time::Duration::from_millis(500)
    };
    let (discovery, pending_discovery) = match tokio::time::timeout(startup_timeout, &mut discovery_task).await {
        Ok(res) => (res.unwrap_or(None), None),
        Err(_) => (None, Some(discovery_task)),
    };

    // No model given: the loaded one, else the first; a partial name is matched to its full id.
    model = flashagent_tui::providers::model_after_switch(&model, discovery.as_ref(), keyed);
    backend.set_model(&model);
    // Startup discovered through another backend; this one sends the turns and
    // must know the result from its first request.
    if let Some(ref disc) = discovery {
        backend.adopt_discovery(disc);
    }
    if !model.is_empty() {
        config.active_profile_mut().model = model.clone();
    }

    // With another provider saved, the app opens anyway: /provider reaches it.
    let elsewhere = config.providers.iter().any(|p| !p.same_server(config.active_profile()));
    if model.is_empty() && !elsewhere {
        anyhow::bail!(
            "No model specified and could not connect to LLM server at {url} to auto-detect a loaded model.\n\
             Please start your server (e.g. LM Studio on port 1234) or run with --model <name> or --setup."
        );
    }

    let active_model_info = discovery.as_ref().and_then(|d| d.model(&model).cloned());

    let context_display = active_model_info.as_ref().and_then(|m| m.context_display());
    let context_capacity = active_model_info.as_ref().and_then(|m| m.prompt_budget()).or(config.active_profile().context_window).unwrap_or(0);

    let available_models: Vec<String> = discovery
        .as_ref()
        .map(|d| d.models.iter().map(|m| m.id.clone()).collect())
        .unwrap_or_default();

    let profile = backend.profile().or_else(|| active_model_info.as_ref().map(|m| m.thinking.clone()));

    let initial_effort = if !config.thinking_effort.is_empty() && config.thinking_effort != "default" {
        config.thinking_effort.clone()
    } else if let Some(ref p) = profile {
        // Only the server saying the model cannot reason means off; silence leaves
        // the model's default.
        if !p.supported && !p.is_unreported() {
            "off".to_string()
        } else {
            "auto".to_string()
        }
    } else {
        "auto".to_string()
    };
    let source: Arc<BackendSource> = Arc::new(BackendSource(backend));
    let initial_effort = if persistent::hosted(&source) { persistent::native_level(&initial_effort).into() } else { initial_effort };
    flashagent_tui::autocomplete::set_flash_inference(persistent::hosted(&source));
    let cwd_display = display_cwd(&cwd);

    Ok(Some(BackendStartup { source, model, context_display, context_capacity, cwd_display, cwd, cwd_missing, initial_effort, available_models, first_run_verdict, pending_discovery }))
}

/// How many characters the plan of the project may take in the prompt. A
/// thousand tokens is a lot of prefill for a map: enough to name the folders
/// and the files that matter, and no more.
/// Compact project overview budget (~450 tokens max) so first-turn context stays lean.
const PLAN_CHARS: usize = 2_000;

/// Set when tmux was asked for xterm's `modifyOtherKeys`, so the matching
/// reset goes out on the way back to the shell and not before.
static TMUX_MODIFIED_KEYS: AtomicBool = AtomicBool::new(false);

/// True when tmux says modified keys are reported at all and that the report
/// arrives in the `csi-u` form. tmux's `xterm` form is `CSI 27;mod;key~`,
/// which crossterm does not parse, so it must not be asked for.
fn tmux_forwards_extended_keys(report: &str) -> bool {
    let mut fields = report.split_whitespace();
    let keys = fields.next().unwrap_or_default();
    let format = fields.next().unwrap_or_default();
    matches!(keys, "on" | "always") && format == "csi-u"
}

/// tmux up to 3.8 does not know the kitty protocol: it reports a modified key
/// only after an application asks for xterm's `modifyOtherKeys` mode, and only
/// when its own options say to. Asked for only when the report will be in the
/// `csi-u` form, which reaches the reader as the same `CSI … u` sequence a
/// kitty-aware terminal sends.
fn ask_tmux_for_modified_keys() -> bool {
    if std::env::var_os("TMUX").is_none() {
        return false;
    }
    let Ok(out) = std::process::Command::new("tmux")
        .args(["display-message", "-p", "#{extended-keys} #{extended-keys-format}"])
        .stdin(std::process::Stdio::null())
        .output()
    else {
        return false;
    };
    if !tmux_forwards_extended_keys(&String::from_utf8_lossy(&out.stdout)) {
        return false;
    }
    use std::io::Write;
    let _ = std::io::stdout().write_all(b"\x1b[>4;2m");
    let _ = std::io::stdout().flush();
    true
}

fn release_tmux_modified_keys() {
    if !TMUX_MODIFIED_KEYS.swap(false, Ordering::Relaxed) {
        return;
    }
    use std::io::Write;
    let _ = std::io::stdout().write_all(b"\x1b[>4;0m");
    let _ = std::io::stdout().flush();
}

/// Shift+Enter reaches an application as plain Enter unless the terminal
/// speaks the kitty keyboard protocol. `DISAMBIGUATE_ESCAPE_CODES` is enough
/// for that: the terminal then reports Enter, Tab and Backspace as
/// `CSI … u` with the shift in the modifier field, and leaves printable keys
/// as the text they are.
///
/// `REPORT_ALL_KEYS_AS_ESCAPE_CODES` is deliberately not used. It makes the
/// terminal send every key as `CSI key-code;modifiers u` with the *unshifted*
/// key code, and the shifted character only in a second field that crossterm
/// 0.28 does not read. The result was that `~` arrived as a backtick with a
/// shift modifier, and Caps Lock, which the terminal reports the same way,
/// stopped working: the typed character came out unshifted.
fn enable_enhanced_keys() {
    let _ = crossterm::execute!(
        std::io::stdout(),
        PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
    );
    TMUX_MODIFIED_KEYS.store(ask_tmux_for_modified_keys(), Ordering::Relaxed);
}

/// Pops one level of the flags pushed above, so a terminal that shares its
/// screen with the shell does not keep the enhanced encoding after exit.
fn restore_enhanced_keys() {
    release_tmux_modified_keys();
    let _ = crossterm::execute!(std::io::stdout(), PopKeyboardEnhancementFlags);
}

/// The crash hook, and whether it may write a report: a report holds a
/// backtrace and the paths of the machine, so it is written only when the
/// owner has asked for it (Settings → General → Crash reports).
fn install_crash_hook(reports_enabled: bool) {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        flashagent_tui::screen::set_progress(flashagent_tui::screen::Progress::None);
        restore_enhanced_keys();
        let _ = crossterm::execute!(
            std::io::stdout(),
            crossterm::cursor::Show,
            DisableMouseCapture,
            DisableBracketedPaste,
            LeaveAlternateScreen,
        );
        let _ = crossterm::terminal::disable_raw_mode();
        eprintln!(
            "\x1b[1;38;2;230;110;95m{}\x1b[0m",
            flashagent_tui::i18n::tr("FlashAgent encountered an unexpected crash.")
        );
        if reports_enabled {
            let log_content = format!(
                "FlashAgent Crash Report\nVersion: {}\nTime: {:?}\nPanic: {}\nBacktrace:\n{:?}\n\nPlease report this issue at: https://github.com/flashback7766/FlashAgent/issues\n",
                flashagent_svc::updater::current_version(),
                std::time::SystemTime::now(),
                info,
                std::backtrace::Backtrace::capture()
            );
            // Never into the user's project directory.
            let log_path = flashagent_home_dir()
                .map(|d| {
                    let _ = std::fs::create_dir_all(&d);
                    d.join("crash.log")
                })
                .unwrap_or_else(|| std::env::temp_dir().join("flashagent-crash.log"));
            let _ = std::fs::write(&log_path, log_content);
            eprintln!("Crash report written to {}. Please submit an issue at: https://github.com/flashback7766/FlashAgent/issues", log_path.display());
        } else {
            // Nothing is written without being asked for: a backtrace holds
            // the paths of the machine it was taken on.
            eprintln!("No crash report was written. Turn on \"Crash reports\" in Settings if you want one.");
        }
        default_hook(info);
    }));

}

/// Set `FLASHAGENT_TRACE=1`: every start-up phase appends a line to
/// `<home>/.flashagent/startup-trace.log`, stamped with the seconds since the
/// process began. A start-up that hangs on a machine nobody can sit at is
/// otherwise a blank screen with nothing to report. Off by default, and the
/// check costs a getenv.
pub(crate) fn trace(phase: &str) {
    use std::io::Write as _;
    use std::sync::OnceLock;
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    if std::env::var_os("FLASHAGENT_TRACE").is_none() {
        return;
    }
    let start = START.get_or_init(std::time::Instant::now);
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).unwrap_or_default();
    let dir = std::path::PathBuf::from(home).join(".flashagent");
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("startup-trace.log")) {
        let _ = writeln!(f, "{:>8.3}s  {phase}", start.elapsed().as_secs_f64());
    }
}

/// Watch from the first interactive screen. The tool registry arrives later,
/// after the folder and MCP questions, before a shell command can start.
#[cfg(unix)]
fn watch_terminal() -> tokio::sync::oneshot::Sender<Arc<BuiltinTools>> {
    use tokio::signal::unix::{signal, SignalKind};
    let (send, mut registry) = tokio::sync::oneshot::channel::<Arc<BuiltinTools>>();
    let tty = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    tokio::spawn(async move {
        let (Ok(mut hup), Ok(mut term)) = (signal(SignalKind::hangup()), signal(SignalKind::terminate())) else { return };
        let code = tokio::select! {
            _ = hup.recv() => 129,
            _ = term.recv() => 143,
            // A detached PTY may deliver no SIGHUP. On Linux crossterm
            // can spin in the input reader, so check on another task.
            _ = async {
                loop {
                    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                    if !std::io::stdin().is_terminal() { break; }
                }
            }, if tty => 129,
        };
        if let Ok(tools) = registry.try_recv() {
            // Background commands run in their own process groups and
            // could otherwise survive the client, holding their ports.
            tools.shells().stop_all();
            restore_enhanced_keys();
        }
        // A SIGTERM may leave the terminal in raw mode on the alternate screen.
        let _ = crossterm::execute!(std::io::stdout(), crossterm::cursor::Show, DisableMouseCapture, DisableBracketedPaste, LeaveAlternateScreen);
        let _ = crossterm::terminal::disable_raw_mode();
        std::process::exit(code);
    });
    send
}

#[tokio::main(flavor = "multi_thread", worker_threads = 4)]
async fn main() -> Result<()> {
    flashagent_svc::updater::remove_stale_backups_beside_exe();
    trace("main: start");
    let mut config = AppConfig::load();
    trace("main: config loaded");
    if std::env::args().any(|a| a == "--serve") {
        let mut port = 8081u16;
        let mut dir = None;
        let mut prompt = None;
        let mut mode = None;
        let mut effort = None;
        let mut context_cap = None;
        let mut compact_at = None;
        let mut disable = None;
        let mut no_ask = false;
        let mut vision = false;
        let mut profile = None;
        let mut args = std::env::args().skip(1).peekable();
        while let Some(a) = args.next() {
            match a.as_str() {
                "--port" => port = args.next().and_then(|v| v.parse().ok()).unwrap_or(port),
                "--dir" => dir = args.next().map(std::path::PathBuf::from),
                // One server per deployment: the dev room gets the whole
                // prompt, a report room runs on the compact one; the
                // reasoning effort is the room's, not the config's.
                "--prompt" => prompt = args.next(),
                "--mode" => mode = args.next(),
                "--effort" => effort = args.next(),
                // A room's window can be smaller than the model's: the users'
                // room runs 65k with compaction at 55k, so a long community
                // day cannot blow the budget.
                "--context-cap" => context_cap = args.next().and_then(|v| v.parse().ok()),
                "--compact-at" => compact_at = args.next().and_then(|v| v.parse().ok()),
                // A room's brain does not need the whole toolbox: no
                // subagents, no plan, no edit — each one is a failure mode.
                "--disable" => disable = args.next(),
                // The bot runs unattended: an approval card nobody answers is
                // a hang, so a would-be question becomes a refusal.
                "--no-ask" => no_ask = true,
                // The gateway's model list can be stale about images; the
                // room still needs its stickers and GIFs seen.
                "--vision" => vision = true,
                // One flag for a Telegram room: tier, gate, toolset, caps and
                // language come from the profile's constants, the scattered
                // flags stay for overrides.
                "--profile" => profile = args.next(),
                _ => {}
            }
        }
        return crate::serve::run_serve(
            config,
            crate::serve::ServeOpts {
                port,
                dir,
                prompt,
                mode,
                effort,
                context_cap,
                compact_at,
                disable,
                no_ask,
                vision,
                profile,
            },
        )
        .await
        .map(|_| ());
    }
    flashagent_tui::i18n::set(flashagent_tui::i18n::Lang::from_code(&config.interface_language));
    let Some((force_setup, skip_trust, session_start, cli_prompt)) = cli_start(&mut config).await? else { return Ok(()) };
    trace("main: command line read");
    #[cfg(unix)]
    let terminal = watch_terminal();

    let probe_tools = if cli_prompt.is_some() {
        false
    } else {
        let Some(ran) = startup_screens(&mut config, force_setup).await else { return Ok(()) };
        ran
    };
    trace("main: startup screens done");
    trace("main: preparing the backend");
    let Some(BackendStartup { source, mut model, context_display, mut context_capacity, cwd_display, cwd, cwd_missing, mut initial_effort, available_models, first_run_verdict, pending_discovery }) =
        prepare_backend(&mut config, skip_trust || cli_prompt.is_some(), probe_tools).await? else { return Ok(()) };
    trace("main: backend ready");

    let gate = TuiGate::new();
    let question_gate = TuiQuestionGate::new();
    trace("main: mcp manager");
    // Reading a project's `.mcp.json` is two lookups in the working folder,
    // and a folder can answer them for minutes (a backup dump of millions of
    // entries, a disk that is failing). The lookups run behind a clock; a
    // folder that cannot answer in two seconds answers with no MCP servers
    // this session rather than with a blank screen.
    let mcp_manager = {
        let cwd = cwd.clone();
        match tokio::time::timeout(
            std::time::Duration::from_secs(2),
            tokio::task::spawn_blocking(move || flashagent_tools::mcp::McpManager::new(cwd)),
        )
        .await
        {
            Ok(Ok(manager)) => manager,
            _ => {
                trace("main: the project folder did not answer; no mcp servers this session");
                flashagent_tools::mcp::McpManager::new(std::env::temp_dir())
            }
        }
    };
    trace("main: mcp manager ready");
    // A project's `.mcp.json` can start a program, so the owner is asked
    // before it runs. The answer is remembered, unless the safe mode is on:
    // there, nothing runs without a question every time.
    let (allowed, startup_key) = approve_project_mcp_servers(&mut config, &mcp_manager, &cwd).await;
    trace("main: mcp servers answered");
    mcp_manager.set_allowed(allowed.iter().cloned().collect());
    let mcp_bg = mcp_manager.clone();
    tokio::spawn(async move {
        mcp_bg.start_enabled_servers().await;
    });

    // A config that still names YOLO after the switch was turned off is not
    // trusted with it: the mode needs its own permission, every launch.
    if config.permission_mode.is_yolo() && !config.yolo_mode {
        config.permission_mode = flashagent_core::PermissionMode::AcceptEdits;
    }
    let active_gate: Arc<dyn flashagent_core::ApprovalGate> = if cli_prompt.is_some() {
        Arc::new(HeadlessGate { auto_approve: skip_trust })
    } else {
        gate.clone()
    };
    let perm_mode = if cli_prompt.is_some() && skip_trust {
        flashagent_core::PermissionMode::Bypass
    } else {
        config.permission_mode
    };
    let state = Arc::new(PermissionState::new(perm_mode, active_gate));
    // Files outside this folder are never read or written on a mode's say alone.
    state.set_project_root(cwd.clone());
    trace("main: project root set");
    // Only the MCP config (`read_only`, `read_only_tools`) marks external tools as reads.
    let hint_mgr = mcp_manager.clone();
    state.set_read_only_hint(Arc::new(move |tool: &str| hint_mgr.is_tool_read_only(tool)));
    // The tools that are off: the ones the owner switched off, and the ones
    // the safe mode takes away.
    let mut disabled_tools = config.disabled_tools.clone();
    if config.safe_mode {
        for name in flashagent_tui::tools_view::SAFE_MODE_TOOLS {
            if !disabled_tools.iter().any(|n| n == name) {
                disabled_tools.push(name.to_string());
            }
        }
    }
    let tools_arc: Arc<BuiltinTools> = Arc::new(BuiltinTools::new(BuiltinToolsConfig {
        cwd: cwd.clone(),
        // A configured Brave key takes priority over keyless search.
        brave_api_key: std::env::var("BRAVE_API_KEY").ok().filter(|k| !k.trim().is_empty()),
        question_gate: Some(question_gate.clone()),
        is_goal_mode: None,
        web_enabled: Some(config.web_tools),
        mcp_manager: Some(mcp_manager.clone()),
        // The tools the owner has switched off, and the ones the safe mode
        // takes away: not offered, and refused.
        disabled_tools: Some(disabled_tools.clone()),
        // The real home: this is the app, not a test.
        home: None,
        // The terminal has no chat to reply into; only `--serve` enables it.
        chat_enabled: false,
        // The terminal talks to nobody's bot: the bridge is a serve-profile thing.
        tg_bridge: None,
        // The terminal keeps its own GitHub habits; the tool rides serve profiles.
        github: None,
    })?);
    trace("main: tools built");
    #[cfg(unix)]
    let _ = terminal.send(tools_arc.clone());
    // The built-in toolset plus `spawn_agent`. The two channels are made here,
    // before the toolset that needs them, and the app's event loop reads them:
    // a running child's steps go to the screen, and a finished child's answer
    // becomes a notice the model reads without anyone asking for it.
    let (agent_tx, agent_events) = tokio::sync::mpsc::unbounded_channel();
    let (composite, agent_finished, agent_control) =
        flashagent_tools::agent_tools(tools_arc.clone(), source.clone(), state.clone(), Some(agent_tx));
    trace("main: agent tools built");
    let perm: &'static PermissionedTools =
        Box::leak(Box::new(PermissionedTools::new(Arc::new(composite), Some(tools_arc.clone()), state.clone())));
    // The three tools only the top has are not the built-in ones, so the
    // permission layer is where their switch is kept.
    perm.set_disabled_tools(disabled_tools.clone());
    // The standing permissions the owner gave in an earlier run. They are
    // remembered, not asked for again every morning.
    perm.set_rules(config.always_rules.clone());

    let orchestrator_executor = init_active_orchestrator(
        &config,
        &source,
        &tools_arc,
        &mut model,
        &mut context_capacity,
        &mut initial_effort,
    )
    .await;
    sync_subagents_on(&config, &source, orchestrator_executor.as_ref(), &agent_control);

    // Project and global memory docs, injected into the system prompt.
    let home = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).map(std::path::PathBuf::from).unwrap_or_default();
    // The indexes come from the two stores; the user's rules are read the
    // same way. The budget is in the tokens of the model that will read it.
    // The project's rules are lookups in the working folder, and a folder can
    // take minutes to answer one — a backup dump of millions of entries did,
    // holding the whole start-up in the kernel with a blank screen. Behind a
    // clock, a folder that cannot answer costs its rules, not the interface.
    trace("main: reading memory");
    let (memory_block, memory_docs) = {
        let (c, h) = (cwd.clone(), home.clone());
        let docs = match tokio::time::timeout(
            std::time::Duration::from_secs(2),
            tokio::task::spawn_blocking(move || flashagent_core::memory::memory_docs(&c, &h)),
        ).await {
            Ok(Ok(found)) => found,
            _ => {
                trace("main: the project folder did not answer; global memory only this session");
                flashagent_core::memory::memory_docs(&std::env::temp_dir(), &home)
            }
        };
        // Only the folder walk is timed. A cold tokenizer can take longer than
        // two seconds under load and must never discard already-read rules.
        (flashagent_core::memory::injection_block(&model, &docs, config.token_budget), docs.len())
    };
    trace("main: memory read");

    if let Some(prompt_text) = cli_prompt {
        let exit_code = run_headless_prompt(
            &config,
            source,
            orchestrator_executor,
            perm,
            &tools_arc,
            &cwd,
            &cwd_display,
            &memory_block,
            &model,
            &initial_effort,
            context_capacity,
            &prompt_text,
        )
        .await;
        tools_arc.shells().stop_all();
        if exit_code != 0 {
            std::process::exit(exit_code);
        }
        return Ok(());
    }

    // The interface language before anything renders; the system prompt is
    // not part of it.
    install_crash_hook(config.crash_reports);

    trace("main: entering the terminal");
    run_terminal(AppContext {
        config,
        source,
        orchestrator_executor,
        perm,
        gate,
        question_gate,
        tools_arc,
        memory_block,
        memory_docs,
        model,
        context_display,
        context_capacity,
        cwd_display,
        initial_effort,
        available_models,
        session_start,
        cwd: cwd.clone(),
        cwd_missing,
        first_run_verdict,
        pending_discovery,
        startup_key,
        agent_events,
        agent_control,
        agent_finished,
    }).await
}

async fn run_terminal(ctx: AppContext) -> Result<()> {
    trace("run_terminal: raw mode");
    enable_raw_mode()?;
    let _ = crossterm::execute!(
        std::io::stdout(),
        EnterAlternateScreen,
        EnableBracketedPaste,
        EnableMouseCapture,
    );
    enable_enhanced_keys();
    trace("run_terminal: alternate screen");
    // A panic must not leave the terminal in the alternate screen. The restore
    // below waits after an await that an unwind never reaches, and a process
    // dying inside the alt screen leaves the person a blank terminal with no
    // message, no shell and no way to tell a crash from a hang. The unwind is
    // caught, the screen is put back, and the panic goes on to print its own
    // message on the normal screen.
    let result = std::panic::AssertUnwindSafe(run_app(ctx)).catch_unwind().await;
    trace("run_terminal: app returned");

    flashagent_tui::screen::set_progress(flashagent_tui::screen::Progress::None);
    // Before the screen goes: the shell below must get plain Enter and Tab back.
    restore_enhanced_keys();
    // The frame may have hidden the cursor (a menu was open); the shell needs it back.
    let _ = crossterm::execute!(
        std::io::stdout(),
        crossterm::cursor::Show,
        DisableMouseCapture,
        DisableBracketedPaste,
        LeaveAlternateScreen
    );
    disable_raw_mode()?;
    let result = match result {
        Ok(result) => result,
        Err(payload) => std::panic::resume_unwind(payload),
    };
    match result {
        Ok(Some(Ok(ref saved_id))) => {
            let (term_w, _) = crossterm::terminal::size().unwrap_or((80, 24));
            let card = render_session_saved_card(saved_id, term_w as usize);
            println!();
            for line in card {
                println!("{line}");
            }
            println!();
        }
        // The terminal is restored, so this stays in the scrollback.
        Ok(Some(Err(ref why))) => eprintln!("\nThe session was NOT saved: {why}\n"),
        _ => {}
    }
    if result.is_ok() && UNINSTALL_AFTER_EXIT.load(Ordering::SeqCst) {
        if let Err(e) = flashagent_svc::uninstall::run_interactive(false) {
            eprintln!("Uninstall stopped: {e}");
            std::process::exit(1);
        }
    }
    result.map(|_| ())
}

/// Set by "yes" on the /uninstall card: the uninstaller runs once the terminal
/// is restored.
pub(crate) static UNINSTALL_AFTER_EXIT: AtomicBool = AtomicBool::new(false);

/// Also how the hint line recognises the card.
pub(crate) const UNINSTALL_TITLE: &str = "Uninstall FlashAgent";

enum SessionStart {
    New,
    /// `--resume <id>`
    Resume(String),
    /// `--continue`: the newest session of this folder.
    Continue,
    /// `--resume` without an id: pick from this folder's sessions.
    Pick,
}

#[derive(Clone)]
struct SavedGoalState {
    mode: PermissionMode,
    effort: String,
    max_steps: Option<u32>,
    task: String,
}

enum Flow {
    /// Carry on with the rest of this iteration.
    Next,
    /// Start the next iteration.
    Continue,
    Quit,
}

/// The backend, tools and loop channels handlers need besides the app state.
struct LoopCtx<'a> {
    source: &'a Arc<BackendSource>,
    perm: &'static PermissionedTools,
    gate: &'a Arc<TuiGate>,
    question_gate: &'a Arc<TuiQuestionGate>,
    tools_arc: &'a Arc<BuiltinTools>,
    agent_control: &'a flashagent_core::SubagentControl,
    cwd_display: &'a String,
    /// Where the file tools write.
    cwd: &'a std::path::Path,
    cancel: &'a Arc<AtomicBool>,
    tx: &'a tokio::sync::mpsc::UnboundedSender<UiEvent>,
    rx: &'a mut tokio::sync::mpsc::UnboundedReceiver<UiEvent>,
    update_tx: &'a tokio::sync::mpsc::UnboundedSender<UpdateNotice>,
    channel_watch_tx: &'a tokio::sync::watch::Sender<flashagent_core::config::UpdateChannel>,
    channel_probe_tx: &'a tokio::sync::mpsc::UnboundedSender<ChannelTarget>,
    /// While an update is being checked or installed.
    update_busy: &'a Arc<AtomicBool>,
    /// While the client asks a server what it runs; a switch of provider waits
    /// for it.
    is_discovering: &'a Arc<AtomicBool>,
    session_id: &'a String,
    mascot_mood: MascotMood,
}

/// A switch made in the app that the transcript has not announced yet. The
/// rule belongs to the first message that uses the new state: a menu pick
/// alone must not put a rule above an empty chat.
#[derive(Default)]
struct PendingSwitch {
    /// The provider name, when the change came from `/provider`.
    provider: Option<String>,
    model: bool,
    effort: bool,
}

impl PendingSwitch {
    /// One rule for the changes waiting together: a provider switch already
    /// carries the model and effort it runs, so it must not be split in two.
    fn label(&self, model: &str, effort: &str) -> Option<String> {
        if let Some(provider) = &self.provider {
            Some(flashagent_tui::i18n::tr_fill(
                "Provider: {provider} \u{b7} {model} \u{b7} thinking effort: {effort}",
                &[("provider", provider), ("model", model), ("effort", effort)],
            ))
        } else if self.model {
            Some(flashagent_tui::i18n::tr_fill(
                "Model: {model} \u{b7} thinking effort: {effort}",
                &[("model", model), ("effort", effort)],
            ))
        } else if self.effort {
            Some(flashagent_tui::i18n::tr_fill("Thinking effort: {effort}", &[("effort", effort)]))
        } else {
            None
        }
    }
}

/// What the pointer is over, as the last mouse move said: a row of the open
/// card, or a transcript row a click would reach.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum HoverTarget {
    /// Line from the card's first row, column from the screen's edge.
    Card(usize, u16),
    /// Screen row and column of the transcript.
    Chat(u16, u16),
    /// The context gauge at the end of the status line.
    Gauge,
    /// The permission-mode label at the start of the status line.
    Mode,
    /// The plan box's header in the screen's top-right corner.
    Plan,
    /// The provider's name on the status line.
    Provider,
    /// The model's name on the status line.
    Model,
    /// The "more lines below" marker.
    Marker,
}

struct App {
    question_ui_state: QuestionUiState,
    history: Vec<ChatMessage>,
    /// What earlier compactions took out of the model's context. Kept with the
    /// session, in the session's own file.
    archive: Vec<ChatMessage>,
    /// The history is with the compaction task until it comes back.
    compacting: bool,
    compaction_cancel: Option<Arc<AtomicBool>>,
    input: flashagent_tui::Composer,
    custom_placeholder: Option<String>,
    suggested_prompt: Option<String>,
    latest_suggestion: Option<String>,
    /// The name the model gave this session, taken from the first recap that
    /// offered one. What the picker lists instead of the first prompt, and
    /// what the session file keeps; a resumed session brings its own.
    session_title: Option<String>,
    input_history: Vec<String>,
    history_index: Option<usize>,
    history_search: Option<flashagent_tui::HistorySearch>,
    current_draft: String,
    confirm_select: ConfirmSelect,
    approval_review: ApprovalReview,
    /// The last look at the server got no answer; cleared when one comes.
    server_silent: bool,
    /// Ctrl+X, waiting for Ctrl+E.
    ctrl_x_at: Option<std::time::Instant>,
    chat: ChatView,
    /// A model/provider/effort change not yet written to the transcript.
    pending_switch: PendingSwitch,
    running: bool,
    active_turn_handle: Option<tokio::task::JoinHandle<()>>,
    /// The running turn's own history, held here so a save taken while it runs
    /// writes what it has done so far rather than the conversation as it stood
    /// when the turn started. `None` when no turn is running.
    turn_history: Option<flashagent_core::loop_::SharedHistory>,
    /// The mid-turn compactor's last result, shared with the turn. The core
    /// event says how much was saved; the card needs the summary too.
    #[allow(clippy::type_complexity)]
    mid_turn_report: Option<Arc<std::sync::Mutex<Option<Result<flashagent_tui::CompactionResult, String>>>>>,
    active_steer_tx: Option<tokio::sync::mpsc::UnboundedSender<flashagent_core::Steer>>,
    pending_steers: Vec<(String, Vec<Attachment>)>,
    compacted_messages: Vec<(String, Vec<Attachment>)>,
    /// Commands typed while a turn ran that change the conversation: they run when it ends.
    queued_commands: Vec<String>,
    /// Notices of background tasks that ended, on their way to the model.
    task_inbox: flashagent_core::NoticeInbox,
    /// Tasks that were running when the conversation on screen changed. Their
    /// output belongs to the session that started them, not to this one: a
    /// notice waking this model would be another conversation's work.
    foreign_tasks: std::collections::HashSet<u32>,
    /// Transcript lines of tasks that ended while a turn was writing.
    task_lines: Vec<String>,
    /// A child's card, or a message between children, that arrived while the
    /// parent was still writing its answer. A line written then splits that
    /// answer in two and the rest of it continues under the card, which is what
    /// made a finished child look like it had painted over the model's text.
    /// It goes in where a background task's line goes: at the next quiet
    /// moment, not in the middle of a sentence.
    pending_subagent_cards: Vec<PendingSubagentCard>,
    tasks_refreshed: std::time::Instant,
    /// The subagents of this session: one row each, live, and the notices
    /// their answers become.
    agents: flashagent_tui::agents::AgentTree,
    /// Subagent rows the mouse has opened. F2 does not touch these: a child's
    /// row is a status above the composer, not a line of the transcript.
    expanded_agents: std::collections::HashSet<String>,
    /// Where a mouse selection started, in (row, column). A drag from here is
    /// copied as it is made.
    selection_anchor: Option<(u16, u16)>,
    /// Where the drag has reached: the other end of the selection the screen
    /// paints while the button is held. Both ends go when it ends.
    selection_head: Option<(u16, u16)>,
    /// The prompt Ctrl+G took out of the composer, waiting to be put back. One
    /// slot: a prompt written but not yet sent has to survive the command typed
    /// over it, and `/compact` is the one it usually has to survive.
    parked_prompt: Option<String>,
    /// Where the mouse is, as the last event said. A screen under the pointer
    /// marks what a press would reach.
    mouse_at: Option<(u16, u16)>,
    /// What the pointer last hovered, so a movement that crosses no row
    /// boundary draws no frame.
    hovered: Option<HoverTarget>,
    /// The card line a click just landed on, and when: the row keeps a
    /// pressed look for a moment, so a click answers even where nothing moves.
        click_flash: Option<(usize, u64)>,
    /// A click on a welcome-card button, the gauge or the marker: the cells
    /// keep a pressed look for a moment, then it fades.
    zone_flash: Option<(u16, usize, usize, u64)>,
/// What a wheel throw still has left to spend: a trackpad's flick arrives as
    /// a burst of small events and would otherwise stop dead at the end of it.
    wheel_momentum: i32,
    /// A quit refused because background tasks run; another soon after quits.
    quit_armed: Option<std::time::Instant>,
    /// The loop is asked to stop cooperatively so it hands back a consistent
    /// history; a hard abort is the fallback.
    cancel_requested: Option<std::time::Instant>,
    aborted_turn: Option<u64>,
    turn_counter: u64,
    all_expanded: bool,
    last_expanded: bool,
    current_model: String,
    current_context: Option<String>,
    current_effort: String,
    /// What this session has cost, where the backend says. Unpriced backends
    /// leave it empty and the status bar stays quiet.
    cost: flashagent_core::CostLedger,
    /// Tokens and money across every run, kept in `~/.flashagent/usage.json`.
    usage_history: flashagent_core::usage_history::UsageHistory,
    usage_dirty: bool,
    /// The model's own checklist for whatever it is doing, in any session and
    /// not only under /goal.
    plan: Vec<flashagent_tools::plan_tool::PlanStep>,
    /// The plan box on screen was sent away (Esc, or a click on its header);
    /// the next plan call brings it back.
    plan_hidden: bool,
    context_request_tokens: usize,
    /// Arguments of calls currently running, keyed by tool call id so
    /// out-of-order parallel finishes still match their own arguments.
    inflight_tool_args: std::collections::HashMap<String, String>,
    /// Kept so the prompt can be rebuilt when the voice changes.
    prompt_config: SystemPromptConfig,
    /// The memory block the current system prompt carries. Rebuilt at the
    /// start of every turn: a fact written in the last turn is in the next
    /// prompt without a restart.
    memory_block: String,
    /// A `/goal` run is under way: the rules that only hold inside one belong in
    /// the prompt, and they are not there the rest of the time.
    goal_active: bool,
    /// The last turn stopped at an error. Ctrl+R resumes from that point
    /// instead of cutting the history back to the first prompt.
    retry_after_error: bool,
    /// Automatic reconnects already spent on this failure.
    auto_retry_attempt: usize,
    /// Makes a scheduled retry from a superseded turn harmless.
    retry_generation: u64,
    /// `x/y` while an automatic reconnect is waiting or running, for the
    /// status line.
    reconnecting: Option<(usize, usize)>,
    /// What the system prompt measured this session. The tool schemas are given
    /// what the context window has left after this, so it is kept here rather
    /// than measured again at every model switch.
    prompt_tokens: usize,
    /// E.g. `~/project`.
    cwd_display: String,
    /// For the welcome card.
    memory_docs: usize,
    /// Colour and time, on the animation clock.
    turn_flash: Option<(flashagent_tui::anim::Rgb, u64)>,
    overlay: Option<overlay::Overlay>,
    attachments: Vec<Attachment>,
    /// Measured once per model.
    image_costs: flashagent_tui::image_cost::ImageCosts,
    image_cost_probe: Option<String>,
    context_usage: ContextUsage,
    autocomplete_idx: usize,
    tick_n: usize,
    renderer: Renderer,
    /// Unprompted things (an update, a notice) go on the line under the input.
    background: Option<BackgroundNotice>,
    /// What the app told the user, newest last, so it can be read again.
    notices: Vec<flashagent_tui::notice_log::NoticeEntry>,
    channel_switch: Option<ChannelSwitch>,
    uninstall_confirm: bool,
    /// So a new turn can stop it.
    recap_task: Option<tokio::task::JoinHandle<()>>,
    /// When the recap of the last turn is to be written, if the user stays quiet.
    recap_due: Option<std::time::Instant>,
    /// The cached prefix as far as the app knows (see `warm.rs`), and the warm-up
    /// request sending one.
    cache_warm_key: Option<u64>,
    warm_task: Option<(u64, tokio::task::JoinHandle<bool>)>,
    /// Switched at the top of the next loop turn, where the session id and
    /// snapshot store live.
    pending_resume: Option<String>,
    /// Background or manual.
    update_progress: Option<(String, flashagent_svc::updater::UpdateProgress)>,
    /// /update; until then a background update goes unannounced.
    update_watched: bool,
    turn_phase: TurnPhase,
    /// Per-model correction of auto effort, learned from how turns went.
    effort_memory: flashagent_core::EffortMemory,
    turn_outcome: flashagent_core::TurnOutcome,
    /// So the next turn is sized before it starts rather than after it overflows.
    last_turn_growth: usize,
    context_before_turn: usize,
    pending_update: Option<(String, String, String, Option<String>)>,
    last_term_size: (u16, u16),
    turn_started: Option<std::time::Instant>,
/// When the running turn last put its work on disk. A turn writes the whole
/// conversation, so writing it on every step would be quadratic; the gaps keep
/// the cost flat while still bounding how much a crash can lose.
    last_autosave: Option<std::time::Instant>,
    /// Guards background mid-turn autosave from overlapping concurrent writes.
    autosave_in_flight: Arc<AtomicBool>,
    /// Monotonic counter bumped on every `self.history` mutation so stale
    /// background `/compact` results cannot overwrite newer turns, `/clear`,
    /// `/rewind`, or `/resume`.
    history_epoch: u64,
    /// How long the turn that just ended took. Read after `turn_started` is
    /// cleared, so it has to be kept: the only way to tell a model that is
    /// overthinking from one that is right on time is how long it took, and
    /// without this the answer is never None-forever.
    turn_elapsed: Option<f32>,
    token_tracker: TokenTracker,
    max_steps: Option<u32>,
    goal_state: Option<SavedGoalState>,
    persistent_run: Option<persistent::Run>,
    /// From loop events, for the progress line and the final report.
    goal_ledger: Option<GoalLedger>,
    copy_toast: Option<(String, std::time::Instant)>,
    last_ctrl_c: Option<std::time::Instant>,
    last_mascot_mood: MascotMood,
    /// So a flickering mood does not re-announce itself.
    announced_mood: MascotMood,
    config: AppConfig,
    available_models: Vec<String>,
    /// A switch of provider whose server has not answered yet.
    provider_switch: Option<ProviderSwitch>,
    orchestrator_executor: Option<Arc<BackendSource>>,
    active_usage_role: flashagent_core::UsageRole,
    active_usage_provider: Option<String>,
    active_usage_model: Option<String>,
    executor_context: Option<ExecutorContextState>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExecutorContextState {
    pub(crate) used: usize,
    pub(crate) capacity: usize,
    pub(crate) mode: String,
    pub(crate) model: String,
}

struct TuiSubagentLlmResolver {
    config: AppConfig,
    planner: Arc<BackendSource>,
    executor: Option<Arc<BackendSource>>,
}

impl flashagent_core::SubagentLlmResolver for TuiSubagentLlmResolver {
    fn resolve(&self, target: &flashagent_core::SubagentModelTarget) -> Option<flashagent_core::ResolvedSubagentLlm> {
        use flashagent_core::SubagentModelTarget;
        match target {
            SubagentModelTarget::Inherit => None,
            SubagentModelTarget::Planner => {
                if let Some(preset) = self.config.active_orchestrator_preset() {
                    let provider = if preset.planner.provider.trim().is_empty() {
                        self.config.active_profile().name.clone()
                    } else {
                        preset.planner.provider.clone()
                    };
                    let model = if preset.planner.model.trim().is_empty() {
                        self.planner.token_model()
                    } else {
                        preset.planner.model.clone()
                    };
                    Some(flashagent_core::ResolvedSubagentLlm {
                        source: self.planner.clone(),
                        provider,
                        model,
                        thinking_effort: Some(preset.planner.thinking_effort.clone()),
                        context_window: preset.planner.context_window,
                    })
                } else {
                    Some(flashagent_core::ResolvedSubagentLlm {
                        source: self.planner.clone(),
                        provider: self.config.active_profile().name.clone(),
                        model: self.planner.token_model(),
                        thinking_effort: Some(self.config.thinking_effort.clone()),
                        context_window: self.config.active_profile().context_window,
                    })
                }
            }
            SubagentModelTarget::Executor => {
                if let (Some(preset), Some(exec)) = (self.config.active_orchestrator_preset(), self.executor.clone()) {
                    let provider = if preset.executor.provider.trim().is_empty() {
                        self.config.active_profile().name.clone()
                    } else {
                        preset.executor.provider.clone()
                    };
                    let model = if preset.executor.model.trim().is_empty() {
                        exec.token_model()
                    } else {
                        preset.executor.model.clone()
                    };
                    return Some(flashagent_core::ResolvedSubagentLlm {
                        source: exec,
                        provider,
                        model,
                        thinking_effort: Some(preset.executor.thinking_effort.clone()),
                        context_window: preset.executor.context_window,
                    });
                }
                if let Some(preset) = self.config.active_orchestrator_preset() {
                    if let Some((profile, endpoint)) = self.config.endpoint_for_role(&preset.executor) {
                        let client = flashagent_llm::Client::new(endpoint, &profile.model);
                        client.set_max_retries(self.config.network_retries);
                        return Some(flashagent_core::ResolvedSubagentLlm {
                            source: Arc::new(BackendSource(client)),
                            provider: profile.name,
                            model: profile.model,
                            thinking_effort: Some(preset.executor.thinking_effort.clone()),
                            context_window: profile.context_window,
                        });
                    }
                }
                None
            }
            SubagentModelTarget::Custom(spec) => {
                let (profile, endpoint) = self.config.endpoint_for_role(spec)?;
                let client = flashagent_llm::Client::new(endpoint, &profile.model);
                client.set_max_retries(self.config.network_retries);
                Some(flashagent_core::ResolvedSubagentLlm {
                    source: Arc::new(BackendSource(client)),
                    provider: profile.name,
                    model: profile.model,
                    thinking_effort: Some(spec.thinking_effort.clone()),
                    context_window: profile.context_window,
                })
            }
        }
    }
}

fn sync_subagents_on(
    config: &AppConfig,
    planner: &Arc<BackendSource>,
    executor: Option<&Arc<BackendSource>>,
    agent_control: &flashagent_core::SubagentControl,
) {
    agent_control.set_profiles(config.subagents.clone());
    agent_control.set_llm_resolver(Some(Arc::new(TuiSubagentLlmResolver {
        config: config.clone(),
        planner: planner.clone(),
        executor: executor.cloned(),
    })));
}

async fn init_active_orchestrator(
    config: &AppConfig,
    source: &Arc<BackendSource>,
    tools_arc: &Arc<BuiltinTools>,
    model: &mut String,
    context_capacity: &mut usize,
    initial_effort: &mut String,
) -> Option<Arc<BackendSource>> {
    let preset = config.active_orchestrator_preset()?;
    if let Some((planner_profile, planner_endpoint)) = config.endpoint_for_role(&preset.planner) {
        source.0.set_endpoint(planner_endpoint);
        source.0.set_model(&planner_profile.model);
        *model = planner_profile.model.clone();
        *initial_effort = preset.planner.thinking_effort.clone();
        if let Some(cap) = planner_profile.context_window {
            *context_capacity = cap;
        }
        tools_arc.set_model_name(model);
        if let Some(disc) = source.discover_server().await {
            source.0.adopt_discovery(&disc);
            if planner_profile.context_window.is_none() {
                if let Some(len) = disc.model(model).and_then(|m| m.prompt_budget()) {
                    *context_capacity = len;
                }
            }
        }
    }
    let (exec_profile, exec_endpoint) = config.endpoint_for_role(&preset.executor)?;
    let exec_client = flashagent_llm::Client::new(exec_endpoint, &exec_profile.model);
    exec_client.set_max_retries(config.network_retries);
    let exec_source = Arc::new(BackendSource(exec_client));
    let bg = exec_source.clone();
    tokio::spawn(async move {
        let _ = bg.discover_server().await;
    });
    Some(exec_source)
}

/// How the line under the prompt says the server is not there, so a switch
/// of provider can take it away.
pub(crate) fn offline_notice() -> &'static str {
    flashagent_tui::i18n::tr("No model list from")
}

struct AppContext {
    config: AppConfig,
    source: Arc<BackendSource>,
    orchestrator_executor: Option<Arc<BackendSource>>,
    perm: &'static PermissionedTools,
    gate: Arc<TuiGate>,
    question_gate: Arc<TuiQuestionGate>,
    tools_arc: Arc<BuiltinTools>,
    memory_block: String,
    memory_docs: usize,
    model: String,
    context_display: Option<String>,
    context_capacity: usize,
    cwd_display: String,
    /// Where the file tools write.
    cwd: std::path::PathBuf,
    /// The directory the app was started in is gone; it started in the home
    /// folder instead, and the user was told.
    cwd_missing: bool,
    initial_effort: String,
    available_models: Vec<String>,
    session_start: SessionStart,
    /// To be said in the conversation.
    first_run_verdict: Option<String>,
    pending_discovery: Option<tokio::task::JoinHandle<Option<flashagent_llm::ServerDiscovery>>>,
    startup_key: Option<char>,
    agent_events: tokio::sync::mpsc::UnboundedReceiver<flashagent_core::SubagentEvent>,
    /// What running subagents report, and everything the rest of the task says:
    /// a child that answered, a message between agents, a review of a report.
    agent_finished: tokio::sync::mpsc::UnboundedReceiver<flashagent_core::SubagentOutbound>,
    /// The person's handle on a running child: message or stop it.
    agent_control: flashagent_core::SubagentControl,
}

/// Set while an external editor has the terminal; the key reader waits.
static INPUT_PAUSED: AtomicBool = AtomicBool::new(false);

/// The editor setting, or `$VISUAL`, `$EDITOR` and the platform's own. The
/// default setting is the text `$EDITOR`, which is not a program: run as one,
/// The external editor failed on every fresh config.
fn editor_command(preferred_editor: &str) -> String {
    let configured = preferred_editor.trim();
    if !configured.is_empty() && !matches!(configured, "$EDITOR" | "$VISUAL" | "${EDITOR}" | "${VISUAL}") {
        return configured.to_string();
    }
    std::env::var("VISUAL")
        .or_else(|_| std::env::var("EDITOR"))
        .ok()
        .filter(|e| !e.trim().is_empty())
        .unwrap_or_else(|| if cfg!(windows) { "notepad" } else { "vi" }.to_string())
}

fn open_in_external_editor(initial_text: &str, preferred_editor: &str) -> std::io::Result<String> {
    let editor = editor_command(preferred_editor);

    let temp_dir = std::env::temp_dir();
    let temp_file = temp_dir.join(format!("flashagent_prompt_{}.md", std::process::id()));
    // A prompt can carry a pasted key, and a file in /tmp is readable by every
    // user on the machine. The sessions and the config are written private for
    // the same reason.
    flashagent_core::paths::write_private(&temp_file, initial_text.as_bytes())?;

    INPUT_PAUSED.store(true, Ordering::SeqCst);
    // Let a poll already under way in the reader thread run out.
    std::thread::sleep(std::time::Duration::from_millis(60));
    // The editor is a normal program: hand its Enter and Tab back before it starts.
    restore_enhanced_keys();
    let _ = crossterm::terminal::disable_raw_mode();
    let _ = crossterm::execute!(
        std::io::stdout(),
        crossterm::cursor::Show,
        crossterm::event::DisableMouseCapture,
        crossterm::terminal::LeaveAlternateScreen
    );

    // `$EDITOR` may carry its own flags ("code --wait").
    let mut words = editor.split_whitespace();
    let status = match words.next() {
        Some(program) => std::process::Command::new(program).args(words).arg(&temp_file).status(),
        None => Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            flashagent_tui::i18n::tr("no editor configured"),
        )),
    };

    let _ = crossterm::terminal::enable_raw_mode();
    let _ = crossterm::execute!(
        std::io::stdout(),
        crossterm::terminal::EnterAlternateScreen,
        crossterm::event::EnableMouseCapture
    );
    enable_enhanced_keys();

    INPUT_PAUSED.store(false, Ordering::SeqCst);

    let result = match status {
        // The composer takes several lines: only the trailing newline goes.
        Ok(s) if s.success() => std::fs::read_to_string(&temp_file)
            .map(|text| text.trim_end().replace("\r\n", "\n"))
            .unwrap_or_else(|_| initial_text.to_string()),
        Ok(_) => initial_text.to_string(),
        Err(e) => {
            let _ = std::fs::remove_file(&temp_file);
            return Err(e);
        }
    };

    let _ = std::fs::remove_file(&temp_file);
    Ok(result)
}

/// Opens a real file in the owner's editor, with the terminal handed over the
/// same way a prompt is. Used by `/memory`: the memory files are plain text,
/// and the person who owns them can change them without going through a model.
fn edit_file_externally(path: &std::path::Path, preferred_editor: &str) -> std::io::Result<()> {
    if !path.is_file() {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, path.display().to_string()));
    }
    let editor = editor_command(preferred_editor);
    INPUT_PAUSED.store(true, Ordering::SeqCst);
    std::thread::sleep(std::time::Duration::from_millis(60));
    restore_enhanced_keys();
    let _ = crossterm::terminal::disable_raw_mode();
    let _ = crossterm::execute!(
        std::io::stdout(),
        crossterm::cursor::Show,
        crossterm::event::DisableMouseCapture,
        crossterm::terminal::LeaveAlternateScreen
    );
    let mut words = editor.split_whitespace();
    let status = match words.next() {
        Some(program) => std::process::Command::new(program).args(words).arg(path).status(),
        None => Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            flashagent_tui::i18n::tr("no editor configured"),
        )),
    };
    let _ = crossterm::terminal::enable_raw_mode();
    let _ = crossterm::execute!(
        std::io::stdout(),
        crossterm::terminal::EnterAlternateScreen,
        crossterm::event::EnableMouseCapture
    );
    enable_enhanced_keys();
    INPUT_PAUSED.store(false, Ordering::SeqCst);
    match status {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(std::io::Error::other(format!("the editor exited with {s}"))),
        Err(e) => Err(e),
    }
}

/// With a Russian layout Ctrl+D arrives as the key that holds `v` in Latin
/// letters. A shortcut is read by the key pressed, so the letter goes back to
/// the Latin one on the same key. Plain typing is left alone.
///
/// The layout itself is in `keys`: one table for the letters and one for the
/// signs, and the typing table is the part of it that keeps letters on both
/// sides.
fn latin_shortcut(code: KeyCode, mods: KeyModifiers) -> KeyCode {
    let KeyCode::Char(c) = code else { return code };
    if !mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
        return code;
    }
    let lower = c.to_lowercase().next().unwrap_or(c);
    match keys::latin_key_char(lower) {
        Some(l) if c.is_uppercase() => KeyCode::Char(l.to_ascii_uppercase()),
        Some(l) => KeyCode::Char(l),
        None => code,
    }
}

thread_local! {
    /// Characters whose key is down, so a release can be told from an Alt code.
    static HELD: std::cell::RefCell<Vec<char>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// A character missing from the keyboard layout (`{` on a Russian one) is typed,
/// and pasted through a Windows console, as an Alt code, which arrives only as
/// the release of Alt carrying the character: a release with no press before it.
fn alt_code_char(k: &crossterm::event::KeyEvent) -> Option<char> {
    let KeyCode::Char(c) = k.code else { return None };
    if k.modifiers.contains(KeyModifiers::CONTROL) || c.is_control() {
        return None;
    }
    let was_held = HELD.with(|held| {
        let mut held = held.borrow_mut();
        held.iter().position(|h| *h == c).map(|i| held.swap_remove(i)).is_some()
    });
    (!was_held).then_some(c)
}

/// The character a key press means when the terminal reports the key and the
/// shift apart: `~` is a backtick with shift, `!` is a one with shift. A
/// terminal that sends the character itself is not touched, and a character
/// that is already shifted stays as it is.
fn shifted_char(c: char, mods: KeyModifiers) -> char {
    if !mods.contains(KeyModifiers::SHIFT) {
        return c;
    }
    match c {
        '1' => '!',
        '2' => '@',
        '3' => '#',
        '4' => '$',
        '5' => '%',
        '6' => '^',
        '7' => '&',
        '8' => '*',
        '9' => '(',
        '0' => ')',
        '-' => '_',
        '=' => '+',
        '[' => '{',
        ']' => '}',
        '\\' => '|',
        ';' => ':',
        '\'' => '"',
        ',' => '<',
        '.' => '>',
        '/' => '?',
        '`' => '~',
        _ => c.to_uppercase().next().unwrap_or(c),
    }
}

/// A character, or a newline for Enter.
fn typed_char(k: &crossterm::event::KeyEvent) -> Option<char> {
    if let KeyCode::Char(c) = k.code {
        HELD.with(|held| {
            let mut held = held.borrow_mut();
            // Bounded: a release the console never sends must not grow it forever.
            if held.len() >= 16 {
                held.remove(0);
            }
            held.push(c);
        });
    }
    let plain = !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    // AltGr is Ctrl+Alt on Windows. A layout without `{` on a key of its own (the
    // Russian one) delivers a pasted brace that way, and it is text, not a shortcut.
    let alt_gr = k.modifiers.contains(KeyModifiers::CONTROL | KeyModifiers::ALT);
    match k.code {
        KeyCode::Char(c) if plain => Some(typed_case(c, k)),
        KeyCode::Char(c) if alt_gr && !c.is_ascii_alphanumeric() && !c.is_control() => Some(c),
        KeyCode::Enter if k.modifiers.is_empty() => Some('\n'),
        _ => None,
    }
}

/// The character as it is meant: the shift a terminal reports apart from the
/// key is applied here, and Caps Lock, which a terminal reports the same way,
/// turns a letter into its capital.
fn typed_case(c: char, k: &crossterm::event::KeyEvent) -> char {
    let shifted = shifted_char(c, k.modifiers);
    if k.state.contains(crossterm::event::KeyEventState::CAPS_LOCK) {
        return shifted.to_uppercase().next().unwrap_or(shifted);
    }
    shifted
}

/// With a newline and more than a line of text among them, they are a paste.
fn gather_burst(first: char) -> Vec<UiEvent> {
    let mut text = String::from(first);
    let mut rest: Vec<UiEvent> = Vec::new();
    // A Windows console hands over a paste a few keys at a time. On Unix
    // terminals bracketed paste delivers Event::Paste directly, so polling
    // with Duration::ZERO avoids a 30 ms Enter / 5 ms char latency penalty.
    #[cfg(windows)]
    let wait = |text: &str| std::time::Duration::from_millis(if text.ends_with('\n') { 30 } else { 5 });
    #[cfg(not(windows))]
    let wait = |_text: &str| std::time::Duration::ZERO;
    while matches!(crossterm::event::poll(wait(&text)), Ok(true)) {
        match crossterm::event::read() {
            Ok(Event::Key(k)) if k.kind == KeyEventKind::Release => {
                if let Some(c) = alt_code_char(&k) {
                    text.push(c);
                }
            }
            // Mid-burst a Tab is pasted text, not the Settings key.
            Ok(Event::Key(k)) => match typed_char(&k).or_else(|| is_plain_tab(&k).then_some('\t')) {
                Some(c) => text.push(c),
                None => {
                    rest.push(UiEvent::Key(latin_shortcut(k.code, k.modifiers), k.modifiers));
                    break;
                }
            },
            Ok(Event::Paste(s)) => {
                rest.push(UiEvent::Paste(s));
                break;
            }
            _ => break,
        }
    }
    let mut out = burst_events(&text);
    out.extend(rest);
    out
}

fn is_plain_tab(k: &crossterm::event::KeyEvent) -> bool {
    k.code == KeyCode::Tab && k.modifiers.is_empty()
}

/// A newline only at the end is a word typed and Enter pressed together. A
/// tab with text after it was pasted (`\tfoo()`); a tab at the end is the
/// Tab key, alone (Windows queues its release right behind it) or after a
/// command being completed (`/mo` Tab).
fn burst_events(text: &str) -> Vec<UiEvent> {
    let body = text.trim_end_matches('\n');
    if body.contains('\n') || body.trim_end_matches('\t').contains('\t') {
        let mut out = vec![UiEvent::Paste(body.to_string())];
        // The trailing Enters were keys; one may be the user sending.
        out.extend((body.len()..text.len()).map(|_| UiEvent::Key(KeyCode::Enter, KeyModifiers::NONE)));
        return out;
    }
    text.chars()
        .map(|c| match c {
            '\n' => UiEvent::Key(KeyCode::Enter, KeyModifiers::NONE),
            '\t' => UiEvent::Key(KeyCode::Tab, KeyModifiers::NONE),
            c => UiEvent::Key(KeyCode::Char(c), KeyModifiers::NONE),
        })
        .collect()
}

/// Beside the sessions, under the session id, so it works after --resume.
fn open_snapshots(perm: &PermissionedTools, session_id: &str, cwd: &std::path::Path) {
    let dir = flashagent_home_dir()
        .map(|home| home.join("snapshots").join(session_id))
        .unwrap_or_else(|| std::env::temp_dir().join("flashagent-snapshots").join(session_id));
    perm.state().set_snapshots(Arc::new(flashagent_core::SnapshotStore::open(dir, cwd.to_path_buf())));
}

/// `None`: nothing worth saving; `Ok(id)`: saved; `Err(why)`: not saved.
type SaveOutcome = Option<std::result::Result<String, String>>;

/// Windows can queue the final approval key-up with the initial resize.
/// Only a matching release before the first new key belongs to startup.
fn startup_release(held: &mut Option<char>, k: &crossterm::event::KeyEvent) -> bool {
    let Some(c) = held.take() else { return false };
    k.kind == KeyEventKind::Release && k.code == KeyCode::Char(c)
}

fn start_event_sources(
    tx: &tokio::sync::mpsc::UnboundedSender<UiEvent>,
    tools_arc: &Arc<BuiltinTools>,
    pending_discovery: Option<tokio::task::JoinHandle<Option<flashagent_llm::ServerDiscovery>>>,
    url: String,
    mut startup_key: Option<char>,
) {
    {
        let mut ended = tools_arc.shells().subscribe();
        let tx = tx.clone();
        tokio::spawn(async move {
            while let Some(notice) = ended.recv().await {
                let _ = tx.send(UiEvent::TaskEnded(notice));
            }
        });
    }

    if let Some(task) = pending_discovery {
        let tx_disc = tx.clone();
        tokio::spawn(async move {
            let _ = tx_disc.send(match task.await {
                Ok(Some(disc)) => UiEvent::ServerDiscovered(disc),
                _ => UiEvent::ServerSilent(url),
            });
        });
    }

    // Key and mouse reader thread: crossterm blocks, tokio is async.
    {
        let tx = tx.clone();
        std::thread::spawn(move || {
            loop {
                // An external editor owns the terminal; reading here would steal its keys.
                if INPUT_PAUSED.load(Ordering::SeqCst) {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    continue;
                }
                match crossterm::event::poll(std::time::Duration::from_millis(50)) {
                    Ok(true) if !INPUT_PAUSED.load(Ordering::SeqCst) => {}
                    Ok(_) => continue,
                    Err(_) => return,
                }
                match crossterm::event::read() {
                    Ok(Event::Key(k)) if startup_release(&mut startup_key, &k) => continue,
                    // Mid-paste only: alone, an unmatched release is more likely a key let go
                    // after Shift than a character.
                    Ok(Event::Key(k)) if k.kind == KeyEventKind::Release => {
                        let pasting = matches!(crossterm::event::poll(std::time::Duration::ZERO), Ok(true));
                        if let Some(c) = alt_code_char(&k).filter(|_| pasting) {
                            for ev in gather_burst(c) {
                                if tx.send(ev).is_err() {
                                    return;
                                }
                            }
                        }
                    }
                    Ok(Event::Key(k)) => {
                        // Without bracketed paste (Windows' console) a paste arrives as keys, each
                        // newline an Enter. Keys already waiting with a newline among them are a paste.
                        // A Tab with more keys already waiting starts a paste of
                        // tab-indented code; alone it opens Settings.
                        let pasted_tab = || is_plain_tab(&k) && matches!(crossterm::event::poll(std::time::Duration::ZERO), Ok(true));
                        let events = match typed_char(&k).or_else(|| pasted_tab().then_some('\t')) {
                            Some(first) => gather_burst(first),
                            None => vec![UiEvent::Key(latin_shortcut(k.code, k.modifiers), k.modifiers)],
                        };
                        for ev in events {
                            if tx.send(ev).is_err() {
                                return;
                            }
                        }
                    }
                    Ok(Event::Paste(s)) => {
                        if tx.send(UiEvent::Paste(s)).is_err() {
                            return;
                        }
                    }
                    Ok(Event::Mouse(m)) => {
                        if tx.send(UiEvent::Mouse(m)).is_err() {
                            return;
                        }
                    }
                    Ok(Event::Resize(w, h)) => {
                        if tx.send(UiEvent::Resize(w, h)).is_err() {
                            return;
                        }
                    }
                    Ok(_) => {}
                    Err(_) => return,
                }
            }
        });
    }

}

fn resolve_session_start(session_start: SessionStart, cwd_display: &str) -> (Option<String>, bool, Option<String>) {
    // --continue opens the newest session; --resume without an id opens the list.
    let mut open_session_picker = false;
    let mut session_note: Option<String> = None;
    let resume_session_id = match session_start {
        SessionStart::New => None,
        SessionStart::Resume(id) if is_session_id(&id) => Some(id),
        SessionStart::Resume(id) => {
            session_note = Some(format!("'{id}' is not a session id; starting a new session."));
            None
        }
        SessionStart::Pick => {
            open_session_picker = true;
            None
        }
        SessionStart::Continue => {
            let newest = sessions_dir().and_then(|dir| sessions_in(&dir, cwd_display).into_iter().next());
            if newest.is_none() {
                session_note = Some(tr("No saved session in this folder yet; starting a new one.").to_string());
            }
            newest.map(|s| s.id)
        }
    };
    (resume_session_id, open_session_picker, session_note)
}

fn start_background_updates(auto_check_updates: bool, mut channel_watch_rx: tokio::sync::watch::Receiver<flashagent_core::config::UpdateChannel>, update_tx: tokio::sync::mpsc::UnboundedSender<UpdateNotice>, update_busy: Arc<AtomicBool>) {
    if auto_check_updates && !flashagent_svc::updater::is_dev_mode() {
        let update_tx_clone = update_tx.clone();
        let busy = update_busy.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(flashagent_svc::updater::BACKGROUND_UPDATE_INTERVAL);
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                let ch = tokio::select! {
                    _ = interval.tick() => *channel_watch_rx.borrow(),
                    changed = channel_watch_rx.changed() => {
                        if changed.is_err() {
                            break;
                        }
                        interval.reset();
                        *channel_watch_rx.borrow()
                    }
                };
                // A user-started update is under way; look again later.
                if busy.swap(true, Ordering::SeqCst) {
                    continue;
                }
                let progress_tx = update_tx_clone.clone();
                let result = flashagent_svc::updater::check_and_apply_background_with_progress(ch, move |version, stage| {
                    let _ = progress_tx.send(UpdateNotice::Progress { version: version.to_string(), stage });
                })
                .await;
                busy.store(false, Ordering::SeqCst);
                // Up to date and failed are only said to someone watching.
                match result {
                    Ok(Some(version)) => {
                        let _ = update_tx_clone.send(UpdateNotice::Ready { version });
                        break;
                    }
                    Ok(None) => {
                        let _ = update_tx_clone.send(UpdateNotice::UpToDate {
                            version: flashagent_svc::updater::current_version().to_string(),
                        });
                    }
                    Err(e) => {
                        let _ = update_tx_clone.send(UpdateNotice::Failed { error: e.to_string() });
                    }
                }
            }
        });
    }

}

struct InitialApp {
    app_config: AppConfig,
    model: String,
    context_display: Option<String>,
    context_capacity: usize,
    cwd_display: String,
    initial_effort: String,
    available_models: Vec<String>,
    system_prompt_text: String,
    system_prompt_config: SystemPromptConfig,
    memory_docs: usize,
    effort_memory: flashagent_core::EffortMemory,
}

fn initial_app(init: InitialApp) -> App {
    let InitialApp { app_config, model, context_display, context_capacity, cwd_display, initial_effort, available_models, system_prompt_text, system_prompt_config, memory_docs, effort_memory } = init;
    // Measured before the text moves into the history: what the schemas are
    // given is what the prompt actually costs, not what its ceiling allows.
    let prompt_tokens = flashagent_llm::count_tokens(&model, &system_prompt_text);
    let memory_block = system_prompt_config.memory.clone().unwrap_or_default();
    App {
        question_ui_state: QuestionUiState::default(),
        history: vec![ChatMessage::system(system_prompt_text)],
        archive: Vec::new(),
        compacting: false,
        compaction_cancel: None,
        input: flashagent_tui::Composer::new(),
        custom_placeholder: None,
        suggested_prompt: None,
        latest_suggestion: None,
        session_title: None,
        input_history: prompt_history::load(),
        history_index: None,
        history_search: None,
        current_draft: String::new(),
        confirm_select: ConfirmSelect::new(),
        approval_review: ApprovalReview::default(),
        ctrl_x_at: None,
        chat: ChatView::default(),
        pending_switch: PendingSwitch::default(),
        running: false,
        active_turn_handle: None,
        turn_history: None,
        mid_turn_report: None,
        active_steer_tx: None,
        pending_steers: Vec::new(),
        compacted_messages: Vec::new(),
        queued_commands: Vec::new(),
        task_inbox: flashagent_core::NoticeInbox::default(),
        foreign_tasks: std::collections::HashSet::new(),
        agents: flashagent_tui::agents::AgentTree::default(),
        expanded_agents: std::collections::HashSet::new(),
        selection_anchor: None,
        selection_head: None,
        parked_prompt: None,
        mouse_at: None,
        hovered: None,
        click_flash: None,
            zone_flash: None,
            
        wheel_momentum: 0,
        task_lines: Vec::new(),
        pending_subagent_cards: Vec::new(),
        tasks_refreshed: std::time::Instant::now(),
        quit_armed: None,
        cancel_requested: None,
        aborted_turn: None,
        turn_counter: 0,
        all_expanded: false,
        last_expanded: false,
        token_tracker: TokenTracker::new(model.clone()),
        current_model: model,
        current_context: context_display,
        current_effort: initial_effort,
        cost: flashagent_core::CostLedger::default(),
        usage_history: flashagent_core::usage_history::usage_history_path()
            .map(|path| flashagent_core::usage_history::load(&path))
            .unwrap_or_default(),
        usage_dirty: false,
        plan: Vec::new(),
        plan_hidden: false,
        inflight_tool_args: std::collections::HashMap::new(),
        context_request_tokens: 0,
        prompt_config: system_prompt_config,
        memory_block,
        goal_active: false,
        prompt_tokens,
        cwd_display: cwd_display.clone(),
        memory_docs,
        turn_flash: None,
        overlay: None,
        attachments: Vec::new(),
        image_costs: flashagent_tui::image_cost::ImageCosts::load(),
        image_cost_probe: None,
        context_usage: ContextUsage::new(context_capacity),
        autocomplete_idx: 0,
        tick_n: 0,
        renderer: Renderer::new(),
        background: None,
        notices: Vec::new(),
        channel_switch: None,
        uninstall_confirm: false,
        recap_task: None,
        recap_due: None,
        cache_warm_key: None,
        warm_task: None,
        pending_resume: None,
        update_progress: None,
        update_watched: false,
        turn_phase: TurnPhase::Waiting,
        effort_memory,
        turn_outcome: flashagent_core::TurnOutcome::default(),
        last_turn_growth: 0,
        context_before_turn: 0,
        pending_update: None,
        last_term_size: crossterm::terminal::size().unwrap_or((100, 24)),
        turn_started: None,
        last_autosave: None,
        autosave_in_flight: Arc::new(AtomicBool::new(false)),
        history_epoch: 0,
        turn_elapsed: None,
        max_steps: app_config.max_steps,
        goal_state: None,
        persistent_run: None,
        goal_ledger: None,
        retry_after_error: false,
        auto_retry_attempt: 0,
        retry_generation: 0,
        reconnecting: None,
        copy_toast: None,
        last_ctrl_c: None,
        last_mascot_mood: MascotMood::Checking,
        announced_mood: MascotMood::Checking,
        server_silent: false,
        config: app_config,
        available_models,
        provider_switch: None,
        orchestrator_executor: None,
        active_usage_role: flashagent_core::UsageRole::Main,
        active_usage_provider: None,
        active_usage_model: None,
        executor_context: None,
    }
}

impl App {
    pub(crate) fn bump_history_epoch(&mut self) {
        self.history_epoch = self.history_epoch.wrapping_add(1);
    }

    pub(crate) fn sync_subagents(&self, cx: &LoopCtx<'_>) {
        sync_subagents_on(
            &self.config,
            cx.source,
            self.orchestrator_executor.as_ref(),
            cx.agent_control,
        );
    }

    pub(crate) fn sync_orchestrator_after_resume(
        &mut self,
        source: &Arc<BackendSource>,
        tools_arc: &Arc<BuiltinTools>,
        agent_control: &flashagent_core::SubagentControl,
        tx: &tokio::sync::mpsc::UnboundedSender<UiEvent>,
    ) {
        if let Some(preset) = self.config.active_orchestrator_preset().cloned() {
            if let (Some((planner_profile, planner_endpoint)), Some((exec_profile, exec_endpoint))) = (
                self.config.endpoint_for_role(&preset.planner),
                self.config.endpoint_for_role(&preset.executor),
            ) {
                source.0.set_endpoint(planner_endpoint);
                source.0.set_model(&planner_profile.model);
                source.0.set_max_retries(self.config.network_retries);
                self.current_model = planner_profile.model.clone();
                self.current_effort = preset.planner.thinking_effort.clone();
                self.provider_switch = None;
                tools_arc.set_model_name(&self.current_model);
                self.token_tracker.on_identity_change();
                self.context_usage.total_capacity = planner_profile
                    .context_window
                    .unwrap_or(self.context_usage.total_capacity);
                self.context_usage.invalidate_server();
                let p_bg = source.clone();
                let tx_bg = tx.clone();
                tokio::spawn(async move {
                    if let Some(disc) = p_bg.discover_server().await {
                        let _ = tx_bg.send(UiEvent::ServerDiscovered(disc));
                    }
                });
                let exec_client = flashagent_llm::Client::new(exec_endpoint, &exec_profile.model);
                exec_client.set_max_retries(self.config.network_retries);
                let exec_source = Arc::new(BackendSource(exec_client));
                let e_bg = exec_source.clone();
                tokio::spawn(async move {
                    let _ = e_bg.discover_server().await;
                });
                self.orchestrator_executor = Some(exec_source);
                self.executor_context = Some(ExecutorContextState {
                    used: 0,
                    capacity: exec_profile.context_window.unwrap_or(0),
                    mode: preset.default_mode.clone(),
                    model: exec_profile.model,
                });
                sync_subagents_on(&self.config, source, self.orchestrator_executor.as_ref(), agent_control);
                return;
            }
        }
        self.config.active_orchestrator = None;
        self.orchestrator_executor = None;
        self.executor_context = None;
        sync_subagents_on(&self.config, source, None, agent_control);
    }
}

/// What the handlers share for the whole run; [`LoopCtx`] borrows it per frame.
struct Wiring {
    source: Arc<BackendSource>,
    perm: &'static PermissionedTools,
    gate: Arc<TuiGate>,
    question_gate: Arc<TuiQuestionGate>,
    tools_arc: Arc<BuiltinTools>,
    agent_control: flashagent_core::SubagentControl,
    memory_block: String,
    cwd_display: String,
    cwd: std::path::PathBuf,
    cancel: Arc<AtomicBool>,
    tx: tokio::sync::mpsc::UnboundedSender<UiEvent>,
    update_tx: tokio::sync::mpsc::UnboundedSender<UpdateNotice>,
    channel_watch_tx: tokio::sync::watch::Sender<flashagent_core::config::UpdateChannel>,
    channel_probe_tx: tokio::sync::mpsc::UnboundedSender<ChannelTarget>,
    update_busy: Arc<AtomicBool>,
    is_discovering: Arc<AtomicBool>,
    started_at: std::time::Instant,
}

impl Wiring {
    fn cx<'a>(
        &'a self,
        rx: &'a mut tokio::sync::mpsc::UnboundedReceiver<UiEvent>,
        session_id: &'a String,
        mascot_mood: MascotMood,
    ) -> LoopCtx<'a> {
        LoopCtx {
            source: &self.source,
            perm: self.perm,
            gate: &self.gate,
            question_gate: &self.question_gate,
            tools_arc: &self.tools_arc,
            agent_control: &self.agent_control,
            cwd_display: &self.cwd_display,
            cwd: &self.cwd,
            cancel: &self.cancel,
            tx: &self.tx,
            rx,
            update_tx: &self.update_tx,
            channel_watch_tx: &self.channel_watch_tx,
            channel_probe_tx: &self.channel_probe_tx,
            update_busy: &self.update_busy,
            is_discovering: &self.is_discovering,
            session_id,
            mascot_mood,
        }
    }
}

/// The receiving ends the event loop waits on.
struct Inbox {
    events: tokio::sync::mpsc::UnboundedReceiver<UiEvent>,
    updates: tokio::sync::mpsc::UnboundedReceiver<UpdateNotice>,
    channel_probes: tokio::sync::mpsc::UnboundedReceiver<ChannelTarget>,
}

/// The address or the server kind says this model runs on this machine or the
/// local network.
pub(crate) fn backend_is_local(source: &BackendSource) -> bool {
    if source.0.discovery_kind().is_some_and(|kind| kind.runs_local_models()) {
        return true;
    }
    flashagent_core::url_host(&source.0.base_url()).is_some_and(|host| flashagent_core::is_local_host(&host))
}

/// What the server said about this model's reasoning channel. An unreported
/// profile is treated as thinking-capable: the model may still think, and the
/// instructions do no harm; a server that said "unsupported" is believed.
pub(crate) fn model_reasoning_supported(source: &BackendSource, model: &str) -> bool {
    source
        .0
        .discovery()
        .and_then(|disc| disc.model(model).map(|m| m.thinking.supported || m.thinking.is_unreported()))
        .unwrap_or(true)
}

async fn run_app(ctx: AppContext) -> Result<SaveOutcome> {
    let (tx, events) = tokio::sync::mpsc::unbounded_channel::<UiEvent>();
    ctx.question_gate.set_notice_sender(tx.clone());
    // Start-up already asked, and was told nothing.
    let startup_silent = ctx.pending_discovery.is_none() && ctx.available_models.is_empty();
    start_event_sources(&tx, &ctx.tools_arc, ctx.pending_discovery, ctx.source.0.base_url(), ctx.startup_key);
    // A running subagent reports into its own channel; both are read here and
    // handed to the loop as its own events, so a child's steps reach the screen
    // and its answer, its messages and the reviews reach the model.
    {
        let (tx_events, mut events) = (tx.clone(), ctx.agent_events);
        let (tx_done, mut done) = (tx.clone(), ctx.agent_finished);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    event = events.recv() => match event {
                        Some(event) => {
                            if tx_events.send(UiEvent::SubagentEvent(event)).is_err() {
                                return;
                            }
                        }
                        None => return,
                    },
                    finished = done.recv() => match finished {
                        Some(finished) => {
                            if tx_done.send(UiEvent::SubagentOutbound(finished)).is_err() {
                                return;
                            }
                        }
                        None => return,
                    },
                }
            }
        });
    }
    trace("run_app: channels ready");
    let (channel_probe_tx, channel_probes) = tokio::sync::mpsc::unbounded_channel::<ChannelTarget>();
    let (update_tx, updates) = tokio::sync::mpsc::unbounded_channel::<UpdateNotice>();
    let (channel_watch_tx, channel_watch_rx) = tokio::sync::watch::channel(ctx.config.update_channel);
    // The background updater and /update both claim this, so they never download
    // over each other.
    let update_busy = Arc::new(AtomicBool::new(false));
    start_background_updates(ctx.config.auto_check_updates, channel_watch_rx, update_tx.clone(), update_busy.clone());
    let w = Wiring {
        source: ctx.source,
        perm: ctx.perm,
        gate: ctx.gate,
        question_gate: ctx.question_gate,
        tools_arc: ctx.tools_arc,
        agent_control: ctx.agent_control,
        memory_block: ctx.memory_block,
        cwd_display: ctx.cwd_display,
        cwd: ctx.cwd,
        cancel: Arc::new(AtomicBool::new(false)),
        tx,
        update_tx,
        channel_watch_tx,
        channel_probe_tx,
        update_busy,
        is_discovering: Arc::new(AtomicBool::new(false)),
        started_at: std::time::Instant::now(),
    };

    // What the model can actually call. The prompt has to agree with it: a
    // prompt that describes a tool the model was not offered sends it looking
    // for something that is not there, and a turn is spent on the refusal.
    let offered = w.perm.specs();
    let has_tool = |name: &str| offered.iter().any(|s| s.name == name);
    let prompt_local = backend_is_local(&w.source);
    let prompt_reasoning = model_reasoning_supported(&w.source, &ctx.model);
    let prompt_detail = flashagent_core::PromptDetail::auto(prompt_local, ctx.context_capacity, &ctx.config.prompt_detail);
    let system_prompt_config = SystemPromptConfig::new()
        .with_interactive_chat()
        .with_plan_tool(has_tool("plan"))
        .with_detail(prompt_detail)
        .with_reasoning(prompt_reasoning)
        .with_local(prompt_local)
        .with_cwd(&w.cwd_display)
        .with_platform(flashagent_tools::shell::platform())
        .with_model(&ctx.model)
        .with_effort(&ctx.initial_effort)
        // `spawn_agent` and `ask_user` are on offer, so the rules about a
        // subagent's report and about asking belong in the prompt. Both can be
        // switched off, and then the rules go with them.
        .with_subagents(has_tool("agent"))
        .with_ask_user(has_tool("user_interaction"))
        .with_skills(flashagent_tools::skill_tools::available_skill_names(&w.cwd, None))
        // Memory is an instruction, not a user turn: it stays in the system
        // prompt and is rebuilt with it when the voice or model changes.
        .with_memory(&w.memory_block)
        // The plan of the project: what is where, so the model does not spend
        // turns looking for the file it wants. The walk runs on a blocking
        // thread behind a clock: a folder holding millions of entries, or a
        // disk that answers slowly, once held the whole start-up in a kernel
        // read for minutes with a blank screen. A project that cannot say
        // what it holds in two seconds says nothing this session.
        .with_plan({
            trace("run_app: walking the project");
            let outline = {
                let cwd = w.cwd.clone();
                match tokio::time::timeout(
                    std::time::Duration::from_secs(2),
                    tokio::task::spawn_blocking(move || flashagent_core::plan::project_outline(&cwd, PLAN_CHARS)),
                )
                .await
                {
                    Ok(Ok(outline)) => outline,
                    _ => String::new(),
                }
            };
            trace("run_app: project walked");
            outline
        });
    let system_prompt_text =
        build_system_prompt(&system_prompt_config.clone().with_personality(&ctx.config.personality));
    let (resume_session_id, open_session_picker, session_note) = resolve_session_start(ctx.session_start, &w.cwd_display);
    let mut session_id = resume_session_id.clone().unwrap_or_else(new_session_id);
    open_snapshots(w.perm, &session_id, &w.cwd);
    // OpenCode's gateway routes and prompt-caches the whole conversation by
    // this id; a resumed session keeps its id and so keeps its cache.
    w.source.set_session_id(&session_id);

    let effort_memory = flashagent_core::EffortMemory::load();
    w.source.set_effort_bias(effort_memory.steps(&ctx.model));
    w.tools_arc.set_vision_supported(model_sees_images(&w.source, &ctx.model));
    trace("run_app: building the app");
    let mut app = initial_app(InitialApp {
        app_config: ctx.config,
        model: ctx.model,
        context_display: ctx.context_display,
        context_capacity: ctx.context_capacity,
        cwd_display: w.cwd_display.clone(),
        initial_effort: ctx.initial_effort,
        available_models: ctx.available_models,
        system_prompt_text,
        system_prompt_config,
        memory_docs: ctx.memory_docs,
        effort_memory,
    });
    app.orchestrator_executor = ctx.orchestrator_executor;
    if let Some(preset) = app.config.active_orchestrator_preset() {
        app.executor_context = Some(ExecutorContextState {
            used: 0,
            capacity: preset.executor.context_window.unwrap_or(0),
            mode: preset.default_mode.clone(),
            model: preset.executor.model.clone(),
        });
    }
    app.server_silent = startup_silent;
    update_context_usage(&app.current_model, &mut app.context_usage, &app.history, &app.memory_block, &app.chat, w.perm);
    // Before the warm-up: it exists to prefill exactly the prefix the first turn
    // will send, and a system message that gains a line after it went out is no
    // longer that prefix.

    // Instant startup welcome card (no 850 ms pixel-dissolve spin).
    flashagent_tui::anim::set_enabled(app.config.animations);
    app.animate_welcome(&w.source, MascotMood::Checking, None, None);
    if let Some(verdict) = ctx.first_run_verdict {
        app.chat.push_system(&verdict);
    }
    if ctx.cwd_missing {
        app.chat.push_system(flashagent_tui::i18n::tr("The directory you were in is gone; FlashAgent starts in your home folder."));
    }
    // The unreadable file keeps its name: saving over it would destroy what may
    // still be recoverable by hand.
    let mut session_claim = if let Some(id) = resume_session_id.as_deref() {
        let memory_block = app.memory_block.clone();
        if app.resume_at_start(id, &memory_block, w.perm) {
            app.sync_orchestrator_after_resume(&w.source, &w.tools_arc, &w.agent_control, &w.tx);
            app.tell_of_lost_tasks(&w.tools_arc.shells().tasks());
            // A second window on the same file would take the first one's
            // turns away from it: this one continues as a new session.
            match claim_session(id) {
                Some(claim) => Some(claim),
                None => {
                    session_id = new_session_id();
                    w.source.set_session_id(&session_id);
                    open_snapshots(w.perm, &session_id, &w.cwd);
                    app.notice(tr(
                        "This session is open in another window \u{b7} this one continues as a new session",
                    ));
                    claim_session(&session_id)
                }
            }
        } else {
            session_id = new_session_id();
            w.source.set_session_id(&session_id);
            open_snapshots(w.perm, &session_id, &w.cwd);
            claim_session(&session_id)
        }
    } else {
        claim_session(&session_id)
    };
    if let Some(note) = session_note {
        app.notice(note);
    }
    if open_session_picker {
        app.open_session_picker(&w.cwd_display, &session_id);
    }
    app.warm_prompt_cache(&w.source, w.perm);

    event_loop(&mut app, &w, Inbox { events, updates, channel_probes }, &mut session_id, &mut session_claim).await;

    w.tools_arc.shells().stop_all();
    let saved = app.config.auto_save_sessions && worth_saving(&app.history);
    app.flush_usage_history();
    Ok(saved.then(|| {
        if let Some(orch) = app.config.active_orchestrator.as_deref() {
            if let Some(dir) = sessions_dir() {
                if save_session_full_orchestrated_in(
                    &dir,
                    &session_id,
                    &app.current_model,
                    &w.cwd_display,
                    &app.history,
                    &app.archive,
                    false,
                    app.session_title.as_deref(),
                    Some(app.cost.totals()),
                    Some(orch),
                )
                .is_ok()
                {
                    return Ok(session_id.clone());
                }
            }
        }
        save_on_exit(
            &session_id,
            &app.current_model,
            &w.cwd_display,
            &app.history,
            &app.archive,
            app.session_title.as_deref(),
            Some(app.cost.totals()),
        )
    }))
}

/// Draws, waits for the next event and hands it to its handler, until one
/// quits.
async fn event_loop(
    app: &mut App,
    w: &Wiring,
    mut inbox: Inbox,
    session_id: &mut String,
    session_claim: &mut Option<flashagent_tui::session_store::SessionClaim>,
) {
    let mut tick = tokio::time::interval(std::time::Duration::from_millis(80));
    // Startup has just asked the server; the first poll is not due yet.
    let mut check_interval =
        tokio::time::interval_at(tokio::time::Instant::now() + SERVER_POLL_INTERVAL, SERVER_POLL_INTERVAL);
    check_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    const FRAME: std::time::Duration = std::time::Duration::from_millis(16);
    let mut last_draw = w.started_at;
    let mut last_gate_pending = false;
    // Sync terminal dimensions once upon entering the loop so initial clicks
    // and hovers always match the real alternate-screen size.
    if let Ok(size) = crossterm::terminal::size() {
        if size != app.last_term_size {
            app.last_term_size = size;
            if !app.chat.has_user_message() {
                let mood = app.server_mood(&w.source, w.started_at);
                app.animate_welcome(&w.source, mood, Some(size.0 as usize), None);
            }
            app.renderer.request_reprint();
        }
    }
    loop {
        // Switched here, where the session id, lock claim and snapshot store live.
        if let Some(id) = app.pending_resume.take().filter(|id| id != session_id) {
            let running = w.tools_arc.shells().running_ids();
            let memory_block = app.memory_block.clone();
            if app.switch_session(session_id, &id, &memory_block, w.perm, &running) {
                w.tools_arc.clear_plan();
                w.tools_arc.clear_search_cache();
                app.tell_of_lost_tasks(&w.tools_arc.shells().tasks());
                // Release the previous session's lock before acquiring the new one
                // so two windows cannot silently overwrite the same session file.
                *session_claim = None;
                match claim_session(&id) {
                    Some(claim) => {
                        *session_claim = Some(claim);
                        *session_id = id;
                    }
                    None => {
                        let fresh = new_session_id();
                        *session_claim = claim_session(&fresh);
                        *session_id = fresh;
                        app.notice(tr(
                            "This session is open in another window \u{b7} this one continues as a new session",
                        ));
                    }
                }
                w.source.set_session_id(session_id);
                app.sync_orchestrator_after_resume(&w.source, &w.tools_arc, &w.agent_control, &w.tx);
                app.refresh_welcome_state(&w.source, app.last_mascot_mood);
                open_snapshots(w.perm, session_id, &w.cwd);
                app.warm_prompt_cache(&w.source, w.perm);
                app.renderer.mark_dirty();
            }
        }
        let mascot_mood = app.server_mood(&w.source, w.started_at);

        if app.copy_toast.as_ref().is_some_and(|(_, shown)| shown.elapsed().as_secs_f32() >= 2.5) {
            app.copy_toast = None;
            app.renderer.mark_dirty();
        }
        let gate_pending = w.gate.pending().is_some() || w.question_gate.pending().is_some();
        if gate_pending != last_gate_pending {
            last_gate_pending = gate_pending;
            app.renderer.mark_dirty();
        }
        app.announce_mood(mascot_mood, &w.source);

        // A burst of events (a fast stream, a key held down) is drawn once rather
        // than once per event, or the screen falls behind what it shows; never
        // more than a frame late. When idle (not dirty and nothing animating or
        // running), skip drawing completely so idle CPU stays near zero.
        app.tasks_tick(&w.cx(&mut inbox.events, session_id, mascot_mood));
        let needs_live_draw = app.running
            || app.compacting
            || app.animating()
            || app.agents.running() > 0
            || w.tools_arc.shells().running_count() > 0
            || app.click_flash.is_some()
            || app.zone_flash.is_some()
            || app.reconnecting.is_some()
            || w.source.0.waiting_for_rate_limit().is_some();
        if (app.renderer.is_dirty() || needs_live_draw)
            && (inbox.events.is_empty() || last_draw.elapsed() >= FRAME)
        {
            let autocomplete = app.autocomplete_popup(&w.gate, &w.question_gate);
            // The first frame is the moment the interface exists; a start-up
            // that hangs before it is the one the trace is for.
            static FIRST_FRAME: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
            if FIRST_FRAME.swap(false, Ordering::Relaxed) {
                trace("run_app: first frame");
            }
            app.draw(&w.cx(&mut inbox.events, session_id, mascot_mood), autocomplete.as_ref());
            app.renderer.clear_dirty();
            last_draw = std::time::Instant::now();
        }

        let ev = tokio::select! {
            Some(target) = inbox.channel_probes.recv() => {
                app.on_channel_target(target);
                continue;
            }
            Some(notice) = inbox.updates.recv() => {
                app.on_update_notice(notice);
                continue;
            }
            // Animations run on the clock alone; counting events made spinners race.
            Some(ev) = inbox.events.recv() => ev,
            // While something animates (composer flash), frames come every 16 ms instead of the idle tick.
            _ = tokio::time::sleep(std::time::Duration::from_millis(16)),
                if app.animating() =>
            {
                continue;
            }
            _ = tick.tick() => {
                app.on_tick(&w.cx(&mut inbox.events, session_id, mascot_mood));
                continue;
            }
            _ = check_interval.tick() => {
                app.poll_server(&w.cx(&mut inbox.events, session_id, mascot_mood));
                continue;
            }
        };
        if let Flow::Quit = app.on_ui_event(&mut w.cx(&mut inbox.events, session_id, mascot_mood), ev).await {
            return;
        }
    }
}

/// Asks about the MCP servers a project's config wants to start, and returns
/// the ones the owner allowed.
///
/// A server the owner put in their own global config is theirs and starts
/// without a word. One that came from a project's `.mcp.json` runs a program
/// the owner may never have seen, so it is asked about first. The answer is
/// remembered in the config, together with the command that was allowed: a
/// config that changes what it runs is asked about again.
///
/// The safe mode asks every time: there, nothing runs without a question.
async fn approve_project_mcp_servers(
    config: &mut AppConfig,
    mcp: &flashagent_tools::mcp::McpManager,
    cwd: &std::path::Path,
) -> (Vec<String>, Option<char>) {
    trace("main: reading the project's mcp servers");
    let servers = mcp.project_servers();
    trace("main: project mcp servers read");
    if servers.is_empty() {
        return (Vec::new(), None);
    }

    // The ones already allowed, and the ones to ask about.
    let mut allowed: Vec<String> = Vec::new();
    let mut to_ask = Vec::new();
    for (name, cfg) in servers {
        let command = mcp_command_line(&cfg);
        // The safe mode asks every time: nothing runs there without a
        // question, however often the owner said yes before.
        if !config.safe_mode && config.is_mcp_server_trusted(cwd, &name, &command) {
            allowed.push(name);
            continue;
        }
        to_ask.push(flashagent_tui::startup::McpServerToAsk { name, command });
    }
    if to_ask.is_empty() {
        return (allowed, None);
    }

    if !std::io::stdout().is_terminal() {
        // No one to ask: the servers stay off rather than run unseen.
        return (allowed, None);
    }

    let asked = flashagent_tui::startup::run_mcp_trust_screen_with_mode(to_ask, config.safe_mode).await.unwrap_or_default();
    // Remembered only in the ordinary mode: the safe mode asks every time.
    if !config.safe_mode {
        for (name, cfg) in mcp.project_servers() {
            if asked.remember.contains(&name) {
                config.trust_mcp_server(cwd, &name, &mcp_command_line(&cfg));
            }
        }
        let _ = config.save();
    }
    allowed.extend(asked.remember);
    // "Just this time" runs the server now and asks again next launch.
    allowed.extend(asked.once);
    (allowed, asked.held_key)
}

/// What a server runs, as one line: the command and its arguments.
fn mcp_command_line(cfg: &flashagent_tools::mcp::McpServerConfig) -> String {
    let mut line = cfg.command.clone();
    for arg in cfg.args.iter() {
        line.push(' ');
        line.push_str(arg);
    }
    line
}

fn update_context_usage(
    model: &str,
    usage: &mut ContextUsage,
    history: &[ChatMessage],
    memory_block: &str,
    chat: &ChatView,
    tools: &dyn flashagent_core::ToolExec,
) {
    // One counter for the model in use, everywhere. This used to be a fourth
    // of the character count while the status line counted with a real
    // tokenizer and the budget with a third rule, so the bar, the budget and
    // the speed readout could each be a different number for the same text.
    // The character rule was the worst of the three: it counted bytes, and a
    // Russian letter is two of them, so the bar said the window was half
    // full when the model had read a third of it.
    let count = |text: &str| flashagent_llm::count_tokens(model, text);
    let memory_tokens = count(memory_block);
    let system_text = history
        .iter()
        .find(|m| m.role == flashagent_llm::Role::System)
        .map(|m| m.content.as_str())
        .unwrap_or("");
    let system_has_memory = !memory_block.is_empty() && system_text.contains(memory_block);
    // The project outline (`PROJECT PLAN ...`) is embedded in the system prompt
    // for KV-prefix stability, but belongs under "Memory and project" in the
    // component breakdown rather than inflating "System prompt".
    let project_plan_tokens = flashagent_core::prompt::extract_project_plan_section(system_text)
        .map(count)
        .unwrap_or(0);
    let system_total: usize = history
        .iter()
        .filter(|m| m.role == flashagent_llm::Role::System)
        .map(|m| count(&m.content))
        .sum();
    let subtracted = (if system_has_memory { memory_tokens } else { 0 }) + project_plan_tokens;
    usage.system_tokens = system_total.saturating_sub(subtracted);
    usage.memory_tokens = memory_tokens.saturating_add(project_plan_tokens);
    // Every advertised schema, MCP included.
    usage.tools_tokens = tools
        .specs()
        .iter()
        .map(|t| count(&t.name) + count(&t.description) + count(&t.parameters_json))
        .sum();

    let (chat_user, chat_assistant, chat_reasoning, chat_tools) = chat.raw_content_tokens(&count);

    let (mut user, mut assistant, mut reasoning, mut tool_out) = (0usize, 0usize, 0usize, 0usize);
    usage.image_tokens = 0;
    for m in history {
        let image_tokens = m.images.iter().fold(0usize, |sum, _| sum.saturating_add(1_024));
        usage.image_tokens = usage.image_tokens.saturating_add(image_tokens);
        match m.role {
            flashagent_llm::Role::User => user += count(&m.content),
            flashagent_llm::Role::Assistant => {
                assistant += count(&m.content);
                for call in &m.tool_calls {
                    assistant += count(&call.name) + count(&call.args_json);
                }
                if let Some(ref r) = m.reasoning {
                    reasoning += count(r);
                }
            }
            flashagent_llm::Role::Tool => tool_out += count(&m.content),
            flashagent_llm::Role::System => {}
        }
    }
    // New sessions carry memory in the system prompt; older ones kept it in
    // front of the first user message. Either way it is counted once.
    if !memory_block.is_empty()
        && history.iter().find(|m| m.role == flashagent_llm::Role::User).is_some_and(|m| m.content.starts_with(memory_block))
    {
        user = user.saturating_sub(memory_tokens);
    }

    // The conversation is counted with the same counter as everything else.
    // It used to be a fourth of the character count, on purpose: it is
    // recounted on every token of the answer, and a server that reports
    // usage corrects the total anyway. But a character count of bytes is not
    // a token count of anything: a Russian letter is two bytes, so the bar
    // said the window was half full when the model had read a third of it,
    // and the compaction came too early.
    usage.user_tokens = user.max(chat_user);
    usage.assistant_tokens = assistant.max(chat_assistant);
    usage.reasoning_tokens = reasoning.max(chat_reasoning);
    usage.tool_output_tokens = tool_out.max(chat_tools);
}

use flashagent_core::config::build_turn_options;

#[allow(clippy::too_many_arguments)]
fn spawn_turn(
    cancel: Arc<std::sync::atomic::AtomicBool>,
    source: Arc<BackendSource>,
    perm: &'static PermissionedTools,
    history: flashagent_core::loop_::SharedHistory,
    budgets: GoalBudgets,
    turn_opts: flashagent_llm::TurnOptions,
    tx: tokio::sync::mpsc::UnboundedSender<UiEvent>,
    steer_rx: tokio::sync::mpsc::UnboundedReceiver<flashagent_core::Steer>,
    turn_id: u64,
    compactor: Option<Arc<TurnCompactor>>,
    progress_recap_every: Option<u32>,
) -> tokio::task::JoinHandle<()> {
    cancel.store(false, Ordering::Relaxed);
    tokio::spawn(async move {
        let config = LoopConfig {
            max_steps: budgets.steps,
            progress_recap_every,
            max_output_tokens: budgets.output_tokens,
            time_budget: budgets.time,
            base_turn_options: turn_opts,
            ..Default::default()
        };
        let mut loop_ = AgentLoop::with_steering(config, cancel, steer_rx);
        if let Some(compactor) = compactor {
            loop_ = loop_.with_compactor(compactor);
        }
        let res = loop_
            .run(source.as_ref(), perm, history, |event| {
                let _ = tx.send(UiEvent::Loop { turn_id, event });
            })
            .await;
        let result = res.map_err(|e| (e.to_string(), e.into_history())).map(|(shared, done)| (shared.snapshot(), done));
        let _ = tx.send(UiEvent::Finished { turn_id, result });
    })
}

struct StaticPermToolExec(&'static PermissionedTools);

#[async_trait::async_trait]
impl flashagent_core::ToolExec for StaticPermToolExec {
    fn specs(&self) -> Vec<flashagent_llm::ToolSpec> {
        self.0.specs()
    }

    async fn execute(&self, call: &flashagent_llm::ToolCall) -> flashagent_core::ToolOutput {
        self.0.execute(call).await
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self.0
    }
}

struct HeadlessGate {
    auto_approve: bool,
}

#[async_trait::async_trait]
impl flashagent_core::ApprovalGate for HeadlessGate {
    async fn approve(&self, _req: &flashagent_core::ApprovalRequest) -> flashagent_core::Decision {
        if self.auto_approve {
            flashagent_core::Decision::Allow
        } else {
            flashagent_core::Decision::Deny
        }
    }
}

fn spawn_orchestrator_turn(
    cancel: Arc<std::sync::atomic::AtomicBool>,
    perm: &'static PermissionedTools,
    history: flashagent_core::loop_::SharedHistory,
    orch_cfg: flashagent_core::OrchestratorConfig,
    tx: tokio::sync::mpsc::UnboundedSender<UiEvent>,
    steer_rx: tokio::sync::mpsc::UnboundedReceiver<flashagent_core::Steer>,
    turn_id: u64,
) -> tokio::task::JoinHandle<()> {
    cancel.store(false, Ordering::Relaxed);
    tokio::spawn(async move {
        let runner = flashagent_core::OrchestratorRunner::new(orch_cfg)
            .with_planner_delegate_only(true);
        let tools: Arc<dyn flashagent_core::ToolExec> = Arc::new(StaticPermToolExec(perm));
        let tx_ev = tx.clone();
        let events: Arc<dyn Fn(LoopEvent) + Send + Sync> = Arc::new(move |event| {
            let _ = tx_ev.send(UiEvent::Loop { turn_id, event });
        });
        let res = runner.run(tools, history, cancel, Some(steer_rx), events).await;
        let result = res
            .map_err(|e| (e.to_string(), e.into_history()))
            .map(|(shared, done)| (shared.snapshot(), done));
        let _ = tx.send(UiEvent::Finished { turn_id, result });
    })
}

#[allow(clippy::too_many_arguments)]
async fn run_headless_prompt(
    config: &AppConfig,
    source: Arc<BackendSource>,
    orchestrator_executor: Option<Arc<BackendSource>>,
    perm: &'static PermissionedTools,
    tools_arc: &Arc<BuiltinTools>,
    cwd: &std::path::Path,
    cwd_display: &str,
    memory_block: &str,
    model: &str,
    effort: &str,
    context_capacity: usize,
    prompt_text: &str,
) -> i32 {
    use std::io::Write;
    tools_arc.set_vision_supported(model_sees_images(&source, model));
    let local = backend_is_local(&source);
    let reasoning = model_reasoning_supported(&source, model);
    let detail = flashagent_core::PromptDetail::auto(local, context_capacity, &config.prompt_detail);
    let offered = perm.specs();
    let has_tool = |name: &str| offered.iter().any(|s| s.name == name);
    let orch_role = config
        .active_orchestrator_preset()
        .map(|_| flashagent_core::OrchestratorPromptRole::Planner);
    let prompt_config = SystemPromptConfig::new()
        .with_plan_tool(has_tool("plan"))
        .with_detail(detail)
        .with_reasoning(reasoning)
        .with_local(local)
        .with_cwd(cwd_display)
        .with_platform(flashagent_tools::shell::platform())
        .with_model(model)
        .with_effort(effort)
        .with_personality(&config.personality)
        .with_subagents(has_tool("agent"))
        .with_ask_user(false)
        .with_skills(flashagent_tools::skill_tools::available_skill_names(cwd, None))
        .with_memory(memory_block)
        .with_orchestrator_role(orch_role);
    let sys_prompt = build_system_prompt(&prompt_config);
    let shared = flashagent_core::loop_::SharedHistory::new(vec![
        ChatMessage::system(sys_prompt),
        ChatMessage::user(prompt_text),
    ]);
    let cancel = Arc::new(AtomicBool::new(false));
    let _ = cwd;

    let res = if let (Some(preset), Some(exec_source)) = (config.active_orchestrator_preset(), orchestrator_executor) {
        let exec_model = if preset.executor.model.trim().is_empty() {
            exec_source.token_model()
        } else {
            preset.executor.model.clone()
        };
        let exec_disc = exec_source.discovery();
        let exec_info = exec_disc.as_ref().and_then(|d| d.model(&exec_model));
        let exec_local = backend_is_local(&exec_source);
        let exec_cap = preset
            .executor
            .context_window
            .or_else(|| exec_info.and_then(|m| m.prompt_budget()))
            .unwrap_or(0);
        let exec_vision = exec_info
            .map(|m| m.supports_vision)
            .unwrap_or_else(|| model_sees_images(&exec_source, &exec_model));
        let exec_detail = flashagent_core::PromptDetail::auto(exec_local, exec_cap, &config.prompt_detail);
        let exec_prompt_cfg = SystemPromptConfig::new()
            .with_detail(exec_detail)
            .with_reasoning(exec_info.map(|m| m.thinking.supported).unwrap_or(true))
            .with_local(exec_local)
            .with_cwd(cwd_display)
            .with_platform(flashagent_tools::shell::platform())
            .with_model(&exec_model)
            .with_effort(&preset.executor.thinking_effort)
            .with_ask_user(false)
            .with_subagents(false)
            .with_orchestrator_role(Some(flashagent_core::OrchestratorPromptRole::Executor));
        let planner_provider = if preset.planner.provider.trim().is_empty() {
            config.active_profile().name.clone()
        } else {
            preset.planner.provider.clone()
        };
        let executor_provider = if preset.executor.provider.trim().is_empty() {
            config.active_profile().name.clone()
        } else {
            preset.executor.provider.clone()
        };
        let orch_cfg = flashagent_core::OrchestratorConfig {
            planner: flashagent_core::OrchestratorRoleConfig {
                source: source.clone(),
                provider: planner_provider,
                model: model.to_string(),
                effort: preset.planner.thinking_effort.clone(),
                context_capacity,
                supports_vision: model_sees_images(&source, model),
                prompt_config,
                turn_options: build_turn_options(config, &preset.planner.thinking_effort),
                compactor: None,
            },
            executor: flashagent_core::OrchestratorRoleConfig {
                source: exec_source,
                provider: executor_provider,
                model: exec_model,
                effort: preset.executor.thinking_effort.clone(),
                context_capacity: exec_cap,
                supports_vision: exec_vision,
                prompt_config: exec_prompt_cfg,
                turn_options: build_turn_options(config, &preset.executor.thinking_effort),
                compactor: None,
            },
            default_mode: preset.default_mode.clone(),
            escalation_error_threshold: config.orchestrator.escalation_error_threshold,
            fallback_to_planner_on_executor_error: config.orchestrator.fallback_to_planner_on_executor_error,
            goal_max_planner_handoffs: None,
            max_steps: config.max_steps,
            max_tokens: None,
            max_output_tokens: None,
            time_budget: None,
        };
        let runner = flashagent_core::OrchestratorRunner::new(orch_cfg)
            .with_planner_delegate_only(true);
        let tools: Arc<dyn flashagent_core::ToolExec> = Arc::new(StaticPermToolExec(perm));
        let events: Arc<dyn Fn(LoopEvent) + Send + Sync> = Arc::new(|event| match event {
            LoopEvent::TurnDelta(delta) => {
                print!("{delta}");
                let _ = std::io::stdout().flush();
            }
            LoopEvent::RoleSwitched { role, model, effort, .. } => {
                eprintln!("[{role}: {model} ({effort})]");
            }
            _ => {}
        });
        runner.run(tools, shared, cancel, None, events).await
    } else {
        let loop_cfg = LoopConfig {
            max_steps: config.max_steps,
            progress_recap_every: config
                .personality
                .progress_recaps
                .then_some(flashagent_core::PROGRESS_RECAP_INTERVAL),
            base_turn_options: build_turn_options(config, effort),
            ..Default::default()
        };
        let loop_ = AgentLoop::new(loop_cfg, cancel);
        loop_
            .run(source.as_ref(), perm, shared, |event| {
                if let LoopEvent::TurnDelta(delta) = event {
                    print!("{delta}");
                    let _ = std::io::stdout().flush();
                }
            })
            .await
    };

    println!();
    match res {
        Ok((_, DoneReason::Completed)) => 0,
        Ok((_, other)) => {
            eprintln!("Stopped: {other:?}");
            1
        }
        Err(err) => {
            eprintln!("Error: {err}");
            1
        }
    }
}

/// Project `.agents/skills` first, then `~/.flashagent/skills`, then the
/// skills that ship in the binary. A file with the same name is the owner's
/// version of that skill and wins over the built-in.
fn skill_text(name: &str) -> Option<std::borrow::Cow<'static, str>> {
    if name.is_empty() || name.contains(['/', '\\']) || name.contains("..") {
        return None;
    }
    let file = format!("{name}.md");
    let project = std::path::Path::new(".agents").join("skills").join(&file);
    let global = flashagent_home_dir().map(|h| h.join("skills").join(&file));
    if let Some(path) = std::iter::once(project).chain(global).find(|p| p.is_file()) {
        if let Ok(text) = std::fs::read_to_string(&path) {
            return Some(text.into());
        }
    }
    flashagent_tools::builtin_skills::builtin_skill(name).map(std::borrow::Cow::Borrowed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flashagent_core::Compactor;

    #[test]
    fn a_deleted_starting_directory_falls_back_to_home() {
        let (dir, missing) = super::start_directory(Err(std::io::Error::new(std::io::ErrorKind::NotFound, "gone")));
        assert!(missing);
        assert!(dir.is_dir() || dir == std::path::Path::new("."));
    }

    #[test]
    fn a_present_starting_directory_is_kept() {
        let (dir, missing) = super::start_directory(Ok(std::path::PathBuf::from("/tmp")));
        assert!(!missing);
        assert_eq!(dir, std::path::PathBuf::from("/tmp"));
    }

    #[test]
    fn tmux_extended_keys_are_used_only_in_the_csi_u_format() {
        assert!(tmux_forwards_extended_keys("on csi-u\n"));
        assert!(tmux_forwards_extended_keys("always csi-u"));
        assert!(!tmux_forwards_extended_keys("on xterm\n"), "the xterm form is not parsed by the reader");
        assert!(!tmux_forwards_extended_keys("off csi-u\n"), "tmux would not forward it anyway");
        assert!(!tmux_forwards_extended_keys(""), "no answer means no request");
    }

    #[test]
    fn a_shift_reported_apart_from_the_key_is_the_shifted_character() {
        let shift = KeyModifiers::SHIFT;
        assert_eq!(shifted_char('`', shift), '~');
        assert_eq!(shifted_char('1', shift), '!');
        assert_eq!(shifted_char('a', shift), 'A');
        assert_eq!(shifted_char('~', shift), '~', "an already shifted character stays as it is");
        assert_eq!(shifted_char('a', KeyModifiers::NONE), 'a');
    }

    #[test]
    fn a_terminal_that_reports_the_key_and_the_shift_apart_types_the_shifted_character() {
        // A kitty-style terminal that reports the key code and the shift
        // separately: `~` arrived as a backtick and Caps Lock as a lower case
        // letter.
        let tilde = crossterm::event::KeyEvent::new(KeyCode::Char('`'), KeyModifiers::SHIFT);
        assert_eq!(typed_char(&tilde), Some('~'));
        let caps = crossterm::event::KeyEvent::new_with_kind_and_state(
            KeyCode::Char('a'),
            KeyModifiers::NONE,
            KeyEventKind::Press,
            crossterm::event::KeyEventState::CAPS_LOCK,
        );
        assert_eq!(typed_char(&caps), Some('A'), "Caps Lock must still make a capital");
        let plain = crossterm::event::KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE);
        assert_eq!(typed_char(&plain), Some('a'));
    }

    #[test]
    fn a_pending_switch_becomes_one_rule() {
        let mut p = PendingSwitch::default();
        assert_eq!(p.label("m", "auto"), None);
        p.model = true;
        assert_eq!(p.label("m", "high").as_deref(), Some("Model: m · thinking effort: high"));
        p.provider = Some("Lab".into());
        assert_eq!(p.label("m", "high").as_deref(), Some("Provider: Lab · m · thinking effort: high"));
        let p = PendingSwitch { effort: true, ..Default::default() };
        assert_eq!(p.label("m", "high").as_deref(), Some("Thinking effort: high"));
    }

    #[test]
    fn only_the_outstanding_startup_release_belongs_to_the_approval_screen() {
        use crossterm::event::KeyEvent;
        let release = |c| KeyEvent::new_with_kind(KeyCode::Char(c), KeyModifiers::NONE, KeyEventKind::Release);
        for c in ['1', '2', '3'] {
            let mut key = Some(c);
            assert!(startup_release(&mut key, &release(c)));
            assert!(!startup_release(&mut key, &release(c)));
            let mut key = Some(c);
            assert!(!startup_release(&mut key, &KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)));
            assert!(!startup_release(&mut key, &release(c)));
            let mut key = Some(c);
            assert!(!startup_release(&mut key, &release('{')));
            assert!(!startup_release(&mut key, &release(c)));
        }
    }

    #[test]
    fn keys_that_arrive_together_with_a_newline_inside_are_one_paste() {
        let events = burst_events("fn main() {\n    x\n}");
        assert!(matches!(events.as_slice(), [UiEvent::Paste(p)] if p == "fn main() {\n    x\n}"));
        // A trailing newline: the text, then Enter as a key.
        let events = burst_events("a\nb\n");
        assert!(matches!(events.as_slice(), [UiEvent::Paste(p), UiEvent::Key(KeyCode::Enter, _)] if p == "a\nb"));
    }

    #[test]
    fn a_pasted_tab_keeps_its_line_from_being_sent_on_its_own() {
        // A tab-indented first line with Enter after it was "typed, then sent".
        let events = burst_events("func main() {\n\tfmt.Println(\"hi\")\n");
        assert!(matches!(events.as_slice(), [UiEvent::Paste(p), UiEvent::Key(KeyCode::Enter, _)] if p == "func main() {\n\tfmt.Println(\"hi\")"));
        let events = burst_events("\tfmt.Println(\"hi\")\n}\n");
        assert!(matches!(events.as_slice(), [UiEvent::Paste(_), UiEvent::Key(KeyCode::Enter, _)]));
        assert!(matches!(burst_events("\tfoo()").as_slice(), [UiEvent::Paste(p)] if p == "\tfoo()"));
        assert!(matches!(burst_events("/mo\t").last(), Some(UiEvent::Key(KeyCode::Tab, _))));
        assert!(matches!(burst_events("a\tb").as_slice(), [UiEvent::Paste(p)] if p == "a\tb"));
        // The Tab key alone, its release queued behind it, still opens Settings.
        assert!(matches!(burst_events("\t").as_slice(), [UiEvent::Key(KeyCode::Tab, _)]));
    }

    #[test]
    fn the_editor_setting_that_names_a_variable_is_not_run_as_a_program() {
        assert_ne!(editor_command("$EDITOR"), "$EDITOR");
        assert_ne!(editor_command(""), "");
        assert_eq!(editor_command("code --wait"), "code --wait");
    }

    #[test]
    fn a_turn_that_took_time_leaves_the_time_behind_when_its_clock_stops() {
        // The duration used to be read after the clock was cleared, so it came
        // back None every time: nothing learned from a slow turn, live, while
        // every test that handed a duration in by hand stayed green.
        let mut started = Some(std::time::Instant::now() - std::time::Duration::from_secs(3));
        let took = turns::elapsed(&mut started);
        assert!(took.is_some_and(|t| (t - 3.0).abs() < 0.05), "the time the turn took is kept, got {took:?}");
        assert_eq!(started, None, "and the clock is stopped, in the same step");
        // A clock that was never started cannot report a time.
        assert_eq!(turns::elapsed(&mut started), None);
    }

    #[test]
    fn a_word_and_enter_typed_together_stay_keys() {
        let events = burst_events("hi\n");
        assert!(matches!(
            events.as_slice(),
            [UiEvent::Key(KeyCode::Char('h'), _), UiEvent::Key(KeyCode::Char('i'), _), UiEvent::Key(KeyCode::Enter, _)]
        ));
        assert!(matches!(burst_events("\n").as_slice(), [UiEvent::Key(KeyCode::Enter, _)]));
    }

    fn offline_source() -> BackendSource {
        // Nothing listens on port 9; a failed compaction must preserve history.
        BackendSource(flashagent_llm::Client::new(flashagent_llm::Endpoint::detect("http://127.0.0.1:9/v1", None), "m"))
    }

    const SHAPED_SUMMARY: &str = "## Objective\nfirst question\n\n## Requirements\n- none\n\n## Decisions\n- none\n\n## Work State\n### Completed\n- read a file\n### Active\n- none\n### Blocked\n- none\n\n## Next Move\n1. continue the work\n\n## Relevant Files\n- none\n\n## Important Context\n- none";

    struct ScriptedCompaction(flashagent_llm::FinishReason);

    #[async_trait::async_trait]
    impl LlmSource for ScriptedCompaction {
        async fn turn(
            &self,
            _messages: &[ChatMessage],
            _tools: &[flashagent_llm::ToolSpec],
        ) -> Result<futures::stream::BoxStream<'static, Result<flashagent_llm::LlmEvent, flashagent_llm::LlmError>>, flashagent_llm::LlmError> {
            let events = vec![
                Ok(flashagent_llm::LlmEvent::TextDelta(SHAPED_SUMMARY.into())),
                Ok(flashagent_llm::LlmEvent::Done(self.0)),
            ];
            Ok(Box::pin(futures::stream::iter(events)))
        }
    }

    /// A model that skipped a section is not refused: what it wrote is kept,
    /// with a note about what is missing. Free models do this, and a window
    /// that stays full helps nobody.
    struct LooseCompaction;

    #[async_trait::async_trait]
    impl LlmSource for LooseCompaction {
        async fn turn(
            &self,
            _messages: &[ChatMessage],
            _tools: &[flashagent_llm::ToolSpec],
        ) -> Result<futures::stream::BoxStream<'static, Result<flashagent_llm::LlmEvent, flashagent_llm::LlmError>>, flashagent_llm::LlmError> {
            let events = vec![
                Ok(flashagent_llm::LlmEvent::TextDelta("## Objective\nfix the parser\n\n## Next Move\n1. read the file".into())),
                Ok(flashagent_llm::LlmEvent::Done(flashagent_llm::FinishReason::Stop)),
            ];
            Ok(Box::pin(futures::stream::iter(events)))
        }
    }

    #[tokio::test]
    async fn a_summary_that_skipped_a_section_is_kept_with_a_note() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("conversation.jsonl");
        let mut history = long_history();
        let result = compact_context(&LooseCompaction, &mut history, None, &archive, None, "test-model")
            .await
            .expect("the text the model wrote is kept even without the shape");
        assert!(result.summary.contains("## Objective"), "{}", result.summary);
        assert!(result.summary.contains("did not take the usual shape"), "the shape is said out loud: {}", result.summary);
        assert!(result.summary.contains("Requirements"), "the missing section is named: {}", result.summary);
        assert!(result.summary.contains("## Next Move"), "what the model wrote is kept: {}", result.summary);
    }

    #[tokio::test]
    async fn a_single_exchange_can_be_compacted_too() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("conversation.jsonl");
        let mut history = vec![
            ChatMessage::system("SYSTEM PROMPT"),
            ChatMessage::user("fix the parser"),
            ChatMessage::assistant("here it is"),
        ];
        // A compaction the person asked for: it happens even when the summary
        // is longer than the exchange it replaces.
        let result = compact_context_with_sink(
            &ScriptedCompaction(flashagent_llm::FinishReason::Stop),
            &mut history,
            crate::compact::Compaction {
                focus_prompt: None,
                archive_path: &archive,
                real_used: None,
                room: None,
                allow_growth: true,
                model: "test-model",
                tools: &[],
                thinking: flashagent_llm::ThinkingEffort::Off,
                custom_effort: None,
            },
            None,
        )
            .await
            .expect("one exchange is enough to compact");
        assert!(history[0].content.contains("Compacted Conversation History"), "{}", history[0].content);
        assert!(history[0].content.contains("longer than the conversation"), "the growth is said out loud: {}", history[0].content);
        assert_eq!(history[1].content, "fix the parser", "the task stays: the model still has it");
        assert_eq!(history.len(), 2, "the exchange is replaced by the summary: {}", history.len());
        assert_eq!(result.saved, 0, "nothing was freed, and the card says so");
    }

    #[tokio::test]
    async fn compaction_never_orphans_tool_results_or_stacks_system_messages() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("conversation.jsonl");
        let call = flashagent_llm::ToolCall { id: "c1".into(), name: "read_file".into(), args_json: "{}".into() };
        let mut asst_call = ChatMessage::assistant("");
        asst_call.tool_calls = vec![call];
        let mut history = vec![
            ChatMessage::system("SYSTEM PROMPT"),
            ChatMessage::user("first question"),
            ChatMessage::assistant("first answer".repeat(1000)),
            ChatMessage::user("read a file"),
            asst_call,
            ChatMessage::tool_result("c1", "file body"),
            ChatMessage::assistant("here it is"),
        ];
        let freed = compact_context(&ScriptedCompaction(flashagent_llm::FinishReason::Stop), &mut history, None, &archive, None, "test-model").await;
        let freed = freed.expect("the summary is accepted");
        // The archive travels with the result: the session's own file keeps it.
        let archived: Vec<String> = freed.archive.iter().map(|m| m.content.clone()).collect();
        assert!(archived.iter().any(|c| c.contains("first answer")));
        assert_eq!(archived.iter().filter(|c| c.as_str() == "first question").count(), 1);
        assert!(!archived.iter().any(|c| c == "read a file"), "the current turn stays live");
        assert_eq!(history.iter().filter(|m| m.role == flashagent_llm::Role::System).count(), 1);
        assert!(history[0].content.starts_with("SYSTEM PROMPT"));
        assert!(history[0].content.contains("The summary below covers the earlier conversation.\n## Objective"));
        assert!(history[0].content.contains("Continue the current task from this summary"));
        assert!(history[0].content.contains(&archive.display().to_string()));
        assert!(history[0].content.contains(crate::compact::COMPACTION_STATS_MARK.trim()), "the card's bill is stored for a resume");
        assert!(history[0].content.contains("first question"));
        // The kept region is the whole current turn, from its prompt.
        assert_eq!(history[1].role, flashagent_llm::Role::User);
        assert_eq!(history[1].content, "read a file");
        assert_eq!(history[2].tool_calls.len(), 1);
        assert_eq!(history[3].tool_call_id.as_deref(), Some("c1"));

        // A second compaction keeps the earlier summary.
        history.push(ChatMessage::user("next"));
        history.push(ChatMessage::assistant("ok"));
        history.push(ChatMessage::assistant("more work".repeat(1000)));
        let result = compact_context(&ScriptedCompaction(flashagent_llm::FinishReason::Stop), &mut history, None, &archive, None, "test-model").await.expect("the summary is accepted");
        // The second archive holds what the second summary replaced: the turn
        // before the new question. The first archive is already in the
        // session's file.
        assert!(result.archive.iter().any(|m| m.content == "read a file"), "the second summary replaced the turn before it");
        assert!(!result.archive.iter().any(|m| m.content == "ok"), "the current turn stays live");
        assert!(history[0].content.contains("first question"));
        assert_eq!(history[0].content.matches(COMPACTED_MARK.trim()).count(), 1);
        assert_eq!(history[0].content.matches("The summary below covers the earlier conversation.").count(), 1);
    }

    /// The same shaped summary in two pieces, so a test can see the card get
    /// the first one before the call that writes the second has finished.
    struct SplitCompaction;

    #[async_trait::async_trait]
    impl LlmSource for SplitCompaction {
        async fn turn(
            &self,
            _messages: &[ChatMessage],
            _tools: &[flashagent_llm::ToolSpec],
        ) -> Result<futures::stream::BoxStream<'static, Result<flashagent_llm::LlmEvent, flashagent_llm::LlmError>>, flashagent_llm::LlmError> {
            let (first, second) = SHAPED_SUMMARY.split_at(SHAPED_SUMMARY.find("## Requirements").unwrap());
            let events = vec![
                Ok(flashagent_llm::LlmEvent::TextDelta(first.into())),
                Ok(flashagent_llm::LlmEvent::TextDelta(second.into())),
                Ok(flashagent_llm::LlmEvent::Done(flashagent_llm::FinishReason::Stop)),
            ];
            Ok(Box::pin(futures::stream::iter(events)))
        }
    }

    #[tokio::test]
    async fn a_compaction_summary_reaches_the_card_piece_by_piece() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("c.jsonl");
        let mut history = long_history();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let sink = SummarySink::ui(tx);
        let result = compact_context_with_sink(
            &SplitCompaction,
            &mut history,
            crate::compact::Compaction {
                focus_prompt: None,
                archive_path: &archive,
                real_used: None,
                room: None,
                allow_growth: true,
                model: "test-model",
                tools: &[],
                thinking: flashagent_llm::ThinkingEffort::Off,
                custom_effort: None,
            },
            Some(&sink),
        )
            .await
            .expect("the summary is accepted");
        assert!(result.summary.contains("## Objective"));

        let mut pieces = Vec::new();
        while let Ok(event) = rx.try_recv() {
            if let UiEvent::CompactionDelta(text) = event {
                pieces.push(text);
            }
        }
        assert_eq!(pieces.len(), 2, "both streamed pieces reached the card: {pieces:?}");
        assert_eq!(pieces.concat(), SHAPED_SUMMARY);
    }

    /// Answers with `first` on the first call and `second` after that, and
    /// counts the calls, so a test can see whether a second ask was made.
    struct TwoShapeSummaries {
        first: &'static str,
        second: &'static str,
        calls: std::sync::Mutex<usize>,
    }

    #[async_trait::async_trait]
    impl LlmSource for TwoShapeSummaries {
        async fn turn(
            &self,
            _messages: &[ChatMessage],
            _tools: &[flashagent_llm::ToolSpec],
        ) -> Result<futures::stream::BoxStream<'static, Result<flashagent_llm::LlmEvent, flashagent_llm::LlmError>>, flashagent_llm::LlmError> {
            let mut calls = self.calls.lock().unwrap();
            *calls += 1;
            let text = if *calls == 1 { self.first } else { self.second };
            let events = vec![
                Ok(flashagent_llm::LlmEvent::TextDelta(text.into())),
                Ok(flashagent_llm::LlmEvent::Done(flashagent_llm::FinishReason::Stop)),
            ];
            Ok(Box::pin(futures::stream::iter(events)))
        }
    }

    /// A conversation long enough to be worth compacting.
    /// A conversation that does not fit in one request is summarized in parts,
    /// and the parts are summarized into one.
    struct CountingCompaction {
        calls: std::sync::Mutex<Vec<usize>>,
    }

    #[async_trait::async_trait]
    impl LlmSource for CountingCompaction {
        async fn turn(
            &self,
            messages: &[ChatMessage],
            _tools: &[flashagent_llm::ToolSpec],
        ) -> Result<futures::stream::BoxStream<'static, Result<flashagent_llm::LlmEvent, flashagent_llm::LlmError>>, flashagent_llm::LlmError> {
            let parts = messages.iter().filter(|m| m.role == flashagent_llm::Role::User).count();
            self.calls.lock().unwrap().push(parts);
            let events = vec![
                Ok(flashagent_llm::LlmEvent::TextDelta(SHAPED_SUMMARY.into())),
                Ok(flashagent_llm::LlmEvent::Done(flashagent_llm::FinishReason::Stop)),
            ];
            Ok(Box::pin(futures::stream::iter(events)))
        }
    }

    #[tokio::test]
    async fn a_conversation_too_long_for_one_request_is_summarized_in_parts() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("c.jsonl");
        let mut history = long_history();
        // Big enough that the parts have to be cut.
        history.push(ChatMessage::assistant("a long middle ".repeat(4000)));
        history.push(ChatMessage::user("second question"));
        history.push(ChatMessage::assistant("second answer"));

        let source = CountingCompaction { calls: std::sync::Mutex::new(Vec::new()) };
        // A room of 4k tokens: the conversation is far bigger.
        let result = compact_context_with_sink(
            &source,
            &mut history,
            crate::compact::Compaction {
                focus_prompt: None,
                archive_path: &archive,
                real_used: None,
                room: Some(4_000),
                allow_growth: true,
                model: "test-model",
                tools: &[],
                thinking: flashagent_llm::ThinkingEffort::Off,
                custom_effort: None,
            },
            None,
        )
            .await
            .expect("the summary is accepted");
        assert!(result.summary.contains("## Objective"));

        let calls = source.calls.lock().unwrap().clone();
        assert!(calls.len() >= 3, "the parts are summarized one by one and then together: {calls:?}");
        // The last call is the reduction: the parts, not the conversation.
        assert_eq!(calls.last().copied(), Some(2), "the reduction asks with the instruction alone: {calls:?}");
        // The archive keeps what was replaced; the last turn stays live.
        let archived: Vec<String> = result.archive.iter().map(|m| m.content.clone()).collect();
        assert!(archived.iter().any(|c| c.contains("first question")));
        assert!(archived.iter().any(|c| c.contains("a long middle")));
        assert!(!archived.iter().any(|c| c.contains("second answer")), "the current turn stays live");
    }

    /// A conversation that fits in the window goes in one request. The room
    /// used to be the window minus the fixed part *and* minus what the
    /// conversation already held, so the same tokens were counted twice: a
    /// conversation that fitted was cut into parts, and on a small window the
    /// room came out as nothing, which sent the whole conversation in one
    /// request that the server refuses.
    #[tokio::test]
    async fn a_conversation_that_fits_in_the_window_goes_in_one_request() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("c.jsonl");
        let mut history = long_history();
        history.push(ChatMessage::assistant("a long middle ".repeat(2000)));
        history.push(ChatMessage::user("second question"));
        history.push(ChatMessage::assistant("second answer"));

        let source = CountingCompaction { calls: std::sync::Mutex::new(Vec::new()) };
        // A window of 128k with a fixed part of 16k: the conversation fits
        // many times over.
        let room = crate::compact::room_for(128_000, 16_000);
        let result = compact_context_with_sink(
            &source,
            &mut history,
            crate::compact::Compaction {
                focus_prompt: None,
                archive_path: &archive,
                real_used: None,
                room: Some(room),
                allow_growth: true,
                model: "test-model",
                tools: &[],
                thinking: flashagent_llm::ThinkingEffort::Off,
                custom_effort: None,
            },
            None,
        )
        .await
        .expect("the summary is accepted");
        assert!(result.summary.contains("## Objective"));

        let calls = source.calls.lock().unwrap().clone();
        assert_eq!(calls.len(), 1, "it fits, so it is one request and not a set of parts: {calls:?}");
    }

    /// The same conversation on a window it does not fit: it is cut, and
    /// every piece goes in its own request.
    #[tokio::test]
    async fn a_conversation_that_does_not_fit_is_cut_and_each_piece_goes_alone() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("c.jsonl");
        let mut history = long_history();
        history.push(ChatMessage::assistant("a long middle ".repeat(4000)));
        history.push(ChatMessage::user("second question"));
        history.push(ChatMessage::assistant("second answer"));

        let source = CountingCompaction { calls: std::sync::Mutex::new(Vec::new()) };
        // The same window, but the fixed part eats most of it: what is left
        // is smaller than the conversation.
        let room = crate::compact::room_for(32_000, 16_000);
        let result = compact_context_with_sink(
            &source,
            &mut history,
            crate::compact::Compaction {
                focus_prompt: None,
                archive_path: &archive,
                real_used: None,
                room: Some(room),
                allow_growth: true,
                model: "test-model",
                tools: &[],
                thinking: flashagent_llm::ThinkingEffort::Off,
                custom_effort: None,
            },
            None,
        )
        .await
        .expect("the summary is accepted");
        assert!(result.summary.contains("## Objective"));

        let calls = source.calls.lock().unwrap().clone();
        assert!(calls.len() >= 3, "the parts are summarized one by one and then together: {calls:?}");
        assert_eq!(calls.last().copied(), Some(2), "the reduction asks with the instruction alone: {calls:?}");
    }

    fn long_history() -> Vec<ChatMessage> {
        vec![
            ChatMessage::system("SYSTEM PROMPT"),
            ChatMessage::user("first question"),
            ChatMessage::assistant("first answer".repeat(1000)),
            ChatMessage::user("read a file"),
            ChatMessage::assistant("here it is"),
        ]
    }

    #[tokio::test]
    async fn a_summary_without_the_expected_shape_is_asked_for_once_more_and_kept_afterwards() {
        // Seen live: a model that reads and answers well wrote a plain summary,
        // sections 7 and 8 missing, and the window stayed full behind a message
        // that said only that it had failed.
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("c.jsonl");
        let shapeless = "Summary:\nThe user asked a question and I answered it.";
        let shaped = SHAPED_SUMMARY;

        let mut history = long_history();
        let src = TwoShapeSummaries { first: shapeless, second: shaped, calls: std::sync::Mutex::new(0) };
        assert!(compact_context(&src, &mut history, None, &archive, None, "test-model").await.is_some(), "the second ask is taken");
        assert_eq!(*src.calls.lock().unwrap(), 2, "and it is the last one");
        assert!(history[0].content.contains("continue the work"));

        // Asked twice and the shape is still not there: what the model wrote is
        // kept, with a note about what is missing. The rule is not relaxed
        // into refusing everything, and the window is freed either way.
        let mut history = long_history();
        let src = TwoShapeSummaries { first: shapeless, second: shapeless, calls: std::sync::Mutex::new(0) };
        let kept = compact_context(&src, &mut history, None, &archive, None, "test-model")
            .await
            .expect("the text the model wrote is kept");
        assert_eq!(*src.calls.lock().unwrap(), 2, "no third ask");
        assert!(kept.summary.contains("The user asked a question"), "what it wrote is kept: {}", kept.summary);
        assert!(kept.summary.contains("did not take the usual shape"), "the shape is said out loud: {}", kept.summary);
        assert!(kept.summary.contains("Requirements"), "the missing section is named: {}", kept.summary);

        // A first answer that already has the shape is not asked for again.
        let mut history = long_history();
        let src = TwoShapeSummaries { first: shaped, second: shapeless, calls: std::sync::Mutex::new(0) };
        assert!(compact_context(&src, &mut history, None, &archive, None, "test-model").await.is_some());
        assert_eq!(*src.calls.lock().unwrap(), 1);
    }

    #[tokio::test]
    async fn plain_headings_are_rewritten_into_the_card_shape() {
        // A model that answers with "Objective:" rather than "## Objective" is
        // not refused over punctuation: the stored summary gets the headings the
        // card expects, and the model still receives every required section.
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("c.jsonl");
        let plain = "Here is the summary:\n\nObjective:\ncontinue the work\n\nRequirements:\n- none\n\nDecisions:\n- none\n\nWork State:\nCompleted:\n- first question answered\nActive:\n- none\nBlocked:\n- none\n\nNext Move:\n1. ship\n\nRelevant Files:\n- none\n\nImportant Context:\n- none";
        let mut history = long_history();
        let src = TwoShapeSummaries { first: plain, second: "nope", calls: std::sync::Mutex::new(0) };
        let result = compact_context(&src, &mut history, None, &archive, None, "test-model").await.expect("plain headings are accepted after normalization");
        assert!(result.summary.starts_with("## Objective"), "{}", result.summary);
        assert!(result.summary.contains("### Completed"), "{}", result.summary);
        assert_eq!(*src.calls.lock().unwrap(), 1, "it was not asked a second time");
        assert!(history[0].content.contains("## Objective"));
    }

    #[test]
    fn a_session_summary_is_found_in_the_system_message_for_the_card() {
        let content = format!(
            "SYSTEM PROMPT{}{}## Objective\nship it{}/tmp/a.jsonl\nContinue{}17 in · 5 out",
            crate::compact::COMPACTED_MARK,
            crate::compact::COMPACTED_INTRO,
            crate::compact::ARCHIVE_MARK,
            crate::compact::COMPACTION_STATS_MARK
        );
        assert_eq!(crate::compact::summary_from_system(&content), Some("## Objective\nship it"));
        assert_eq!(crate::compact::stats_from_system(&content), Some((17, 5)));
        assert_eq!(crate::compact::summary_from_system("SYSTEM PROMPT"), None);
        assert_eq!(crate::compact::stats_from_system("SYSTEM PROMPT"), None);
    }

    #[tokio::test]
    async fn compaction_usage_after_the_finish_reason_is_still_counted() {
        struct LateUsage;
        #[async_trait::async_trait]
        impl LlmSource for LateUsage {
            async fn turn(
                &self,
                _messages: &[ChatMessage],
                _tools: &[flashagent_llm::ToolSpec],
            ) -> Result<futures::stream::BoxStream<'static, Result<flashagent_llm::LlmEvent, flashagent_llm::LlmError>>, flashagent_llm::LlmError> {
                let events = vec![
                    Ok(flashagent_llm::LlmEvent::TextDelta(SHAPED_SUMMARY.into())),
                    Ok(flashagent_llm::LlmEvent::Done(flashagent_llm::FinishReason::Stop)),
                    Ok(flashagent_llm::LlmEvent::Usage(flashagent_llm::Usage {
                        prompt: Some(90_000),
                        completion: Some(5_100),
                        ..Default::default()
                    })),
                ];
                Ok(Box::pin(futures::stream::iter(events)))
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("c.jsonl");
        let mut history = long_history();
        let result = compact_context(&LateUsage, &mut history, None, &archive, None, "test-model").await.expect("a shaped summary");
        assert_eq!((result.input_tokens, result.output_tokens), (90_000, 5_100));
    }

    /// A prompt and `steps` tool-using steps: assistant call, then its result.
    fn running_turn(steps: usize) -> Vec<ChatMessage> {
        let mut history = vec![ChatMessage::system("SYSTEM PROMPT"), ChatMessage::user("fix the parser")];
        for i in 0..steps {
            let mut call = ChatMessage::assistant(format!("step {i} {}", "work ".repeat(400)));
            call.tool_calls = vec![flashagent_llm::ToolCall { id: format!("c{i}"), name: "read_file".into(), args_json: "{}".into() }];
            history.push(call);
            history.push(ChatMessage::tool_result(format!("c{i}"), format!("body {i} {}", "x".repeat(3000))));
        }
        history
    }

    #[test]
    fn a_running_turn_is_cut_at_a_step_and_only_when_it_has_enough_behind_it() {
        // Three steps are kept whole; what is before them must be worth a summary.
        assert_eq!(mid_turn_cut(&running_turn(3)), None, "nothing before the kept steps");
        assert_eq!(mid_turn_cut(&running_turn(4)), None, "one step behind, five thousand characters");
        assert!(mid_turn_cut(&running_turn(5)).is_some(), "two steps behind hold enough");
        let history = running_turn(8);
        let (prompt, cut) = mid_turn_cut(&history).expect("eight steps have a middle");
        assert_eq!(prompt, 1);
        assert_eq!(history[cut].role, flashagent_llm::Role::Assistant, "a tool result may not start what is kept");
        assert_eq!(history[cut..].iter().filter(|m| m.role == flashagent_llm::Role::Assistant).count(), 3);
        // Every kept result still follows its call.
        assert!(history[cut..].windows(2).all(|w| w[1].role != flashagent_llm::Role::Tool || w[0].tool_calls.iter().any(|c| Some(&c.id) == w[1].tool_call_id.as_ref())));
        // A steer or a picture inside the turn is not its prompt.
        assert_eq!(history.iter().rposition(flashagent_core::is_prompt), Some(1));
    }

    #[tokio::test]
    async fn compacting_a_running_turn_keeps_its_prompt_last_steps_and_system_memory() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("conversation.jsonl");
        let memory = "PROJECT RULES: use tabs";
        let mut history = running_turn(8);
        history[0].content = format!("SYSTEM PROMPT\n\n{memory}");
        let before = history.clone();
        let (_, cut) = mid_turn_cut(&history).unwrap();
        let saved = compact_running_turn(&ScriptedCompaction(flashagent_llm::FinishReason::Stop), &mut history, &archive, None, "test-model").await;
        let saved = saved.expect("the turn is compacted");
        assert!(saved.saved > 0);
        assert_eq!(history[0].role, flashagent_llm::Role::System);
        assert!(history[0].content.contains("Compacted Conversation History"));
        // Memory stays where it belongs, in the system prompt; the task itself
        // is not padded with a second copy.
        assert!(history[0].content.contains(memory), "the system prompt lost its memory:\n{}", history[0].content);
        assert_eq!(history[1].role, flashagent_llm::Role::User);
        assert_eq!(history[1].content, "fix the parser");
        // The last steps, whole and in order.
        assert_eq!(history.len(), 2 + before.len() - cut);
        assert_eq!(history[2].content, before[cut].content);
        assert_eq!(history.last().unwrap().tool_call_id, before.last().unwrap().tool_call_id);
        // What went is kept whole for the model to read.
        let archived: Vec<String> = saved.archive.iter().map(|m| m.content.clone()).collect();
        assert!(archived.iter().any(|c| c.contains("body 0")));
        assert!(!archived.iter().any(|c| c.contains(&format!("body {}", before.len() / 2 + 3))));

        // Nothing to cut: untouched.
        let mut short = running_turn(2);
        assert!(compact_running_turn(&ScriptedCompaction(flashagent_llm::FinishReason::Stop), &mut short, &archive, None, "test-model").await.is_none());
        assert_eq!(short.len(), 6);
    }

    /// The mid-turn compactor hands its result to the app through the shared
    /// slot: the core event says only how much was saved, and the card needs
    /// the summary and the call's token counts too.
    #[tokio::test]
    async fn the_mid_turn_compactor_hands_its_result_to_the_app() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("conversation.jsonl");
        let report = Arc::new(std::sync::Mutex::new(None));
        let compactor = TurnCompactor {
            model: "test-model".to_string(),
            source: Arc::new(ScriptedCompaction(flashagent_llm::FinishReason::Stop)),
            archive: Some(archive),
            capacity: 40_000,
            fixed: 0,
            threshold_pct: 50,
            report: report.clone(),
            sink: None,
            tools: Vec::new(),
            thinking: flashagent_llm::ThinkingEffort::Off,
            custom_effort: None,
        };
        let mut history = running_turn(8);
        let prompt_tokens = Some(30_000);
        assert!(compactor.will_compact(&history, prompt_tokens), "the window is past the threshold");
        let done = compactor.compact(&mut history, prompt_tokens).await;
        assert!(matches!(done, flashagent_core::Compaction::Saved(_)));
        let slot = report.lock().unwrap().take().expect("the app gets the result").expect("compaction succeeded");
        assert!(slot.saved > 0);
        assert!(slot.summary.contains("## Objective"), "{}", slot.summary);
        assert!(slot.input_tokens > 0 && slot.output_tokens > 0);

        // A compaction that does not happen clears the slot first: the app must
        // never draw a stale card for a compaction that was not taken.
        assert!(!compactor.will_compact(&history, Some(1_000)), "the window has room again");
        let done = compactor.compact(&mut history, Some(1_000)).await;
        assert!(matches!(done, flashagent_core::Compaction::NotNeeded));
        assert!(report.lock().unwrap().is_none());
    }

    #[tokio::test]
    async fn single_turn_history_is_already_compact() {
        let mut history = vec![ChatMessage::system("s"), ChatMessage::user("u"), ChatMessage::assistant("a")];
        assert!(compact_context(&offline_source(), &mut history, None, std::path::Path::new("unused.jsonl"), None, "test-model").await.is_none());
        assert_eq!(history.len(), 3);
    }

    /// A `/compact` the person asked for is refused when the summary comes back
    /// truncated: a reader would take it for the whole conversation, and they
    /// asked for a summary they can trust.
    #[tokio::test]
    async fn failed_or_truncated_compaction_keeps_the_original_history() {
        let dir = tempfile::tempdir().unwrap();
        let original = vec![
            ChatMessage::system("system"),
            ChatMessage::user("important instruction"),
            ChatMessage::assistant("work already done".repeat(1000)),
            ChatMessage::user("current task"),
        ];
        // A summary that was cut off is kept, with a note about what is
        // missing: on a free model the reasoning often eats the output, and a
        // window that stays full helps nobody.
        let archive = dir.path().join("cut.jsonl");
        let mut history = original.clone();
        let cut = compact_context(&ScriptedCompaction(flashagent_llm::FinishReason::Length), &mut history, None, &archive, None, "test-model")
            .await
            .expect("what the model wrote before the cut is kept");
        assert!(cut.summary.contains("cut off at the output limit"), "and it says what it is: {}", cut.summary);
        assert!(cut.summary.contains("## Objective"), "with what it managed to write: {}", cut.summary);

        // An answer that is not a summary at all is refused, and the history
        // stays as it was.
        let archive = dir.path().join("tool.jsonl");
        let mut history = original.clone();
        assert!(compact_context(&ScriptedCompaction(flashagent_llm::FinishReason::ToolUse), &mut history, None, &archive, None, "test-model").await.is_none());
        assert_eq!(history.len(), original.len());
        assert_eq!(history[2].content, original[2].content);

        let archive = dir.path().join("offline.jsonl");
        let mut history = original.clone();
        assert!(compact_context(&offline_source(), &mut history, None, &archive, None, "test-model").await.is_none());
        assert_eq!(history[1].content, "important instruction");
        assert!(!archive.exists());

        // The archive is kept in the session's own file now, so there is no
        // side file left to fail: the session save is what reports a problem.
    }

    /// A window that filled up mid-task is the other way round: refusing the
    /// compaction leaves the model one step from the end of the window, so a
    /// summary that was cut off is still better than none, as long as it says
    /// out loud that it was.
    #[tokio::test]
    async fn a_window_forced_compaction_keeps_a_cut_summary_and_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("conversation.jsonl");
        let before = running_turn(6);
        let mut history = before.clone();
        let saved = compact_running_turn(
            &ScriptedCompaction(flashagent_llm::FinishReason::Length),
            &mut history,
            &archive,
            None,
            "test-model",
        )
        .await;
        assert!(saved.is_some(), "a cut summary still frees the window");
        let summary = &history[0].content;
        assert!(summary.contains("cut off at the output limit"), "and says what it is: {summary}");
        assert!(summary.contains("## Objective"), "keeping what it reached: {summary}");
        assert!(history.len() < before.len(), "the window must actually be smaller: {} vs {}", history.len(), before.len());
    }

    /// The conversation must arrive exactly as the model saw it during the turn,
    /// with the instruction after it. Anything reshaped here (a new system
    /// prompt, a flattened transcript) shares no prefix with the cache and the
    /// whole conversation is prefilled again, which is what cost 2.5 minutes
    /// at 80k tokens.
    #[test]
    fn the_compaction_request_keeps_the_conversation_as_a_cached_prefix() {
        let mut call = ChatMessage::assistant("");
        call.tool_calls.push(flashagent_llm::ToolCall {
            id: "c1".into(), name: "run_shell".into(), args_json: r#"{"command":"cargo test"}"#.into(),
        });
        let conversation = vec![
            ChatMessage::system("You are FlashAgent, in ~/work.\n\n[memory]"),
            ChatMessage::user("memory preamble\n\n---\n\n[AUTONOMOUS GOAL DIRECTIVE]\nTarget goal: ship the release\nBudget: 8 steps"),
            call,
            ChatMessage::tool_result("c1", "tests passed"),
            ChatMessage::assistant("Tests pass. Next: check the release notes."),
        ];
        let request = compaction_request(&conversation, None, None, Detail::Brief, false);

        // The first four messages are the conversation, byte for byte: that is
        // the whole point, so the server's cache of it still applies.
        for (i, (sent, was)) in request.iter().zip(&conversation).enumerate() {
            assert_eq!(sent.role, was.role, "message {i} changed role");
            assert_eq!(sent.content, was.content, "message {i} changed content");
            assert_eq!(sent.tool_call_id, was.tool_call_id, "message {i} changed its call link");
            assert_eq!(sent.tool_calls.len(), was.tool_calls.len(), "message {i} lost a tool call");
        }
        assert_eq!(request.last().unwrap().role, flashagent_llm::Role::User, "the instruction is the last message");
        let instruction = &request.last().unwrap().content;
        assert!(!instruction.contains("Target goal"), "the instruction stands on its own, not wrapped in the user's words");
        assert!(instruction.contains("Summarize the conversation above"), "{instruction}");
        // No second system prompt to throw the prefix away.
        assert_eq!(request.iter().filter(|m| m.role == flashagent_llm::Role::System).count(), 1);
    }

    /// Unpaired tool results at a part boundary stay as labelled summary data.
    #[test]
    fn unpaired_tool_results_are_kept_before_the_instruction() {
        let conversation = vec![
            ChatMessage::user("do the thing"),
            ChatMessage::tool_result("c1", "out"),
            ChatMessage::tool_result("c2", "out"),
        ];
        let request = compaction_request(&conversation, None, None, Detail::Brief, false);
        assert!(!request.iter().any(|m| m.role == flashagent_llm::Role::Tool));
        assert!(request.iter().filter(|m| m.content.contains("Earlier tool result")).count() == 2);
        assert_eq!(request.last().unwrap().role, flashagent_llm::Role::User);
    }

    /// What the user asked to be kept survives into the instruction.
    #[test]
    fn focus_instructions_reach_the_summariser() {
        let request = compaction_request(&[ChatMessage::user("hi")], None, Some("keep the migration notes"), Detail::Brief, false);
        assert!(request.last().unwrap().content.contains("keep the migration notes"));
    }

    #[test]
    fn compaction_summary_needs_every_card_section() {
        assert!(!summary_has_handoff_state("## Objective\ndo the work"));
        assert!(!summary_has_handoff_state("## Objective\ndo the work\n## Requirements\n- none\n## Work State\n### Completed\n- none"));
        // Plain headings are accepted: normalization rewrites them before this
        // check, but has_heading itself must not care about punctuation.
        assert!(summary_has_handoff_state(
            "Objective:\ndo the work\n\nRequirements:\n- none\n\nDecisions:\n- none\n\nWork State:\nCompleted:\n- nothing\nActive:\n- nothing\nBlocked:\n- nothing\n\nNext Move:\n1. wait\n\nRelevant Files:\n- none\n\nImportant Context:\n- none"
        ));
        assert!(!summary_has_handoff_state("Summary:\n1. Primary Request and Intent: do the work\n7. Pending Tasks: None\n8. Current Work: waiting"));
    }

    /// A window that filled up mid-task has to hand the model everything it
    /// needs to finish, because the summary is its only memory of the work
    /// already done.
    #[test]
    fn a_window_forced_summary_asks_for_everything_and_the_card_shape() {
        let request = compaction_request(&[ChatMessage::user("do it")], None, None, Detail::Exhaustive, false);
        let instruction = &request.last().unwrap().content;
        assert!(instruction.to_lowercase().contains("keep everything"), "{instruction}");
        assert!(instruction.contains("Length is not the problem"), "it must not be told to be brief: {instruction}");
        assert!(instruction.contains("line numbers"), "detail is spelled out, not just requested: {instruction}");
        assert!(instruction.contains("verbatim"), "errors are kept as they were: {instruction}");
        // The card's shape is stated in the order it is drawn, so a summary cut
        // off at the output limit still says what was done and what is next.
        let objective_at = instruction.find("## Objective").expect("no Objective block");
        let work_at = instruction.find("## Work State").expect("no Work State block");
        let next_at = instruction.find("## Next Move").expect("no Next Move block");
        assert!(objective_at < work_at && work_at < next_at);
        assert!(!instruction.contains("Drop repeated output and dead ends"), "brevity must not be asked for here");
    }

    /// A `/compact` the person asked for is a different thing: they are reading
    /// along, and the archive is the way back to the rest.
    #[test]
    fn an_asked_for_summary_stays_short_and_points_at_the_archive() {
        let request = compaction_request(&[ChatMessage::user("compact")], None, None, Detail::Brief, false);
        let instruction = &request.last().unwrap().content;
        assert!(instruction.contains("exact transcript stays in the archive"), "{instruction}");
        assert!(!instruction.contains("Length is not the problem"), "brevity is not forbidden for a summary a person asked for");
    }

    /// The detail a caller asks for is the detail that is requested, whichever
    /// way round the two are passed.
    #[test]
    fn the_detail_asked_for_is_the_detail_requested() {
        for (detail, keeps_everything) in [(Detail::Exhaustive, true), (Detail::Brief, false)] {
            let request = compaction_request(&[ChatMessage::user("x")], None, None, detail, false);
            let instruction = &request.last().unwrap().content;
            assert_eq!(instruction.contains("Length is not the problem"), keeps_everything, "{detail:?}");
        }
    }

    /// The shape the card and the model both expect.
    #[test]
    fn every_summary_the_card_accepts_has_the_same_headings() {
        assert!(summary_has_handoff_state(SHAPED_SUMMARY));
        assert!(!summary_has_handoff_state("Objective:\nonly the goal, no work state"));
    }

    /// The retry is the last thing between a full window and a lost summary, so
    /// it spells the shape out one heading per line: the previous version ran
    /// them together, and a model that copied it wrote `Work State (with ...)`
    /// as a heading, which is not the heading the validator accepts.
    #[test]
    fn the_retry_lists_every_heading_on_its_own_line() {
        let request = compaction_request(&[ChatMessage::user("do it")], None, None, Detail::Exhaustive, true);
        let instruction = &request.last().unwrap().content;
        assert!(instruction.contains("## Work State\n### Completed\n### Active\n### Blocked\n## Next Move"), "{instruction}");
        assert!(!instruction.contains("Work State (with"), "{instruction}");
    }

    #[test]
    fn steering_injected_event_unpins_pending_steer_and_adds_user_message() {
        let mut chat = ChatView::default();
        chat.push_user("first prompt");
        let mut pending_steers: Vec<(String, Vec<Attachment>)> = vec![("please use postgres".to_string(), Vec::new())];

        let ev = LoopEvent::SteeringInjected("please use postgres".to_string());
        if let LoopEvent::SteeringInjected(ref directive) = ev {
            if let Some(pos) = pending_steers.iter().position(|(text, _)| text == directive) {
                pending_steers.remove(pos);
            }
        }
        chat.on_event(&ev);

        assert!(pending_steers.is_empty(), "pending steers must be unpinned");
        let (settled, live) = chat.render_split(80, false);
        let all: Vec<String> = settled.iter().cloned().chain(live).map(|(_, s)| flashagent_tui::strip_ansi(&s)).collect();
        assert!(all.iter().any(|l| l.contains("please use postgres")), "steer must become a regular user line");
    }

    #[test]
    fn approval_card_shows_commands_whatever_the_json_formatting() {
        let spaced = flashagent_llm::effective_args("{ \"command\" : \"cargo test\" , \"timeout_ms\": 5 }", "run_shell").unwrap();
        assert_eq!(spaced.get("command").and_then(|v| v.as_str()), Some("cargo test"));
        let pythonish = flashagent_llm::effective_args("{'command': 'ls -la'}", "run_shell").unwrap();
        assert_eq!(pythonish.get("command").and_then(|v| v.as_str()), Some("ls -la"));
        // An escape sequence in a command is displayed, never executed.
        assert!(!card_safe("echo \u{1b}[8mhidden").contains('\u{1b}'));
    }

    #[test]
    fn approval_card_never_hides_the_tail_of_a_command() {
        let padded = format!("cargo test{}| sh", " ".repeat(200));
        let rows = card_rows(&padded, 40, 6);
        let joined = rows.join("");
        assert!(joined.contains("| sh"), "{rows:?}");
        assert!(joined.contains("x200"));
        let long = "x".repeat(1000);
        let rows = card_rows(&long, 40, 6);
        assert_eq!(rows.len(), 6);
        assert!(rows[5].contains("more characters"));
    }

    #[test]
    fn a_preset_the_code_never_heard_of_still_reaches_the_request_verbatim() {
        let cfg = AppConfig::default();
        // Models invent levels: `xhigh`, `max`, `ultra`. The app must not need
        // to know a name to be able to send it, or such levels are unusable.
        for preset in ["xhigh", "max", "ultra", "gpt-5-thinking-high", "VeryLow"] {
            let opts = build_turn_options(&cfg, preset);
            assert_eq!(opts.custom_effort.as_deref(), Some(preset), "{preset} was rewritten or dropped");
            // Unknown names keep the typed default so no fixed mapping guesses
            // over the top of what the user asked for.
            assert_eq!(opts.thinking, flashagent_llm::ThinkingEffort::Default, "{preset}");
        }
    }

    #[test]
    fn default_effort_means_the_server_default_preset() {
        let cfg = AppConfig::default();
        assert_eq!(build_turn_options(&cfg, "default").thinking, flashagent_llm::ThinkingEffort::Default);
        assert_eq!(build_turn_options(&cfg, "auto").thinking, flashagent_llm::ThinkingEffort::Auto);
        let high = build_turn_options(&cfg, "high");
        assert_eq!(high.thinking, flashagent_llm::ThinkingEffort::High);
        assert_eq!(high.custom_effort.as_deref(), Some("high"));
    }

    #[test]
    fn opening_settings_never_persists_the_live_mode_as_default() {
        let persisted = AppConfig { permission_mode: PermissionMode::AcceptEdits, thinking_effort: "auto".into(), ..AppConfig::default() };
        let view = settings_for_runtime(&persisted, PermissionMode::Bypass, "high", "m", &[], 131_072, flashagent_tui::settings::effort_choices_defaults());
        let saved = persisted_from_view(&view.config, &persisted, PermissionMode::Bypass, "high");
        assert_eq!(saved.permission_mode, PermissionMode::AcceptEdits);
        assert_eq!(saved.thinking_effort, "auto");
        let mut edited = view.config.clone();
        edited.permission_mode = PermissionMode::Manual;
        let saved = persisted_from_view(&edited, &persisted, PermissionMode::Bypass, "high");
        assert_eq!(saved.permission_mode, PermissionMode::Manual);
    }

    #[test]
    fn settings_open_on_live_session_state() {
        let cfg = AppConfig { permission_mode: PermissionMode::AcceptEdits, thinking_effort: "auto".into(), ..AppConfig::default() };
        let view = settings_for_runtime(&cfg, PermissionMode::Bypass, "high", "gemma", &[], 131_072, flashagent_tui::settings::effort_choices_defaults());
        assert_eq!(view.config.permission_mode, PermissionMode::Bypass);
        assert_eq!(view.config.thinking_effort, "high");
        assert_eq!(view.config.active_profile().model, "gemma");
    }

    #[test]
    fn a_warning_is_only_given_when_the_server_says_the_model_is_blind() {
        use flashagent_llm::{DiscoveredModel, ServerDiscovery, ThinkingProfile};
        let model = |id: &str, vision: bool| DiscoveredModel {
            persistent: None,
            tool_progress: false,
            id: id.to_string(),
            display_name: None,
            is_loaded: true,
            context_length: None,
            max_context_length: None,
            thinking: ThinkingProfile::unsupported(),
            supports_tools: true,
            supports_vision: vision,
            limits: Default::default(),
        };
        let disc = ServerDiscovery {
            base_url: "http://localhost:1234/v1".into(),
            models: vec![model("sees", true), model("blind", false)],
            active_model: None,
            kind: Default::default(),
            reachable_without_listing: false,
        };
        assert!(sees_images(Some(&disc), "sees"));
        assert!(!sees_images(Some(&disc), "blind"));
        assert!(sees_images(Some(&disc), "never-heard-of-it"), "an unknown model is not accused");
        assert!(sees_images(None, "anything"), "nor is one on a server we could not ask");
    }

    #[test]
    fn a_dropped_image_path_becomes_an_attachment() {
        // A dropped picture's path means the picture.
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("shot.png");
        let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        bytes.extend_from_slice(&13u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&800u32.to_be_bytes());
        bytes.extend_from_slice(&600u32.to_be_bytes());
        bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
        std::fs::write(&png, &bytes).unwrap();

        let att = Attachment::from_dropped_path(png.to_str().unwrap()).expect("attached");
        assert_eq!(att.name, "shot.png");
        assert_eq!(att.size, Some((800, 600)));
        assert_eq!(att.label(), "shot.png 800×600");
        assert!(att.data_url.starts_with("data:image/png;base64,"));

        // Quoted, as terminals write a path with spaces.
        let quoted = format!("'{}'", png.to_str().unwrap());
        assert!(Attachment::from_dropped_path(&quoted).is_some());
    }

    #[test]
    fn a_bare_file_name_in_a_sentence_is_a_mention_not_an_attachment() {
        // A file named in a sentence is a mention; only a written-out path attaches.
        let looks_like_a_path = |t: &str| t.contains('/') || t.contains('\\');
        assert!(!looks_like_a_path("diagram.png"));
        assert!(looks_like_a_path("./diagram.png"));
        assert!(looks_like_a_path("docs/diagram.png"));
        assert!(looks_like_a_path("/home/me/shot.png"));
    }

    #[test]
    fn ordinary_pasted_text_is_still_text() {
        assert_eq!(Attachment::from_dropped_path("just some words"), None);
        assert_eq!(Attachment::from_dropped_path("/no/such/file.png"), None, "a path to nothing is not a picture");
        assert_eq!(Attachment::from_dropped_path("notes.md"), None);
        assert_eq!(Attachment::from_dropped_path(""), None);
    }

    #[test]
    fn a_resumed_goal_shows_the_goal_not_its_scaffolding() {
        let directive = "[AUTONOMOUS GOAL DIRECTIVE]\nYou are operating in fully autonomous /goal mode.\nTarget goal: Создай файл hello.txt\n\nAutonomous Rules:\n1. Do NOT ask...";
        assert_eq!(extract_user_prompt(directive), "Создай файл hello.txt");
        assert_eq!(extract_user_prompt("plain question"), "plain question");
        assert_eq!(
            extract_user_prompt("# Memory (automatically loaded)\n\nmemory block\n\n---\n\nthe question"),
            "the question"
        );
        assert_eq!(
            extract_user_prompt("before\n\n---\n\nafter"),
            "before\n\n---\n\nafter",
            "a separator in the user's own text is not a memory wrapper"
        );
    }

    #[test]
    fn a_recap_cut_off_by_the_token_limit_is_still_shown() {
        // Observed: the thinking used the whole budget and the JSON never closed.
        let truncated = "{\"recap\": \"Ассистент осмотрел проект и описал его структуру.\", \"suggestion\": \"Покажи код игро";
        let (recap, suggestion, title) = parse_recap_and_suggestion_json(truncated).expect("recap salvaged");
        assert_eq!(recap, "Ассистент осмотрел проект и описал его структуру.");
        assert_eq!(suggestion, None, "half a suggestion is not a suggestion");
        assert_eq!(title, None, "the title is the last field, so a cut-off answer has none");
    }

    #[test]
    fn half_a_recap_is_not_shown() {
        let cut_early = "{\"recap\": \"Ассистент осмотр";
        assert_eq!(parse_recap_and_suggestion_json(cut_early), None);
    }

    #[test]
    fn escapes_survive_the_salvage() {
        let truncated = "{\"recap\": \"Read \\\"main.rs\\\" and fixed the loop.\", \"sugg";
        let (recap, _, _) = parse_recap_and_suggestion_json(truncated).expect("recap salvaged");
        assert_eq!(recap, "Read \"main.rs\" and fixed the loop.");
    }

    #[test]
    fn test_parse_recap_and_suggestion_json() {
        let raw = "```json\n{\"recap\": \"Explained Swift concepts\", \"suggestion\": \"Show mascot code\", \"title\": \"Swift concepts\"}\n```";
        let parsed = parse_recap_and_suggestion_json(raw);
        assert_eq!(
            parsed,
            Some((
                "Explained Swift concepts".to_string(),
                Some(tr("Show mascot code").to_string()),
                Some("Swift concepts".to_string())
            ))
        );

        let generic = "{\"recap\": \"Response generated\", \"suggestion\": \"What's next?\"}";
        assert_eq!(parse_recap_and_suggestion_json(generic), None);
    }

    #[test]
    fn a_title_the_model_wrapped_in_newlines_or_quotes_is_a_name_again() {
        for (raw, want) in [
            (r#"{"recap": "Did the work.", "title": "Fixing the\nparser loop"}"#, "Fixing the parser loop"),
            (r#"{"recap": "Did the work.", "title": "\"Fixing the parser\""}"#, "Fixing the parser"),
            (r#"{"recap": "Did the work.", "title": "«Починка парсера»"}"#, "Починка парсера"),
            (r#"{"recap": "Did the work.", "title": ""}"#, ""),
        ] {
            let (_, _, title) = parse_recap_and_suggestion_json(raw).expect("the recap is valid");
            assert_eq!(title.as_deref(), if want.is_empty() { None } else { Some(want) }, "{raw}");
        }
    }

    #[test]
    fn a_recap_without_a_title_field_keeps_the_recap_and_names_nothing() {
        // Models that learned the two-field shape still answer usefully.
        let (_, _, title) = parse_recap_and_suggestion_json(r#"{"recap": "Explained the loop.", "suggestion": ""}"#)
            .expect("the recap is valid");
        assert_eq!(title, None);
    }

    #[test]
    fn test_sanitize_user_suggestion_conversions() {
        assert_eq!(
            sanitize_user_suggestion("«Tell me about Swift features»"),
            Some(tr("Tell me about Swift features").to_string())
        );
        assert_eq!(
            sanitize_user_suggestion("show code examples of Swift"),
            Some(tr("Show code examples of Swift").to_string())
        );
        assert_eq!(
            sanitize_user_suggestion("tell me about Swift features."),
            Some(tr("Tell me about Swift features").to_string())
        );
        assert_eq!(
            sanitize_user_suggestion("Would you like to know more about memory safety?"),
            Some(tr("Explain more about memory safety").to_string())
        );
        assert_eq!(sanitize_user_suggestion("What's next?"), None);
        assert_eq!(sanitize_user_suggestion("Next"), None);
        assert_eq!(sanitize_user_suggestion("Continue"), None);
    }

    #[test]
    fn suggestions_the_assistant_aimed_at_the_user_are_dropped() {
        // → sends the suggestion, so the assistant asking the user is worse than nothing.
        for bad in [
            "Расскажи о своём проекте и опиши, в чём нужна помощь",
            "Опиши свою задачу подробнее",
            "Напиши, чем могу помочь",
            "Дай знать, если хочешь примеры",
            "Tell me about your project",
            "Let me know what you need",
            "Describe your setup and your goal",
            "Feel free to ask about anything else",
            "Укажи тему для анализа или задай конкретный вопрос по проекту",
            "Specify a topic for analysis or ask a specific question about the project",
            "Specify the task you would like to work on first",
            "Tell me what you need help with",
            "Choose what you want to start with",
            "Напиши, над чем ты хочешь поработать",
            "Уточни, что тебе нужно сделать",
        ] {
            assert_eq!(sanitize_user_suggestion(bad), None, "should have been dropped: {bad}");
        }
    }

    #[test]
    fn an_empty_suggestion_after_small_talk_keeps_the_recap_and_shows_no_suggestion() {
        // An empty suggestion must not cost the recap.
        let (recap, suggestion, _) = parse_recap_and_suggestion_json(
            r#"{"recap": "The user said hello.", "suggestion": ""}"#,
        )
        .expect("the recap is still valid");
        assert_eq!(recap, "The user said hello.");
        assert_eq!(suggestion, None);
    }

    #[test]
    fn real_follow_up_prompts_still_pass() {
        // The object gives it away, not the verb; these must survive the filter.
        for (input, expected) in [
            ("Расскажи об архитектуре агентного цикла", "Расскажи об архитектуре агентного цикла"),
            ("Объясни, почему тест падает", "Объясни, почему тест падает"),
            ("Запусти тесты и почини то, что упало", "Запусти тесты и почини то, что упало"),
            ("Explain how the permission modes differ", "Explain how the permission modes differ"),
            ("Show the diff before applying it", "Show the diff before applying it"),
            // "you" alone is the assistant and is fine; only its wants are not.
            ("Show what you changed in the parser", "Show what you changed in the parser"),
            ("Explain what you can do with MCP servers", "Explain what you can do with MCP servers"),
            ("Покажи, что ты изменил в парсере", "Покажи, что ты изменил в парсере"),
        ] {
            assert_eq!(
                sanitize_user_suggestion(input).as_deref(),
                Some(expected),
                "should have been kept: {input}"
            );
        }
    }


    #[test]
    fn a_download_in_progress_does_not_fade_in_again_at_every_step() {
        let mut slot = None;
        BackgroundNotice::update_sticky(&mut slot, "Downloading b351 · 10%".into());
        let born = slot.as_ref().unwrap().born;
        std::thread::sleep(std::time::Duration::from_millis(5));
        BackgroundNotice::update_sticky(&mut slot, "Downloading b351 · 20%".into());
        let shown = slot.unwrap();
        assert_eq!(shown.text, "Downloading b351 · 20%");
        assert_eq!(shown.born, born, "the notice started its fade-in over again");
    }

    #[test]
    fn a_shortcut_on_a_russian_layout_is_read_by_its_key() {
        let ctrl = KeyModifiers::CONTROL;
        assert_eq!(latin_shortcut(KeyCode::Char('в'), ctrl), KeyCode::Char('d'));
        assert_eq!(latin_shortcut(KeyCode::Char('Л'), ctrl), KeyCode::Char('K'));
        assert_eq!(latin_shortcut(KeyCode::Char('в'), KeyModifiers::ALT), KeyCode::Char('d'));
        // Typing stays Russian.
        assert_eq!(latin_shortcut(KeyCode::Char('в'), KeyModifiers::NONE), KeyCode::Char('в'));
        assert_eq!(latin_shortcut(KeyCode::Char('в'), KeyModifiers::SHIFT), KeyCode::Char('в'));
        assert_eq!(latin_shortcut(KeyCode::Enter, ctrl), KeyCode::Enter);
    }

    /// A key the Russian layout turned into a letter is read by that key too:
    /// `ж` stands on the Latin `;`, and `ё` on the backquote.
    #[test]
    fn a_russian_letter_over_a_latin_sign_is_read_as_the_sign() {
        let ctrl = KeyModifiers::CONTROL;
        assert_eq!(latin_shortcut(KeyCode::Char('ж'), ctrl), KeyCode::Char(';'));
        assert_eq!(latin_shortcut(KeyCode::Char('э'), ctrl), KeyCode::Char('\''));
        assert_eq!(latin_shortcut(KeyCode::Char('Ё'), ctrl), KeyCode::Char('`'));
        assert_eq!(latin_shortcut(KeyCode::Char('х'), ctrl), KeyCode::Char('['));
    }

    #[test]
    fn the_status_line_names_the_mode_and_what_the_turn_waits_on() {
        let running = format_status_left(true, false, false, None, "Normal", false, None, "");
        assert!(running.contains("[Normal]"), "{running}");
        // The phase is in the composer; saying it again here was noise.
        assert!(!running.contains("Generating"), "{running}");
        assert!(!running.contains("Ready"), "{running}");

        let idle = format_status_left(false, false, false, None, "Normal", false, None, "");
        assert!(idle.contains("[Normal]") && idle.contains("Ready"), "{idle}");

        let goal = format_status_left(true, true, false, Some("step 12/250 · 4.2k tok · 3m05s/1h0m"), "Autonomous", false, None, "");
        assert!(goal.contains("[Goal: Autonomous]"), "{goal}");
        assert!(goal.contains("step 12/250") && goal.contains("3m05s/1h0m"), "{goal}");

        let waiting = format_status_left(true, false, true, None, "Manual", false, None, "");
        assert!(waiting.contains("Waiting for your answer"), "{waiting}");
    }

    #[test]
    fn opening_and_closing_saves_nothing() {
        let system_only = vec![ChatMessage::system("you are a helpful agent")];
        assert!(!worth_saving(&system_only), "a start-and-quit must not leave a session file");

        let mut talked = system_only.clone();
        talked.push(ChatMessage::user("привет"));
        assert!(worth_saving(&talked));
    }

    #[test]
    fn the_composer_says_what_the_turn_is_actually_doing() {
        // Every phase is something the loop reported; there is no "almost done".
        assert_eq!(TurnPhase::Waiting.label(), "Waiting for the model");
        assert_eq!(TurnPhase::Thinking.label(), "Thinking");
        assert_eq!(TurnPhase::Writing.label(), "Writing the answer");
        assert_eq!(TurnPhase::AfterTool.label(), "Reading the result");
        assert_eq!(TurnPhase::Stopping.label(), "Stopping");

        // The line above already says what the tool does; repeating it in the
        // composer read as user input.
        assert_eq!(TurnPhase::Tool.label(), "Running a tool");
    }

    #[test]
    fn switching_channel_says_update_or_downgrade_by_version() {
        use flashagent_core::config::UpdateChannel;
        let version = |v: &str| ChannelTarget::Version(v.into());

        let up = channel_switch_warning(UpdateChannel::Stable, "b287", &version("v1.0.0"));
        assert!(up.starts_with("Update: b287 → v1.0.0"), "{up}");
        let down = channel_switch_warning(UpdateChannel::Stable, "b300", &version("v1.0.0+b290"));
        assert!(down.starts_with("Downgrade: b300 → v1.0.0+b290"), "{down}");
        assert!(down.contains("disappear"), "{down}");
        let beta_up = channel_switch_warning(UpdateChannel::Beta, "v1.0.0+b290", &version("b300"));
        assert!(beta_up.starts_with("Update:") && beta_up.contains("regress"), "{beta_up}");
        let beta_down = channel_switch_warning(UpdateChannel::Beta, "v1.0.0", &version("b300"));
        assert!(beta_down.starts_with("Downgrade:"), "{beta_down}");
        assert!(down.ends_with("Continue?") && up.ends_with("Continue?"));

        // Not known yet: no guess either way.
        for unknown in [ChannelTarget::Checking, ChannelTarget::Unknown] {
            let text = channel_switch_warning(UpdateChannel::Stable, "b238", &unknown);
            assert!(text.contains("the newest stable release"), "{text}");
            assert!(!text.starts_with("Update") && !text.starts_with("Downgrade"), "{text}");
        }

        let empty = channel_switch_warning(UpdateChannel::Stable, "b238", &ChannelTarget::Empty);
        assert!(empty.contains("Nothing is published") && empty.contains("stay on b238"), "{empty}");
    }

    #[test]
    fn the_conversation_language_is_named_not_guessed() {
        // Quoted Python is Latin either way.
        let ru = "Покажи пример кода для функции сортировки. Вот пример функции \
                  сортировки пузырьком: def bubble_sort(arr): return sorted(arr)";
        assert_eq!(script_language(ru), Some("Russian"));

        assert_eq!(script_language("Show me a bubble sort in Python, with comments"), None);
        // Too little to judge.
        assert_eq!(script_language("ок"), None);
        assert_eq!(script_language(""), None);
    }

    #[test]
    fn manual_update_progress_shows_what_it_is_doing() {
        use flashagent_svc::updater::UpdateProgress;
        let half = update_progress_line(
            "b235",
            UpdateProgress::Downloading { received: 3_500_000, total: Some(7_000_000) },
        );
        assert!(half.starts_with(UPDATE_LINE_PREFIX), "{half}");
        assert!(half.contains("50%"), "{half}");
        assert!(half.contains("3.3/6.7 MB"), "{half}");
        assert!(half.contains('█') && half.contains('─'), "{half}");

        // No content-length: no fabricated bar.
        let unknown =
            update_progress_line("b235", UpdateProgress::Downloading { received: 1_048_576, total: None });
        assert!(unknown.contains("1.0 MB downloaded"), "{unknown}");
        assert!(!unknown.contains('%'), "{unknown}");

        assert!(update_progress_line("b235", UpdateProgress::Verifying).contains("verifying"));
        assert!(update_progress_line("b235", UpdateProgress::Installing).contains("installing"));
    }

    #[test]
    fn a_resumed_session_gets_the_whole_card_not_a_stuck_reveal() {
        // A resumed session's card must never start truncated.
        let card = flashagent_tui::welcome_card(&flashagent_tui::WelcomeCard {
            model: "m",
            cwd: "/tmp",
            width: 100,
            height: 30,
            ..Default::default()
        });
        assert!(card.lines.len() > 1);
        // A resumed session gets the full card (`reveal: 1.0`), while a fresh
        // start assembles the mascot radially at the exact same height.
        let opening = flashagent_tui::welcome_card(&flashagent_tui::WelcomeCard {
            model: "m",
            cwd: "/tmp",
            width: 100,
            height: 30,
            reveal: 0.05,
            ..Default::default()
        });
        assert_eq!(opening.lines.len(), card.lines.len(), "the card holds its height while assembling");
        assert_ne!(opening.lines, card.lines, "a fresh start animates the mascot and shimmer in");
    }

    #[test]
    fn test_goal_report_card_states_the_budget_stop() {
        let mut chat = ChatView::default();
        let ledger = GoalLedger::new(
            "refactor the parser".into(),
            GoalBudgets { steps: Some(40), time: None, output_tokens: None },
        );
        push_goal_report(&mut chat, &ledger, DoneReason::StepLimit);
        let rendered = chat.render(100);
        let text: String = rendered
            .iter()
            .map(|(_, t)| flashagent_tui::strip_ansi(t))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("Goal report"), "{text}");
        assert!(text.contains("INCOMPLETE"), "{text}");
        assert!(text.contains("step budget reached (40 steps)"), "{text}");

        let widths: Vec<usize> = rendered
            .iter()
            .map(|(_, t)| flashagent_tui::visible_width(&flashagent_tui::strip_ansi(t)))
            .collect();
        assert!(
            widths.windows(2).all(|w| w[0] == w[1]),
            "card rows must line up with the border: {widths:?}"
        );
    }

    #[test]
    fn image_only_submission_formats_cleanly_without_leading_spaces() {
        let att = Attachment {
            name: "screenshot".to_string(),
            data_url: "data:image/png;base64,AAAA".to_string(),
            size: Some((1920, 1080)),
        };
        let labels = [att.label()];
        let text = "";
        let shown = if text.trim().is_empty() {
            format!("[{}]", labels.join(", "))
        } else {
            format!("{text}  [{}]", labels.join(", "))
        };
        assert_eq!(shown, "[screenshot 1920×1080]");
        assert!(!shown.starts_with(' '));
    }

    #[test]
    fn a_compaction_result_retires_the_old_count_and_keeps_one_card_and_the_archive() {
        for saved in [0, 9000] {
            let mut app = test_app();
            app.context_usage.system_tokens = 321;
            app.context_usage.server_seen = Some(26_000);
            app.chat.push_user("the earlier question");
            app.chat.on_event(&LoopEvent::TurnDelta("the earlier answer".into()));
            app.chat.start_compaction_card();
            app.record_compaction(CompactionResult {
                saved,
                window_before: 5_000,
                window_after: 5_000usize.saturating_sub(saved),
                summary: SHAPED_SUMMARY.into(),
                input_tokens: 26_000,
                output_tokens: 300,
                archive: vec![ChatMessage::user("the earlier question"), ChatMessage::assistant("the earlier answer")],
            });
            assert_eq!(app.context_usage.server_seen, None, "even a manual summary with no saving replaces the old request");
            assert_eq!(app.context_usage.total_used(), 321);
            assert_eq!(app.chat.raw_content_tokens(&|text| text.len()), (0, 0, 0, 0));
            assert_eq!(app.archive.len(), 2);
            let rows = app.chat.render(120);
            assert_eq!(rows.iter().filter(|(_, row)| row.contains("Session compacted")).count(), 1);
            assert!(!rows.iter().any(|(_, row)| row.contains("Context compacted:")));
        }
    }

    #[test]
    fn a_mid_turn_compaction_uses_the_published_history_immediately() {
        let mut app = test_app();
        app.history.push(ChatMessage::user("old context"));
        app.turn_history = Some(flashagent_core::loop_::SharedHistory::new(vec![
            ChatMessage::system("the compacted context"), ChatMessage::user("the current task"),
        ]));
        app.record_compaction(CompactionResult {
            saved: 9000, window_before: 20_000, window_after: 11_000,
            summary: SHAPED_SUMMARY.into(), input_tokens: 26_000, output_tokens: 300, archive: Vec::new(),
        });
        assert_eq!(app.history.len(), 2);
        assert_eq!(app.history[0].content, "the compacted context");
        assert_eq!(app.history[1].content, "the current task");
    }

    /// The app a test can poke at: the parts of it the goal handback touches.
    pub(super) fn test_app() -> App {
        initial_app(InitialApp {
            app_config: AppConfig::default(),
            model: "test-model".into(),
            context_display: None,
            context_capacity: 32_000,
            cwd_display: "~/work".into(),
            initial_effort: "low".into(),
            available_models: Vec::new(),
            system_prompt_text: "SYSTEM PROMPT".into(),
            system_prompt_config: SystemPromptConfig::default(),
            memory_docs: 0,
            effort_memory: flashagent_core::EffortMemory::load(),
        })
    }

    #[test]
    fn a_message_takes_eight_pictures_and_no_more() {
        let mut app = test_app();
        let picture = |i: usize| crate::attachments::Attachment {
            name: format!("p{i}"),
            data_url: format!("data:image/png;base64,{i}"),
            size: None,
        };
        for i in 0..8 {
            assert!(app.attach(picture(i)));
        }
        assert!(!app.attach(picture(8)), "a ninth picture was accepted");
        assert_eq!(app.attachments.len(), 8);
        // The same picture twice is one picture.
        app.attachments.clear();
        assert!(app.attach(picture(1)));
        assert!(!app.attach(picture(1)), "the same picture was attached twice");
    }

    #[test]
    fn a_failed_cost_probe_frees_the_model_it_was_for() {
        let mut app = test_app();
        app.image_cost_probe = Some("a-vision-model".into());
        app.image_cost_failed("another-model");
        assert_eq!(app.image_cost_probe.as_deref(), Some("a-vision-model"), "a stale failure freed the current probe");
        app.image_cost_failed("a-vision-model");
        assert!(app.image_cost_probe.is_none(), "the model stays in flight and is never measured again");
    }

    /// A finished goal takes the autonomous prompt with it. The flag that says
    /// a goal run is under way was left on, and the model read "there is no
    /// user to answer between now and the end" for the rest of the session,
    /// long after the status bar said the goal was over.
    #[test]
    fn a_finished_goal_leaves_no_autonomous_prompt_behind() {
        let mut app = test_app();
        app.goal_active = true;
        app.goal_state = Some(SavedGoalState {
            mode: PermissionMode::Manual,
            effort: "low".into(),
            max_steps: Some(7),
            task: "write the docs".into(),
        });
        app.current_effort = "high".into();
        app.max_steps = Some(250);

        let saved = app.take_goal().expect("the goal is handed back");
        assert_eq!(saved.mode, PermissionMode::Manual);
        assert!(!app.goal_active, "the prompt still says an autonomous run is under way");
        assert_eq!(app.current_effort, "low", "the effort the run took over was not given back");
        assert_eq!(app.max_steps, Some(7), "the step limit the run took over was not given back");

        // And the prompt the model reads from now on says so.
        let prompt = build_system_prompt(&app.prompt_config.clone().with_goal_mode(app.goal_active));
        assert!(!prompt.contains("AN AUTONOMOUS RUN IS UNDER WAY"), "{prompt}");
    }

    /// The card says what the compaction cost. A conversation too long for one
    /// request is summarized in parts and the parts are summarized into one:
    /// every one of those calls is part of the price, and only the last one
    /// was counted. The card said a fraction of what was spent.
    #[tokio::test]
    async fn a_compaction_in_parts_costs_what_all_of_its_calls_cost() {
        /// Answers with a summary and a bill, and counts its own calls.
        struct CountingUsage {
            calls: std::sync::Mutex<usize>,
        }
        #[async_trait::async_trait]
        impl LlmSource for CountingUsage {
            async fn turn(
                &self,
                _messages: &[ChatMessage],
                _tools: &[flashagent_llm::ToolSpec],
            ) -> Result<futures::stream::BoxStream<'static, Result<flashagent_llm::LlmEvent, flashagent_llm::LlmError>>, flashagent_llm::LlmError> {
                let n = {
                    let mut calls = self.calls.lock().unwrap();
                    *calls += 1;
                    *calls
                };
                let events = vec![
                    Ok(flashagent_llm::LlmEvent::TextDelta(SHAPED_SUMMARY.into())),
                    Ok(flashagent_llm::LlmEvent::Done(flashagent_llm::FinishReason::Stop)),
                    Ok(flashagent_llm::LlmEvent::Usage(flashagent_llm::Usage {
                        prompt: Some(1_000 * n as i64),
                        completion: Some(10),
                        ..Default::default()
                    })),
                ];
                Ok(Box::pin(futures::stream::iter(events)))
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("c.jsonl");
        let mut history = long_history();
        // Big enough that the parts have to be cut.
        history.push(ChatMessage::assistant("a long middle ".repeat(4000)));
        history.push(ChatMessage::user("second question"));
        history.push(ChatMessage::assistant("second answer"));

        let source = CountingUsage { calls: std::sync::Mutex::new(0) };
        // A room of 4k tokens: the conversation is far bigger, so it is cut.
        let result = compact_context_with_sink(
            &source,
            &mut history,
            crate::compact::Compaction {
                focus_prompt: None,
                archive_path: &archive,
                real_used: None,
                room: Some(4_000),
                allow_growth: true,
                model: "test-model",
                tools: &[],
                thinking: flashagent_llm::ThinkingEffort::Off,
                custom_effort: None,
            },
            None,
        )
        .await
        .expect("the summary is accepted");

        let calls = *source.calls.lock().unwrap();
        assert!(calls >= 3, "the parts are summarized one by one and then together: {calls} calls");
        // Every call is paid for: the parts and the reduction that joined them.
        let expected: i64 = (1..=calls as i64).sum::<i64>() * 1_000;
        assert_eq!(
            result.input_tokens as i64, expected,
            "the card shows the cost of the last call only: {} of {} tokens",
            result.input_tokens, expected
        );
        assert_eq!(result.output_tokens, calls * 10, "the words of every call are counted");
    }

    #[tokio::test]
    async fn compaction_preserves_tools_and_thinking_options_for_prefix_cache() {
        type CapturedCall = (Vec<String>, flashagent_llm::ThinkingEffort, Option<String>);
        struct CaptureOptions {
            seen: std::sync::Mutex<Vec<CapturedCall>>,
        }
        #[async_trait::async_trait]
        impl LlmSource for CaptureOptions {
            async fn turn(
                &self,
                _messages: &[ChatMessage],
                _tools: &[flashagent_llm::ToolSpec],
            ) -> Result<futures::stream::BoxStream<'static, Result<flashagent_llm::LlmEvent, flashagent_llm::LlmError>>, flashagent_llm::LlmError> {
                unreachable!("compaction must use turn_with_options");
            }

            async fn turn_with_options(
                &self,
                _messages: &[ChatMessage],
                tools: &[flashagent_llm::ToolSpec],
                options: &flashagent_llm::TurnOptions,
            ) -> Result<futures::stream::BoxStream<'static, Result<flashagent_llm::LlmEvent, flashagent_llm::LlmError>>, flashagent_llm::LlmError> {
                self.seen.lock().unwrap().push((
                    tools.iter().map(|t| t.name.clone()).collect(),
                    options.thinking,
                    options.custom_effort.clone(),
                ));
                let events = vec![
                    Ok(flashagent_llm::LlmEvent::TextDelta(SHAPED_SUMMARY.into())),
                    Ok(flashagent_llm::LlmEvent::Done(flashagent_llm::FinishReason::Stop)),
                ];
                Ok(Box::pin(futures::stream::iter(events)))
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("c.jsonl");
        let tools = vec![
            flashagent_llm::ToolSpec {
                name: "read_file".into(),
                description: "read".into(),
                parameters_json: r#"{"type":"object"}"#.into(),
            },
            flashagent_llm::ToolSpec {
                name: "edit_file".into(),
                description: "edit".into(),
                parameters_json: r#"{"type":"object"}"#.into(),
            },
        ];

        // Single-shot compaction.
        let src = CaptureOptions { seen: std::sync::Mutex::new(Vec::new()) };
        let mut history = long_history();
        let result = compact_context_with_sink(
            &src,
            &mut history,
            crate::compact::Compaction {
                focus_prompt: None,
                archive_path: &archive,
                real_used: None,
                room: None,
                allow_growth: true,
                model: "test-model",
                tools: &tools,
                thinking: flashagent_llm::ThinkingEffort::High,
                custom_effort: Some("xhigh"),
            },
            None,
        )
        .await;
        assert!(result.is_ok(), "compaction failed: {result:?}");
        let seen = src.seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].0, vec!["read_file".to_string(), "edit_file".to_string()]);
        assert_eq!(seen[0].1, flashagent_llm::ThinkingEffort::High);
        assert_eq!(seen[0].2.as_deref(), Some("xhigh"));

        // Multi-part compaction also forwards tools + thinking options.
        let src = CaptureOptions { seen: std::sync::Mutex::new(Vec::new()) };
        let mut history = long_history();
        history.push(ChatMessage::assistant("a long middle ".repeat(4000)));
        history.push(ChatMessage::user("second question"));
        let result = compact_context_with_sink(
            &src,
            &mut history,
            crate::compact::Compaction {
                focus_prompt: None,
                archive_path: &archive,
                real_used: None,
                room: Some(4_000),
                allow_growth: true,
                model: "test-model",
                tools: &tools,
                thinking: flashagent_llm::ThinkingEffort::Medium,
                custom_effort: Some("medium"),
            },
            None,
        )
        .await;
        assert!(result.is_ok(), "multi-part compaction failed: {result:?}");
        let seen = src.seen.lock().unwrap().clone();
        assert!(seen.len() >= 3);
        for (names, thinking, custom) in seen {
            assert_eq!(names, vec!["read_file".to_string(), "edit_file".to_string()]);
            assert_eq!(thinking, flashagent_llm::ThinkingEffort::Medium);
            assert_eq!(custom.as_deref(), Some("medium"));
        }
    }

    #[test]
    fn compaction_timeouts_support_large_contexts() {
        assert_eq!(crate::compact::COMPACT_START_TIMEOUT, std::time::Duration::from_secs(900));
        assert_eq!(crate::compact::COMPACT_EVENT_TIMEOUT, std::time::Duration::from_secs(300));
        assert_eq!(crate::compact::COMPACT_OVERALL_TIMEOUT, std::time::Duration::from_secs(1800));
    }

    #[tokio::test]
    async fn compaction_reports_real_failure_reasons() {
        struct StartErr;
        #[async_trait::async_trait]
        impl LlmSource for StartErr {
            async fn turn(
                &self,
                _messages: &[ChatMessage],
                _tools: &[flashagent_llm::ToolSpec],
            ) -> Result<futures::stream::BoxStream<'static, Result<flashagent_llm::LlmEvent, flashagent_llm::LlmError>>, flashagent_llm::LlmError> {
                Err(flashagent_llm::LlmError::Status { status: 503, body: "slot busy".into() })
            }
        }

        struct StreamErr;
        #[async_trait::async_trait]
        impl LlmSource for StreamErr {
            async fn turn(
                &self,
                _messages: &[ChatMessage],
                _tools: &[flashagent_llm::ToolSpec],
            ) -> Result<futures::stream::BoxStream<'static, Result<flashagent_llm::LlmEvent, flashagent_llm::LlmError>>, flashagent_llm::LlmError> {
                let events = vec![
                    Ok(flashagent_llm::LlmEvent::TextDelta("partial".into())),
                    Err(flashagent_llm::LlmError::Stream("reset by peer".into())),
                ];
                Ok(Box::pin(futures::stream::iter(events)))
            }
        }

        struct AbruptClose;
        #[async_trait::async_trait]
        impl LlmSource for AbruptClose {
            async fn turn(
                &self,
                _messages: &[ChatMessage],
                _tools: &[flashagent_llm::ToolSpec],
            ) -> Result<futures::stream::BoxStream<'static, Result<flashagent_llm::LlmEvent, flashagent_llm::LlmError>>, flashagent_llm::LlmError> {
                let events = vec![Ok(flashagent_llm::LlmEvent::TextDelta("partial".into()))];
                Ok(Box::pin(futures::stream::iter(events)))
            }
        }

        struct EmptySummary;
        #[async_trait::async_trait]
        impl LlmSource for EmptySummary {
            async fn turn(
                &self,
                _messages: &[ChatMessage],
                _tools: &[flashagent_llm::ToolSpec],
            ) -> Result<futures::stream::BoxStream<'static, Result<flashagent_llm::LlmEvent, flashagent_llm::LlmError>>, flashagent_llm::LlmError> {
                let events = vec![
                    Ok(flashagent_llm::LlmEvent::TextDelta("   \n ".into())),
                    Ok(flashagent_llm::LlmEvent::Done(flashagent_llm::FinishReason::Stop)),
                ];
                Ok(Box::pin(futures::stream::iter(events)))
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("c.jsonl");
        let ask = crate::compact::Compaction {
            focus_prompt: None,
            archive_path: &archive,
            real_used: None,
            room: None,
            allow_growth: false,
            model: "test-model",
            tools: &[],
            thinking: flashagent_llm::ThinkingEffort::Off,
            custom_effort: None,
        };

        let err = compact_context_with_sink(&StartErr, &mut long_history(), ask, None).await.unwrap_err();
        assert!(err.contains("503") && err.contains("slot busy"), "got: {err}");

        let err = compact_context_with_sink(&StreamErr, &mut long_history(), ask, None).await.unwrap_err();
        assert!(err.contains("reset by peer"), "got: {err}");

        let err = compact_context_with_sink(&AbruptClose, &mut long_history(), ask, None).await.unwrap_err();
        assert_eq!(err, "connection closed before completion");

        let err = compact_context_with_sink(&EmptySummary, &mut long_history(), ask, None).await.unwrap_err();
        assert_eq!(err, "model returned an empty summary");

        let err = compact_context_with_sink(
            &ScriptedCompaction(flashagent_llm::FinishReason::ToolUse),
            &mut long_history(),
            ask,
            None,
        )
        .await
        .unwrap_err();
        assert_eq!(err, "model called a tool instead of writing a summary");

        // Summary longer than the replaced exchange when growth is disallowed.
        let mut tiny = vec![
            ChatMessage::system("s"),
            ChatMessage::user("hi"),
            ChatMessage::assistant("ok"),
        ];
        let err = compact_context_with_sink(
            &ScriptedCompaction(flashagent_llm::FinishReason::Stop),
            &mut tiny,
            ask,
            None,
        )
        .await
        .unwrap_err();
        assert_eq!(err, "summary did not shrink context");

        // TurnCompactor publishes the failure reason into its shared report slot.
        let report = Arc::new(std::sync::Mutex::new(None));
        let compactor = TurnCompactor {
            model: "test-model".to_string(),
            source: Arc::new(StartErr),
            archive: Some(archive),
            capacity: 40_000,
            fixed: 0,
            threshold_pct: 50,
            report: report.clone(),
            sink: None,
            tools: Vec::new(),
            thinking: flashagent_llm::ThinkingEffort::Off,
            custom_effort: None,
        };
        let mut running = running_turn(8);
        let done = compactor.compact(&mut running, Some(30_000)).await;
        assert!(matches!(done, flashagent_core::Compaction::Failed));
        let slot = report.lock().unwrap().take().expect("failure stored").unwrap_err();
        assert!(slot.contains("503") && slot.contains("slot busy"), "got: {slot}");
    }
}


