//! The agent loop. It consumes [`LlmSource`] and [`ToolExec`], knows nothing
//! about HTTP or UI, and reports everything as [`LoopEvent`]s.

pub mod budget;
pub mod config;
pub mod context_usage;
pub mod cost;
pub mod diff;
pub mod effort_memory;
pub mod loop_;
pub mod memory;
pub mod orchestrator;
pub mod plan;
pub mod memory_store;
pub mod paths;
pub mod permissions;
mod persistent;
pub mod personality;
pub mod prompt;
pub mod registry;
mod repetition;
pub mod snapshots;
pub mod subagents;
pub mod task_notices;
pub mod toolcheck;
pub mod usage_history;
mod web_failure;

pub use budget::Budget;
pub use config::{
    AppConfig, BackendPreset, ColorTheme, OrchestratorPreset, OrchestratorSettings, ProviderProfile,
    RgbColor, RoleModelSpec, SamplingPreset, SubagentModelTarget, SubagentProfile, ThemeColors,
    ThemePalette, UpdateChannel,
};
pub use cost::{CostLedger, ProviderCost, UsageRole, UsageTotals};
pub use context_usage::{
    default_compact_threshold, resolved_compact_threshold, should_compact, CompactionInput,
    CompactionVerdict, ContextUsage,
};
pub use diff::unified;
pub use flashagent_llm::base64_encode;
pub use effort_memory::{EffortMemory, ModelBias, TurnOutcome};
pub use loop_::{
    collapse_failed_retry_tail, is_prompt, mark_cut_short, prepare_resume_after_error,
    stopped_by_user, AgentLoop, Compaction, Compactor, CutShort, Steer, CANCELLED_RESULT,
    PROGRESS_RECAP_INTERVAL, RETRY_AFTER_ERROR_NOTE, STOPPED_RESULT, DoneReason, LoopConfig,
    LoopError, LoopEvent, LlmSource, ToolExec, ToolOutput, WritePreview,
};
pub use memory_store::{
    backup_legacy, import_legacy, legacy_inventory, project_slug, remove_legacy_project_dir,
    split_generated, strip_legacy_index, Entry as MemoryEntry, Kind as MemoryEntryKind,
    LegacyEntry, LegacyInventory, MemoryError, Scope as MemoryScope, Store as MemoryStore, INDEX as MEMORY_INDEX,
};
pub use memory::context as memory_context;
pub use orchestrator::{
    OrchestratorConfig, OrchestratorRoleConfig, OrchestratorRunner, DELEGATE_EXECUTION_TOOL,
    ESCALATE_TO_PLANNER_TOOL,
};
pub use paths::{expand_home, is_test_runner, resolve_path};
pub use permissions::{
    is_local_host, is_local_ip, is_read_only_shell, parse_chain, path_is_inside, set_shell_dialect, url_host,
    ApprovalGate, ApprovalRequest, Category, Decision, DenyAllGate, PermissionMode, PermissionState,
    PermissionedTools, RuleSet, ShellDialect, Verdict,
};
pub use personality::{BaseStyle, Level as TraitLevel, Personality, Trait as PersonalityTrait};
pub use prompt::{build_system_prompt, OrchestratorPromptRole, PromptDetail, SystemPromptConfig};
pub use task_notices::{is_task_notice, NoticeInbox, TASK_NOTICE_NOTE, TASK_NOTICE_OPENING};
pub use web_failure::WebFailure;
pub use snapshots::{FilePreview, RewindReport, Rewindable, SnapshotStore};
pub use subagents::{
    AgentRole, ChildUsage, Mailbox, MessageTool, ResolvedSubagentLlm,
    SpawnRefused, SubagentControl, SubagentEvent, SubagentFinished, SubagentHandle, SubagentHost,
    SubagentLlmResolver, SubagentMessage, SubagentOutbound, SubagentResult,
    SubagentSpec, SubagentTool, SubagentToolFactory,
};
