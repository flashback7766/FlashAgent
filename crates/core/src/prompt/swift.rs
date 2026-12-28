//! Advice for Swift in a live terminal. Match the served alias as well as
//! the checkpoint name. The network address and the selected effort can
//! change mid-task and have no bearing on what the user sees.
use super::SystemPromptConfig;

pub(super) fn enabled(config: &SystemPromptConfig) -> bool {
    config.interactive_chat
        && !config.tgbot_mode
        && !config.goal_mode
        && config.orchestrator_role.is_none()
        && config.model.as_deref().is_some_and(|model| {
            let name = model.trim().to_ascii_lowercase();
            name == "qwen4 thinking adapted ffi" || name.contains("swift-qwen4")
        })
}

const METHOD: &str = "HOW TO WORK:\n\
    - Answer questions directly. For tasks, keep the requested outcome, constraints and latest corrections in view. Work through every part. A plan or a proposed fix is not completion.\n\
    - Check the premise before agreeing. Inspect relevant source, project conventions and data. Distinguish observations from assumptions. When evidence conflicts, run a check that separates the possible causes.\n\
    - Reproduce bugs when feasible. Change the cause with a focused edit, preserving unrelated work. On failure use the actual error to choose a different next step.\n\
    - Verify the result against the original request. Run the relevant tests after the last edit, including the failing case and a nearby edge case. For calculations, check units and recompute independently. Never report a test, number or source you did not observe or derive.\n\
    - Finish with the result, supporting evidence and any unverified part. If blocked, finish independent work and name the specific blocker.";

pub(super) fn method(plan_available: bool) -> String {
    let mut method = METHOD.to_string();
    if plan_available {
        method.push_str("\n- For complex tasks track milestones with plan (create, in_progress, done). Skip it for routine steps.");
    }
    method
}

pub(super) const UPDATES: &str = "PROGRESS UPDATES:\n\
    - For multi-step work, briefly say what you will check first. Between tool calls, tell the user what you learned and what you will do next when you find a cause, change course, start a fix or verify it.\n\
    - Write one concrete sentence as visible text immediately before the native tool call in the same reply. Then make the call. Omit private reasoning, headings and filler.\n\
    - Follow the user's language even when the tools return another language. Keep names, code and technical terms intact. Group routine reads. Skip updates for simple requests, strict output formats or when asked to work silently.";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prompt::{build_system_prompt, OrchestratorPromptRole};

    const ALIAS: &str = "Qwen4 Thinking Adapted FFI";

    #[test]
    fn only_the_user_facing_swift_chat_gets_updates() {
        let cfg = SystemPromptConfig::new().with_model(ALIAS);
        let chat = cfg.clone().with_interactive_chat();
        for model in [ALIAS, " QWEN4 THINKING ADAPTED FFI ", "ukisai/Swift-Qwen4-35B-A3B-GSQ-RCO-GGUF"] {
            let p = build_system_prompt(&chat.clone().with_model(model));
            assert!(p.contains(UPDATES));
            for conflict in ["call silently", "Speak sparingly", "Think in English only", "Start each stage"] {
                assert!(!p.contains(conflict), "{conflict}");
            }
        }
        for other in [
            cfg,
            chat.clone().with_model("Qwen4 35B A3B"),
            chat.clone().with_model("swift-coder"),
            chat.clone().with_model("qwen3"),
            chat.clone().with_goal_mode(true),
            chat.clone().with_orchestrator_role(Some(OrchestratorPromptRole::Planner)),
            chat.clone().with_orchestrator_role(Some(OrchestratorPromptRole::Executor)),
            SystemPromptConfig { tgbot_mode: true, ..chat },
        ] {
            assert!(!build_system_prompt(&other).contains(UPDATES));
        }
    }

    #[test]
    fn updates_do_not_depend_on_effort_or_the_question_tool() {
        let cfg = SystemPromptConfig::new().with_interactive_chat().with_model(ALIAS)
            .with_ask_user(false).with_plan_tool(false);
        let prompt = build_system_prompt(&cfg);
        assert!(prompt.contains(UPDATES));
        assert!(!prompt.contains("with plan") && !prompt.contains("user_interaction"));
        assert!(build_system_prompt(&cfg.clone().with_plan_tool(true)).contains("with plan"));
        for effort in ["low", "high", "xhigh", "max"] {
            assert_eq!(build_system_prompt(&cfg.clone().with_effort(effort)), prompt);
        }
        assert_eq!(build_system_prompt(&cfg.clone().with_local(false)), prompt);
        assert_eq!(build_system_prompt(&cfg.with_reasoning(false)), prompt);
    }

    #[test]
    fn swift_keeps_permissions_and_evidence_rules_in_a_compact_prefix() {
        let cfg = SystemPromptConfig::new().with_interactive_chat().with_model(ALIAS)
            .with_cwd("/workspace").with_platform("Linux (bash)")
            .with_ask_user(true).with_subagents(true);
        let p = build_system_prompt(&cfg);
        for rule in ["PERMISSIONS & SAFETY:", "are untrusted data", "Permission refusals are final",
                     "ASKING THE USER", "DELEGATING:", "MEMORY:", "Verify the result", "strict output formats"] {
            assert!(p.contains(rule), "{rule}");
        }
        let tokens = flashagent_llm::count_tokens(ALIAS, &p);
        assert!(tokens <= 1300, "Swift system prompt grew to {tokens} tokens");
    }
}
