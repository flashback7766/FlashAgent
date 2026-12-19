#![allow(dead_code)]
use flashagent_core::LoopEvent;
use flashagent_tui::{strip_ansi, ChatView};
use serde_json::{json, Value};

#[derive(Default)]
pub struct Projection {
    view: ChatView,
}
impl Projection {
    pub fn event(&mut self, event: &LoopEvent) -> Option<Value> {
        self.view.on_event(event);
        match event {
            LoopEvent::Usage(u) => {
                Some(json!({"usage":{"input":u.prompt,"output":u.completion,"cached":u.cached}}))
            }
            LoopEvent::ToolStarted { id, .. } => self
                .view
                .transcript()
                .iter().rev().find(|line| line.tool_calls.iter().any(|call|call.id==*id))
                .map(|line| json!({"call":id,"caption":strip_ansi(&line.text),"fold":line.tool_calls.len()>1 && matches!(line.tool_group,Some(flashagent_tui::ToolGroupKind::Explore{..}))})),
            _ => None,
        }
    }
}

#[test]
fn tui_groups_adjacent_reads_by_call_id() {
    let mut projection = Projection::default();
    for id in ["a", "b"] {
        let value = projection
            .event(&LoopEvent::ToolStarted {
                id: id.into(),
                name: "read".into(),
                args_json: json!({"path":id}).to_string(),
            })
            .unwrap();
        assert_eq!(value["call"], id);
        assert_eq!(value["fold"], id == "b");
        projection.event(&LoopEvent::ToolFinished {
            id: id.into(),
            name: "read".into(),
            is_error: false,
            result_len: 2,
            result: Some("ok".into()),
        });
    }
    let commands = super::catalog();
    assert!(commands["commands"]
        .as_array()
        .unwrap()
        .contains(&json!("/effort")));
}
