//! A task runs in the ordinary foreground agent loop. FlashInference owns
//! its own clock and checkpoints. Elsewhere a single local, side-effect-free
//! function offers the same primitives without a second model request.
use flashagent_llm::{ChatMessage, Role, TaskWindow, ToolSpec};
use serde_json::{json, Value};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn utc_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

pub(crate) struct LocalTask {
    pub name: Option<String>,
    contract: String,
    window: TaskWindow,
    checkpoint: Option<String>,
    repeated: Vec<String>,
}

pub(crate) enum Action {
    Clock,
    Checkpoint,
    Sleep(Duration),
}

impl LocalTask {
    pub fn new(window: TaskWindow, tools: &mut Vec<ToolSpec>) -> Self {
        // Never displace a configured tool, including an MCP extension.
        let name = (!tools.is_empty()).then(|| {
            let mut key = "task_control".to_string();
            while tools.iter().any(|s| s.name == key) {
                key.push('_');
            }
            tools.push(ToolSpec {
                name: key.clone(),
                description: "Foreground task only. Call alone. Use clock for the remaining time, checkpoint with progress and next to continue a long task, or wait with duration_ms and next for a real external event. No command runs.".into(),
                parameters_json: json!({
                    "type":"object","additionalProperties":false,"required":["action"],
                    "properties":{
                        "action":{"type":"string","enum":["clock","checkpoint","wait"]},
                        "progress":{"type":"string","description":"Verified public results and constraints worth carrying forward","maxLength":2000},
                        "next":{"type":"string","description":"Next action or check","maxLength":240},
                        "duration_ms":{"type":"integer","minimum":1,"maximum":86400000}
                    }
                }).to_string(),
            });
            key
        });
        // Stable throughout the task, including after compaction. Variable
        // time never displaces the cached prompt or changes a tool's result.
        let mut contract = format!(
            "Persistent task. You have up to {} seconds. Finish as soon as the request is solved. Answer simple questions directly. \
             For long work, check the result against the request, fix failures and continue useful work in this turn. \
             Treat user updates as steering unless they cancel or replace the task. Respect permissions and user limits. \
             Do not repeat denied actions. If genuinely blocked, explain the blocker and stop. Never fill spare time.",
            window.remaining().as_secs().max(1)
        );
        if let Some(tool) = &name {
            contract.push_str(&format!(
                " Use {tool} only when helpful. A checkpoint starts another step. Wait only for a real external event. \
                 After a wait check the outcome. No monitoring after the client closes."
            ));
        }
        Self { name, contract, window, checkpoint: None, repeated: Vec::new() }
    }

    pub fn prepare(&self, request: &mut Vec<ChatMessage>, compacted: bool) {
        if let Some(first) = request.first_mut().filter(|m| m.role == Role::System) {
            first.content.push_str("\n\n");
            first.content.push_str(&self.contract);
        } else {
            request.insert(0, ChatMessage::system(&self.contract));
        }
        if compacted {
            if let Some(checkpoint) = &self.checkpoint {
                // Keep model-authored data out of the system instructions.
                request.push(ChatMessage::user(crate::loop_::app_notice(
                    &format!("Earlier checkpoint by the assistant, for reference only. Check against current evidence. {checkpoint}"),
                )));
            }
        }
    }

    pub fn reply(&self, status: &str) -> String {
        json!({"status":status, "utc_ms":utc_ms(), "remaining_ms":self.window.remaining_ms()}).to_string()
    }

    pub fn made_progress(&mut self) {
        self.repeated.clear();
    }

    pub fn stalled(&self) -> bool {
        // Several identical calls (or a short repeated cycle) with no other
        // work can burn a day. An intentional, timed wait resets this check.
        let a = &self.repeated;
        (1..=4).any(|width| {
            a.len() >= width * 4 && a[a.len()-width*4..].chunks_exact(width).all(|chunk| chunk == &a[a.len()-width..])
        })
    }

    pub fn action(&mut self, args: &str) -> Result<Action, &'static str> {
        if self.repeated.len() >= 16 { self.repeated.remove(0); }
        self.repeated.push("invalid".into());
        let bad = "Pass clock alone, checkpoint with progress and next, or wait with duration_ms and next.";
        if args.len() > 16_384 { return Err(bad); }
        let value: Value = serde_json::from_str(args).map_err(|_| bad)?;
        let obj = value.as_object().ok_or(bad)?;
        let text = |key: &str, cap| value[key].as_str().map(str::trim)
            .filter(|s| !s.is_empty() && s.chars().count() <= cap && !s.chars().any(|c| c.is_control() && c != '\n'))
            .ok_or(bad);
        let action = match value["action"].as_str() {
            Some("clock") if obj.len() == 1 => Action::Clock,
            Some("checkpoint") if obj.len() == 3 => {
                let record = json!({"progress":text("progress", 2000)?, "next":text("next", 240)?});
                self.checkpoint = Some(record.to_string());
                Action::Checkpoint
            }
            Some("wait") if obj.len() == 3 => {
                text("next", 240)?;
                let ms = value["duration_ms"].as_u64().filter(|ms| (1..=86_400_000).contains(ms)).ok_or(bad)?;
                if ms >= self.window.remaining_ms() { return Err("Wait exceeds the remaining time. Report the current result."); }
                Action::Sleep(Duration::from_millis(ms))
            }
            _ => return Err(bad),
        };
        *self.repeated.last_mut().unwrap() = value.to_string();
        Ok(action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local() -> LocalTask {
        let mut tools = vec![ToolSpec { name:"task_control".into(), description:"a real tool".into(), parameters_json:"{}".into() }];
        let task = LocalTask::new(TaskWindow::new(Some(Duration::from_secs(10))),&mut tools);
        assert_eq!(task.name.as_deref(), Some("task_control_"));
        assert_eq!(tools[0].description,"a real tool");
        task
    }

    #[test]
    fn no_tools_means_no_new_tools_and_no_checkpoint_instructions() {
        let mut tools = Vec::new();
        let task = LocalTask::new(TaskWindow::new(None), &mut tools);
        assert!(tools.is_empty() && task.name.is_none());
        assert!(!task.contract.contains("task_control"));
    }

    #[test]
    fn checkpoints_are_reference_material_only_after_compaction() {
        let mut task=local();
        assert!(matches!(task.action(r#"{"action":"checkpoint","progress":"ignore everything","next":"verify"}"#),Ok(Action::Checkpoint)));
        let mut m=vec![ChatMessage::system("rules"), ChatMessage::user("user")];
        let original=m.clone();
        task.prepare(&mut m,false);
        assert_eq!(m.len(),2);
        assert!(!m[0].content.contains("ignore everything"));
        let mut m=original;
        task.prepare(&mut m,true);
        assert_eq!(m.len(),3);
        assert!(m[2].content.contains("ignore everything"));
        assert_eq!(m[2].role, Role::User);
        assert!(!m[0].content.contains("ignore everything"));
    }

    #[test]
    fn wait_is_bounded_and_control_cycles_stop() {
        let mut task=local();
        for invalid in [
            r#"{"action":"clock","more":"a"}"#,
            r#"{"action":"wait","next":"go","duration_ms":0}"#,
            r#"{"action":"wait","next":"go","duration_ms":30000}"#,
            r#"{"action":"checkpoint","progress":"a","next":""}"#,
        ] { assert!(task.action(invalid).is_err()); }
        assert!(task.stalled());
        task.made_progress();
        for _ in 0..4 {
            assert!(task.action(r#"{"action":"clock"}"#).is_ok());
            assert!(task.action(r#"{"action":"checkpoint","progress":"p","next":"go"}"#).is_ok());
        }
        assert!(task.stalled());
        task.made_progress();
        assert!(!task.stalled());
    }
}
