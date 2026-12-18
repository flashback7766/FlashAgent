//! The model's own checklist for a long task, shown as it works. Available in
//! ordinary chat as well as under `/goal`: the model decides whether a task
//! deserves one, and it only spends tokens on a plan when it is genuinely doing
//! several things in order.
//!
//! The tool is stateless on purpose: the plan the screen shows is kept by the
//! UI, which applies every call to its own copy. `create` and `change` send
//! the whole list; `done` and `in_progress` name steps and move only their
//! status, so finishing a step costs one short call instead of a full rewrite.

use serde::Deserialize;

use crate::ToolError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanStatus {
    Pending,
    InProgress,
    Completed,
}

impl PlanStatus {
    fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::to_lowercase).as_deref() {
            Some("in_progress" | "in-progress" | "doing" | "current" | "active") => Self::InProgress,
            Some("completed" | "complete" | "done" | "finished") => Self::Completed,
            _ => Self::Pending,
        }
    }

    pub fn glyph(self) -> char {
        match self {
            // From the set the Windows-console font test checks, so a plan
            // renders on every terminal the app claims to support.
            Self::Pending => '·',
            Self::InProgress => '▸',
            Self::Completed => '√',
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanStep {
    pub text: String,
    pub status: PlanStatus,
}

/// What a `done`/`in_progress` call names: a step by its place in the list or
/// by its exact text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepRef {
    Index(usize),
    Text(String),
}

/// One `plan` call, read through `effective_args`. A wrapped call under the
/// old name still opens, so a prompt that taught `update_plan` keeps working
/// through the rename.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanAction {
    /// The whole plan, in order; statuses default to pending.
    Create(Vec<PlanStep>),
    /// The whole list again, with texts, order or statuses edited.
    Change(Vec<PlanStep>),
    /// Move the named steps' status; texts stay as they are.
    Mark { status: PlanStatus, refs: Vec<StepRef> },
    Clear,
}

#[derive(Debug, Default, Deserialize)]
struct RawStep {
    #[serde(default, alias = "step", alias = "title", alias = "description")]
    text: Option<String>,
    #[serde(default)]
    status: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct RawPlanArgs {
    #[serde(default, alias = "action")]
    action: Option<String>,
    #[serde(default, alias = "plan", alias = "todos", alias = "items")]
    items: Option<Vec<serde_json::Value>>,
    #[serde(default, alias = "step", alias = "item", alias = "targets", alias = "ids")]
    steps: Option<serde_json::Value>,
}

fn sanitize_step_text(raw: &str) -> String {
    raw.chars()
        .map(|c| match c {
            '\r' | '\n' | '\t' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// One step from its raw fields or plain string: blanks are dropped.
fn step_from_value(value: &serde_json::Value) -> Option<PlanStep> {
    if let Some(s) = value.as_str() {
        let text = sanitize_step_text(s);
        return (!text.is_empty()).then_some(PlanStep { text, status: PlanStatus::Pending });
    }
    let raw: RawStep = serde_json::from_value(value.clone()).ok()?;
    let text = sanitize_step_text(raw.text.as_deref()?);
    (!text.is_empty()).then(|| PlanStep { text, status: PlanStatus::parse(raw.status.as_deref()) })
}

fn values_to_list(val: Option<&serde_json::Value>) -> Vec<serde_json::Value> {
    match val {
        Some(serde_json::Value::Array(arr)) => arr.clone(),
        Some(serde_json::Value::Null) | None => Vec::new(),
        Some(other) => vec![other.clone()],
    }
}

/// One step's reference, read out of `done`/`in_progress`/`pending` arguments:
/// a number is a 0-based index, a string is text (or numeric index), and an
/// object wrapper like `{"step": ...}` is unwrapped cleanly.
fn step_ref(value: &serde_json::Value) -> Option<StepRef> {
    if let Some(n) = value.as_u64() {
        return Some(StepRef::Index(n as usize));
    }
    if let Some(s) = value.as_str() {
        let text = sanitize_step_text(s);
        return (!text.is_empty()).then_some(StepRef::Text(text));
    }
    if let Some(obj) = value.as_object() {
        for key in ["index", "id", "step", "text", "title", "description"] {
            if let Some(inner) = obj.get(key) {
                if inner.is_number() || inner.is_string() {
                    if let Some(r) = step_ref(inner) {
                        return Some(r);
                    }
                }
            }
        }
    }
    None
}

/// Read the call. `None` when the arguments do not parse (a bad call).
pub fn parse_plan_args(args_json: &str) -> Option<PlanAction> {
    fn read(value: serde_json::Value) -> Option<PlanAction> {
        let raw: RawPlanArgs = match serde_json::from_value(value) {
            Ok(raw) => raw,
            Err(_) => return None,
        };
        let action = raw.action.as_deref().map(|s| s.trim().to_ascii_lowercase());
        let step_values = values_to_list(raw.steps.as_ref());
        let collect_steps = |vals: &[serde_json::Value]| -> Vec<PlanStep> {
            vals.iter().filter_map(step_from_value).collect()
        };
        let items_vec = raw.items.as_deref().map(collect_steps).unwrap_or_default();
        let steps_list = if !items_vec.is_empty() {
            items_vec.clone()
        } else {
            collect_steps(&step_values)
        };
        let collect_refs = || -> Vec<StepRef> {
            let mut refs: Vec<StepRef> = step_values.iter().filter_map(step_ref).collect();
            if refs.is_empty() {
                if let Some(items) = &raw.items {
                    refs = items.iter().filter_map(step_ref).collect();
                }
            }
            refs
        };
        match action.as_deref() {
            Some("create" | "new" | "start") => Some(PlanAction::Create(steps_list)),
            Some("change" | "update" | "edit" | "replace") => Some(PlanAction::Change(steps_list)),
            Some("done" | "complete" | "completed") => {
                let refs = collect_refs();
                (!refs.is_empty()).then_some(PlanAction::Mark { status: PlanStatus::Completed, refs })
            }
            Some("in_progress" | "in-progress" | "start step" | "begin" | "doing") => {
                let refs = collect_refs();
                (!refs.is_empty()).then_some(PlanAction::Mark { status: PlanStatus::InProgress, refs })
            }
            Some("pending" | "todo" | "uncheck") => {
                let refs = collect_refs();
                (!refs.is_empty()).then_some(PlanAction::Mark { status: PlanStatus::Pending, refs })
            }
            Some("clear" | "reset") => Some(PlanAction::Clear),
            None if raw.items.is_some() || raw.steps.is_some() => {
                Some(if steps_list.is_empty() { PlanAction::Clear } else { PlanAction::Change(steps_list) })
            }
            _ => None,
        }
    }
    read(flashagent_llm::effective_args(args_json, "plan")?)
        .or_else(|| read(flashagent_llm::effective_args(args_json, "update_plan")?))
}

fn find_step_index(steps: &[PlanStep], r: &StepRef) -> Option<usize> {
    match r {
        StepRef::Index(i) => (*i < steps.len()).then_some(*i),
        StepRef::Text(text) => {
            let trimmed = text.trim();
            if let Some(i) = steps.iter().position(|s| s.text == trimmed) {
                return Some(i);
            }
            if let Some(i) = steps.iter().position(|s| s.text.trim().eq_ignore_ascii_case(trimmed)) {
                return Some(i);
            }
            if let Ok(i) = trimmed.strip_prefix('#').unwrap_or(trimmed).parse::<usize>() {
                if i < steps.len() {
                    return Some(i);
                }
            }
            if trimmed.chars().count() >= 3 {
                let needle = trimmed.to_ascii_lowercase();
                let mut matches = steps
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| s.text.to_ascii_lowercase().contains(&needle))
                    .map(|(i, _)| i);
                if let (Some(first), None) = (matches.next(), matches.next()) {
                    return Some(first);
                }
            }
            None
        }
    }
}

/// Applies a `done`/`in_progress`/`pending` call to the plan: matches by 0-based
/// index, exact text, case-insensitive text, numeric string index, or unique
/// substring. Returns how many steps moved.
pub fn apply_mark(steps: &mut [PlanStep], status: PlanStatus, refs: &[StepRef]) -> usize {
    let mut moved = 0;
    for r in refs {
        if let Some(idx) = find_step_index(steps, r) {
            steps[idx].status = status;
            moved += 1;
        }
    }
    moved
}

/// Applies a whole call to the plan the UI keeps, and says whether anything
/// changed. `create` and `change` replace the list; a mark moves only the
/// steps it named, so a text that matched nothing leaves the plan alone.
pub fn apply_plan_action(plan: &mut Vec<PlanStep>, action: PlanAction) -> bool {
    match action {
        PlanAction::Create(steps) | PlanAction::Change(steps) => {
            let changed = *plan != steps;
            *plan = steps;
            changed
        }
        PlanAction::Mark { status, refs } => apply_mark(plan, status, &refs) > 0,
        PlanAction::Clear => {
            let changed = !plan.is_empty();
            plan.clear();
            changed
        }
    }
}

/// The short line the transcript keeps while the plan box shows on screen:
/// one row, whatever the plan holds.
pub fn format_plan_summary(steps: &[PlanStep]) -> String {
    if steps.is_empty() {
        return "Plan cleared".to_string();
    }
    let done = steps.iter().filter(|s| s.status == PlanStatus::Completed).count();
    let doing = steps.iter().filter(|s| s.status == PlanStatus::InProgress).count();
    // The lowercase label is the transcript's own convention: the block is
    // found and updated in place by the prefix it starts with.
    format!("plan: {} step(s) · {} done · {} in progress", steps.len(), done, doing)
}

fn format_checklist(steps: &[PlanStep]) -> String {
    steps
        .iter()
        .enumerate()
        .map(|(i, s)| format!("{i}: [{}] {}", s.status.glyph(), s.text))
        .collect::<Vec<_>>()
        .join("\n")
}

fn describe_ref(r: &StepRef) -> String {
    match r {
        StepRef::Index(i) => i.to_string(),
        StepRef::Text(t) => format!("{t:?}"),
    }
}

/// Runs a call against live `state` so invalid `done`/`in_progress` refs
/// fail loudly with the current checklist instead of silently returning `Ok`.
pub fn run_plan_stateful(state: &mut Vec<PlanStep>, args_json: &str) -> Result<String, ToolError> {
    let Some(action) = parse_plan_args(args_json) else {
        return Err(ToolError::Other(
            "plan needs `action` (create, change, done, in_progress, pending or clear); create and change take `items`, mark actions take `steps`".into(),
        ));
    };
    match action {
        PlanAction::Clear => {
            state.clear();
            Ok("Plan cleared".to_string())
        }
        PlanAction::Create(steps) if steps.is_empty() => {
            Err(ToolError::Other("plan create needs `items`: a list of {text, status}".into()))
        }
        PlanAction::Create(steps) => {
            *state = steps;
            Ok(format!("Plan created: {} step(s)\n{}", state.len(), format_checklist(state)))
        }
        PlanAction::Change(steps) => {
            *state = steps;
            if state.is_empty() {
                return Ok("Plan cleared".to_string());
            }
            let done = state.iter().filter(|s| s.status == PlanStatus::Completed).count();
            let doing = state.iter().filter(|s| s.status == PlanStatus::InProgress).count();
            Ok(format!(
                "Plan changed: {} step(s) ({done} done, {doing} in progress)\n{}",
                state.len(),
                format_checklist(state)
            ))
        }
        PlanAction::Mark { status, refs } => {
            if state.is_empty() {
                return Err(ToolError::Other(
                    "No active plan yet; call plan with action \"create\" first.".into(),
                ));
            }
            let what = match status {
                PlanStatus::Completed => "done",
                PlanStatus::InProgress => "in progress",
                PlanStatus::Pending => "pending",
            };
            let mut moved = 0usize;
            let mut missing = Vec::new();
            for r in &refs {
                if let Some(idx) = find_step_index(state, r) {
                    state[idx].status = status;
                    moved += 1;
                } else {
                    missing.push(describe_ref(r));
                }
            }
            if moved == 0 {
                return Err(ToolError::Other(format!(
                    "plan: could not match step(s): {}. Current steps:\n{}",
                    missing.join(", "),
                    format_checklist(state)
                )));
            }
            let mut out = format!("Marked {moved} step(s) {what}\n{}", format_checklist(state));
            if !missing.is_empty() {
                out.push_str(&format!("\nUnmatched: {}", missing.join(", ")));
            }
            Ok(out)
        }
    }
}

/// Runs a call. The UI applies every call to its own copy; stateless callers
/// get confirmation of what parsed.
pub fn run_plan(args_json: &str) -> Result<String, ToolError> {
    let Some(action) = parse_plan_args(args_json) else {
        return Err(ToolError::Other(
            "plan needs `action` (create, change, done, in_progress, pending or clear); create and change take `items`, mark actions take `steps`".into(),
        ));
    };
    match action {
        PlanAction::Clear => Ok("Plan cleared".to_string()),
        PlanAction::Create(steps) if steps.is_empty() => {
            Err(ToolError::Other("plan create needs `items`: a list of {text, status}".into()))
        }
        PlanAction::Create(steps) => Ok(format!("Plan created: {} step(s)", steps.len())),
        PlanAction::Change(steps) => {
            let done = steps.iter().filter(|s| s.status == PlanStatus::Completed).count();
            let doing = steps.iter().filter(|s| s.status == PlanStatus::InProgress).count();
            Ok(format!("Plan changed: {} step(s) ({done} done, {doing} in progress)", steps.len()))
        }
        PlanAction::Mark { status, refs } => {
            let what = match status {
                PlanStatus::Completed => "done",
                PlanStatus::InProgress => "in progress",
                PlanStatus::Pending => "pending",
            };
            Ok(format!("Marked {} step(s) {}", refs.len(), what))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_and_change_take_the_whole_list() {
        let a = parse_plan_args(r#"{"action":"create","items":[{"text":"read the notes"},{"text":"fix it","status":"done"}]}"#).unwrap();
        assert_eq!(
            a,
            PlanAction::Create(vec![
                PlanStep { text: "read the notes".into(), status: PlanStatus::Pending },
                PlanStep { text: "fix it".into(), status: PlanStatus::Completed },
            ])
        );
        let b = parse_plan_args(r#"{"action":"change","items":[{"text":"only this now"}]}"#).unwrap();
        assert_eq!(b, PlanAction::Change(vec![PlanStep { text: "only this now".into(), status: PlanStatus::Pending }]));
    }

    #[test]
    fn a_mark_names_steps_by_index_or_text() {
        let a = parse_plan_args(r#"{"action":"done","steps":[0,"fix it"]}"#).unwrap();
        assert_eq!(
            a,
            PlanAction::Mark { status: PlanStatus::Completed, refs: vec![StepRef::Index(0), StepRef::Text("fix it".into())] }
        );
        let b = parse_plan_args(r#"{"action":"in_progress","steps":["find the bug"]}"#).unwrap();
        assert_eq!(
            b,
            PlanAction::Mark { status: PlanStatus::InProgress, refs: vec![StepRef::Text("find the bug".into())] }
        );
    }

    #[test]
    fn clear_stands_alone_and_the_old_name_still_opens() {
        assert_eq!(parse_plan_args(r#"{"action":"clear"}"#), Some(PlanAction::Clear));
        // A prompt from before the rename wraps the call under the old name.
        let old = parse_plan_args(r#"{"update_plan":{"steps":[{"text":"a"}]}}"#).unwrap();
        assert_eq!(old, PlanAction::Change(vec![PlanStep { text: "a".into(), status: PlanStatus::Pending }]));
        // The old shape with no steps at all cleared the plan, and still does.
        assert_eq!(parse_plan_args(r#"{"update_plan":{"steps":[]}}"#), Some(PlanAction::Clear));
    }

    #[test]
    fn a_call_with_no_action_and_no_items_is_a_bad_call() {
        assert_eq!(parse_plan_args(r#"{}"#), None);
        assert_eq!(parse_plan_args(r#"{"action":"done"}"#), None, "a mark without steps names nothing");
    }

    #[test]
    fn apply_mark_moves_only_the_steps_that_matched() {
        let mut steps = vec![
            PlanStep { text: "read".into(), status: PlanStatus::Pending },
            PlanStep { text: "fix".into(), status: PlanStatus::Pending },
        ];
        let moved = apply_mark(&mut steps, PlanStatus::Completed, &[StepRef::Index(0), StepRef::Text("gone".into())]);
        assert_eq!(moved, 1, "the text that matched nothing is not a step");
        assert_eq!(steps[0].status, PlanStatus::Completed);
        assert_eq!(steps[1].status, PlanStatus::Pending);
    }

    #[test]
    fn the_answers_say_what_happened() {
        assert_eq!(run_plan(r#"{"action":"create","items":[{"text":"a"},{"text":"b"}]}"#).unwrap(), "Plan created: 2 step(s)");
        assert!(run_plan(r#"{"action":"change","items":[{"text":"a","status":"done"},{"text":"b"}]}"#)
            .unwrap()
            .contains("1 done"));
        assert_eq!(run_plan(r#"{"action":"done","steps":["a"]}"#).unwrap(), "Marked 1 step(s) done");
        assert_eq!(run_plan(r#"{"action":"clear"}"#).unwrap(), "Plan cleared");
        assert!(run_plan(r#"{}"#).is_err());
        assert!(run_plan(r#"{"action":"create"}"#).is_err(), "a create without items makes no plan");
    }

    #[test]
    fn the_summary_is_one_line_whatever_the_plan_holds() {
        let steps = vec![
            PlanStep { text: "a".into(), status: PlanStatus::Completed },
            PlanStep { text: "b".into(), status: PlanStatus::InProgress },
            PlanStep { text: "c".into(), status: PlanStatus::Pending },
        ];
        assert_eq!(format_plan_summary(&steps), "plan: 3 step(s) · 1 done · 1 in progress");
        assert_eq!(format_plan_summary(&[]), "Plan cleared");
    }

    #[test]
    fn aliases_and_status_synonyms_are_understood() {
        let a = parse_plan_args(r#"{"action":"update","todos":[{"step":"do the thing","status":"done"},{"title":"next","status":"doing"}]}"#).unwrap();
        assert_eq!(
            a,
            PlanAction::Change(vec![
                PlanStep { text: "do the thing".into(), status: PlanStatus::Completed },
                PlanStep { text: "next".into(), status: PlanStatus::InProgress },
            ])
        );
    }

    #[test]
    fn wrapped_steps_plain_strings_case_insensitive_and_stateful_validation() {
        // Schema wrapper objects (`{"step": ...}`), scalar steps, plain string items, pending action.
        assert_eq!(
            parse_plan_args(r#"{"action":"done","steps":[{"step":"0"},{"step":"Fix It"}]}"#).unwrap(),
            PlanAction::Mark {
                status: PlanStatus::Completed,
                refs: vec![StepRef::Text("0".into()), StepRef::Text("Fix It".into())],
            }
        );
        assert_eq!(
            parse_plan_args(r#"{"action":"pending","steps":"step one"}"#).unwrap(),
            PlanAction::Mark { status: PlanStatus::Pending, refs: vec![StepRef::Text("step one".into())] }
        );
        assert_eq!(
            parse_plan_args(r#"{"action":"create","items":["first\nstep","second"]}"#).unwrap(),
            PlanAction::Create(vec![
                PlanStep { text: "first step".into(), status: PlanStatus::Pending },
                PlanStep { text: "second".into(), status: PlanStatus::Pending },
            ])
        );
        assert_eq!(
            parse_plan_args(r#"{"action":"create","steps":["via steps"]}"#).unwrap(),
            PlanAction::Create(vec![PlanStep { text: "via steps".into(), status: PlanStatus::Pending }])
        );

        let mut state = Vec::new();
        assert!(run_plan_stateful(&mut state, r#"{"action":"done","steps":[0]}"#).is_err());
        let created = run_plan_stateful(
            &mut state,
            r#"{"action":"create","items":["Read notes","Patch parser"]}"#,
        )
        .unwrap();
        assert!(created.contains("0: [·] Read notes"));
        assert!(run_plan_stateful(&mut state, r#"{"action":"done","steps":["nonexistent"]}"#).is_err());
        let marked = run_plan_stateful(&mut state, r#"{"action":"done","steps":[{"step":"0"},"patch parser"]}"#).unwrap();
        assert!(marked.contains("Marked 2 step(s) done"));
        assert_eq!(state[0].status, PlanStatus::Completed);
        assert_eq!(state[1].status, PlanStatus::Completed);
    }
}
