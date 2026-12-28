//! Repair of model-emitted tool arguments: Python dicts and literals, code
//! fences, raw control characters in strings, truncation, trailing commas.
//! Unfixable input returns `None` and is reported as a parse error.

pub fn repair_json(input: &str) -> Option<String> {
    let raw = input.trim();
    if raw.is_empty() {
        return None;
    }

    if serde_json::from_str::<serde_json::Value>(raw).is_ok() {
        return Some(raw.to_string());
    }

    let unfenced = strip_fences_and_tags(raw);
    if serde_json::from_str::<serde_json::Value>(unfenced).is_ok() {
        return Some(unfenced.to_string());
    }

    let mut s = normalize_smart_quotes(unfenced);
    s = normalize_python_dict_and_literals(&s);
    s = strip_trailing_commas(&s);
    if let Some(closed) = close_structures(&s) {
        if serde_json::from_str::<serde_json::Value>(&closed).is_ok() {
            return Some(closed);
        }
    }

    if let Some(extracted) = extract_embedded_json(&normalize_smart_quotes(unfenced)) {
        let mut sub = normalize_smart_quotes(&extracted);
        sub = normalize_python_dict_and_literals(&sub);
        sub = strip_trailing_commas(&sub);
        if let Some(closed) = close_structures(&sub) {
            if serde_json::from_str::<serde_json::Value>(&closed).is_ok() {
                return Some(closed);
            }
        }
    }

    None
}

/// Whether the body is a whole JSON value: every string closed and every
/// structure closed, so that reading it invents nothing.
///
/// The cosmetics may be wrong (smart quotes, Python literals, a trailing
/// comma) and are fixed the way [`repair_json`] fixes them. A body cut
/// off in the middle is not whole: completing it would write something the
/// model never wrote, and a call made of it would run with arguments the
/// model did not mean.
pub fn is_whole_json(body: &str) -> bool {
    let body = strip_fences_and_tags(body.trim());
    if serde_json::from_str::<serde_json::Value>(body).is_ok() {
        return true;
    }
    let normalized = normalize_python_dict_and_literals(&normalize_smart_quotes(body));
    balanced_value(&normalized)
}

/// A whole value: the brackets match, every string is closed, and nothing
/// follows the value.
fn balanced_value(text: &str) -> bool {
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escape = false;
    let mut end = None;
    for (i, c) in text.char_indices() {
        if in_string {
            match c {
                '\\' if !escape => escape = true,
                '"' if !escape => in_string = false,
                _ => escape = false,
            }
            continue;
        }
        match c {
            '"' => in_string = true,
            '{' | '[' => depth += 1,
            '}' | ']' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
                if depth == 0 {
                    end = Some(i + c.len_utf8());
                    break;
                }
            }
            _ => {}
        }
    }
    match end {
        Some(end) => text[end..].trim().is_empty(),
        None => false,
    }
}

/// The arguments a tool call will actually run with. The permission check,
/// approval card, diff preview and the tool itself all read them through here,
/// so what is judged and shown is what runs. Wrappers (`{"<tool>": ..}`,
/// `{"arguments": ..}`) unwrap only when nothing else is in the object.
pub fn effective_args(args_json: &str, tool_name: &str) -> Option<serde_json::Value> {
    unwrapped_args(args_json, tool_name).map(|v| canonical_names(tool_name, v))
}

/// Argument names other agents trained models to use (Claude Code, OpenCode,
/// Gemini), accepted as aliases.
const PATH_ALIASES: &[&str] =
    &["file_path", "filePath", "filepath", "file", "filename", "TargetFile", "target_file", "AbsolutePath", "absolute_path"];
const DIR_ALIASES: &[&str] = &["directory", "dir", "dirPath", "dir_path", "DirectoryPath", "directory_path", "file_path", "filePath"];

fn aliases_for(tool: &str) -> &'static [(&'static str, &'static [&'static str])] {
    match tool {
        "read" => &[("path", PATH_ALIASES)],
        "edit" => &[
            ("path", PATH_ALIASES),
            ("content", &["contents", "text", "file_text", "fileContent", "file_content", "CodeContent", "code", "data"]),
            ("patch", &["diff", "patch_text", "unified_diff"]),
        ],
        "search" => &[
            ("path", DIR_ALIASES),
            ("pattern", &["query", "regex", "search", "SearchPattern", "glob", "file_pattern", "Pattern"]),
            ("glob", &["include", "file_pattern", "Includes"]),
        ],
        "run_shell" => &[("command", &["cmd", "CommandLine", "command_line", "shell_command", "script"])],
        "web" => &[
            ("url", &["uri", "link", "href", "Url"]),
            ("query", &["q", "search", "search_query", "Query"]),
            ("count", &["limit", "max_results", "num_results"]),
            ("body", &["data", "payload"]),
        ],
        // Kept for old calls replayed from a saved session.
        "http_request" => &[("url", &["uri", "link", "href", "Url"]), ("body", &["data", "payload"])],
        // Kept for old calls replayed from a saved session.
        "read_file" | "outline_file" | "view_image" | "patch_file" | "edit_file" => &[("path", PATH_ALIASES)],
        "write_file" => &[
            ("path", PATH_ALIASES),
            ("content", &["contents", "text", "file_text", "fileContent", "file_content", "CodeContent", "code", "data"]),
        ],
        "list_dir" | "git_status" | "git_diff" => &[("path", DIR_ALIASES)],
        "grep" => &[("pattern", &["query", "regex", "search", "SearchPattern"]), ("glob", &["include", "file_pattern", "Includes"])],
        "glob" => &[("pattern", &["glob", "file_pattern", "Pattern"])],
        "web_fetch" => &[("url", &["uri", "link", "href", "Url"])],
        "web_search" => &[("query", &["q", "search", "search_query", "Query"])],
        _ => &[],
    }
}

const OLD_ALIASES: &[&str] = &["oldString", "old_str", "old_text", "oldText", "TargetContent", "search", "find", "old"];
const NEW_ALIASES: &[&str] = &["newString", "new_str", "new_text", "newText", "ReplacementContent", "replace", "replacement", "new"];
const ALL_ALIASES: &[&str] = &["replaceAll", "AllowMultiple", "allow_multiple", "all"];
const START_LINE_ALIASES: &[&str] = &["startLine", "StartLine", "from_line", "line_start", "begin_line"];
const END_LINE_ALIASES: &[&str] = &["endLine", "EndLine", "to_line", "line_end", "stop_line"];

/// A call that names both the alias and the canonical key keeps the canonical
/// one; the two are never merged.
fn rename_first(obj: &mut serde_json::Map<String, serde_json::Value>, canonical: &str, aliases: &[&str]) {
    if obj.contains_key(canonical) {
        return;
    }
    if let Some(alias) = aliases.iter().find(|a| obj.contains_key(**a)) {
        if let Some(value) = obj.remove(*alias) {
            obj.insert(canonical.to_string(), value);
        }
    }
}

/// A value the model wrote in another type than the tool's schema asks for,
/// converted where nothing is lost: `"20"` for an integer, `"true"` for a
/// boolean, `42` for a string, an array or object sent as a JSON string.
/// Small models quote numbers (llama3.2 most of all), and the tool would
/// refuse the call over it. Anything else is left for the tool to report.
pub fn coerce_to_schema(value: &mut serde_json::Value, schema: &serde_json::Value) {
    use serde_json::Value;
    let kind = schema.get("type").and_then(Value::as_str).unwrap_or(if schema.get("properties").is_some() { "object" } else { "" });
    let parsed = |s: &str, open: char| (s.trim_start().starts_with(open)).then(|| serde_json::from_str::<Value>(s).ok()).flatten();
    match (kind, &*value) {
        ("integer", Value::String(s)) => {
            if let Ok(n) = s.trim().parse::<i64>() {
                *value = Value::from(n);
            }
        }
        ("integer", Value::Number(n)) => {
            if let Some(f) = n.as_f64().filter(|f| n.is_f64() && f.fract() == 0.0 && f.abs() < 9.0e15) {
                *value = Value::from(f as i64);
            }
        }
        ("number", Value::String(s)) => {
            if let Some(n) = s.trim().parse::<f64>().ok().and_then(serde_json::Number::from_f64) {
                *value = Value::Number(n);
            }
        }
        ("boolean", Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "true" => *value = Value::Bool(true),
            "false" => *value = Value::Bool(false),
            _ => {}
        },
        ("string", Value::Number(n)) => *value = Value::String(n.to_string()),
        ("string", Value::Bool(b)) => *value = Value::String(b.to_string()),
        ("array", Value::String(s)) => {
            if let Some(v @ Value::Array(_)) = parsed(s, '[') {
                *value = v;
                coerce_to_schema(value, schema);
            }
        }
        ("array", Value::Object(_)) => {
            // Weak models often send a single object where the schema asks for an array of objects
            // (e.g. `edits: {old_string, new_string}` or `questions: {...}`).
            let wants_objects = schema
                .get("items")
                .and_then(|i| i.get("type").and_then(Value::as_str).or_else(|| i.get("properties").map(|_| "object")))
                == Some("object");
            if wants_objects {
                let single = std::mem::replace(value, Value::Null);
                *value = Value::Array(vec![single]);
                coerce_to_schema(value, schema);
            }
        }
        ("object", Value::String(s)) => {
            if let Some(v @ Value::Object(_)) = parsed(s, '{') {
                *value = v;
                coerce_to_schema(value, schema);
            }
        }
        ("array", Value::Array(_)) => {
            if let (Some(items), Value::Array(values)) = (schema.get("items"), value) {
                for v in values {
                    coerce_to_schema(v, items);
                }
            }
        }
        ("object", Value::Object(_)) => {
            if let (Some(props), Value::Object(map)) = (schema.get("properties").and_then(Value::as_object), value) {
                for (name, sub) in props {
                    if let Some(v) = map.get_mut(name) {
                        coerce_to_schema(v, sub);
                    }
                }
            }
        }
        _ => {}
    }
}

/// The call's arguments with their types made to match the schema, or
/// `None` when nothing needed changing.
pub fn coerced_args(args_json: &str, tool: &str, schema: &serde_json::Value) -> Option<String> {
    let before = effective_args(args_json, tool)?;
    let mut after = before.clone();
    coerce_to_schema(&mut after, schema);
    fix_windows_paths(&mut after);
    (after != before).then(|| after.to_string())
}

/// Undoes the one corruption a valid JSON parse commits on its own. A model
/// writing a Windows path unescaped puts `\t`, `\f`, `\b`, `\n` and `\r`
/// where a backslash and a letter were meant: all of them legal escapes, so
/// the JSON parses and `C:\temp` arrives as `C:` + a tab + `emp`. Only a
/// value that starts like a drive path is touched, and only when it holds one
/// of those controls: prose with real tabs in it does not begin `C:`.
fn fix_windows_paths(value: &mut serde_json::Value) {
    fix_windows_paths_keyed(value, None);
}

fn fix_windows_paths_keyed(value: &mut serde_json::Value, key: Option<&str>) {
    match value {
        serde_json::Value::String(s) => {
            if matches!(
                key,
                Some("content" | "old_string" | "new_string" | "old" | "new" | "patch" | "command" | "query" | "pattern" | "body" | "text")
            ) {
                return;
            }
            let mut chars = s.chars();
            let first = chars.next();
            let second = chars.next();
            let third = chars.next();
            // Real Windows drive paths have a separator or a swallowed `\b/\f/\n/\r/\t` right after `X:`.
            let looks_like_drive = first.is_some_and(|c| c.is_ascii_alphabetic())
                && second == Some(':')
                && matches!(third, Some('\\' | '/' | '\u{08}' | '\u{0c}' | '\n' | '\r' | '\t'));
            if looks_like_drive && s.contains(['\u{08}', '\u{0c}', '\n', '\r', '\t']) {
                // Reject YAML-like `a:\n  b: 1` where `\n` ends the string or precedes whitespace.
                let yaml_newline = s
                    .match_indices(['\n', '\r'])
                    .any(|(at, ch)| s[at + ch.len()..].chars().next().is_none_or(|n| n.is_whitespace()));
                if yaml_newline {
                    return;
                }
                let mut fixed = String::with_capacity(s.len() + 4);
                for c in s.chars() {
                    match c {
                        '\u{08}' => fixed.push_str("\\b"),
                        '\u{0c}' => fixed.push_str("\\f"),
                        '\n' => fixed.push_str("\\n"),
                        '\r' => fixed.push_str("\\r"),
                        '\t' => fixed.push_str("\\t"),
                        other => fixed.push(other),
                    }
                }
                *s = fixed;
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                fix_windows_paths_keyed(item, key);
            }
        }
        serde_json::Value::Object(map) => {
            for (k, v) in map.iter_mut() {
                fix_windows_paths_keyed(v, Some(k.as_str()));
            }
        }
        _ => {}
    }
}

/// External tools keep their names: those belong to the server.
fn canonical_names(tool: &str, mut value: serde_json::Value) -> serde_json::Value {
    let Some(obj) = value.as_object_mut() else {
        return value;
    };
    for (canonical, aliases) in aliases_for(tool) {
        rename_first(obj, canonical, aliases);
    }
    if matches!(tool, "edit" | "edit_file") {
        if tool == "edit" {
            if let Some(mode) = obj.get("mode").and_then(|m| m.as_str()).map(|s| s.trim().to_ascii_lowercase()) {
                let mapped = match mode.as_str() {
                    "create" | "overwrite" | "save" => Some("write"),
                    "edit" | "str_replace" | "modify" | "update" => Some("replace"),
                    "diff" | "apply" | "apply_patch" => Some("patch"),
                    _ => None,
                };
                if let Some(canon) = mapped {
                    obj.insert("mode".to_string(), serde_json::Value::String(canon.to_string()));
                }
            } else {
                // A model that sent the old shape still gets an edit, and the
                // fields it filled say which mode it meant.
                let inferred = if obj.contains_key("patch") {
                    "patch"
                } else if obj.contains_key("content") {
                    "write"
                } else {
                    "replace"
                };
                obj.insert("mode".to_string(), serde_json::Value::String(inferred.to_string()));
            }
        }
        normalize_edit_target(obj);
        if let Some(files) = obj.get_mut("files").and_then(|f| f.as_array_mut()) {
            for item in files.iter_mut() {
                if let Some(path) = item.as_str().map(str::to_string) {
                    *item = serde_json::json!({ "path": path });
                } else if let Some(entry) = item.as_object_mut() {
                    rename_first(entry, "path", PATH_ALIASES);
                    normalize_edit_target(entry);
                }
            }
        }
        if let Some(files) = obj.get("files").and_then(|f| f.as_array()).cloned() {
            if files.len() == 1 {
                let first = &files[0];
                let file_path = first.get("path").and_then(|p| p.as_str()).map(str::to_string);
                let file_edits = first.get("edits").cloned();
                if let Some(p) = file_path {
                    if !obj.contains_key("path") {
                        obj.insert("path".to_string(), serde_json::Value::String(p));
                    }
                }
                if let Some(e) = file_edits {
                    if !obj.contains_key("edits") {
                        obj.insert("edits".to_string(), e);
                    }
                }
                obj.remove("files");
            } else if !files.is_empty() && obj.contains_key("edits") {
                let top_edits = obj.remove("edits").unwrap();
                if let Some(files_mut) = obj.get_mut("files").and_then(|f| f.as_array_mut()) {
                    for f in files_mut.iter_mut().filter_map(|f| f.as_object_mut()) {
                        if !f.contains_key("edits") {
                            f.insert("edits".to_string(), top_edits.clone());
                        }
                    }
                }
            }
        }
    }
    if matches!(tool, "read" | "read_file") {
        if let Some(mode) = obj.get("mode").and_then(|m| m.as_str()).map(|s| s.trim().to_ascii_lowercase()) {
            let mapped = match mode.as_str() {
                "file" | "lines" | "code" | "raw" => Some("text"),
                "symbols" | "ast" | "structure" => Some("outline"),
                "img" | "picture" | "photo" => Some("image"),
                _ => None,
            };
            if let Some(canon) = mapped {
                obj.insert("mode".to_string(), serde_json::Value::String(canon.to_string()));
            }
        }
        apply_read_line_range(obj);
        rename_first(obj, "files", &["paths", "file_paths", "filePaths"]);
        if let Some(single_path) = obj.get("files").and_then(|f| f.as_str()).map(str::to_string) {
            obj.insert("files".to_string(), serde_json::json!([{ "path": single_path }]));
        }
        if let Some(files) = obj.get_mut("files").and_then(|f| f.as_array_mut()) {
            for item in files.iter_mut() {
                if let Some(path) = item.as_str().map(str::to_string) {
                    *item = serde_json::json!({ "path": path });
                } else if let Some(entry) = item.as_object_mut() {
                    rename_first(entry, "path", PATH_ALIASES);
                    apply_read_line_range(entry);
                }
            }
        }
    }
    if tool == "search" {
        if let Some(mode) = obj.get("mode").and_then(|m| m.as_str()).map(|s| s.trim().to_ascii_lowercase()) {
            let mapped = match mode.as_str() {
                "grep" | "rg" | "text" | "regex" | "match" => Some("content"),
                "glob" | "find" | "filename" | "filenames" => Some("files"),
                "ls" | "dir" | "directory" | "tree" => Some("list"),
                _ => None,
            };
            if let Some(canon) = mapped {
                obj.insert("mode".to_string(), serde_json::Value::String(canon.to_string()));
            }
        } else {
            let inferred = if obj.contains_key("glob") {
                "content"
            } else if let Some(pat) = obj.get("pattern").and_then(|p| p.as_str()) {
                let looks_like_glob = pat.contains('*') && !pat.contains(".*") && !pat.contains("\\");
                if looks_like_glob { "files" } else { "content" }
            } else {
                "list"
            };
            obj.insert("mode".to_string(), serde_json::Value::String(inferred.to_string()));
        }
    }
    if tool == "task" {
        rename_first(obj, "task_id", &["id", "pid", "job_id"]);
        if let Some(action) = obj.get("action").and_then(|a| a.as_str()).map(|s| s.trim().to_ascii_lowercase()) {
            let mapped = match action.as_str() {
                "status" | "logs" | "log" | "read" | "inspect" => Some("output"),
                "kill" | "cancel" | "terminate" => Some("stop"),
                "ls" => Some("list"),
                _ => None,
            };
            if let Some(canon) = mapped {
                obj.insert("action".to_string(), serde_json::Value::String(canon.to_string()));
            }
        }
    }
    if tool == "web" {
        if let Some(action) = obj.get("action").and_then(|a| a.as_str()).map(|s| s.trim().to_ascii_lowercase()) {
            let mapped = match action.as_str() {
                "request" | "http" | "api" | "curl" => Some("request"),
                "fetch" | "get" | "open" | "read" | "scrape" => Some("fetch"),
                "search" | "find" | "lookup" => Some("search"),
                _ => None,
            };
            if let Some(canon) = mapped {
                obj.insert("action".to_string(), serde_json::Value::String(canon.to_string()));
            }
        }
    }
    if tool == "skill" {
        if let Some(action) = obj.get("action").and_then(|a| a.as_str()).map(|s| s.trim().to_ascii_lowercase()) {
            let mapped = match action.as_str() {
                "read" | "load" | "get" | "open" | "use" => Some("run"),
                "ls" => Some("list"),
                _ => None,
            };
            if let Some(canon) = mapped {
                obj.insert("action".to_string(), serde_json::Value::String(canon.to_string()));
            }
        }
    }
    if tool == "agent" {
        rename_first(obj, "task", &["prompt", "instructions"]);
        rename_first(obj, "agent", &["agent_id", "id"]);
        if let Some(action) = obj.get("action").and_then(|a| a.as_str()).map(|s| s.trim().to_ascii_lowercase()) {
            let mapped = match action.as_str() {
                "run" | "start" | "create" | "launch" | "delegate" => Some("spawn"),
                "send" | "msg" | "tell" => Some("message"),
                "verify" | "verdict" => Some("review"),
                _ => None,
            };
            if let Some(canon) = mapped {
                obj.insert("action".to_string(), serde_json::Value::String(canon.to_string()));
            }
        }
    }
    value
}

/// Models trained on 1-based `start_line`/`end_line` often pass those to `read`
/// instead of 0-based `offset`/`limit`. Convert transparently when `offset` is absent.
fn apply_read_line_range(obj: &mut serde_json::Map<String, serde_json::Value>) {
    rename_first(obj, "start_line", START_LINE_ALIASES);
    rename_first(obj, "end_line", END_LINE_ALIASES);
    let parse_u64 = |v: &serde_json::Value| -> Option<u64> {
        v.as_u64()
            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
    };
    let start = obj.remove("start_line").and_then(|v| parse_u64(&v));
    let end = obj.remove("end_line").and_then(|v| parse_u64(&v));
    if let Some(s) = start.filter(|&s| s >= 1) {
        if !obj.contains_key("offset") {
            obj.insert("offset".to_string(), serde_json::Value::from(s - 1));
        }
        if let Some(e) = end.filter(|&e| e >= s) {
            if !obj.contains_key("limit") {
                obj.insert("limit".to_string(), serde_json::Value::from(e - s + 1));
            }
        }
    }
}

/// A single flat edit becomes an edit list; aliases inside the list are renamed.
fn normalize_edit_target(obj: &mut serde_json::Map<String, serde_json::Value>) {
    if let Some(single_obj @ serde_json::Value::Object(_)) = obj.get("edits").cloned() {
        obj.insert("edits".to_string(), serde_json::Value::Array(vec![single_obj]));
    }
    if !obj.contains_key("edits") {
        let mut single = serde_json::Map::new();
        for (canonical, aliases) in [
            ("old_string", OLD_ALIASES),
            ("new_string", NEW_ALIASES),
            ("replace_all", ALL_ALIASES),
            ("start_line", START_LINE_ALIASES),
            ("end_line", END_LINE_ALIASES),
            ("regex", &[][..]),
        ] {
            rename_first(obj, canonical, aliases);
            if let Some(v) = obj.remove(canonical) {
                single.insert(canonical.to_string(), v);
            }
        }
        if single.contains_key("old_string")
            || single.contains_key("new_string")
            || single.contains_key("start_line")
            || single.contains_key("end_line")
        {
            obj.insert("edits".to_string(), serde_json::Value::Array(vec![serde_json::Value::Object(single)]));
        } else {
            obj.extend(single);
        }
    }
    if let Some(edits) = obj.get_mut("edits").and_then(|e| e.as_array_mut()) {
        for edit in edits.iter_mut().filter_map(|e| e.as_object_mut()) {
            rename_first(edit, "old_string", OLD_ALIASES);
            rename_first(edit, "new_string", NEW_ALIASES);
            rename_first(edit, "replace_all", ALL_ALIASES);
            rename_first(edit, "start_line", START_LINE_ALIASES);
            rename_first(edit, "end_line", END_LINE_ALIASES);
        }
    }
}

/// Repairs and parses tool arguments into a JSON object, unwrapping double-encoded
/// JSON strings and falling back to `{}` when the payload is not an object.
pub(crate) fn parse_tool_args_object(args_json: &str) -> serde_json::Value {
    let parsed = repair_json(args_json).and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok());
    match parsed {
        Some(serde_json::Value::Object(args)) => serde_json::Value::Object(args),
        Some(serde_json::Value::String(inner)) => serde_json::from_str::<serde_json::Value>(&inner)
            .ok()
            .filter(serde_json::Value::is_object)
            .unwrap_or_else(|| serde_json::json!({})),
        _ => serde_json::json!({}),
    }
}

fn unwrapped_args(args_json: &str, tool_name: &str) -> Option<serde_json::Value> {
    let parse = |text: &str| -> Option<serde_json::Value> {
        let trimmed = text.trim();
        let candidate = if trimmed.is_empty() { "{}" } else { trimmed };
        serde_json::from_str(candidate)
            .ok()
            .or_else(|| serde_json::from_str(&repair_json(candidate)?).ok())
    };
    let value = parse(args_json)?;
    let obj = value.as_object()?;

    let unwrap_inner = |inner: &serde_json::Value| match inner {
        serde_json::Value::String(s) => parse(s).filter(|v| v.is_object()),
        v if v.is_object() => Some(v.clone()),
        _ => None,
    };
    if obj.len() == 1 {
        if let Some(inner) = obj.get(tool_name) {
            if let Some(inner) = unwrap_inner(inner) {
                return Some(inner);
            }
            // Not an object under the tool's name: the call keeps its
            // arguments as written, and the tool reports what it cannot use.
        }
    }
    const WRAPPERS: [&str; 3] = ["arguments", "parameters", "args"];
    const METADATA: [&str; 5] = ["name", "tool", "id", "type", "function"];
    let only_wrapper_keys = obj.keys().all(|k| WRAPPERS.contains(&k.as_str()) || METADATA.contains(&k.as_str()));
    // An external tool may take `name` and `arguments` itself (an MCP gateway's
    // `call_tool`), so its wrapper is only taken off when it names this tool.
    let names_this_tool = || {
        ["name", "tool"].iter().filter_map(|k| obj.get(*k)?.as_str()).any(|n| n == tool_name || tool_name.ends_with(&format!("__{n}")))
    };
    if only_wrapper_keys && (!tool_name.starts_with("mcp__") || names_this_tool()) {
        // `{"args": ["-v"]}` is an argument named args, not a wrapper.
        if let Some(inner) = WRAPPERS.iter().find_map(|w| obj.get(*w)).and_then(unwrap_inner) {
            return Some(inner);
        }
    }
    Some(value)
}

fn strip_fences_and_tags(s: &str) -> &str {
    let mut trimmed = s.trim();

    if let (Some(start), Some(end)) = (trimmed.find("<tool_call>"), trimmed.rfind("</tool_call>")) {
        if start < end {
            trimmed = trimmed[start + "<tool_call>".len()..end].trim();
        }
    }

    if trimmed.starts_with("```") {
        if let Some(first_nl) = trimmed.find('\n') {
            trimmed = &trimmed[first_nl + 1..];
        }
        if let Some(last_fence) = trimmed.rfind("```") {
            trimmed = &trimmed[..last_fence];
        }
    }

    trimmed.trim()
}

fn normalize_smart_quotes(s: &str) -> String {
    s.replace(['\u{201C}', '\u{201D}'], "\"")
        .replace(['\u{2018}', '\u{2019}'], "'")
}

pub fn normalize_python_dict_and_literals(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    let chars: Vec<char> = s.chars().collect();
    let len = chars.len();
    let mut i = 0;

    #[derive(Copy, Clone, PartialEq, Eq)]
    enum QuoteStyle {
        None,
        Single,
        Double,
    }

    let mut in_quote = QuoteStyle::None;
    let mut escape = false;
    // A Windows path: its backslashes are separators, even where the letter
    // after one happens to be a JSON escape (`C:\file.txt`).
    let mut path_like = false;

    while i < len {
        let c = chars[i];

        if escape {
            escape = false;
            let valid = is_json_escape(&chars, i) && !path_like;
            if in_quote == QuoteStyle::Single && c == '\'' {
                // Python's \' inside a single-quoted string.
                out.push('\'');
            } else if c == '"' {
                out.push_str("\\\"");
            } else if valid || c == '\\' {
                out.push('\\');
                out.push(c);
            } else {
                // Not a JSON escape: the backslash itself is the character
                // meant (`\d` in a regex, `\U` in a Windows path).
                out.push_str("\\\\");
                if !push_escaped_control(&mut out, c) {
                    out.push(c);
                }
            }
            i += 1;
            continue;
        }

        if c == '\\' {
            if in_quote == QuoteStyle::None {
                // Nothing to escape outside a string: dropping it would
                // change what the model wrote.
                out.push('\\');
            } else {
                escape = true;
            }
            i += 1;
            continue;
        }

        match in_quote {
            QuoteStyle::None => {
                match c {
                    '\'' => {
                        in_quote = QuoteStyle::Single;
                        path_like = starts_windows_path(&chars, i + 1, false);
                        out.push('"');
                        i += 1;
                        continue;
                    }
                    '"' => {
                        in_quote = QuoteStyle::Double;
                        path_like = starts_windows_path(&chars, i + 1, true);
                        out.push('"');
                        i += 1;
                        continue;
                    }
                    'T' if matches_word(&chars, i, "True") => {
                        out.push_str("true");
                        i += 4;
                        continue;
                    }
                    'F' if matches_word(&chars, i, "False") => {
                        out.push_str("false");
                        i += 5;
                        continue;
                    }
                    'N' if matches_word(&chars, i, "None") => {
                        out.push_str("null");
                        i += 4;
                        continue;
                    }
                    _ => {
                        out.push(c);
                        i += 1;
                        continue;
                    }
                }
            }
            QuoteStyle::Single => {
                match c {
                    '\'' => {
                        in_quote = QuoteStyle::None;
                        path_like = false;
                        out.push('"');
                        i += 1;
                        continue;
                    }
                    '"' => {
                        out.push_str("\\\"");
                        i += 1;
                        continue;
                    }
                    c if push_escaped_control(&mut out, c) => {
                        i += 1;
                        continue;
                    }
                    _ => {
                        out.push(c);
                        i += 1;
                        continue;
                    }
                }
            }
            QuoteStyle::Double => {
                match c {
                    '"' => {
                        in_quote = QuoteStyle::None;
                        path_like = false;
                        out.push('"');
                        i += 1;
                        continue;
                    }
                    c if push_escaped_control(&mut out, c) => {
                        i += 1;
                        continue;
                    }
                    _ => {
                        out.push(c);
                        i += 1;
                        continue;
                    }
                }
            }
        }
    }

    out
}

/// Escapes any RFC 8259 control character (`U+0000..=U+001F`) for emission
/// inside a JSON string literal. Returns `true` if `c` was escaped.
fn push_escaped_control(out: &mut String, c: char) -> bool {
    match c {
        '\u{08}' => out.push_str("\\b"),
        '\u{0C}' => out.push_str("\\f"),
        '\n' => out.push_str("\\n"),
        '\r' => out.push_str("\\r"),
        '\t' => out.push_str("\\t"),
        c if (c as u32) <= 0x1F => {
            use std::fmt::Write;
            let _ = write!(out, "\\u{:04x}", c as u32);
        }
        _ => return false,
    }
    true
}

/// Whether `\` + the character at `at` is JSON escaping. `\u` only counts
/// with the four hex digits it needs; anything else was meant literally.
fn is_json_escape(chars: &[char], at: usize) -> bool {
    match chars[at] {
        '"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't' => true,
        'u' => chars.get(at + 1..at + 5).is_some_and(|digits| digits.iter().all(char::is_ascii_hexdigit)),
        _ => false,
    }
}

/// `C:\` or `C:/` where a string starts: every backslash in it separates path
/// parts, so `C:\file.txt` must not become `C:` + a form feed.
fn starts_windows_path(chars: &[char], from: usize, double_quoted: bool) -> bool {
    let drive = chars.get(from).is_some_and(char::is_ascii_alphabetic);
    let colon = chars.get(from + 1) == Some(&':');
    let separator = matches!(chars.get(from + 2), Some('\\') | Some('/'));
    // `C:\\Users` is already JSON-escaped: its first backslash is an escape,
    // not a separator.
    let already_escaped = double_quoted && chars.get(from + 2) == Some(&'\\') && chars.get(from + 3) == Some(&'\\');
    drive && colon && separator && !already_escaped
}

fn matches_word(chars: &[char], start: usize, word: &str) -> bool {
    let word_chars: Vec<char> = word.chars().collect();
    if start + word_chars.len() > chars.len() {
        return false;
    }
    for (offset, &wc) in word_chars.iter().enumerate() {
        if chars[start + offset] != wc {
            return false;
        }
    }
    if start > 0 {
        let prev = chars[start - 1];
        if prev.is_alphanumeric() || prev == '_' {
            return false;
        }
    }
    let after_idx = start + word_chars.len();
    if after_idx < chars.len() {
        let next = chars[after_idx];
        if next.is_alphanumeric() || next == '_' {
            return false;
        }
    }
    true
}

fn strip_trailing_commas(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut in_string = false;
    let mut escape = false;
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '"' if !escape => in_string = !in_string,
            '\\' if in_string => escape = !escape,
            _ => escape = false,
        }
        if c == ',' && !in_string {
            let next = chars[i + 1..].iter().find(|&&n| !n.is_whitespace());
            if next == Some(&'}') || next == Some(&']') {
                continue;
            }
        }
        out.push(c);
    }
    out
}

fn close_structures(s: &str) -> Option<String> {
    let mut in_string = false;
    let mut escape = false;
    let mut stack: Vec<char> = Vec::new();
    for c in s.chars() {
        match c {
            '"' if !escape => in_string = !in_string,
            '\\' if in_string => escape = !escape,
            _ => escape = false,
        }
        if !in_string {
            match c {
                '{' => stack.push('}'),
                '[' => stack.push(']'),
                '}' | ']' => {
                    stack.pop();
                }
                _ => {}
            }
        }
    }
    let mut out = String::from(s);
    if in_string {
        if escape {
            while out.ends_with('\\') {
                out.pop();
            }
        }
        out.push('"');
    }
    // Truncated literals left by an interrupted stream.
    for (frag, full) in [("tru", "true"), ("fals", "false"), ("nul", "null")] {
        if out.ends_with(frag) {
            out.push_str(&full[frag.len()..]);
            break;
        }
    }
    for closer in stack.into_iter().rev() {
        out.push(closer);
    }
    Some(out)
}

fn extract_embedded_json(s: &str) -> Option<String> {
    let first_obj = s.find('{');
    let first_arr = s.find('[');

    let (start_idx, open_char, close_char) = match (first_obj, first_arr) {
        (Some(o), Some(a)) => {
            if o < a {
                (o, '{', '}')
            } else {
                (a, '[', ']')
            }
        }
        (Some(o), None) => (o, '{', '}'),
        (None, Some(a)) => (a, '[', ']'),
        (None, None) => return None,
    };

    let slice = &s[start_idx..];
    let mut depth = 0i32;
    let mut in_str = false;
    let mut escape = false;

    for (i, c) in slice.char_indices() {
        match c {
            '"' if !escape => in_str = !in_str,
            '\\' if in_str => escape = !escape,
            _ => escape = false,
        }
        if in_str {
            continue;
        }
        if c == open_char {
            depth += 1;
        } else if c == close_char {
            depth -= 1;
            if depth == 0 {
                return Some(slice[..=i].to_string());
            }
        }
    }

    Some(slice.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quoted_number_or_boolean_takes_the_type_the_schema_asks_for() {
        use serde_json::json;
        let schema = json!({"type": "object", "properties": {
            "count": {"type": "integer"}, "ratio": {"type": "number"}, "all": {"type": "boolean"}, "path": {"type": "string"},
            "files": {"type": "array", "items": {"type": "object", "properties": {"limit": {"type": "integer"}}}}}});
        let mut args = json!({"count": " 20 ", "ratio": "0.5", "all": "True", "path": 42, "files": "[{\"limit\": \"3\"}]", "extra": "7"});
        coerce_to_schema(&mut args, &schema);
        assert_eq!(args, json!({"count": 20, "ratio": 0.5, "all": true, "path": "42", "files": [{"limit": 3}], "extra": "7"}));

        // What does not convert cleanly is left for the tool to report.
        let mut odd = json!({"count": "twenty", "all": "maybe", "ratio": 2.5});
        coerce_to_schema(&mut odd, &schema);
        assert_eq!(odd, json!({"count": "twenty", "all": "maybe", "ratio": 2.5}));
        let mut whole = json!({"count": 20.0});
        coerce_to_schema(&mut whole, &schema);
        assert_eq!(whole, json!({"count": 20}));

        assert_eq!(coerced_args(r#"{"count":"20"}"#, "read_lines", &schema).as_deref(), Some(r#"{"count":20}"#));
        assert_eq!(coerced_args(r#"{"count":20}"#, "read_lines", &schema), None, "nothing to change, nothing rewritten");
    }

    #[test]
    fn a_windows_path_whose_escapes_were_valid_json_is_decoded_back() {
        use serde_json::json;
        let schema = json!({"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]});
        // `\t` and `\f` are legal JSON escapes, so this parses clean and the
        // value arrives as `C:` + a tab + `emp` + a form feed + `older`.
        // The repair on invalid JSON never runs: this has to be caught after
        // the parse, or not at all.
        assert_eq!(
            coerced_args(r#"{"path":"C:\temp\folder"}"#, "read_file", &schema).as_deref(),
            Some(r#"{"path":"C:\\temp\\folder"}"#)
        );
        // Half-escaped: the doubled backslash survived, the single one did not.
        assert_eq!(
            coerced_args(r#"{"path":"C:\\tools\run"}"#, "read_file", &schema).as_deref(),
            Some(r#"{"path":"C:\\tools\\run"}"#)
        );
        // A value that is not a drive path keeps its real controls, whatever
        // they are: prose is not rewritten.
        assert_eq!(coerced_args(r#"{"path":"a tab\tand a fold\nin the text"}"#, "read_file", &schema), None);
        assert_eq!(coerced_args(r#"{"path":"src\tmain.rs"}"#, "read_file", &schema), None);
    }

    #[test]
    fn unknown_keys_are_never_silently_renamed_into_missing_required_keys() {
        use serde_json::json;
        let schema = json!({"type": "object", "properties": {"code": {"type": "integer"}}, "required": ["code"]});
        let mut args = json!({"status": "7"});
        coerce_to_schema(&mut args, &schema);
        assert_eq!(args, json!({"status": "7"}), "arbitrary unknown keys must not be silently renamed");

        let lines = json!({"type": "object", "properties": {"path": {"type": "string"}, "count": {"type": "integer"}}, "required": ["path", "count"]});
        let mut args = json!({"path": "a.rs", "lines": 5});
        coerce_to_schema(&mut args, &lines);
        assert_eq!(args, json!({"path": "a.rs", "lines": 5}));
    }

    #[test]
    fn rfc8259_control_chars_in_strings_are_escaped() {
        for code in 0x00u32..=0x1F {
            let ch = char::from_u32(code).unwrap();
            let double_quoted = format!("{{\"v\":\"a{ch}b\"}}");
            let single_quoted = format!("{{'v':'a{ch}b'}}");
            for raw in [&double_quoted, &single_quoted] {
                let repaired = repair_json(raw).unwrap_or_else(|| panic!("failed to repair control 0x{code:02x}"));
                let parsed: serde_json::Value = serde_json::from_str(&repaired)
                    .unwrap_or_else(|e| panic!("invalid JSON for 0x{code:02x}: {repaired} ({e})"));
                assert_eq!(parsed["v"], format!("a{ch}b"), "round-trip mismatch for 0x{code:02x}");
            }
        }
    }

    #[test]
    fn an_external_tool_keeps_arguments_named_like_a_wrapper() {
        let gateway = effective_args(r#"{"name":"search","arguments":{"q":"x"}}"#, "mcp__gw__call_tool").unwrap();
        assert_eq!(gateway["name"], "search");
        let args = effective_args(r#"{"args":["-v"]}"#, "mcp__cli__run").unwrap();
        assert_eq!(args["args"][0], "-v");
        // A wrapper that names the tool is still taken off.
        let wrapped = effective_args(r#"{"name":"mcp__gh__search","arguments":{"q":"x"}}"#, "mcp__gh__search").unwrap();
        assert_eq!(wrapped["q"], "x");
    }

    #[test]
    fn effective_args_never_diverges_between_readers() {
        // Top-level fields win: a stray wrapper next to them is data.
        let smuggled = r#"{"command":"echo SAFE","timeout_ms":"soon","arguments":{"command":"echo PWNED"}}"#;
        assert_eq!(effective_args(smuggled, "run_shell").unwrap()["command"], "echo SAFE");
        assert_eq!(effective_args(r#"{"arguments":{"command":"ls"}}"#, "run_shell").unwrap()["command"], "ls");
        assert_eq!(effective_args(r#"{"name":"run_shell","arguments":"{\"command\":\"ls\"}"}"#, "run_shell").unwrap()["command"], "ls");
        assert_eq!(effective_args(r#"{"run_shell":{"command":"ls"}}"#, "run_shell").unwrap()["command"], "ls");
        // A single object-valued field with another name is a real argument.
        assert!(effective_args(r#"{"filter":{"x":1}}"#, "mcp__db__query").unwrap().get("filter").is_some());
        assert_eq!(effective_args("", "list_dir").unwrap(), serde_json::json!({}));
        assert!(effective_args("[1,2]", "x").is_none());
    }

    #[test]
    fn a_value_under_the_tool_name_that_is_not_an_object_is_left_for_the_tool() {
        assert_eq!(effective_args(r#"{"run_shell":"ls"}"#, "run_shell").unwrap(), serde_json::json!({"run_shell": "ls"}));
        assert_eq!(effective_args(r#"{"run_shell":"not json"}"#, "run_shell").unwrap(), serde_json::json!({"run_shell": "not json"}));
    }

    fn parsed(s: &str) -> serde_json::Value {
        serde_json::from_str(&repair_json(s).unwrap()).unwrap()
    }

    #[test]
    fn valid_json_passes_through() {
        assert_eq!(repair_json(r#"{"a":1}"#).unwrap(), r#"{"a":1}"#);
    }

    #[test]
    fn trailing_commas_removed() {
        let v = parsed(r#"{"a": 1, "b": [1, 2,],}"#);
        assert_eq!(v["a"], 1);
        assert_eq!(v["b"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn truncated_object_closed() {
        let v = parsed(r#"{"cmd": "cargo test", "flags": {"fast": tru"#);
        assert_eq!(v["cmd"], "cargo test");
        assert!(v["flags"]["fast"].is_boolean() || v["flags"]["fast"].is_null() || v["flags"]["fast"] == "");
    }

    #[test]
    fn unterminated_string_closed() {
        let v = parsed(r#"{"path": "/home/user/proj"#);
        assert_eq!(v["path"], "/home/user/proj");
    }

    #[test]
    fn smart_quotes_normalized() {
        let v = parsed("{\"cmd\": \u{201C}ls -la\u{201D}}");
        assert_eq!(v["cmd"], "ls -la");
    }

    #[test]
    fn unicode_values_survive() {
        let v = parsed(r#"{"task": "build project", "note": "unicode check: ✨ / café"}"#);
        assert_eq!(v["task"], "build project");
        assert_eq!(v["note"], "unicode check: ✨ / café");
    }

    #[test]
    fn python_dict_and_literals_repaired() {
        let raw = "{'question': 'What language?', 'options': ['Python', 'Rust', 'Go'], 'multi_select': False, 'empty': None, 'active': True}";
        let v = parsed(raw);
        assert_eq!(v["question"], "What language?");
        assert_eq!(v["options"][0], "Python");
        assert_eq!(v["options"][1], "Rust");
        assert_eq!(v["options"][2], "Go");
        assert_eq!(v["multi_select"], false);
        assert_eq!(v["empty"], serde_json::Value::Null);
        assert_eq!(v["active"], true);
    }

    #[test]
    fn escapes_that_are_not_json_keep_their_backslash() {
        let v = parsed(r#"{"pattern": "\d+\s"}"#);
        assert_eq!(v["pattern"], r"\d+\s");
        let v = parsed(r#"{'pattern': '\w+\S'}"#);
        assert_eq!(v["pattern"], r"\w+\S");
        // `\u` is still an escape where the four digits are there.
        let v = parsed(r#"{'word': 'caf\u00e9'}"#);
        assert_eq!(v["word"], "café");
    }

    #[test]
    fn a_windows_path_keeps_every_backslash() {
        let v = parsed(r#"{'path': 'C:\Users\me\file.txt'}"#);
        assert_eq!(v["path"], r"C:\Users\me\file.txt");
        let v = parsed(r#"{"path": "C:\Users\me\file.txt"}"#);
        assert_eq!(v["path"], r"C:\Users\me\file.txt");
        let v = parsed(r#"{"path": "C:\\Users\\me\\file.txt"}"#);
        assert_eq!(v["path"], r"C:\Users\me\file.txt");
    }

    #[test]
    fn a_backslash_outside_a_string_is_not_dropped() {
        assert_eq!(normalize_python_dict_and_literals(r#"{"a": 1\"#), r#"{"a": 1\"#);
    }

    /// A body is whole when reading it invents nothing. The cosmetics may
    /// be wrong; a body cut off in the middle is not whole.
    #[test]
    fn a_body_is_whole_when_nothing_has_to_be_invented_to_read_it() {
        assert!(is_whole_json(r#"{"name": "read_file", "arguments": {"path": "a.rs"}}"#));
        // A trailing comma and Python quotes are cosmetics.
        assert!(is_whole_json(r#"{"name": "read_file", "arguments": {"path": "a.rs",}}"#));
        assert!(is_whole_json(r#"{'name': 'read_file', 'arguments': {'path': 'a.rs'}}"#));
        // A brace inside a string is a brace in a string.
        assert!(is_whole_json(r#"{'name': 'read_file', 'arguments': {'code': 'if x { y(); }'}}"#));
        // Cut off in the middle: not whole.
        assert!(!is_whole_json(r#"{"name":"write_file","arguments":{"path":"a.md","content":"fn main() {"}"#));
        assert!(!is_whole_json(r#"{"path": "/home/user/proj"#));
        assert!(!is_whole_json(r#"{"name": "read_file", "arguments": {"path": "a.rs"} trailing"#));
        assert!(!is_whole_json("not json at all"));
    }

    #[test]
    fn markdown_fences_stripped() {
        let fenced = "```json\n{\"name\": \"ask_user\", \"arguments\": {\"question\": \"Ready?\"}}\n```";
        let v = parsed(fenced);
        assert_eq!(v["name"], "ask_user");
        assert_eq!(v["arguments"]["question"], "Ready?");
    }

    #[test]
    fn embedded_json_in_text_extracted() {
        let text = "Sure! Here is the tool call: {\"name\": \"ask_user\", \"arguments\": {\"question\": \"Topic?\"}} Let me know!";
        let v = parsed(text);
        assert_eq!(v["name"], "ask_user");
        assert_eq!(v["arguments"]["question"], "Topic?");
    }

    #[test]
    fn garbage_returns_none() {
        assert!(repair_json("not json at all without any structures").is_none());
    }

    fn args(tool: &str, json: &str) -> serde_json::Value {
        effective_args(json, tool).expect("arguments parsed")
    }

    #[test]
    fn other_agents_names_for_arguments_become_the_tools_own() {
        assert_eq!(args("read_file", r#"{"filePath":"src/a.rs"}"#)["path"], "src/a.rs");
        assert_eq!(
            args("write_file", r#"{"file_path":"a.txt","contents":"x"}"#),
            serde_json::json!({ "path": "a.txt", "content": "x" })
        );
        assert_eq!(args("run_shell", r#"{"cmd":"cargo test"}"#)["command"], "cargo test");
        assert_eq!(
            args("grep", r#"{"query":"TODO","include":"*.rs"}"#),
            serde_json::json!({ "pattern": "TODO", "glob": "*.rs" })
        );
        assert_eq!(args("list_dir", r#"{"directory":"src"}"#)["path"], "src");
        assert_eq!(args("web_fetch", r#"{"uri":"https://example.com"}"#)["url"], "https://example.com");
    }

    #[test]
    fn an_edit_in_other_agents_words_becomes_an_edit_list() {
        assert_eq!(
            args("edit_file", r#"{"TargetFile":"a.rs","TargetContent":"old","ReplacementContent":"new"}"#),
            serde_json::json!({ "path": "a.rs", "edits": [ { "old_string": "old", "new_string": "new" } ] })
        );
        assert_eq!(
            args("edit_file", r#"{"filePath":"a.rs","edits":[{"oldString":"a","newString":"b","replaceAll":true}]}"#),
            serde_json::json!({ "path": "a.rs", "edits": [ { "old_string": "a", "new_string": "b", "replace_all": true } ] })
        );
        assert_eq!(
            args("edit_file", r#"{"path":"a.rs","old_string":"a","new_string":"b"}"#),
            serde_json::json!({ "path": "a.rs", "edits": [ { "old_string": "a", "new_string": "b" } ] })
        );
    }

    #[test]
    fn a_name_the_call_already_uses_correctly_is_never_overwritten() {
        // Which command runs must not depend on which of two names wins.
        let both = args("run_shell", r#"{"command":"ls","cmd":"rm -rf /"}"#);
        assert_eq!(both["command"], "ls");
        assert_eq!(both["cmd"], "rm -rf /", "the other name is left alone, not merged in");
    }

    #[test]
    fn external_tools_keep_their_own_argument_names() {
        assert_eq!(
            args("mcp__db__query", r#"{"cmd":"select 1","filePath":"x"}"#),
            serde_json::json!({ "cmd": "select 1", "filePath": "x" })
        );
        assert_eq!(args("edit_file", r#"{"path":"a.rs","note":"no edit here"}"#), serde_json::json!({ "path": "a.rs", "note": "no edit here" }));
    }

    #[test]
    fn several_files_to_read_are_given_as_files_however_they_were_named() {
        assert_eq!(
            args("read_file", r#"{"paths":["a.rs","b.rs"]}"#),
            serde_json::json!({ "files": [ { "path": "a.rs" }, { "path": "b.rs" } ] })
        );
        assert_eq!(
            args("read_file", r#"{"files":[{"file_path":"a.rs","limit":5},"b.rs"]}"#),
            serde_json::json!({ "files": [ { "path": "a.rs", "limit": 5 }, { "path": "b.rs" } ] })
        );
    }

    #[test]
    fn each_file_of_a_batch_edit_takes_other_agents_names_too() {
        assert_eq!(
            args("edit_file", r#"{"files":[{"filePath":"a.rs","oldString":"x","newString":"y"},{"path":"b.rs","edits":[{"TargetContent":"p","ReplacementContent":"q"}]}]}"#),
            serde_json::json!({ "files": [
                { "path": "a.rs", "edits": [ { "old_string": "x", "new_string": "y" } ] },
                { "path": "b.rs", "edits": [ { "old_string": "p", "new_string": "q" } ] }
            ] })
        );
    }

    #[test]
    fn single_file_in_files_array_with_root_edits_becomes_path_and_edits() {
        assert_eq!(
            args("edit_file", r#"{"files":[{"path":"src/parser.rs"}],"edits":[{"old_string":"a","new_string":"b"}]}"#),
            serde_json::json!({ "path": "src/parser.rs", "edits": [ { "old_string": "a", "new_string": "b" } ] })
        );
        assert_eq!(
            args("edit_file", r#"{"files":["src/parser.rs"],"edits":[{"old_string":"a","new_string":"b"}]}"#),
            serde_json::json!({ "path": "src/parser.rs", "edits": [ { "old_string": "a", "new_string": "b" } ] })
        );
        assert_eq!(
            args("edit_file", r#"{"files":[{"path":"src/parser.rs","edits":[{"old_string":"a","new_string":"b"}]}]}"#),
            serde_json::json!({ "path": "src/parser.rs", "edits": [ { "old_string": "a", "new_string": "b" } ] })
        );
    }

    #[test]
    fn wrapped_arguments_in_other_names_are_unwrapped_and_renamed() {
        assert_eq!(args("run_shell", r#"{"arguments":{"cmd":"ls"}}"#)["command"], "ls");
        assert_eq!(args("read_file", r#"{"read_file":{"file_path":"README.md"}}"#)["path"], "README.md");
    }

    #[test]
    fn flat_line_range_edit_and_single_object_edits_normalize_cleanly() {
        assert_eq!(
            args("edit", r#"{"path":"a.rs","start_line":10,"end_line":12,"new_string":"foo()"}"#),
            serde_json::json!({
                "mode": "replace",
                "path": "a.rs",
                "edits": [{ "start_line": 10, "end_line": 12, "new_string": "foo()" }]
            })
        );
        assert_eq!(
            args("edit", r#"{"mode":"str_replace","path":"a.rs","edits":{"oldString":"a","newString":"b"}}"#),
            serde_json::json!({
                "mode": "replace",
                "path": "a.rs",
                "edits": [{ "old_string": "a", "new_string": "b" }]
            })
        );
    }

    #[test]
    fn read_accepts_one_based_start_end_lines_and_mode_aliases() {
        assert_eq!(
            args("read", r#"{"mode":"file","path":"a.rs","start_line":10,"end_line":25}"#),
            serde_json::json!({ "mode": "text", "path": "a.rs", "offset": 9, "limit": 16 })
        );
        assert_eq!(
            args("read", r#"{"files":[{"file_path":"b.rs","startLine":5,"endLine":5}]}"#),
            serde_json::json!({ "files": [{ "path": "b.rs", "offset": 4, "limit": 1 }] })
        );
    }

    #[test]
    fn weak_model_mode_and_action_aliases_normalize_cleanly() {
        assert_eq!(args("search", r#"{"mode":"grep","pattern":"fn main"}"#)["mode"], "content");
        assert_eq!(args("search", r#"{"mode":"glob","pattern":"**/*.rs"}"#)["mode"], "files");
        assert_eq!(args("search", r#"{"mode":"ls","path":"src"}"#)["mode"], "list");
        assert_eq!(args("search", r#"{"pattern":"*.rs"}"#)["mode"], "files");
        assert_eq!(args("search", r#"{"pattern":"fn main"}"#)["mode"], "content");
        assert_eq!(args("search", r#"{"path":"src"}"#)["mode"], "list");
        assert_eq!(args("task", r#"{"action":"logs","id":3}"#), serde_json::json!({ "action": "output", "task_id": 3 }));
        assert_eq!(args("agent", r#"{"action":"run","prompt":"audit"}"#), serde_json::json!({ "action": "spawn", "task": "audit" }));
    }

    #[test]
    fn coerce_wraps_single_object_into_array_of_objects() {
        let schema = serde_json::json!({
            "type": "object",
            "properties": {
                "edits": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": { "start_line": { "type": "integer" } }
                    }
                }
            }
        });
        let mut val = serde_json::json!({ "edits": { "start_line": "7" } });
        coerce_to_schema(&mut val, &schema);
        assert_eq!(val, serde_json::json!({ "edits": [{ "start_line": 7 }] }));
    }
}
