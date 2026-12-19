use super::*;
use flashagent_core::subagents::{AgentRole, SubagentHost, SubagentSpec, SubagentToolFactory};
use std::sync::Mutex;

const ROLES: [&str; 3] = ["researcher", "reviewer", "planner"];
pub(super) fn names(safe: bool) -> Vec<String> {
    if safe {
        vec![]
    } else {
        vec!["agent".into()]
    }
}
pub(super) fn info(safe: bool) -> Value {
    json!({"enabled":!names(safe).is_empty(),"roles":ROLES,"maxLive":3,"readOnly":true})
}
#[derive(Deserialize)]
pub(super) struct Command {
    child: String,
    #[serde(default)]
    stop: bool,
    #[serde(default)]
    message: String,
}
#[derive(Default)]
pub(super) struct Control(Mutex<Option<Arc<SubagentHost>>>);
impl Control {
    pub(super) fn send(&self, cmd: Command) {
        if let Some(host) = self.0.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            if cmd.stop {
                host.stop(&cmd.child);
            } else if !cmd.message.trim().is_empty() {
                let _ = host.message(&cmd.child, &cmd.message);
            }
        }
    }
}
fn result(content: impl Into<String>, is_error: bool) -> ToolOutput {
    ToolOutput {
        content: content.into(),
        is_error,
        images: vec![],
    }
}
struct Factory(Arc<tools::MobileTools>);

impl SubagentToolFactory for Factory {
    fn build(&self, id: &str, _role: &AgentRole, tools: &[String]) -> Arc<dyn ToolExec> {
        let allowed: Vec<String> = tools
            .iter()
            .filter(|name| is_child_tool(name))
            .cloned()
            .collect();

        Arc::new(Child {
            id: id.to_string(),
            parent: self.0.clone(),
            allowed,
        })
    }
}

fn is_child_tool(name: &str) -> bool {
    name == "read" || name == "search"
}

struct Child {
    id: String,
    parent: Arc<tools::MobileTools>,
    allowed: Vec<String>,
}

#[async_trait]
impl ToolExec for Child {
    fn specs(&self) -> Vec<ToolSpec> {
        self.parent
            .specs()
            .into_iter()
            .filter(|spec| {
                is_child_tool(spec.name.as_str())
                    && self.allowed.iter().any(|name| name == &spec.name)
            })
            .collect()
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    async fn execute(&self, call: &ToolCall) -> ToolOutput {
        let allowed =
            is_child_tool(call.name.as_str()) && self.allowed.iter().any(|name| name == &call.name);

        if !allowed {
            return result(
                format!(
                    "tool '{}' is not available to subagent {}",
                    call.name, self.id
                ),
                true,
            );
        }

        self.parent.execute(call).await
    }
}

type Usage = Arc<Mutex<flashagent_core::cost::UsageTotals>>;
struct Parent {
    results:
        Mutex<tokio::sync::mpsc::UnboundedReceiver<flashagent_core::subagents::SubagentOutbound>>,
    usage: Option<Usage>,
    tools: Arc<tools::MobileTools>,
    tx: tools::Events,
    host: Option<Arc<SubagentHost>>,
}
pub(super) fn wrap(
    tools: tools::MobileTools,
    safe: bool,
    source: Arc<Source>,
    tx: tools::Events,
    control: Arc<Control>,
    enabled: bool,
    usage: Option<Usage>,
) -> impl ToolExec {
    let tools = Arc::new(tools);
    let (host, results) =
        SubagentHost::with_max_live(source, Arc::new(Factory(tools.clone())), None, 3);
    let host = (enabled && !names(safe).is_empty()).then(|| Arc::new(host));
    *control.0.lock().unwrap_or_else(|e| e.into_inner()) = host.clone();
    Parent {
        tools,
        tx,
        host,
        results: Mutex::new(results),
        usage,
    }
}
struct Abort(tokio::task::AbortHandle);
impl Drop for Abort {
    fn drop(&mut self) {
        self.0.abort();
    }
}
#[async_trait]
impl ToolExec for Parent {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn specs(&self) -> Vec<ToolSpec> {
        let mut specs = self.tools.specs();
        if self.host.is_some() {
            specs.push(ToolSpec{name:"agent".into(),description:"Delegate a read-only task using this model. Waits for the answer. Only when requested by user.".into(),parameters_json:json!({"type":"object","properties":{"action":{"enum":["spawn"]},"role":{"enum":ROLES},"task":{"type":"string"}},"required":["action","role","task"]}).to_string()});
        }
        specs
    }
    async fn execute(&self, c: &ToolCall) -> ToolOutput {
        if c.name != "agent" {
            return self.tools.execute(c).await;
        }
        let Some(host) = &self.host else {
            return result("Delegation disabled", true);
        };
        let Some(args) = flashagent_llm::effective_args(&c.args_json, &c.name) else {
            return result("Invalid arguments", true);
        };
        let role = args["role"].as_str().unwrap_or_default();
        let task = args["task"]
            .as_str()
            .or_else(|| args["prompt"].as_str())
            .unwrap_or_default()
            .trim();
        if args["action"] != "spawn"
            || !ROLES.contains(&role)
            || task.is_empty()
            || task.len() > 16000
        {
            return result("Invalid child task or role", true);
        }
        let Ok(handle) = host.spawn(SubagentSpec {
            role: host.role(role),
            prompt: task.into(),
            max_steps: 10,
            timeout: None,
            max_output_chars: 16000,
        }) else {
            return result("Three agents already running", true);
        };
        let _guard = Abort(handle.task.abort_handle());
        let update = |state: &str, answer: &str| {
            let _ = self
                .tx
                .send(json!({"agent":{"id":handle.id,"role":role,"task":task,"state":state,"answer":answer}}));
        };
        update("running", "");
        let outcome = handle.task.await;
        let mut results = self.results.lock().unwrap_or_else(|e| e.into_inner());
        while let Ok(report) = results.try_recv() {
            if let flashagent_core::subagents::SubagentOutbound::Finished(f) = report {
                let u = f.usage;
                if let Some(totals) = &self.usage {
                    let mut t = totals.lock().unwrap_or_else(|e| e.into_inner());
                    t.requests += u.steps as u64;
                    t.prompt_tokens += u.prompt_tokens;
                    t.completion_tokens += u.completion_tokens;
                    t.cached_tokens += u.cached_tokens;
                }
                let _=self.tx.send(json!({"usage":{"input":u.prompt_tokens,"output":u.completion_tokens,"cached":u.cached_tokens,"role":"subagent"}}));
            }
        }
        match outcome {
            Ok(child) => {
                let ok = matches!(child.done, DoneReason::Completed);
                update(if ok { "done" } else { "failed" }, &child.answer);
                result(child.answer, !ok)
            }
            Err(_) => {
                update("failed", "");
                result("Child stopped", true)
            }
        }
    }
}
