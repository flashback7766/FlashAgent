//! The terminal and its paired mobile client use one on-disk format,
//! atomic writer, workspace name and per-session writer claim.
use crate::i18n::tr_fill;
use flashagent_llm::ChatMessage;

#[derive(serde::Serialize, serde::Deserialize)]
pub struct SavedToolCall {
    pub id: String,
    pub name: String,
    pub args_json: String,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct SavedMessage {
    pub role: String,
    pub content: String,
    pub reasoning: Option<String>,
    pub tool_call_id: Option<String>,
    pub tool_calls: Vec<SavedToolCall>,
    /// `data:` URLs. Without them a resumed model would answer about a picture it
    /// cannot see.
    #[serde(default)]
    pub images: Vec<String>,
    /// Signed thinking and the like, which the provider wants back verbatim
    /// when a resumed session goes on (see `ChatMessage::replay`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay: Option<serde_json::Value>,
}

impl From<&ChatMessage> for SavedMessage {
    fn from(m: &ChatMessage) -> Self {
        Self {
            role: m.role.as_str().to_string(),
            content: redact_secrets(&m.content),
            reasoning: m.reasoning.as_deref().map(redact_secrets),
            tool_call_id: m.tool_call_id.clone(),
            tool_calls: m
                .tool_calls
                .iter()
                .map(|tc| SavedToolCall {
                    id: tc.id.clone(),
                    name: tc.name.clone(),
                    // The arguments carry keys as readily as the result does: a
                    // write of a `.env`, a curl with a bearer token. The file is
                    // the one thing people hand to a bug report.
                    args_json: redact_secrets(&tc.args_json),
                })
                .collect(),
            images: m.images.clone(),
            replay: m.replay.clone(),
        }
    }
}

impl From<SavedMessage> for ChatMessage {
    fn from(m: SavedMessage) -> Self {
        let role = match m.role.as_str() {
            "system" => flashagent_llm::Role::System,
            "assistant" => flashagent_llm::Role::Assistant,
            "tool" => flashagent_llm::Role::Tool,
            _ => flashagent_llm::Role::User,
        };
        Self {
            role,
            content: m.content,
            reasoning: m.reasoning,
            tool_call_id: m.tool_call_id,
            tool_calls: m
                .tool_calls
                .into_iter()
                .map(|tc| flashagent_llm::ToolCall {
                    id: tc.id,
                    name: tc.name,
                    args_json: tc.args_json,
                })
                .collect(),
            images: m.images,
            replay: m.replay,
        }
    }
}

/// What a saved copy of a message shows instead of a key-shaped token.
///
/// Sessions and archives are the files users paste into a bug report, and a key
/// reaches them the ordinary way: the agent reads `~/.flashagent/config.json`
/// or a `.env` and the tool result is kept in the transcript. Losing the tail
/// of a token costs nothing; leaking one costs the account.
pub fn redact_secrets(text: &str) -> String {
    const PATTERNS: [&str; 8] = [
        "sk-ant-", "sk-proj-", "sk-or-v1-", "sk-", "AIza", "ghp_", "gho_", "xai-",
    ];
    let mut out = text.to_string();
    for prefix in PATTERNS {
        let mut from = 0;
        while let Some(rel) = out[from..].find(prefix) {
            let at = from + rel;
            // Skip mid-word matches such as `flask-sqlalchemy` or `task-scheduler`.
            if at > 0 && out.as_bytes()[at - 1].is_ascii_alphanumeric() {
                from = at + prefix.len();
                continue;
            }
            // A token is the run of key characters after the prefix; everything
            // from the first one that cannot belong to a key is the user's text
            // again, so words like "sk-learn" or "sketch" are left alone.
            let end = out[at + prefix.len()..]
                .find(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_' && c != '.')
                .map_or(out.len(), |i| at + prefix.len() + i);
            if end - at < prefix.len() + 8 {
                // Too short to be a key: ordinary prose that begins like one.
                from = at + prefix.len();
                continue;
            }
            out.replace_range(at..end, &format!("{prefix}[redacted]"));
            from = at + prefix.len() + "[redacted]".len();
        }
    }
    out
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct SavedSession {
    pub id: String,
    pub timestamp: u64,
    pub model: String,
    pub cwd: String,
    pub messages: Vec<SavedMessage>,
    /// What earlier compactions took out of the model's context, kept here so
    /// the session is one file: the exact wire messages of the turns that were
    /// summarized away, in the order they happened.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub archive: Vec<SavedMessage>,
    /// True while a turn was still running when this file was written.
    ///
    /// Without it the last message of a session interrupted by a reboot is
    /// indistinguishable from a finished answer: on resume the model reads half
    /// an answer as if it were the conclusion. Older files have no such field
    /// and are read as complete, which is what they were.
    #[serde(default, skip_serializing_if = "is_false")]
    pub turn_in_flight: bool,
    /// The name the model gave this conversation, for the picker. Older files
    /// have none and are listed under their first prompt, as they always were.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// What the session spent, when it was saved by a build that counted it.
    /// Older files have none: `/usage`'s history tab says so rather than
    /// reading a missing number as a free session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<flashagent_core::cost::UsageTotals>,
    /// Active orchestrator preset name for this session, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orchestrator: Option<String>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// Word for the notice, so the reader and the writer cannot disagree on it.
pub const CUT_OFF_NOTICE: &str =
    "This session was interrupted while FlashAgent was answering. The last answer below may be cut off mid-sentence; ask again if it ends strangely.";

pub fn flashagent_home_dir() -> Option<std::path::PathBuf> {
    std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .ok()
        .map(|h| std::path::PathBuf::from(h).join(".flashagent"))
}

/// One window per session file.
///
/// Two windows resuming the same session used to write their own copies over
/// each other's, so one of them lost the turn it had just taken. The second
/// window is given a fresh id instead of sharing the file.
pub struct SessionClaim {
    path: std::path::PathBuf,
}

impl Drop for SessionClaim {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// `None` when another live process holds the session.
pub fn claim_session(session_id: &str) -> Option<SessionClaim> {
    claim_session_in(&sessions_dir()?, session_id)
}

pub fn claim_session_in(dir: &std::path::Path, session_id: &str) -> Option<SessionClaim> {
    if !is_session_id(session_id) {
        return None;
    }
    std::fs::create_dir_all(dir).ok()?;
    let path = dir.join(format!("{session_id}.lock"));
    for _ in 0..2 {
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                use std::io::Write;
                let _ = writeln!(file, "{}", std::process::id());
                return Some(SessionClaim { path });
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if holder_is_alive(&path) {
                    return None;
                }
                // A lock left by a process that is gone: the next window takes
                // the session rather than being shut out of it forever.
                let _ = std::fs::remove_file(&path);
            }
            Err(_) => return None,
        }
    }
    None
}

fn holder_is_alive(path: &std::path::Path) -> bool {
    let Ok(text) = std::fs::read_to_string(path) else { return false };
    let trimmed = text.trim();
    // A newly created lock file may be momentarily empty before the holder writes its PID.
    if trimmed.is_empty() {
        return std::fs::metadata(path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age < std::time::Duration::from_secs(3));
    }
    let Ok(pid) = trimmed.parse::<u32>() else { return false };
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        std::path::Path::new(&format!("/proc/{pid}")).exists()
    }
    #[cfg(windows)]
    {
        windows_pid_is_alive(pid)
    }
    #[cfg(not(any(target_os = "linux", target_os = "android", windows)))]
    {
        let _ = pid;
        std::fs::metadata(path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age < std::time::Duration::from_secs(12 * 3600))
    }
}

#[cfg(windows)]
fn windows_pid_is_alive(pid: u32) -> bool {
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const STILL_ACTIVE: u32 = 259;
    const ERROR_ACCESS_DENIED: u32 = 5;
    extern "system" {
        fn OpenProcess(access: u32, inherit_handle: i32, pid: u32) -> *mut std::ffi::c_void;
        fn GetExitCodeProcess(process: *mut std::ffi::c_void, exit_code: *mut u32) -> i32;
        fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
        fn GetLastError() -> u32;
    }
    // SAFETY: Plain Win32 handle query with no aliasing; handle is always closed if non-null.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return GetLastError() == ERROR_ACCESS_DENIED;
        }
        let mut exit_code: u32 = 0;
        let ok = GetExitCodeProcess(handle, &mut exit_code);
        CloseHandle(handle);
        ok != 0 && exit_code == STILL_ACTIVE
    }
}


/// As [`save_session_full_in`], also saving an optional orchestrator preset name.
#[allow(clippy::too_many_arguments)]
pub fn save_session_full_orchestrated_in(
    base_dir: &std::path::Path,
    session_id: &str,
    model: &str,
    cwd: &str,
    history: &[ChatMessage],
    archive: &[ChatMessage],
    turn_in_flight: bool,
    title: Option<&str>,
    usage: Option<&flashagent_core::cost::UsageTotals>,
    orchestrator: Option<&str>,
) -> Result<std::path::PathBuf, String> {
    if !is_session_id(session_id) {
        return Err("invalid session id".to_owned());
    }
    std::fs::create_dir_all(base_dir).map_err(|e| {
        tr_fill("cannot create {path}: {e}", &[("path", &base_dir.display().to_string()), ("e", &e.to_string())])
    })?;
    // The folder holds conversations: only the user should see what is in it.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(base_dir, std::fs::Permissions::from_mode(0o700));
    }
    let path = base_dir.join(format!("{session_id}.json"));
    let saved = SavedSession {
        id: session_id.to_string(),
        timestamp: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
        model: model.to_string(),
        cwd: cwd.to_string(),
        messages: history.iter().map(SavedMessage::from).collect(),
        archive: archive.iter().map(SavedMessage::from).collect(),
        turn_in_flight,
        title: title.map(str::to_string).filter(|t| !t.trim().is_empty()),
        usage: usage.cloned(),
        orchestrator: orchestrator.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string),
    };
    let data = serde_json::to_string_pretty(&saved)
        .map_err(|e| tr_fill("cannot encode the session: {e}", &[("e", &e.to_string())]))?;
    // The pid keeps two instances saving the same id from sharing a temp file.
    let tmp = base_dir.join(format!(".{session_id}.{}.tmp", std::process::id()));
    let written = write_private(&tmp, data.as_bytes());
    if let Err(e) = written.and_then(|_| std::fs::rename(&tmp, &path)) {
        let _ = std::fs::remove_file(&tmp);
        return Err(tr_fill("cannot write {path}: {e}", &[("path", &path.display().to_string()), ("e", &e.to_string())]));
    }
    // The rename itself is only durable once the folder says so: a crash after
    // it but before this can leave the previous save in place, which is how a
    // session loses the last turn to a machine that lost power.
    sync_dir(base_dir);
    Ok(path)
}

/// With the mode set at creation: a session holds the whole conversation,
/// including whatever the user pasted into it. The same helper writes the
/// config, so the two cannot drift apart.
use flashagent_core::paths::write_private;

#[cfg(unix)]
fn sync_dir(dir: &std::path::Path) {
    if let Ok(f) = std::fs::File::open(dir) {
        let _ = f.sync_all();
    }
}

#[cfg(not(unix))]
fn sync_dir(_dir: &std::path::Path) {}

pub fn sessions_dir() -> Option<std::path::PathBuf> {
    flashagent_home_dir().map(|home| home.join("sessions"))
}

/// No separators, no `..`: the id is also the save path, so it must not climb
/// out of the folder.
pub fn is_session_id(id: &str) -> bool {
    !id.is_empty() && !id.contains(['/', '\\']) && !id.contains("..")
}

pub fn extract_user_prompt(content: &str) -> &str {
    // Older builds put the memory block in front of the first user message.
    // The separator belongs to that block, not to the user's own text.
    let content = if content.starts_with("# Memory (automatically loaded") {
        content.split_once("\n\n---\n\n").map(|(_, user_part)| user_part).unwrap_or("")
    } else {
        content
    };
    // Show the goal the user typed, not the directive scaffolding.
    if content.starts_with("[AUTONOMOUS GOAL DIRECTIVE]") {
        if let Some(rest) = content.split_once("Target goal:") {
            let goal = rest.1.lines().next().unwrap_or("").trim();
            if !goal.is_empty() {
                return goal;
            }
        }
    }
    content.trim()
}

pub fn display_cwd(cwd: &std::path::Path) -> String {
    let home_str = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).unwrap_or_default();
    if !home_str.is_empty() {
        // Both sides are read resolved: macOS hands out /var/folders/… as a
        // home while the process cwd answers as /private/var/folders/…, and a
        // prefix match on the written names never fires, so a home under a
        // symlinked path showed its full spelling instead of ~.
        let home = std::path::Path::new(&home_str);
        let home = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
        let cwd = cwd.canonicalize().unwrap_or_else(|_| cwd.to_path_buf());
        cwd.strip_prefix(&home).map(|rel| {
            let s = rel.to_string_lossy();
            if s.is_empty() { "~".to_string() } else { format!("~/{}", s.trim_start_matches('/')) }
        }).unwrap_or_else(|_| cwd.display().to_string())
    } else {
        cwd.display().to_string()
    }
}

/// Marker that introduces the rolling summary inside the system message.
pub const COMPACTED_MARK: &str = "\n\n[Compacted Conversation History]:\n";
pub const COMPACTED_INTRO: &str = "This session is being continued after context compaction. The summary below covers the earlier conversation.\n";
pub const ARCHIVE_MARK: &str = "\n\n[Full Earlier Transcript Archive]:\n";
/// The summary embedded in a system message, for the card a resumed session
/// shows, in either shape: the current one (after the marker) and the older
/// one, where the summary was the whole system message. Older sessions
/// stored the summary as its own system message; without this it was lost on
/// a resume, and the model answered as if it had never been written.
pub fn summary_from_system(content: &str) -> Option<&str> {
    let body = match content.split_once(COMPACTED_MARK) {
        Some((_, body)) => body.strip_prefix(COMPACTED_INTRO).unwrap_or(body),
        None => content.strip_prefix(COMPACTED_INTRO)?,
    };
    let summary = body.split_once(ARCHIVE_MARK).map_or(body, |(summary, _)| summary);
    let summary = summary.trim();
    (!summary.is_empty()).then_some(summary)
}

