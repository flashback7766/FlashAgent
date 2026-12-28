//! Compact transcript rows name the action, its exact target and the known
//! outcome. In the main chat every call stays independently accessible.
//! Compact panels may group adjacent successful filesystem reads/searches.

use super::*;
use crate::i18n::tr;
use crate::tool_views::CallState;

const MUTED: &str = "\x1b[38;2;160;165;180m";
const STRONG: &str = "\x1b[38;2;225;230;240m";
const FAILED: &str = "\x1b[38;2;230;110;95m";
const FAINT: &str = "\x1b[38;2;135;130;125m";
const OFF: &str = "\x1b[0m";
const ADDED_COLOUR: &str = "\x1b[38;2;145;205;140m";
const REMOVED_COLOUR: &str = "\x1b[38;2;230;110;95m";

/// Counts keep the same meaning and colours as the diff below them.
pub(crate) fn colored_size(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let is_size = (c == '+' || c == '-')
            && (i == 0 || chars[i - 1] == ' ')
            && chars.get(i + 1).is_some_and(char::is_ascii_digit);
        if !is_size {
            out.push(c);
            i += 1;
            continue;
        }
        let colour = if c == '+' { ADDED_COLOUR } else { REMOVED_COLOUR };
        let start = i;
        i += 1;
        while i < chars.len() && chars[i].is_ascii_digit() {
            i += 1;
        }
        out.push_str(colour);
        out.extend(chars[start..i].iter());
        out.push_str(OFF);
    }
    out
}

/// The margin mark used by non-call tool notices, such as a child's answer.
pub(crate) const TOOL_MARK: &str = "▸";

fn one_line(text: &str) -> String {
    crate::terminal_safe(&strip_ansi(text).replace('\n', " \\n "))
}

pub(crate) fn arguments(call: &ToolCallRecord) -> serde_json::Value {
    flashagent_llm::effective_args(&call.args_json, &call.name).unwrap_or_default()
}

pub(crate) fn is_web_search(name: &str, parsed: &serde_json::Value) -> bool {
    name == "web_search" || (name == "web" && parsed["action"] == "search")
}

fn query_label(query: &str) -> String {
    // Exact phrase operators are part of the query. Distinguish them from
    // the quotes around the preview without changing what gets searched.
    if query.contains('"') {
        crate::i18n::tr_fill("'{query}'", &[("query", query)])
    } else {
        crate::i18n::tr_fill("\"{query}\"", &[("query", query)])
    }
}

/// Nothing here shortens a path to its basename or rewrites a shell command.
/// Width clipping belongs to the row, not to the retained facts.
pub(crate) fn target(name: &str, parsed: &serde_json::Value) -> String {
    let text = |key: &str| parsed.get(key).and_then(|value| value.as_str());
    match name {
        n if local_control(n, parsed) => text("next").unwrap_or_default().to_string(),
        "read" | "read_file" | "outline_file" => {
            let paths = call_paths(parsed);
            if paths.is_empty() { tr("file").to_string() } else { paths.join(", ") }
        }
        "edit" | "edit_file" | "write_file" | "patch_file" => {
            let paths = call_paths(parsed);
            if paths.is_empty() { tr("file").to_string() } else { paths.join(", ") }
        }
        "search" => {
            let mode = text("mode").unwrap_or("content");
            match mode {
                "list" => text("path").unwrap_or(".").to_string(),
                "files" => format!("\"{}\"", text("pattern").unwrap_or("")),
                _ => {
                    let pattern = text("pattern").unwrap_or("");
                    match text("glob") {
                        Some(filter) => format!("\"{pattern}\" [{filter}]"),
                        None => format!("\"{pattern}\""),
                    }
                }
            }
        }
        "web" => {
            let action = text("action").unwrap_or("fetch");
            if action == "search" {
                query_label(text("query").unwrap_or(""))
            } else if action == "request" {
                format!("{} {}", text("method").unwrap_or("GET"), text("url").unwrap_or(""))
            } else {
                text("url").unwrap_or("").to_string()
            }
        }
        "skill" => match text("name") {
            Some(name) => format!("{} {name}", text("action").unwrap_or("list")),
            None => text("action").unwrap_or("list").to_string(),
        },
        "task" => match parsed.get("task_id").and_then(|id| id.as_u64()) {
            Some(id) => format!("{} #{id}", text("action").unwrap_or("list")),
            None => text("action").unwrap_or("list").to_string(),
        },
        "agent" => {
            let action = text("action").unwrap_or("spawn");
            match action {
                "message" => format!("message {}", text("to").unwrap_or("")),
                "review" => format!("review {}", text("agent").unwrap_or("")),
                _ => text("task").unwrap_or(tr("task")).to_string(),
            }
        }
        "run_shell" => text("command").unwrap_or(tr("command")).to_string(),
        "grep" => {
            let pattern = text("pattern").or_else(|| text("query")).unwrap_or("");
            match text("glob") {
                Some(filter) => format!("\"{pattern}\" [{filter}]"),
                None => format!("\"{pattern}\""),
            }
        }
        "glob" => format!("\"{}\"", text("pattern").unwrap_or("")),
        "list_dir" | "git_status" | "git_diff" => text("path").unwrap_or(".").to_string(),
        "web_search" => query_label(text("query").unwrap_or("")),
        "web_fetch" => text("url").unwrap_or("").to_string(),
        "spawn_agent" => text("task").unwrap_or(tr("task")).to_string(),
        "ask_user" => {
            let questions = parsed.get("questions").and_then(|q| q.as_array());
            let first = questions.and_then(|q| q.first()).and_then(|q| q.get("question")).and_then(|q| q.as_str());
            let mut question = first.or_else(|| text("question")).or_else(|| text("prompt")).unwrap_or(tr("a question")).to_string();
            let more = questions.map_or(0, |q| q.len().saturating_sub(1));
            if more > 0 {
                question.push_str(&tr(" (+{more} more)").replace("{more}", &more.to_string()));
            }
            question
        }
        "user_interaction" => {
            let mode = text("mode").unwrap_or("ask");
            match mode {
                "ask" => {
                    let questions = parsed.get("questions").and_then(|q| q.as_array());
                    let first = questions.and_then(|q| q.first()).and_then(|q| q.get("question")).and_then(|q| q.as_str());
                    first.or_else(|| text("question")).unwrap_or(tr("a question")).to_string()
                }
                        "open" => text("target").unwrap_or("").to_string(),
                "form" => text("title").map(str::to_string).unwrap_or_else(|| tr("form").to_string()),
                "steps" => text("title").map(str::to_string).unwrap_or_else(|| tr("steps").to_string()),
                    _ => mode.to_string(),
            }
        }
        "memory" => {
            let command = text("command").unwrap_or("view");
            let scope = text("scope").unwrap_or("project");
            match text("path").or_else(|| text("old_path")) {
                Some(path) => format!("{command} [{scope}] {path}"),
                None => format!("{command} [{scope}]"),
            }
        }
        name if name.starts_with("memory_") => {
            let scope = text("scope").unwrap_or("project");
            match text("name").or_else(|| text("key")) {
                Some(name) => format!("[{scope}] {name}"),
                None => format!("[{scope}]"),
            }
        }
        _ => ["path", "file", "target", "pattern", "query", "command", "task", "scope", "url", "name", "key"]
            .iter().find_map(|key| text(key)).unwrap_or("").to_string(),
    }
}

fn local_control(name: &str, args: &serde_json::Value) -> bool {
    name.trim_end_matches('_') == "task_control"
        && matches!(args["action"].as_str(), Some("clock" | "wait" | "checkpoint"))
}

fn action(name: &str, parsed: &serde_json::Value, state: CallState) -> String {
    if state == CallState::NotRun {
        return tr("Not run:").to_string();
    }
    if state == CallState::Waiting {
        return match name {
            "run_shell" => tr("Waiting to run").to_string(),
            "edit" if parsed["mode"] == "write" => tr("Waiting to write").to_string(),
            "edit" | "edit_file" | "patch_file" => tr("Waiting to edit").to_string(),
            "write_file" => tr("Waiting to write").to_string(),
            "ask_user" => tr("Asking user:").to_string(),
            _ => format!("{} {name}", tr("Waiting on")),
        };
    }
    let verbs = match name {
        n if local_control(n, parsed) => match parsed["action"].as_str() {
            Some("clock") => (tr("Checking time"), tr("Checked time"), tr("Failed")),
            Some("wait") => (tr("Waiting"), tr("Resumed"), tr("Wait interrupted")),
            _ => (tr("Saving checkpoint"), tr("Checkpoint saved"), tr("Checkpoint rejected")),
        },
        "run_shell" => (tr("Running"), tr("Ran"), tr("Failed")),
        "read" => (tr("Reading"), tr("Read"), tr("Failed to read")),
        "search" => (tr("Searching"), tr("Searched"), tr("Failed to explore")),
        "edit" => match parsed.get("mode").and_then(|m| m.as_str()).unwrap_or("replace") {
            "write" => (tr("Writing"), tr("Wrote"), tr("Not written:")),
            "patch" => (tr("Patching"), tr("Patched"), tr("Failed to edit")),
            _ => (tr("Editing"), tr("Edited"), tr("Failed to edit")),
        },
        "web" => match parsed.get("action").and_then(|a| a.as_str()).unwrap_or("fetch") {
            "search" => (tr("Searching web:"), tr("Searched web:"), tr("Web search failed:")),
            "request" => (tr("Requesting"), tr("Requested"), tr("Request failed")),
            _ => (tr("Fetching"), tr("Fetched"), tr("Failed to fetch")),
        },
        "skill" => (tr("Reading skill"), tr("Read skill"), tr("Failed to read skill")),
        "task" => (tr("Checking tasks"), tr("Checked tasks"), tr("Failed to check tasks")),
        "agent" => match parsed.get("action").and_then(|a| a.as_str()).unwrap_or("spawn") {
            "message" => (tr("Messaging agent:"), tr("Messaged agent:"), tr("Message failed:")),
            "review" => (tr("Reviewing subagent:"), tr("Reviewed subagent:"), tr("Review failed:")),
            _ => (tr("Running subagent:"), tr("Subagent finished:"), tr("Subagent failed:")),
        },
        "read_file" => (tr("Reading"), tr("Read"), tr("Failed to read")),
        "outline_file" => (tr("Outlining"), tr("Outlined"), tr("Failed to outline")),
        "list_dir" => (tr("Analyzing"), tr("Analyzed"), tr("Failed to explore")),
        "grep" | "glob" => (tr("Searching"), tr("Searched"), tr("Failed to explore")),
        "edit_file" | "patch_file" => (tr("Editing"), tr("Edited"), tr("Failed to edit")),
        "write_file" => (tr("Writing"), tr("Wrote"), tr("Not written:")),
        "spawn_agent" => (tr("Running subagent:"), tr("Subagent finished:"), tr("Subagent failed:")),
        "user_interaction" => match parsed.get("mode").and_then(|m| m.as_str()).unwrap_or("ask") {
            "attach" => (tr("Asking for files:"), tr("Files attached:"), tr("No files attached")),
            "handoff" => (tr("Opening for you:"), tr("Handed off:"), tr("Handoff failed:")),
            "steps" => (tr("Walking through:"), tr("Walkthrough done:"), tr("Walkthrough stopped:")),
            "notify" => (tr("Notifying user:"), tr("Notified user:"), tr("Notice failed:")),
            _ => (tr("Asking user:"), tr("Asked user:"), tr("Cancelled question")),
        },
        "memory" => match parsed.get("command").and_then(|c| c.as_str()).unwrap_or("view") {
            "create" => (tr("Creating memory"), tr("Created memory"), tr("Failed to create memory")),
            "str_replace" | "insert" => (tr("Updating memory"), tr("Updated memory"), tr("Failed to update memory")),
            "delete" => (tr("Removing memory"), tr("Removed memory"), tr("Failed to remove memory")),
            "rename" => (tr("Renaming memory"), tr("Renamed memory"), tr("Failed to rename memory")),
            _ => (tr("Reading memory"), tr("Read memory"), tr("Failed to read memory")),
        },
        "memory_read" => (tr("Reading memory"), tr("Read memory"), tr("Failed to read memory")),
        "web_search" => (tr("Searching web:"), tr("Searched web:"), tr("Web search failed:")),
        "web_fetch" => (tr("Fetching"), tr("Fetched"), tr("Failed to fetch")),
        "git_status" => (tr("Checking git status"), tr("Checked git status"), tr("Failed to check git status")),
        "ask_user" => (tr("Asking user:"), tr("Asked user:"), tr("Cancelled question")),
        "git_diff" => {
            let what = if parsed.get("staged").and_then(|s| s.as_bool()).unwrap_or(false) { tr("staged git diff") } else { "git diff" };
            let verb = match state {
                CallState::Done => tr("Checked {what}"),
                CallState::Failed => tr("Failed to check {what}"),
                _ => tr("Checking {what}"),
            };
            return verb.replace("{what}", what);
        }
        "subagent_answer" => return tr("A subagent answered").to_string(),
        _ => {
            let verb = match state { CallState::Done => tr("Ran"), CallState::Failed => tr("Failed"), _ => tr("Running") };
            return format!("{verb} {name}");
        }
    };
    match state {
        CallState::Done => verbs.1,
        CallState::Failed => verbs.2,
        CallState::Waiting | CallState::NotRun => unreachable!(),
        CallState::Running => verbs.0,
    }.to_string()
}

pub(crate) fn not_run_note(result: &str) -> Option<&'static str> {
    if result == flashagent_core::permissions::DECLINED {
        Some(tr("declined"))
    } else if result.starts_with(flashagent_core::permissions::DENIED) {
        Some(tr("not allowed"))
    } else if flashagent_core::stopped_by_user(result) {
        Some(tr("stopped"))
    } else if result.contains(flashagent_core::permissions::QUESTION_CLOSED) {
        Some(tr("not answered"))
    } else {
        None
    }
}

fn failure_line(result: &str) -> Option<&str> {
    let mut line = result.lines().map(str::trim).find(|line| !line.is_empty())?;
    while let Some(rest) = ["error:", "Error:", "edit:", "write:", "run_shell:"]
        .iter().find_map(|prefix| line.strip_prefix(prefix))
    {
        line = rest.trim_start();
    }
    (!line.is_empty()).then_some(line)
}

fn failure_reason(result: &str) -> Option<String> {
    failure_line(result).map(|line| crate::tool_views::clip_ellipsis(line, 72))
}

/// The filesystem tool includes its action and path in the diagnostic.
/// Remove only a verb and a complete path already shown in this header.
/// A second path, a partial batch and a nested error carry new information.
fn call_failure(name: &str, parsed: &serde_json::Value, result: &str) -> Option<String> {
    let line = failure_line(result)?;
    let repeated = match name {
        "read" | "read_file" => line.strip_prefix("read "),
        "list_dir" => line.strip_prefix("list "),
        "search" if parsed["mode"] == "list" => line.strip_prefix("list "),
        "write_file" => line.strip_prefix("write "),
        "edit" if parsed["mode"] == "write" => line.strip_prefix("write "),
        _ => None,
    };
    let reason = repeated.and_then(|rest| {
        if parsed["files"].is_array() { return None; }
        let path = parsed["path"].as_str().filter(|p| !p.is_empty())?;
        rest.strip_prefix(path)?.strip_prefix(": ").filter(|s| !s.is_empty())
    });
    // These diagnostics come from fs_tools::io_error. Translate only the
    // header of a matching read. The copy action and the model keep the
    // original diagnostic, including the exact spelling of a suggestion.
    if let (Some(text), "read" | "read_file") = (reason, name) {
        if text == "no such file" {
            return Some(tr("no such file").to_string());
        }
        if let Some(near) = text.strip_prefix("no such file (did you mean ").and_then(|s| s.strip_suffix("?)")) {
            let message = tr("no such file (did you mean {near}?)").replace("{near}", near);
            return Some(crate::tool_views::clip_ellipsis(&message, 72));
        }
    }
    Some(crate::tool_views::clip_ellipsis(reason.unwrap_or(line), 72))
}

/// Only the shell wrapper's first line can indicate the command status.
/// The partial output of a timeout can itself include another exit code.
pub fn shell_exit_code(content: &str) -> Option<i32> {
    let first = content.lines().next()?.trim();
    let status = first.strip_prefix("error: ").unwrap_or(first);
    status.strip_prefix("exit code:")?.trim().parse().ok()
}

fn change_size(added: usize, deleted: usize) -> Option<String> {
    let mut parts = Vec::new();
    if added > 0 { parts.push(format!("+{added}")); }
    if deleted > 0 { parts.push(format!("-{deleted}")); }
    (!parts.is_empty()).then(|| parts.join(" "))
}

pub(crate) fn requested_change(name: &str, parsed: &serde_json::Value) -> (usize, usize, Option<String>) {
    if name == "edit" {
        return match parsed.get("mode").and_then(|m| m.as_str()).unwrap_or("replace") {
            "write" => {
                let content = parsed.get("content").and_then(|s| s.as_str());
                (content.map_or(0, |s| s.lines().count()), 0, content.map(str::to_string))
            }
            "patch" => {
                let patch = parsed.get("patch").and_then(|s| s.as_str());
                let added = patch.map_or(0, |s| s.lines().filter(|l| l.starts_with('+') && !l.starts_with("+++")).count());
                let deleted = patch.map_or(0, |s| s.lines().filter(|l| l.starts_with('-') && !l.starts_with("---")).count());
                (added, deleted, patch.map(str::to_string))
            }
            _ => requested_edits(parsed),
        };
    }
    match name {
        "write_file" => {
            let content = parsed.get("content").and_then(|s| s.as_str());
            (content.map_or(0, |s| s.lines().count()), 0, content.map(str::to_string))
        }
        "patch_file" => {
            let patch = parsed.get("patch").and_then(|s| s.as_str());
            let added = patch.map_or(0, |s| s.lines().filter(|l| l.starts_with('+') && !l.starts_with("+++")).count());
            let deleted = patch.map_or(0, |s| s.lines().filter(|l| l.starts_with('-') && !l.starts_with("---")).count());
            (added, deleted, patch.map(str::to_string))
        }
        _ => requested_edits(parsed),
    }
}

fn requested_edits(parsed: &serde_json::Value) -> (usize, usize, Option<String>) {
    let mut body = String::new();
    let mut added = 0;
    let mut deleted = 0;
    for edit in call_edits(parsed) {
        for (key, mark) in [("old_string", '-'), ("new_string", '+')] {
            for line in edit.get(key).and_then(|s| s.as_str()).unwrap_or("").lines() {
                body.push(mark);
                body.push_str(line);
                body.push('\n');
                if mark == '+' { added += 1; } else { deleted += 1; }
            }
        }
    }
    (added, deleted, (!body.is_empty()).then_some(body))
}

/// One outcome line: what the tool reported. Only a real change size gets the
/// diff colours; any other text keeps its own colour even when it contains
/// something shaped like `-30` (a shell argument, a quoted command).
enum Outcome {
    Text(String),
    Change(String),
    SearchCount(usize),
    SearchFailure(flashagent_core::WebFailure),
}

fn web_failure_label(failure: flashagent_core::WebFailure) -> &'static str {
    use flashagent_core::WebFailure;
    match failure {
        WebFailure::Settings => tr("check settings"),
        WebFailure::Disabled => tr("turned off"),
        WebFailure::Cancelled => tr("cancelled"),
        WebFailure::Busy => tr("service busy"),
        WebFailure::TimeLimit => tr("time limit"),
        WebFailure::Challenge => tr("bot check"),
        WebFailure::RateLimit => tr("rate limit"),
        WebFailure::Unavailable => tr("unavailable"),
    }
}

impl Outcome {
    fn is_change(&self) -> bool {
        matches!(self, Self::Change(_))
    }

    fn is_search(&self) -> bool {
        matches!(self, Self::SearchCount(_) | Self::SearchFailure(_))
    }

    /// The outcome as it goes into a row: diff sizes are coloured, text is not.
    fn styled(&self) -> String {
        match self {
            Self::Text(text) => one_line(text),
            Self::Change(text) => colored_size(&one_line(text)),
            Self::SearchCount(n) => crate::text::plural(*n, "result", "results"),
            Self::SearchFailure(reason) => web_failure_label(*reason).to_owned(),
        }
    }
}

fn outcome(call: &ToolCallRecord, parsed: &serde_json::Value) -> Option<Outcome> {
    if call.is_running {
        return None;
    }
    if let Some(note) = call.result.as_deref().and_then(not_run_note) {
        return Some(Outcome::Text(note.to_string()));
    }
    let result = call.result.as_deref();
    if call.name == "run_shell" {
        if let Some(n) = crate::work::passed_tests(call, parsed) {
            return Some(Outcome::Text(crate::i18n::tr_fill("{n} passed", &[("n", &n.to_string())])));
        }
        if let Some(code) = result.and_then(shell_exit_code) {
            return Some(Outcome::Text(format!("{} {code}", tr("exit"))));
        }
    }
    if call.is_error {
        if let Some(reason) = result.and_then(|s| flashagent_core::WebFailure::from_tool_error(&call.name, s)) {
            return Some(if is_web_search(&call.name, parsed) {
                Outcome::SearchFailure(reason)
            } else {
                Outcome::Text(web_failure_label(reason).to_owned())
            });
        }
        return result.and_then(|text| call_failure(&call.name, parsed, text)).map(Outcome::Text);
    }
    if local_control(&call.name, parsed) {
        return None;
    }
    if is_web_search(&call.name, parsed) {
        return result.and_then(flashagent_tools::web::result_count).map(Outcome::SearchCount);
    }
    if call.name == "run_shell" {
        // Shell output is not a list of lines to count; without an exit code
        // line there is nothing truthful to add to the row.
        return None;
    }
    match call.name.as_str() {
        "read" | "read_file" => result.map(|text| {
            Outcome::Text(if text.trim() == "(empty or past end of file)" { text.trim().to_string() }
            else { crate::text::plural(crate::tool_views::read_line_count(text), "line", "lines") })
        }),
        "search" => result.map(|text| {
            let mode = parsed.get("mode").and_then(|m| m.as_str()).unwrap_or("content");
            match mode {
                "files" => Outcome::Text(crate::text::plural(crate::tool_views::listing_count(text), "file", "files")),
                "list" => Outcome::Text(crate::text::plural(crate::tool_views::listing_count(text), "entry", "entries")),
                _ => Outcome::Text(crate::text::plural(text.lines().filter(|line| crate::tool_views::search_match(line).is_some()).count(), "match", "matches")),
            }
        }),
        "grep" => result.map(|text| Outcome::Text(crate::text::plural(text.lines().filter(|line| crate::tool_views::search_match(line).is_some()).count(), "match", "matches"))),
        "glob" => result.map(|text| Outcome::Text(crate::text::plural(crate::tool_views::listing_count(text), "file", "files"))),
        "list_dir" => result.map(|text| Outcome::Text(crate::text::plural(crate::tool_views::listing_count(text), "entry", "entries"))),
        "edit" | "edit_file" | "write_file" | "patch_file" => {
            if call.diff.is_some() {
                change_size(call.added, call.deleted)
                    .map(Outcome::Change)
                    .or_else(|| result.and_then(failure_reason).map(Outcome::Text))
            } else {
                // Saved sessions keep the arguments, not the original files.
                // Their requested strings cannot stand in for a real diff.
                let (added, deleted, _) = requested_change(&call.name, parsed);
                change_size(added, deleted)
                    .map(|size| Outcome::Change(format!("{} {size}", tr("requested"))))
                    .or_else(|| result.and_then(failure_reason).map(Outcome::Text))
            }
        }
        _ => result.and_then(|text| {
            let count = text.lines().count();
            if count > 1 {
                Some(Outcome::Text(crate::text::plural(count, "line", "lines")))
            } else {
                failure_reason(text).map(Outcome::Text)
            }
        }),
    }
}

struct Summary {
    state: CallState,
    action: String,
    target: String,
    outcome: Option<Outcome>,
    elapsed_ms: Option<u64>,
}

/// Keep both quotes around a shortened search. The full query remains in
/// the tool record, even if there is no room for a preview.
fn clip_query(target: &str, width: usize) -> String {
    if width < 3 { return String::new(); }
    for (open, close) in [('"', '"'), ('«', '»'), ('\'', '\'')] {
        if let Some(inner) = target.strip_prefix(open).and_then(|s| s.strip_suffix(close)) {
            return format!("{open}{}{close}", crate::tool_views::clip_ellipsis(inner, width - 2));
        }
    }
    crate::tool_views::clip_ellipsis(target, width)
}

impl Summary {
    /// With no width this is the unwrapped semantic transcript, including
    /// the full target. Layout and animation belong only to terminal rows.
    fn row(&self, columns: Option<usize>, running: Option<std::time::Duration>) -> String {
        let animated = columns.is_some();
        let width = columns.map_or(usize::MAX, crate::content_width);
        let mark = self.state.marker(animated);
        let colour = self.state.colour();
        let mut action = one_line(&self.action);
        let search = self.outcome.as_ref().filter(|o| o.is_search());
        let result_colour = if self.state == CallState::Failed { FAILED } else { MUTED };
        let mut suffix = String::new();
        if let Some(result) = &self.outcome {
            let shown = result.styled();
            if result.is_change() {
                suffix.push_str(&format!(" {FAINT}·{OFF} {shown}"));
            } else {
                suffix.push_str(&format!(" {FAINT}·{OFF} {result_colour}{shown}{OFF}"));
            }
        }
        let elapsed = running.or_else(|| self.elapsed_ms.map(std::time::Duration::from_millis));
        let action_colour = if animated { colour } else { MUTED };
        let marker = format!("  {FAINT}›{OFF} {colour}{mark}{OFF} ");
        if let Some(result) = search {
            let room = width.saturating_sub(visible_width(&marker) + visible_width(&suffix));
            if visible_width(&action) + 8 > room {
                action = if self.state == CallState::Failed { tr("Web") } else { tr("Web search:") }.into();
            }
            if visible_width(&action) + 4 > room { action = tr("Web").into(); }
            if visible_width(&action) > room {
                // At phone widths recover the separator cells before
                // giving up any part of a result count or a failure reason.
                let status = result.styled();
                suffix = if visible_width(&action) <= room + 2 {
                    format!(" {result_colour}{status}{OFF}")
                } else {
                    action.clear();
                    format!("{result_colour}{status}{OFF}")
                };
            }
        }
        let prefix = format!("{marker}{action_colour}{action}{OFF}");
        let mut target = one_line(&self.target);
        let available = width.saturating_sub(visible_width(&prefix));
        if !target.is_empty() {
            if search.is_none() && visible_width(&suffix) + 8 > available {
                suffix = crate::tool_views::clip_ellipsis(&suffix, available / 2);
            }
            let room = available.saturating_sub(visible_width(&suffix));
            let aligned = 14usize.saturating_sub(visible_width(&prefix)).max(1);
            let gap = if animated && width >= 48 && visible_width(&target) + aligned <= room { aligned } else { 1 };
            let budget = room.saturating_sub(gap);
            let clipped = if search.is_some() { clip_query(&target, budget) } else { crate::tool_views::clip_ellipsis(&target, budget) };
            target = if clipped.is_empty() { String::new() } else { format!("{:gap$}{STRONG}{clipped}{OFF}", "") };
        }
        let row = format!("{prefix}{target}{suffix}");
        if animated {
            crate::work::timed_row(&row, width, elapsed)
        } else {
            row
        }
    }
}

/// The row for a call the model is still writing. Its arguments arrive a piece
/// at a time and may not parse yet, so the one value worth showing (the path,
/// the command, the pattern) is read out of the half-written JSON by hand: it
/// is readable long before the closing brace, and it grows as the model types.
pub(crate) fn preparing_row(name: &str, args: &str, bytes: usize, width: usize) -> String {
    let size = match bytes {
        0 => None,
        1..=1023 => Some(format!("{bytes} B")),
        1024..=1_048_575 => Some(format!("{:.1} KiB", bytes as f64 / 1024.0)),
        _ => Some(format!("{:.1} MiB", bytes as f64 / 1048576.0)),
    };
    let summary = Summary {
        state: CallState::Running,
        action: preparing_action(name).to_string(),
        target: partial_target(args).to_string(),
        outcome: size.map(Outcome::Text),
        elapsed_ms: None,
    };
    summary.row(Some(width), None)
}

/// What is being written, in the words of the tool it will become.
fn preparing_action(name: &str) -> &'static str {
    match name {
        "run_shell" => crate::i18n::tr("Preparing command"),
        "edit" | "edit_file" | "write_file" | "patch_file" => crate::i18n::tr("Preparing edit"),
        "search" | "grep" | "glob" | "list_dir" => crate::i18n::tr("Preparing search"),
        "read" | "read_file" | "outline_file" => crate::i18n::tr("Preparing read"),
        "git" | "git_status" | "git_diff" => crate::i18n::tr("Preparing git command"),
        "web" | "web_search" | "web_fetch" => crate::i18n::tr("Preparing request"),
        "agent" | "spawn_agent" | "send_message" => crate::i18n::tr("Preparing subagent call"),
        "memory" | "memory_read" => crate::i18n::tr("Preparing memory change"),
        "user_interaction" | "ask_user" => crate::i18n::tr("Preparing question"),
        "" => crate::i18n::tr("Preparing call"),
        _ => crate::i18n::tr("Preparing tool call"),
    }
}

/// The first field of the argument list that says what the call is about.
fn partial_target(args: &str) -> &str {
    ["path", "command", "pattern", "query", "url", "task", "name"]
        .iter()
        .find_map(|key| partial_field(args, key))
        .unwrap_or("")
}

/// The text of a JSON string field in a document that may be cut off: a
/// half-written object does not parse, and a preview does not need it to.
fn partial_field<'a>(args: &'a str, key: &str) -> Option<&'a str> {
    let at = args.find(&format!("\"{key}\""))?;
    let rest = args[at + key.len() + 2..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start().strip_prefix('"')?;
    let end = rest.find(['"', '\n']).unwrap_or(rest.len());
    Some(rest[..end].trim()).filter(|text| !text.is_empty())
}

fn call_summary(call: &ToolCallRecord, waiting: bool) -> Summary {
    let parsed = arguments(call);
    let state = call.state(waiting);
    // A batch may return successfully with an error for one of its files.
    // Keep the actual result intact and show that failure in its own row.
    if let Some(count) = failed_reads(call).filter(|_| state == CallState::Done) {
        return Summary {
            state: CallState::Failed,
            action: action(&call.name, &parsed, state),
            target: target(&call.name, &parsed),
            outcome: Some(Outcome::Text(tr("{failed} failed").replace("{failed}", &count.to_string()))),
            elapsed_ms: call.elapsed_ms,
        };
    }
    Summary {
        state,
        action: action(&call.name, &parsed, state),
        target: target(&call.name, &parsed),
        outcome: outcome(call, &parsed),
        elapsed_ms: call.elapsed_ms,
    }
}

pub(crate) fn call_title(call: &ToolCallRecord, waiting: bool) -> String {
    let summary = call_summary(call, waiting);
    let state = summary.state;
    let action = one_line(&summary.action);
    let tool = one_line(&call.name);
    let label = if action.ends_with(&tool) || summary.outcome.as_ref().is_some_and(Outcome::is_search) {
        action.trim_end_matches(':').to_string()
    } else {
        format!("{action} {FAINT}·{OFF} {MUTED}{tool}")
    };
    let mut title = format!("{}{}{OFF} {MUTED}{label}{OFF}", state.colour(), state.marker(true));
    if !summary.target.is_empty() {
        title.push_str(&format!(" {FAINT}·{OFF} {STRONG}{}{OFF}", one_line(&summary.target)));
    }
    if let Some(result) = summary.outcome {
        title.push_str(&format!(" {FAINT}·{OFF} {MUTED}{}{OFF}", result.styled()));
    }
    if let Some(ms) = summary.elapsed_ms {
        title.push_str(&format!(" {FAINT}· {}{OFF}", crate::work::duration(std::time::Duration::from_millis(ms))));
    }
    title
}

fn is_explore(name: &str) -> bool {
    matches!(name, "read" | "read_file" | "outline_file" | "search" | "list_dir" | "glob" | "grep")
}

fn failed_reads(call: &ToolCallRecord) -> Option<usize> {
    if !matches!(call.name.as_str(), "read" | "read_file") { return None; }
    let result = call.result.as_deref()?;
    if !crate::tool_views::is_file_separator(result.lines().next()?) { return None; }
    let count = result.lines().filter(|line| line.trim_start().starts_with("error:")).count();
    (count > 0).then_some(count)
}

pub(crate) fn has_problem(call: &ToolCallRecord) -> bool {
    call.is_error || call.result.as_deref().and_then(not_run_note).is_some() || failed_reads(call).is_some()
}

fn exploration_counts(calls: &[ToolCallRecord]) -> (usize, usize) {
    let mut files = 0;
    let mut searches = 0;
    for call in calls {
        if matches!(call.name.as_str(), "read" | "read_file" | "outline_file") {
            files += call_paths(&arguments(call)).len().max(1);
        } else {
            searches += 1;
        }
    }
    (files, searches)
}

fn line_summary(line: &ChatLine, waiting: bool) -> Option<Summary> {
    let last = line.tool_calls.last()?;
    if line.tool_calls.len() == 1 {
        return Some(call_summary(last, waiting));
    }
    let (files, searches) = exploration_counts(&line.tool_calls);
    let state = if line.tool_calls.iter().any(|call| call.is_running) { last.state(waiting) }
        else if line.tool_calls.iter().any(has_problem) { CallState::Failed }
        else { CallState::Done };
    let action = if state == CallState::Running || state == CallState::Waiting { tr("Exploring") }
        else if state == CallState::Failed { tr("Failed to explore") }
        else { tr("Explored") };
    let mut counts = Vec::new();
    if files > 0 { counts.push(crate::text::plural(files, "file", "files")); }
    if searches > 0 { counts.push(crate::text::plural(searches, "search", "searches")); }
    let targets = line.tool_calls.iter().map(|call| target(&call.name, &arguments(call))).collect::<Vec<_>>().join(", ");
    let results = line.tool_calls.iter().filter(|call| !call.is_running)
        .filter_map(|call| outcome(call, &arguments(call))).collect::<Vec<_>>();
    // Every exact target is retained in the row's source; the cell budget
    // clips it visibly, and the shared card lists the calls individually.
    let outcome = if state == CallState::Failed {
        Some(Outcome::Text(tr("{failed} failed").replace("{failed}", &line.tool_calls.iter().filter(|call| has_problem(call)).count().to_string())))
    } else if results.len() == 1 { results.into_iter().next() } else { None };
    let elapsed_ms = line.tool_calls.iter().try_fold(0u64, |sum, call| sum.checked_add(call.elapsed_ms?));
    Some(Summary { state, action: format!("{action} {}", counts.join(", ")), target: targets, outcome, elapsed_ms })
}

pub(crate) fn compact_row(
    line: &ChatLine,
    waiting: bool,
    width: usize,
    running: Option<std::time::Duration>,
) -> String {
    line_summary(line, waiting).map_or_else(
        || crate::tool_views::clip_ellipsis(&line.text, width),
        |summary| summary.row(Some(width), running),
    )
}

pub(crate) fn group_title(line: &ChatLine, waiting: bool) -> String {
    let Some(summary) = line_summary(line, waiting) else { return one_line(&line.text) };
    let mut title = format!("{}{}{OFF} {MUTED}{}{OFF}", summary.state.colour(), summary.state.marker(true), summary.action);
    if let Some(ms) = summary.elapsed_ms {
        title.push_str(&format!(" {FAINT}· {}{OFF}", crate::work::duration(std::time::Duration::from_millis(ms))));
    }
    title
}

fn sync_line(line: &mut ChatLine) {
    let Some(last) = line.tool_calls.last() else { return };
    line.tool_name = Some(last.name.clone());
    line.details = Some(line.tool_calls.iter().map(|call| call.args_json.as_str()).collect::<Vec<_>>().join("\n\n---\n\n"));
    let results = line.tool_calls.iter().filter_map(|call| call.result.as_deref()).collect::<Vec<_>>();
    line.tool_result = (!results.is_empty()).then(|| results.join("\n\n---\n\n"));
    let running = line.tool_calls.iter().any(|call| call.is_running);
    let parsed = arguments(last);
    let what = target(&last.name, &parsed);
    line.tool_group = Some(if is_explore(&last.name) {
        let (files, searches) = exploration_counts(&line.tool_calls);
        ToolGroupKind::Explore { files, searches, last_target: what, is_running: running }
    } else {
        match last.name.as_str() {
            "run_shell" => ToolGroupKind::Command { count: 1, last_cmd: what, is_running: running },
            "edit" | "edit_file" | "write_file" | "patch_file" => {
                let (added, deleted, _) = requested_change(&last.name, &parsed);
                ToolGroupKind::Edit { path: what, added: last.diff.as_ref().map_or(added, |_| last.added), deleted: last.diff.as_ref().map_or(deleted, |_| last.deleted), is_running: running }
            }
            "agent" if parsed.get("action").and_then(|a| a.as_str()).unwrap_or("spawn") == "spawn" => {
                ToolGroupKind::Subagent { count: 1, last_task: what, is_running: running }
            }
            "spawn_agent" => ToolGroupKind::Subagent { count: 1, last_task: what, is_running: running },
            "memory" | "memory_read" => ToolGroupKind::Memory { scopes: vec![parsed.get("scope").and_then(|s| s.as_str()).unwrap_or("project").to_string()], is_running: running },
            _ => ToolGroupKind::Generic { name: last.name.clone(), summary: what, is_running: running },
        }
    });
    line.kind = if line.tool_calls.iter().any(|call| call.state(false) == CallState::Failed) { LineKind::ToolError } else { LineKind::Tool };
    if let Some(summary) = line_summary(line, false) {
        line.text = summary.row(None, None);
    }
}

impl ChatView {
    pub fn tool_started(&mut self, name: &str, args_json: &str, diff: Option<String>) {
        self.tool_started_id("", name, args_json, diff)
    }

    /// The same row, stamped with the call's own id: parallel calls of one
    /// batch each finish on their own row, not on whatever opened last.
    pub fn tool_started_id(&mut self, id: &str, name: &str, args_json: &str, diff: Option<String>) {
        self.streaming = None;
        // Only the call that is starting leaves the queue. The rest of the
        // batch is still being written or waiting its turn, and its rows are
        // what the person reads while the first one runs: clearing the map
        // made five prepared calls look like one.
        self.preview = None;
        match self.drafts.iter().find(|(_, draft)| draft.name == name).map(|(index, _)| *index) {
            Some(index) => {
                self.drafts.remove(&index);
            }
            None => self.drafts.clear(),
        }
        let started = self.reasoning_start.take();
        if let Some(i) = self.streaming_reasoning.take() {
            self.lines[i].reasoning_secs.get_or_insert_with(|| crate::thought_secs(started));
        }
        let (added, deleted, diff) = diff.map_or((0, 0, None), |text| {
            let (added, deleted, kept) = crate::stored_change(&text);
            (added, deleted, Some(kept))
        });
        let call = ToolCallRecord {
            id: id.to_string(),
            name: name.to_string(), args_json: args_json.to_string(), result: None,
            is_error: false, is_running: true, added, deleted, diff, elapsed_ms: None,
        };
        let fold = !self.work.tracking() && is_explore(name) && self.lines.last().is_some_and(|line| {
            line.kind == LineKind::Tool && matches!(&line.tool_group, Some(ToolGroupKind::Explore { .. }))
                && !line.tool_calls.is_empty()
                && line.tool_calls.iter().all(|call| is_explore(&call.name) && !call.is_running && !has_problem(call))
        });
        if fold {
            let i = self.lines.len() - 1;
            self.lines[i].tool_calls.push(call);
            sync_line(&mut self.lines[i]);
            self.invalidate_from(i);
            self.needs_reprint = true;
        } else {
            let mut line = ChatLine::new(LineKind::Tool, "");
            line.tool_calls.push(call);
            sync_line(&mut line);
            self.lines.push(line);
        }
        let i = self.lines.len() - 1;
        self.open_tool = Some(i);
        self.work.tool_started(id, i);
    }

    /// The line and slot a call id still occupies, searching the newest rows
    /// first: a batch that started together does not finish in order.
    fn find_running(&self, id: &str) -> Option<(usize, usize)> {
        if id.is_empty() {
            return None;
        }
        self.lines.iter().enumerate().rev().find_map(|(i, line)| {
            line.tool_calls
                .iter()
                .rposition(|call| call.is_running && call.id == id)
                .map(|k| (i, k))
        })
    }

    /// The plain form the tests drive; the app always has an id to hand.
    #[cfg(test)]
    pub(crate) fn tool_finished(&mut self, is_error: bool, result: Option<&str>) {
        self.tool_finished_id("", is_error, result)
    }

    /// The row this id started, wherever it is: a batch of reads finishes in
    /// whatever order the work comes back, and each answer belongs to its own
    /// call.
    pub(crate) fn tool_finished_id(&mut self, id: &str, is_error: bool, result: Option<&str>) {
        let located = if id.is_empty() {
            self.open_tool.and_then(|i| {
                let calls = &self.lines.get(i)?.tool_calls;
                calls.iter().rposition(|c| c.is_running).map(|k| (i, k))
            })
        } else {
            // A duplicate or late finish must never complete the next call,
            // or stop an unrelated answer that is already streaming.
            self.find_running(id)
        };
        let Some((i, k)) = located else { return };
        if self.open_tool == Some(i) {
            self.open_tool = None;
        }
        let last = k + 1 == self.lines[i].tool_calls.len();
        let call = &mut self.lines[i].tool_calls[k];
        call.elapsed_ms = self.work.tool_elapsed(id);
        call.is_running = false;
        call.is_error = is_error;
        call.result = result.map(crate::cap_tool_result);
        // Its state is not known when a read starts. If it fails or is
        // refused, detach it from the successful reads immediately above it.
        if has_problem(call) && self.lines[i].tool_calls.len() > 1 && last {
            let call = self.lines[i].tool_calls.pop().expect("the finishing call");
            let mut separate = ChatLine::new(LineKind::Tool, "");
            separate.is_expanded = self.lines[i].is_expanded;
            separate.tool_calls.push(call);
            sync_line(&mut separate);
            self.insert_line(i + 1, separate);
            self.needs_reprint = true;
        }
        sync_line(&mut self.lines[i]);
        self.invalidate_from(i);
    }

    /// A caller can attach a measured execution time without starting a
    /// clock at ToolStarted, which may include an approval wait.
    pub fn set_last_tool_elapsed_ms(&mut self, elapsed_ms: u64) -> bool {
        let Some(i) = self.lines.iter().rposition(|line| !line.tool_calls.is_empty()) else { return false };
        let Some(call) = self.lines[i].tool_calls.last_mut() else { return false };
        call.elapsed_ms = Some(elapsed_ms);
        sync_line(&mut self.lines[i]);
        self.invalidate_from(i);
        true
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    /// The row has to say what is coming while the arguments are still being
    /// written: a half-written edit already names its file, and the name grows
    /// as the model types.
    #[test]
    fn a_call_being_written_says_what_it_is_preparing() {
        let plain = crate::strip_ansi(&preparing_row("edit", "{\"path\": \"crates/tui/src/ma", 0, 100));
        assert!(plain.contains("Preparing edit"), "{plain}");
        assert!(plain.contains("crates/tui/src/ma"), "the file being prepared is not shown: {plain}");

        let plain = crate::strip_ansi(&preparing_row("run_shell", "{\"command\":\"cargo te", 0, 100));
        assert!(plain.contains("Preparing command") && plain.contains("cargo te"), "{plain}");

        // A name that has not arrived yet still says something useful.
        let plain = crate::strip_ansi(&preparing_row("", "{", 0, 100));
        assert!(plain.contains("Preparing call"), "{plain}");
    }

    fn started(name: &str, args: &str) -> ChatView {
        let mut chat = ChatView::default();
        chat.tool_started(name, args, None);
        chat
    }

    fn text_of(chat: &ChatView) -> String {
        strip_ansi(&chat.lines.last().expect("a line was opened").text)
    }

    #[test]
    fn sizes_use_diff_colours_without_colouring_a_paths_hyphens() {
        let out = colored_size("my-file.rs +3 -1");
        assert!(out.contains(&format!("{ADDED_COLOUR}+3{OFF}")));
        assert!(out.contains(&format!("{REMOVED_COLOUR}-1{OFF}")));
        assert_eq!(strip_ansi(&out), "my-file.rs +3 -1");
        assert_eq!(colored_size("c++ -std=c++20"), "c++ -std=c++20");
    }

    #[test]
    fn a_command_argument_shaped_like_a_removed_count_is_never_red() {
        // `head -30` is an option like any other. Only a real change size gets
        // the diff colours; the command, its target and any text quoting it
        // keep the row's own colour.
        let mut shell = started("run_shell", r#"{"command":"head -30 notes.txt"}"#);
        shell.tool_finished(false, Some("exit code: 0\noutput:\nline"));
        let row = &shell.lines.last().expect("the row").text;
        assert!(!row.contains(&format!("{REMOVED_COLOUR}-30")), "the command's -30 was painted as a removed line: {row:?}");
        assert!(strip_ansi(row).contains("head -30 notes.txt"));

        let mut failed = started("run_shell", r#"{"command":"head -30 missing.txt"}"#);
        failed.tool_finished(true, Some("run_shell: head: cannot open 'missing.txt' (head -30)"));
        let row = &failed.lines.last().expect("the row").text;
        assert!(!row.contains(&format!("{REMOVED_COLOUR}-30")), "a failure reason's -30 was painted as a removed line: {row:?}");

        // A change keeps the colours: that is what they are for.
        let mut edit = started("edit_file", r#"{"path":"a.rs","edits":[{"old_string":"one","new_string":"two"}]}"#);
        edit.tool_finished(false, Some("applied"));
        let row = &edit.lines.last().expect("the row").text;
        assert!(row.contains(ADDED_COLOUR) && row.contains(REMOVED_COLOUR), "a requested +1 -1 lost its colours: {row:?}");
    }

    #[test]
    fn web_search_shows_results_instead_of_output_lines() {
        let mut search = started("web", r#"{"action":" SEARCH ","q":"Rust docs"}"#);
        search.tool_finished(false, Some("1. Book\nhttps://example.org/book\n\n\n2. Docs\nhttps://example.org/docs\nDetails\n\n"));
        assert_eq!(text_of(&search), "  › √ Searched web: \"Rust docs\" · 2 results");
        let mut empty = started("web", r#"{"action":"search","query":"no hits"}"#);
        empty.tool_finished(false, Some("no results"));
        assert!(text_of(&empty).ends_with("· 0 results"));
        let mut failed = started("web", r#"{"action":"search","query":"rust"}"#);
        failed.tool_finished(true, Some("error: search unavailable (HTTP 429)"));
        assert!(!text_of(&failed).contains("0 results"));
        let mut old = started("web_search", r#"{"query":"rust"}"#);
        old.tool_finished(false, Some("1. Rust\nhttps://rust-lang.org/\nLanguage\n"));
        assert!(text_of(&old).ends_with("· 1 result"));
    }

    #[test]
    fn search_failures_keep_the_reason_and_balanced_query_without_changing_copy() {
        for (diagnostic, label) in [
            ("search: check FLASHAGENT_SEARCH_PROVIDERS and the Brave key. No query sent.", "check settings"),
            ("search unavailable (DuckDuckGo: bot check, paused for 600s).", "bot check"),
            ("search unavailable (Mwmbl: HTTP 429, paused for 300s).", "rate limit"),
            ("search unavailable (Firecrawl: network error, paused for 20s).", "unavailable"),
            ("search: time limit reached. Do not repeat immediately.", "time limit"),
        ] {
            let mut chat = started("web", r#"{"action":"search","query":"Rust language documentation and examples"}"#);
            let result = format!("error: {diagnostic}");
            chat.tool_finished(true, Some(&result));
            let line = chat.lines.last().unwrap();
            for width in 24..=108 {
                let row = strip_ansi(&compact_row(line, false, width, None));
                assert!(visible_width(&row) <= width && row.contains('×'), "{width}: {row}");
                assert_eq!(row.matches('"').count() % 2, 0, "{width}: {row}");
                assert!(row.ends_with(label), "{width}: {row}");
                if width == 44 { assert!(row.contains("\"Rust"), "{row}"); }
            }
            assert_eq!(chat.tool_copy_text(0).as_deref(), Some(result.as_str()));
        }
    }

    #[test]
    fn a_narrow_search_keeps_the_count_and_balances_the_quoted_query() {
        let mut chat = started("web", r#"{"action":"search","query":"Rust documentation and examples"}"#);
        chat.tool_finished(false, Some("1. Book\nhttps://example.org/book\n\n2. Docs\nhttps://example.org/docs\n"));
        let line = chat.lines.last().unwrap();
        for width in 23..=92 {
            let row = strip_ansi(&compact_row(line, false, width, None));
            assert!(visible_width(&row) <= width, "{width}: {row}");
            assert!(row.ends_with("2 results"), "{width}: {row}");
            assert_eq!(row.matches('"').count() % 2, 0, "{width}: {row}");
        }
        let title = strip_ansi(&call_title(&line.tool_calls[0], false));
        assert!(title.contains("Rust documentation and examples"));
        assert!(title.contains("2 results") && !title.contains("· web ·"), "{title}");
        assert_eq!(clip_query("«документация Python»", 8), "«докум…»");
        assert_eq!(query_label("\"Python 3\" docs"), "'\"Python 3\" docs'");
        assert_eq!(clip_query("'\"Python 3\" docs'", 8), "'\"Pyth…'");
        assert_eq!(clip_query("\"日本語の例\"", 5), "\"日…\"");
        assert_eq!(clip_query("\"日本語の例\"", 2), "");
    }

    #[test]
    fn a_compact_row_states_the_action_exact_target_and_known_count_or_exit() {
        let mut read = started("read_file", r#"{"header":"Inspect settings","file_path":"src/config.rs"}"#);
        assert_eq!(text_of(&read), "  › ◦ Reading src/config.rs");
        let content = (1..=120).map(|i| format!("{i:>6}\tline")).collect::<Vec<_>>().join("\n");
        read.tool_finished(false, Some(&content));
        assert_eq!(text_of(&read), "  › √ Read src/config.rs · 120 lines");
        let mut shell = started("run_shell", r#"{"cmd":"cargo test --features exact"}"#);
        shell.tool_finished(false, Some("exit code: 0\noutput:\nall passed"));
        assert_eq!(text_of(&shell), "  › √ Ran cargo test --features exact · exit 0");
        assert!(!text_of(&shell).ends_with('s'), "no elapsed time was measured");
        let mut edit = ChatView::default();
        edit.tool_started("edit_file", r#"{"path":"src/config.rs","edits":[]}"#, Some("--- a\n+++ b\n-old\n+new\n+extra".into()));
        edit.tool_finished(false, Some("applied"));
        assert_eq!(text_of(&edit), "  › √ Edited src/config.rs · +2 -1");
    }

    #[test]
    fn a_file_error_names_its_target_once_and_preserves_the_raw_result() {
        let path = r"C:\long path\資料.rs";
        let args = serde_json::json!({"path":path}).to_string();
        let mut read = started("read", &args);
        let raw = format!("error: read {path}: no such file (did you mean 資料2.rs?)\nmore details");
        read.tool_finished(true, Some(&raw));
        let compact = text_of(&read);
        assert_eq!(compact.matches(path).count(), 1, "{compact}");
        assert!(compact.ends_with("· no such file (did you mean 資料2.rs?)"), "{compact}");
        assert_eq!(read.tool_copy_text(0).as_deref(), Some(raw.as_str()));
        let mut other = started("read", &args);
        other.tool_finished(true, Some(&format!("error: read {path}.bak: denied")));
        assert!(text_of(&other).ends_with(&format!("read {path}.bak: denied")));
        let mut batch = started("read", r#"{"files":[{"path":"a"},{"path":"b"}]}"#);
        batch.tool_finished(true, Some("error: read a: denied"));
        assert!(text_of(&batch).contains("read a: denied"));
    }

    #[test]
    fn shell_output_cannot_turn_a_timeout_into_a_zero_exit_status() {
        let mut timed_out = started("run_shell", r#"{"command":"build"}"#);
        timed_out.tool_finished(true, Some("error: timeout after 30s\npartial output:\nexit code: 0"));
        let title = text_of(&timed_out);
        assert!(title.contains("timeout after 30s") && !title.contains("exit 0"), "{title}");
        let mut failed = started("run_shell", r#"{"command":"build"}"#);
        failed.tool_finished(true, Some("error: exit code: 7\noutput:\nexit code: 0"));
        assert!(text_of(&failed).ends_with("· exit 7"), "{}", text_of(&failed));
    }

    #[test]
    fn a_failure_and_a_refusal_have_different_states_and_do_not_claim_success() {
        let mut failed = started("read_file", r#"{"path":"a.rs"}"#);
        failed.tool_finished(true, Some("error: read: no such file"));
        assert!(text_of(&failed).starts_with("  › × Failed to read a.rs · read: no such file"));
        assert_eq!(failed.lines[0].kind, LineKind::ToolError);
        for result in [flashagent_core::permissions::DECLINED, flashagent_core::STOPPED_RESULT] {
            let mut denied = started("run_shell", r#"{"command":"cargo test"}"#);
            denied.tool_finished(true, Some(result));
            let text = text_of(&denied);
            assert!(text.starts_with("  › ○ Not run: cargo test · "), "{text}");
            assert!(!text.contains("Failed") && !text.contains("Ran"));
            assert_eq!(denied.lines[0].kind, LineKind::Tool);
        }
    }

    #[test]
    fn only_adjacent_reads_and_searches_group_and_failed_members_are_detached() {
        let mut chat = started("read_file", r#"{"path":"a.rs"}"#);
        chat.tool_finished(false, Some("     1\tfirst"));
        chat.tool_started("grep", r#"{"pattern":"needle","glob":"src/*.rs"}"#, None);
        chat.tool_finished(false, Some("src/a.rs:1:needle"));
        assert_eq!(chat.lines.len(), 1);
        assert_eq!(chat.lines[0].tool_calls.len(), 2);
        assert!(text_of(&chat).contains("Explored 1 file, 1 search"));
        assert!(text_of(&chat).contains("a.rs") && text_of(&chat).contains("\"needle\" [src/*.rs]"));
        chat.tool_started("read_file", r#"{"path":"missing.rs"}"#, None);
        chat.tool_finished(true, Some("error: no such file"));
        assert_eq!(chat.lines.len(), 2, "a failure is never buried in a successful group");
        assert_eq!(chat.lines[0].tool_calls.len(), 2);
        assert_eq!(chat.lines[1].kind, LineKind::ToolError);
        chat.tool_started("read_file", r#"{"path":"b.rs"}"#, None);
        chat.tool_finished(false, Some("second"));
        assert_eq!(chat.lines.len(), 3, "a new read does not group across an error");
        chat.push_line(LineKind::Assistant, "an intervening answer");
        chat.tool_started("grep", r#"{"pattern":"next"}"#, None);
        chat.tool_finished(false, Some("no matches"));
        assert_eq!(chat.lines.len(), 5, "only adjacent reads/searches group");
    }

    #[test]
    fn commands_changes_subagents_and_memory_calls_each_keep_their_own_rows() {
        for (name, args) in [
            ("run_shell", r#"{"command":"pwd"}"#),
            ("edit_file", r#"{"path":"src/a.rs","edits":[]}"#),
            ("spawn_agent", r#"{"task":"inspect"}"#),
            ("memory", r#"{"command":"view","scope":"project"}"#),
        ] {
            let mut chat = started(name, args);
            chat.tool_finished(false, Some("ok"));
            chat.tool_started(name, args, None);
            chat.tool_finished(false, Some("ok"));
            assert_eq!(chat.lines.len(), 2, "{name} must stay separate");
            assert!(chat.lines.iter().all(|line| line.tool_calls.len() == 1));
        }
    }

    #[test]
    fn a_declined_read_and_a_partly_failed_batch_are_not_grouped() {
        let mut chat = started("read_file", r#"{"path":"a.rs"}"#);
        chat.tool_finished(false, Some("a"));
        chat.tool_started("read_file", r#"{"path":"b.rs"}"#, None);
        chat.tool_finished(true, Some(flashagent_core::permissions::DECLINED));
        assert_eq!(chat.lines.len(), 2);
        chat.tool_started("read_file", r#"{"paths":["c.rs","missing.rs"]}"#, None);
        chat.tool_finished(false, Some("=== c.rs ===\n     1\tc\n=== missing.rs ===\nerror: no such file"));
        chat.tool_started("read_file", r#"{"path":"d.rs"}"#, None);
        chat.tool_finished(false, Some("d"));
        assert_eq!(chat.lines.len(), 4, "partial batch errors stop grouping too");
        let partial = strip_ansi(&chat.lines[2].text);
        assert!(partial.contains("× Read") && partial.contains("1 failed"), "{partial}");
    }

    #[test]
    fn an_unknown_tool_is_readable_and_model_headers_never_hide_the_actual_target() {
        let chat = started("mcp__sqlite__query", r#"{"header":"Look up a value","query":"select 1"}"#);
        assert_eq!(text_of(&chat), "  › ◦ Running mcp__sqlite__query select 1");
        let chat = started("edit_file", r#"{"header":"Improve things","path":"nested/src/config.rs","edits":[]}"#);
        assert!(text_of(&chat).contains("Editing nested/src/config.rs"));
        assert!(!text_of(&chat).contains("Improve things"), "intent is in the expanded body, not instead of facts");
    }

    #[test]
    fn a_compact_error_stays_one_row_and_never_splits_unicode_or_overflows() {
        let mut chat = started("read_file", r#"{"path":"日本語/非常に長い設定ファイル.rs"}"#);
        chat.tool_finished(true, Some(&format!("error: {}", "日".repeat(80))));
        for width in [0, 1, 8, 12, 24, 40, 80] {
            let row = compact_row(&chat.lines[0], false, width, None);
            assert!(visible_width(&row) <= width, "{width}: {row:?}");
            assert!(!row.contains('\n'));
        }
        let long = failure_reason(&"日".repeat(80)).unwrap();
        assert!(visible_width(&long) <= 72 && long.ends_with('…'));
    }
}
