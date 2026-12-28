//! Warms the server's prompt cache before the first message. The first request
//! has nothing cached: system prompt, tool schemas and memory are read from
//! scratch (34 s for 8.3k tokens on LM Studio with Gemma 4 E2B, 0.9 s once
//! cached). So the prefix is sent with a one-token answer while the user types:
//! at start, after `--resume`, after a switch of model, provider or voice. It is assembled
//! the way the agent loop assembles a turn, so the cached tokens match. Only
//! for a server on this machine or network: a hosted API bills the warm-up and
//! reads a prompt in a second anyway.

use super::*;
use std::hash::{Hash, Hasher};

/// System prompt (the voice example is quoted in it), history, and a one-token
/// opening user message. Memory is already inside the system prompt, so it is
/// not repeated here.
pub(crate) fn warm_messages(history: &[ChatMessage]) -> Vec<ChatMessage> {
    let mut messages: Vec<ChatMessage> = history.to_vec();
    messages.push(ChatMessage::user("hi"));
    messages
}

/// A model server on this machine or the local network. Anthropic and Gemini
/// are never local; an OpenAI-compatible server is local by what it runs
/// (LM Studio, llama.cpp) or by its address (vLLM on a LAN box). The same
/// question decides both what is worth warming and what the status line can
/// honestly claim about a time to first token.
pub(crate) fn nearby_server(endpoint: &flashagent_llm::Endpoint, kind: Option<flashagent_llm::thinking::ServerKind>) -> bool {
    use flashagent_llm::ApiProtocol;
    let local_address = || flashagent_core::url_host(&endpoint.url).is_some_and(|host| flashagent_core::is_local_host(&host));
    match endpoint.protocol {
        ApiProtocol::Anthropic | ApiProtocol::Gemini => false,
        ApiProtocol::Ollama => true,
        ApiProtocol::OpenAi => kind.is_some_and(|k| k.runs_local_models()) || local_address(),
    }
}

/// So the same prefix is not sent twice to the same server: after a switch
/// of provider it is another server's cache, even for a model of the same name.
fn prefix_key(server: &str, model: &str, messages: &[ChatMessage], specs: &[flashagent_llm::ToolSpec]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (server, model).hash(&mut h);
    for m in messages {
        (m.role as u8).hash(&mut h);
        m.content.hash(&mut h);
        m.reasoning.hash(&mut h);
        m.tool_call_id.hash(&mut h);
        for c in &m.tool_calls {
            (&c.id, &c.name, &c.args_json).hash(&mut h);
        }
        m.images.len().hash(&mut h);
    }
    for s in specs {
        (&s.name, &s.description, &s.parameters_json).hash(&mut h);
    }
    h.finish()
}

/// Drops a warm-up that is still in flight. A turn about to start reads this
/// same prefix itself, so a warm-up running alongside it is not a head start: on
/// a server with one slot it queues a second prefill in front of the one the
/// user is waiting for, and the wait is two prefills long.
fn abort_warm_task(warm: &mut Option<(u64, tokio::task::JoinHandle<bool>)>) {
    if let Some((_, task)) = warm.take() {
        task.abort();
    }
}

impl App {
    fn warm_key(&self, server: &str, perm: &'static PermissionedTools) -> (u64, Vec<ChatMessage>, Vec<flashagent_llm::ToolSpec>) {
        let messages = warm_messages(&self.history);
        let mut specs = perm.specs();
        // The turn sends its tools in this order too. In any other order the
        // warm-up warms a prefix the turn will not send, and the cache misses:
        // the request is paid for and buys nothing.
        flashagent_core::registry::ordered_specs(&mut specs);
        (prefix_key(server, &self.current_model, &messages, &specs), messages, specs)
    }

    /// Skipped when already sent or a turn has just read it.
    pub(crate) fn warm_prompt_cache(&mut self, source: &Arc<BackendSource>, perm: &'static PermissionedTools) {
        if !self.config.auto_warm_prompt_cache {
            // The setting was turned off while a warm-up was in flight: that
            // request is a bill of its own, so it does not run to the end.
            self.cancel_warm_prompt_cache();
            return;
        }
        if self.running || self.current_model.is_empty() || !nearby_server(&source.0.endpoint(), source.discovery_kind()) {
            return;
        }
        if let Some((_, task)) = self.warm_task.as_mut() {
            if !task.is_finished() {
                return;
            }
            // A failed warm-up (server not up yet) is retried.
            let failed = !matches!(futures::FutureExt::now_or_never(task), Some(Ok(true)));
            let key = self.warm_task.take().map(|(key, _)| key);
            if failed && self.cache_warm_key == key {
                self.cache_warm_key = None;
            }
        }
        let (key, messages, specs) = self.warm_key(&source.0.base_url(), perm);
        if self.cache_warm_key == Some(key) {
            return;
        }
        self.cache_warm_key = Some(key);
        let mut opts = build_turn_options(&self.config, &self.current_effort);
        opts.task = None;
        if source.flash_inference().is_some() && opts.custom_effort.as_deref().is_some_and(|e| e.eq_ignore_ascii_case("max")) {
            flashagent_core::config::apply_effort(&mut opts, "high");
        }
        opts.max_tokens = Some(1);
        // Under "auto" the thinking switch depends on the unwritten prompt, and some
        // templates put it in the system turn; the warm-up assumes a task.
        if matches!(
            opts.thinking,
            flashagent_llm::ThinkingEffort::Auto | flashagent_llm::ThinkingEffort::TgbotAuto
        ) {
            opts.thinking = flashagent_llm::ThinkingEffort::Medium;
        }
        let source = source.clone();
        self.warm_task = Some((
            key,
            tokio::spawn(async move {
                use futures::StreamExt;
                let Ok(mut stream) = source.turn_with_options(&messages, &specs, &opts).await else {
                    return false;
                };
                let mut ok = true;
                while let Some(event) = stream.next().await {
                    ok &= event.is_ok();
                }
                ok
            }),
        ));
    }

    /// A turn reads the prefix anyway; warming it first just costs a second
    /// prefill.
    pub(crate) fn cancel_warm_prompt_cache(&mut self) {
        abort_warm_task(&mut self.warm_task);
    }

    /// The next request's prefix is already cached after a turn.
    pub(crate) fn note_prompt_cached(&mut self, source: &BackendSource, perm: &'static PermissionedTools) {
        self.cache_warm_key = Some(self.warm_key(&source.0.base_url(), perm).0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_warm_up_in_flight_is_dropped_when_the_turn_starts() {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let mut warm: Option<(u64, tokio::task::JoinHandle<bool>)> = Some((
            7,
            tokio::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                let _ = tx.send(());
                true
            }),
        ));
        abort_warm_task(&mut warm);
        assert!(warm.is_none(), "the task handle was left behind");
        // What matters is the second prefill stopping, not a handle being dropped:
        // a task that ran to its end would have sent on the channel before it closed.
        assert!(rx.await.is_err(), "the warm-up finished its prefill after the turn started");
    }

    #[test]
    fn dropping_a_warm_up_with_nothing_running_is_harmless() {
        let mut warm: Option<(u64, tokio::task::JoinHandle<bool>)> = None;
        abort_warm_task(&mut warm);
        assert!(warm.is_none());
    }

    #[test]
    fn only_a_server_nearby_is_warmed() {
        use flashagent_llm::{ApiProtocol, Endpoint};
        let warm = |protocol, url: &str| nearby_server(&Endpoint::new(protocol, url, None), None);
        assert!(warm(ApiProtocol::OpenAi, "http://localhost:1234/v1"));
        assert!(warm(ApiProtocol::OpenAi, "http://192.168.1.20:8000/v1"), "vLLM on a LAN box");
        assert!(warm(ApiProtocol::Ollama, "http://gpu-box:11434"));
        assert!(!warm(ApiProtocol::OpenAi, "https://openrouter.ai/api/v1"), "billed, and fast anyway");
        assert!(!warm(ApiProtocol::Anthropic, "https://api.anthropic.com"));
        assert!(!warm(ApiProtocol::Gemini, "http://localhost:8080"), "a tunnel to Google is still Google");
        let tunnelled = Endpoint::new(ApiProtocol::OpenAi, "https://llm.example.com/v1", None);
        assert!(nearby_server(&tunnelled, Some(flashagent_llm::thinking::ServerKind::LmStudio)), "LM Studio behind a proxy caches all the same");
    }

    #[test]
    fn a_fresh_session_warms_the_system_prompt_with_the_voice_in_it() {
        let history = vec![ChatMessage::system("SYSTEM\n\nVOICE EXAMPLE")];
        let m = warm_messages(&history);
        let contents: Vec<&str> = m.iter().map(|m| m.content.as_str()).collect();
        assert_eq!(contents, ["SYSTEM\n\nVOICE EXAMPLE", "hi"]);
    }

    #[test]
    fn memory_is_not_repeated_as_a_user_turn_when_warming() {
        let history = vec![ChatMessage::system("SYSTEM\n\nMEMORY")];
        let warmed = warm_messages(&history);
        assert_eq!(warmed[0].content, "SYSTEM\n\nMEMORY");
        assert_eq!(warmed.last().unwrap().content, "hi");
        assert_eq!(warmed.len(), 2, "nothing between the system prompt and the opener: {warmed:?}");
    }

    #[test]
    fn a_resumed_session_warms_all_of_it() {
        let history = vec![ChatMessage::system("S\n\nMEMORY"), ChatMessage::user("hello"), ChatMessage::assistant("hi there")];
        let m = warm_messages(&history);
        assert_eq!(m.len(), 4);
        assert_eq!(m[1].content, "hello");
        assert_eq!(m[2].content, "hi there");
        assert_eq!(m[3].content, "hi");
    }

    #[test]
    fn a_change_of_model_voice_or_history_is_a_new_prefix() {
        let h = vec![ChatMessage::system("S")];
        let base = prefix_key("s", "m", &warm_messages(&h), &[]);
        assert_eq!(base, prefix_key("s", "m", &warm_messages(&h), &[]));
        assert_ne!(base, prefix_key("s", "other", &warm_messages(&h), &[]));
        assert_ne!(base, prefix_key("another server", "m", &warm_messages(&h), &[]), "a provider switch warms the new server");
        // The voice lives in the system prompt now: a change of voice changes
        // the warmed prefix through its content.
        let voiced = vec![ChatMessage::system("S\n\nYOUR VOICE:\nfriendly")];
        assert_ne!(base, prefix_key("s", "m", &warm_messages(&voiced), &[]));
        let mut longer = h.clone();
        longer.push(ChatMessage::user("x"));
        assert_ne!(base, prefix_key("s", "m", &warm_messages(&longer), &[]));
    }
}
