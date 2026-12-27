//! Writes everything the model sees on the first request of a TUI session:
//! the system prompt and the exact tool list. Run on demand:
//! `FA_DUMP=/path/out.md cargo test -p flashagent-tools --test first_request_dump -- --ignored`

use std::sync::Arc;

use flashagent_core::{build_system_prompt, SystemPromptConfig, ToolExec};

#[test]
#[ignore]
fn dump_first_request() {
    let out = std::env::var("FA_DUMP").expect("set FA_DUMP to the output file");
    let cwd = std::env::current_dir().unwrap().join("../..").canonicalize().unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.enter();

    let builtin = Arc::new(
        flashagent_tools::BuiltinTools::new(flashagent_tools::BuiltinToolsConfig { cwd: cwd.clone(), ..Default::default() })
            .unwrap(),
    );
    struct Silent;
    #[async_trait::async_trait]
    impl flashagent_core::LlmSource for Silent {
        async fn turn(
            &self,
            _m: &[flashagent_llm::ChatMessage],
            _t: &[flashagent_llm::ToolSpec],
        ) -> Result<
            futures::stream::BoxStream<'static, Result<flashagent_llm::LlmEvent, flashagent_llm::LlmError>>,
            flashagent_llm::LlmError,
        > {
            Ok(Box::pin(futures::stream::pending()))
        }
    }
    struct Allow;
    #[async_trait::async_trait]
    impl flashagent_core::ApprovalGate for Allow {
        async fn approve(&self, _req: &flashagent_core::ApprovalRequest) -> flashagent_core::Decision {
            flashagent_core::Decision::Allow
        }
    }
    let state = Arc::new(flashagent_core::PermissionState::new(flashagent_core::PermissionMode::Bypass, Arc::new(Allow)));
    let (composite, _rx, _ctl) = flashagent_tools::subagents::agent_tools(builtin, Arc::new(Silent), state, None);
    let mut specs = composite.specs();
    flashagent_core::registry::ordered_specs(&mut specs);

    let plan_repo = flashagent_core::plan::project_outline(&cwd, 2_000);
    let home = std::path::PathBuf::from(std::env::var("HOME").unwrap());
    let plan_home = flashagent_core::plan::project_outline(&home, 2_000);

    let config = |plan: &str| {
        SystemPromptConfig::new()
            .with_local(true)
            .with_reasoning(true)
            .with_cwd(cwd.display().to_string())
            .with_platform(flashagent_tools::shell::platform())
            .with_model("FlashModel-Qwen-3.6-35B-A3B-Maxed")
            .with_effort("auto")
            .with_subagents(specs.iter().any(|s| s.name == "agent"))
            .with_ask_user(specs.iter().any(|s| s.name == "user_interaction"))
            .with_skills(flashagent_tools::skill_tools::available_skill_names(&cwd, None))
            .with_plan(plan)
    };
    let prompt_repo = build_system_prompt(&config(&plan_repo));
    let prompt_home = build_system_prompt(&config(""));

    let count = |t: &str| flashagent_llm::count_tokens("FlashModel-Qwen-3.6-35B-A3B-Maxed", t);
    let mut md = String::from("# FlashAgent — что видит модель на первом запросе\n\n");
    md.push_str("Сгенерировано тестом `crates/tools/tests/first_request_dump.rs`. Память (MEMORY.md) и правила проекта (AGENTS.md и т.п.) не включены: они зависят от машины.\n\n");
    let tools_json: Vec<String> = specs
        .iter()
        .map(|s| {
            let params: serde_json::Value = serde_json::from_str(&s.parameters_json).unwrap();
            serde_json::to_string_pretty(&serde_json::json!({
                "type": "function",
                "function": { "name": s.name, "description": s.description, "parameters": params }
            }))
            .unwrap()
        })
        .collect();
    let tools_total: usize = tools_json.iter().map(|t| count(t)).sum();
    md.push_str("## Токены\n\n| Часть | Токены |\n|---|---|\n");
    md.push_str(&format!("| Системный промпт (в репо, с WORKSPACE MAP) | {} |\n", count(&prompt_repo)));
    md.push_str(&format!("| Системный промпт (в `~`, без плана) | {} |\n", count(&prompt_home)));
    md.push_str(&format!("| Тулы ({} шт.) | {} |\n", specs.len(), tools_total));
    for (s, j) in specs.iter().zip(&tools_json) {
        md.push_str(&format!("| — `{}` | {} |\n", s.name, count(j)));
    }
    md.push_str(&format!(
        "\nWORKSPACE MAP в `~`: **{}**\n\n",
        if plan_home.is_empty() { "пусто (не генерируется)" } else { "СГЕНЕРИРОВАН — баг" }
    ));
    md.push_str("## Системный промпт (запуск в репозитории FlashAgent)\n\n````text\n");
    md.push_str(&prompt_repo);
    md.push_str("\n````\n\n## Тулы (точный JSON, в порядке отправки)\n\n");
    for j in &tools_json {
        md.push_str("```json\n");
        md.push_str(j);
        md.push_str("\n```\n\n");
    }
    std::fs::write(&out, md).unwrap();
}
