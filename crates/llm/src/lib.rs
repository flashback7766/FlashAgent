//! The model client and its protocols: OpenAI-compatible, Anthropic, Gemini
//! and Ollama. Every tool-call wire format (native, Hermes XML, `[TOOL_CALLS]`,
//! bare JSON) is normalized into one [`ToolCall`]; JSON repair runs before
//! parsing.

pub mod encoding;
pub mod limits;
pub mod protocol;
mod persistent;
pub use persistent::{FlashInference, TaskEvent, TaskWindow};
pub mod repair;
pub mod types;
pub mod thinking;
pub mod tokenizer;

mod anthropic;
mod catalog;
mod client;
mod gemini;
mod ollama;
mod openai;
mod responses;
mod parse;
mod text_tools;

pub use client::{Client, EventStream};
pub use encoding::base64_encode;
pub use protocol::{ApiProtocol, Endpoint};
pub use parse::{is_complete_json, TextToolScanner, ScannerEvent};
pub use repair::{effective_args, repair_json};
pub use thinking::{DiscoveredModel, ModelLimits, ServerDiscovery, ThinkingProfile, ThinkingProtocol};
pub use tokenizer::{
    count_tokens, load_measurements, measurement_of, measurements_path, note_measured, save_measurements,
};
pub use types::{ChatMessage, CompletionMeasurement, FinishReason, LlmError, LlmEvent, MtpStats, Role, ThinkingEffort, ToolCall, ToolPreview, ToolSpec, TurnOptions, Usage};

use async_trait::async_trait;
use futures::stream::BoxStream;

#[async_trait]
pub trait LlmBackend: Send + Sync {
    fn name(&self) -> &str;

    /// Tool results travel inside `messages` with [`Role::Tool`].
    async fn stream(
        &self,
        messages: &[ChatMessage],
        tools: &[ToolSpec],
    ) -> Result<BoxStream<'static, Result<LlmEvent, LlmError>>, LlmError>;

    async fn stream_with_options(
        &self,
        messages: &[ChatMessage],
        tools: &[ToolSpec],
        _options: &TurnOptions,
    ) -> Result<BoxStream<'static, Result<LlmEvent, LlmError>>, LlmError> {
        self.stream(messages, tools).await
    }
}
