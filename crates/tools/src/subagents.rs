//! Subagent tool factory. Children get the same `BuiltinTools`, a restricted
//! tool subset and the parent's permission state, so they never gain rights.

use std::sync::Arc;

use async_trait::async_trait;
use flashagent_core::{
    AgentRole, PermissionedTools, PermissionState, SubagentToolFactory, ToolExec,
    ToolOutput,
};
use flashagent_llm::{ToolCall, ToolSpec};

use crate::BuiltinTools;

/// The built-in toolset plus the unified `agent` tool. `execute` dispatches
/// by name.
pub struct CompositeTools {
    executors: Vec<Arc<dyn ToolExec>>,
    /// Name to executor, built on first use instead of calling every
    /// executor's `specs` (and tokenizing every schema) on every tool call. A
    /// miss rebuilds it, so a tool that appears later -- an MCP server -- is
    /// still found.
    index: std::sync::RwLock<Option<Vec<(String, usize)>>>,
}

impl CompositeTools {
    /// Order matters only for specs: the first wins on a duplicate name.
    pub fn new(executors: Vec<Arc<dyn ToolExec>>) -> Self {
        Self { executors, index: std::sync::RwLock::new(None) }
    }

    fn rebuild_index(&self) -> Vec<(String, usize)> {
        let mut index: Vec<(String, usize)> = Vec::new();
        for (at, executor) in self.executors.iter().enumerate() {
            for spec in executor.specs() {
                if !index.iter().any(|(name, _)| name == &spec.name) {
                    index.push((spec.name, at));
                }
            }
        }
        *self.index.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(index.clone());
        index
    }

    fn executor_for(&self, name: &str) -> Option<&Arc<dyn ToolExec>> {
        if let Some(index) = self.index.read().unwrap_or_else(|poisoned| poisoned.into_inner()).as_ref() {
            if let Some((_, at)) = index.iter().find(|(known, _)| known == name) {
                return self.executors.get(*at);
            }
        }
        self.rebuild_index()
            .iter()
            .find(|(known, _)| known == name)
            .and_then(|(_, at)| self.executors.get(*at))
    }
}

#[async_trait]
impl ToolExec for CompositeTools {
    async fn execute(&self, call: &ToolCall) -> ToolOutput {
        let name = flashagent_core::registry::canonical_name(&call.name);
        match self.executor_for(name) {
            Some(e) => e.execute(call).await,
            None => ToolOutput {
                content: format!("unknown tool: {}", call.name),
                is_error: true,
                images: Vec::new(),
            },
        }
    }

    fn specs(&self) -> Vec<ToolSpec> {
        let mut specs = Vec::new();
        for e in &self.executors {
            specs.extend(e.specs());
        }
        specs
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The built-in toolset plus the unified `agent` tool. `execute` dispatches
/// by name.
///
/// `events` is where a running child's steps are sent for the app to show;
/// `finished` is where a child that has answered says so, so the answer can
/// reach the model as a notice instead of a tool result the parent waited for.
pub fn agent_tools(
    builtin: Arc<BuiltinTools>,
    llm: Arc<dyn flashagent_core::LlmSource>,
    state: Arc<PermissionState>,
    events: Option<tokio::sync::mpsc::UnboundedSender<flashagent_core::SubagentEvent>>,
) -> (
    CompositeTools,
    tokio::sync::mpsc::UnboundedReceiver<flashagent_core::SubagentOutbound>,
    flashagent_core::SubagentControl,
) {
    // The factory and the host must be given the same mailbox: a message the
    // parent writes and a message a child writes have to arrive in one place.
    let (outbound, done) = tokio::sync::mpsc::unbounded_channel();
    let mailbox = Arc::new(flashagent_core::Mailbox::new(outbound.clone()));
    let factory = Arc::new(BuiltinSubagentFactory::with_mailbox(builtin.clone(), state.clone(), mailbox.clone()));
    let host = flashagent_core::SubagentHost::with_shared(llm, factory, events, outbound, mailbox.clone());
    // The parent gets one tool with three actions: spawning, writing to a
    // running agent, and recording a review. The three implementations still
    // live in core; the adapter is what the model sees.
    let review = host.review_tool();
    let talk = Arc::new(flashagent_core::MessageTool::new(mailbox, "parent", "the agent you are talking to"));
    let host = Arc::new(host);
    let control = flashagent_core::SubagentControl::new(host.clone());
    let spawn = Arc::new(flashagent_core::SubagentTool::new(host));
    let agent = Arc::new(UnifiedAgentTool {
        spawn: spawn as Arc<dyn ToolExec>,
        talk: talk as Arc<dyn ToolExec>,
        review: review as Arc<dyn ToolExec>,
    });
    let executors: Vec<Arc<dyn ToolExec>> = vec![builtin, agent];
    (CompositeTools::new(executors), done, control)
}

/// One model-facing tool for the three subagent verbs. The schema is in the
/// registry; the execution goes to the core tool that owns the mailbox or the
/// host, with the action mapped back to its old name.
struct UnifiedAgentTool {
    spawn: Arc<dyn ToolExec>,
    talk: Arc<dyn ToolExec>,
    review: Arc<dyn ToolExec>,
}

#[async_trait]
impl ToolExec for UnifiedAgentTool {
    fn specs(&self) -> Vec<ToolSpec> {
        let Some(def) = flashagent_core::registry::find("agent") else { return Vec::new() };
        vec![ToolSpec {
            name: def.name.into(),
            description: def.description.into(),
            parameters_json: def.schema_json(),
        }]
    }

    async fn execute(&self, call: &ToolCall) -> ToolOutput {
        let value: serde_json::Value = match serde_json::from_str(call.args_json.trim()) {
            Ok(value) => value,
            Err(e) => {
                return ToolOutput {
                    content: format!("agent: bad arguments: {e}"),
                    is_error: true,
                    images: Vec::new(),
                }
            }
        };
        let action = value.get("action").and_then(|a| a.as_str()).unwrap_or("").trim().to_ascii_lowercase();
        let (target, name) = match action.as_str() {
            "spawn" => (&self.spawn, "spawn_agent"),
            "message" => (&self.talk, "send_message"),
            "review" => (&self.review, "review_agent"),
            _ => {
                return ToolOutput {
                    content: "agent: action is required and is spawn, message or review".into(),
                    is_error: true,
                    images: Vec::new(),
                }
            }
        };
        let forwarded = ToolCall {
            id: call.id.clone(),
            name: name.to_string(),
            args_json: call.args_json.clone(),
        };
        target.execute(&forwarded).await
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// Other names are hidden from specs and refused before reaching `inner`.
pub struct ToolSubset {
    inner: Arc<dyn ToolExec>,
    /// `None` means unrestricted; `Some(list)` is a strict allowlist (empty = deny all).
    allowed: Option<Vec<String>>,
}

impl ToolSubset {
    pub fn new(inner: Arc<dyn ToolExec>, allowed: &[String]) -> Self {
        Self { inner, allowed: (!allowed.is_empty()).then(|| allowed.to_vec()) }
    }

    pub fn strict(inner: Arc<dyn ToolExec>, allowed: Vec<String>) -> Self {
        Self { inner, allowed: Some(allowed) }
    }

    fn allows(&self, name: &str) -> bool {
        match &self.allowed {
            None => true,
            Some(list) => list.iter().any(|a| a == name),
        }
    }
}

#[async_trait]
impl ToolExec for ToolSubset {
    async fn execute(&self, call: &ToolCall) -> ToolOutput {
        if !self.allows(&call.name) {
            return ToolOutput {
                content: format!("tool '{}' is not available to this subagent", call.name),
                is_error: true,
                images: Vec::new(),
            };
        }
        self.inner.execute(call).await
    }

    fn specs(&self) -> Vec<ToolSpec> {
        self.inner
            .specs()
            .into_iter()
            .filter(|s| self.allows(&s.name))
            .collect()
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

pub struct BuiltinSubagentFactory {
    tools: Arc<BuiltinTools>,
    state: Arc<PermissionState>,
    /// Shared with the host, so a message finds the child that was meant.
    mailbox: Option<Arc<flashagent_core::Mailbox>>,
}

impl BuiltinSubagentFactory {
    /// Children share `state`, the parent's rights.
    pub fn new(
        tools: Arc<BuiltinTools>,
        state: Arc<PermissionState>,
    ) -> Self {
        Self { tools, state, mailbox: None }
    }

    /// With the mailbox the children write through. The host builds one and
    /// hands it here, so a child and its parent share one.
    pub fn with_mailbox(
        tools: Arc<BuiltinTools>,
        state: Arc<PermissionState>,
        mailbox: Arc<flashagent_core::Mailbox>,
    ) -> Self {
        Self { tools, state, mailbox: Some(mailbox) }
    }
}

impl SubagentToolFactory for BuiltinSubagentFactory {
    fn build(&self, id: &str, role: &AgentRole, tools: &[String]) -> Arc<dyn ToolExec> {
        // An empty list means the parent's full toolset, so a coder gets
        // everything. A role that names its tools is fenced in: `ToolSubset`
        // hides them from the child's specs and refuses them if the child
        // calls one anyway, which is what makes "a researcher cannot write" a
        // boundary instead of a request in a prompt.
        //
        // `ask_user` is dropped for every role: the child has no user on the
        // other end of its question, and an empty list used to hand it the
        // parent's own tool.
        let allowed: Vec<String> = if tools.is_empty() {
            self.tools.specs().into_iter().map(|s| s.name).filter(|n| n != "user_interaction").collect()
        } else {
            tools.iter().filter(|n| n.as_str() != "user_interaction").cloned().collect()
        };
        let subset = ToolSubset::strict(self.tools.clone(), allowed);
        // Only hand WritePreview to roles that are actually allowed to call `edit`:
        // otherwise PermissionedTools::run_allowed executes PreparedEdit directly
        // and bypasses ToolSubset.
        let preview: Option<Arc<dyn flashagent_core::WritePreview>> =
            if subset.allows("edit") { Some(self.tools.clone()) } else { None };
        // A child can only be given the tool to write to the others when it was
        // built with their mailbox; without one it works alone, which is still
        // a valid way to run a task.
        let mut executors: Vec<Arc<dyn ToolExec>> = vec![Arc::new(subset)];
        if let Some(mailbox) = self.mailbox.clone() {
            executors.push(Arc::new(flashagent_core::MessageTool::new(mailbox, id, &role.name)));
        }
        // The child asks through the same gate, and may talk to anyone in the
        // task: a sibling that found something, or the parent.
        Arc::new(PermissionedTools::new(
            Arc::new(CompositeTools::new(executors)),
            preview,
            self.state.clone(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flashagent_core::{ToolExec, ToolOutput};
    use flashagent_llm::{ToolCall, ToolSpec};

    struct Recorder;

    #[async_trait]
    impl ToolExec for Recorder {
        async fn execute(&self, call: &ToolCall) -> ToolOutput {
            ToolOutput { content: format!("ran {}", call.name), is_error: false, images: Vec::new() }
        }
        fn specs(&self) -> Vec<ToolSpec> {
            vec![
                ToolSpec { name: "read".into(), description: "r".into(), parameters_json: "{}".into() },
                ToolSpec { name: "edit".into(), description: "w".into(), parameters_json: "{}".into() },
            ]
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
    }

    struct CountingSpecs {
        calls: Arc<std::sync::atomic::AtomicUsize>,
    }

    #[async_trait]
    impl ToolExec for CountingSpecs {
        async fn execute(&self, call: &ToolCall) -> ToolOutput {
            ToolOutput { content: format!("ran {}", call.name), is_error: false, images: Vec::new() }
        }
        fn specs(&self) -> Vec<ToolSpec> {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            vec![ToolSpec { name: "read".into(), description: "r".into(), parameters_json: "{}".into() }]
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
    }

    #[tokio::test]
    async fn a_tool_call_does_not_rebuild_the_schema_list_each_time() {
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let composite = CompositeTools::new(vec![Arc::new(CountingSpecs { calls: calls.clone() })]);
        for _ in 0..3 {
            let out = composite
                .execute(&ToolCall { id: "t".into(), name: "read".into(), args_json: "{}".into() })
                .await;
            assert!(!out.is_error, "{}", out.content);
        }
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1, "the schemas were rebuilt for every call");
    }

    #[tokio::test]
    async fn subset_hides_and_blocks_disallowed_tools() {
        let inner: Arc<dyn ToolExec> = Arc::new(Recorder);
        let subset = ToolSubset::new(inner, &["read".to_string()]);

        let specs = subset.specs();
        let names: Vec<&str> = specs.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["read"]);

        let out = subset
            .execute(&ToolCall { id: "t".into(), name: "read".into(), args_json: "{}".into() })
            .await;
        assert!(!out.is_error);
        assert_eq!(out.content, "ran read");

        // Refused without reaching the inner executor.
        let out = subset
            .execute(&ToolCall { id: "t".into(), name: "edit".into(), args_json: "{}".into() })
            .await;
        assert!(out.is_error);
        assert!(out.content.contains("not available"));
    }

    #[tokio::test]
    async fn empty_subset_allows_everything() {
        let inner: Arc<dyn ToolExec> = Arc::new(Recorder);
        let subset = ToolSubset::new(inner, &[]);
        assert_eq!(subset.specs().len(), 2);
        let out = subset
            .execute(&ToolCall { id: "t".into(), name: "edit".into(), args_json: "{}".into() })
            .await;
        assert!(!out.is_error);
    }

    #[test]
    fn a_child_is_never_given_the_tool_that_asks_the_user() {
        let tools = Arc::new(
            crate::BuiltinTools::new(crate::BuiltinToolsConfig { cwd: crate::testing::tempdir(), ..Default::default() })
                .expect("tools"),
        );
        let state = Arc::new(PermissionState::new(
            flashagent_core::PermissionMode::Bypass,
            Arc::new(flashagent_core::DenyAllGate),
        ));
        let factory = BuiltinSubagentFactory::new(tools, state);
        let role = flashagent_core::AgentRole { name: "coder".into(), system_prompt: String::new(), tools: Vec::new() };
        let child = factory.build("sub1", &role, &[]);
        let names: Vec<String> = child.specs().into_iter().map(|s| s.name).collect();
        assert!(!names.iter().any(|n| n == "user_interaction"), "a child was given ask_user: {names:?}");
        assert!(names.iter().any(|n| n == "read"), "the rest of the parent's tools are missing: {names:?}");
    }

    #[tokio::test]
    async fn a_role_that_may_not_write_is_refused_even_when_it_tries() {
        // The guarantee a role name makes to the user: a researcher that
        // decides mid-run to write something is stopped by the subset, not by
        // its prompt. This is the check behind that promise.
        let inner: Arc<dyn ToolExec> = Arc::new(Recorder);
        let role = flashagent_core::subagents::SubagentHost::new(
            std::sync::Arc::new(Silent),
            std::sync::Arc::new(PassthroughFactory),
        )
        .role("researcher");
        let subset = ToolSubset::new(inner, &role.tools);

        assert!(subset.specs().iter().any(|s| s.name == "read"), "a researcher may read");
        assert!(!subset.specs().iter().any(|s| s.name == "edit"), "and may not even see the tool");

        for forbidden in ["edit", "run_shell"] {
            let out = subset
                .execute(&ToolCall { id: "t".into(), name: forbidden.into(), args_json: "{}".into() })
                .await;
            assert!(out.is_error, "{forbidden} must be refused to a researcher");
            assert!(out.content.contains("not available"), "{forbidden}: {}", out.content);
        }
    }

    struct Silent;

    #[async_trait]
    impl flashagent_core::LlmSource for Silent {
        async fn turn(
            &self,
            _messages: &[flashagent_llm::ChatMessage],
            _tools: &[ToolSpec],
        ) -> Result<
            futures::stream::BoxStream<'static, Result<flashagent_llm::LlmEvent, flashagent_llm::LlmError>>,
            flashagent_llm::LlmError,
        > {
            Ok(Box::pin(futures::stream::pending()))
        }
    }

    struct PassthroughFactory;

    impl flashagent_core::SubagentToolFactory for PassthroughFactory {
        fn build(&self, _id: &str, _role: &AgentRole, _tools: &[String]) -> Arc<dyn ToolExec> {
            Arc::new(Recorder)
        }
    }
}
