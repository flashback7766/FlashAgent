use serde_json::Value;

use crate::repair::{is_whole_json, repair_json};
use crate::types::{FinishReason, LlmError, LlmEvent};

/// Server-sent events as the standard reads them: a line ends at CRLF, LF or
/// a lone CR (servers mix them), an empty line ends the event, its `data:`
/// lines are joined with newlines, `event:` names the event, and comments
/// (`: OPENROUTER PROCESSING`) and other fields (`id:`, `retry:`) are skipped.
/// `[DONE]` is returned as the payload `"[DONE]"`. Each byte is looked at once,
/// however the body is cut into chunks.
#[derive(Default)]
pub struct SseDecoder {
    /// An unfinished line.
    line: Vec<u8>,
    /// The `event` name of the event being read, if set.
    event: Option<String>,
    /// The `data` of the event being read; bytes, so a character cut
    /// between two chunks is whole again before it is decoded.
    data: Vec<u8>,
    has_data: bool,
    /// The last chunk ended in CR: an LF opening the next one is the same break.
    after_cr: bool,
    seen_line: bool,
}

impl SseDecoder {
    pub fn feed(&mut self, chunk: &[u8]) -> Result<Vec<(Option<String>, String)>, LlmError> {
        let mut out = Vec::new();
        let mut rest = chunk;
        if std::mem::take(&mut self.after_cr) {
            if let Some(stripped) = rest.strip_prefix(b"\n") {
                rest = stripped;
            } else if rest.is_empty() {
                self.after_cr = true;
            }
        }
        while let Some(end) = rest.iter().position(|&b| b == b'\n' || b == b'\r') {
            if self.line.len().saturating_add(end) > crate::client::MAX_FRAME_BYTES {
                self.reset_frame();
                return Err(LlmError::Stream("SSE frame exceeded the byte limit".into()));
            }
            if self.line.is_empty() {
                self.take_line(&rest[..end], &mut out)?;
            } else {
                let mut line = std::mem::take(&mut self.line);
                line.extend_from_slice(&rest[..end]);
                let res = self.take_line(&line, &mut out);
                line.clear();
                self.line = line;
                res?;
            }
            let cr = rest[end] == b'\r';
            rest = &rest[end + 1..];
            if cr {
                match rest.first() {
                    Some(b'\n') => rest = &rest[1..],
                    None => self.after_cr = true,
                    Some(_) => {}
                }
            }
        }
        if self.line.len().saturating_add(rest.len()) > crate::client::MAX_FRAME_BYTES {
            self.reset_frame();
            return Err(LlmError::Stream("SSE frame exceeded the byte limit".into()));
        }
        self.line.extend_from_slice(rest);
        Ok(out)
    }

    /// The body has ended: an event the server did not close with an empty
    /// line is still delivered.
    pub fn finish(&mut self) -> Result<Vec<(Option<String>, String)>, LlmError> {
        let mut out = Vec::new();
        let line = std::mem::take(&mut self.line);
        if !line.is_empty() {
            self.take_line(&line, &mut out)?;
        }
        self.dispatch(&mut out);
        Ok(out)
    }

    fn reset_frame(&mut self) {
        self.line.clear();
        self.event = None;
        self.data.clear();
        self.has_data = false;
    }

    fn take_line(&mut self, line: &[u8], out: &mut Vec<(Option<String>, String)>) -> Result<(), LlmError> {
        let line = if std::mem::replace(&mut self.seen_line, true) { line } else { line.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(line) };
        if line.is_empty() {
            self.dispatch(out);
            return Ok(());
        }
        let (field, value) = match line.iter().position(|&b| b == b':') {
            Some(0) => return Ok(()),
            Some(colon) => (&line[..colon], &line[colon + 1..]),
            None => (line, &line[line.len()..]),
        };
        let value = value.strip_prefix(b" ").unwrap_or(value);
        match field {
            b"event" => {
                self.event = Some(String::from_utf8_lossy(value).into_owned());
            }
            b"data" => {
                if self.data.len().saturating_add(value.len()).saturating_add(1) > crate::client::MAX_FRAME_BYTES {
                    self.event = None;
                    self.data.clear();
                    self.has_data = false;
                    return Err(LlmError::Stream("SSE event exceeded the byte limit".into()));
                }
                if self.has_data {
                    self.data.push(b'\n');
                }
                self.data.extend_from_slice(value);
                self.has_data = true;
            }
            _ => {}
        }
        Ok(())
    }

    fn dispatch(&mut self, out: &mut Vec<(Option<String>, String)>) {
        let event = self.event.take();
        if !std::mem::take(&mut self.has_data) {
            return;
        }
        let data = std::mem::take(&mut self.data);
        if !data.is_empty() {
            let payload = String::from_utf8(data).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
            out.push((event, payload));
        }
    }
}

/// OpenAI stream chunks into events, whatever the server copied them from.
/// Strings are moved out of the parsed chunk, not copied.
#[derive(Default)]
pub struct ChunkParser {
    tool_ids: Vec<Option<String>>,
    tool_names: Vec<Option<String>>,
    /// The arguments gathered so far, so a call without an `index` is only
    /// told apart from the previous one by its name once that one is whole.
    tool_args: Vec<String>,
    thought: ThoughtTags,
    /// Readers stop at the first `Done`, so there is only one: a finish
    /// reason followed by `[DONE]` must not end the stream twice.
    done: bool,
    /// A frame arrived that could not be read and no readable frame has come
    /// since. Whatever it carried may be the finish reason, so a terminal
    /// inferred after it (`[DONE]`) cannot be called a clean stop.
    lost: bool,
}

const THINK_OPEN: &str = "<think>";
const THOUGHT_OPEN: &str = "<thought>";

#[derive(Clone, Copy, PartialEq, Eq)]
enum TagKind {
    Think,
    Thought,
}

impl TagKind {
    const fn open(self) -> &'static str {
        match self {
            TagKind::Think => THINK_OPEN,
            TagKind::Thought => THOUGHT_OPEN,
        }
    }

    const fn close(self) -> &'static str {
        match self {
            TagKind::Think => "</think>",
            TagKind::Thought => "</thought>",
        }
    }
}

/// The calls a turn may have at once, and the bound on the slots a call may
/// be given: an index below the cap is the slot of its call, and a mangled
/// index gets one of the slots above the cap. The same mangled index must
/// always get the same slot, or the fragments of one call would be told
/// apart, and the table must not grow with the fragments.
const MAX_TOOL_INDEX: usize = 64;

/// Models write inline reasoning between `<think>...</think>` or
/// `<thought>...</thought>`, besides or instead of marking chunks as thought.
/// The tags are never shown, and what is between them is reasoning. Tags
/// inside markdown fenced code blocks (```` ``` ```` at line start) are
/// ignored so code examples are never treated as thinking. Text marked as
/// thought is reasoning whole, but its tags still count: a model may open one
/// there and close it at the start of its answer. Such a tag only ends at its
/// close, and the unmarked text before that is still the answer, so a close
/// that never comes cannot swallow it.
#[derive(Default)]
pub(crate) struct ThoughtTags {
    state: Tagged,
    /// A partial tag or fence prefix cut between two pieces, waiting for the
    /// rest, and whether it came in marked text.
    carry: String,
    carry_marked: bool,
    /// Whether unmarked answer text is currently inside a markdown ``` fence.
    fence_open: bool,
    mid_line: bool,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Tagged {
    #[default]
    Answer,
    Thought(TagKind),
    /// Opened in text marked as thought.
    OpenedInThought(TagKind),
}

fn find_line_start_fence(s: &str, mid_line: bool) -> Option<usize> {
    let bytes = s.as_bytes();
    if !mid_line && bytes.starts_with(b"```") {
        return Some(0);
    }
    let mut offset = 0;
    while let Some(nl) = s[offset..].find('\n') {
        let next = offset + nl + 1;
        if bytes[next..].starts_with(b"```") {
            return Some(next);
        }
        offset = next;
    }
    None
}

fn trailing_fence_prefix(s: &str, mid_line: bool) -> usize {
    let tail = match s.rfind('\n') {
        Some(nl) => &s[nl + 1..],
        None if !mid_line => s,
        None => return 0,
    };
    if tail == "`" || tail == "``" {
        tail.len()
    } else {
        0
    }
}

fn trailing_tag_prefix(s: &str, tags: &[&str]) -> usize {
    let mut keep = 0usize;
    for tag in tags {
        for n in (1..tag.len()).rev() {
            if s.ends_with(&tag[..n]) {
                keep = keep.max(n);
                break;
            }
        }
    }
    keep
}

impl ThoughtTags {
    pub(crate) fn split(&mut self, text: String, marked: bool, events: &mut Vec<LlmEvent>) {
        if text.is_empty() {
            return;
        }
        if self.state == Tagged::Answer
            && !self.fence_open
            && self.carry.is_empty()
            && !text.contains('<')
            && (marked || !text.contains('`'))
        {
            if !marked {
                self.mid_line = !text.ends_with('\n');
            }
            events.push(if marked { LlmEvent::ReasoningDelta(text) } else { LlmEvent::TextDelta(text) });
            return;
        }
        if marked != self.carry_marked {
            self.flush(events);
        }
        let joined = std::mem::take(&mut self.carry) + &text;
        let mut rest = joined.as_str();
        loop {
            if rest.is_empty() {
                self.carry_marked = marked;
                return;
            }
            match self.state {
                Tagged::Answer => {
                    if !marked && self.fence_open {
                        match find_line_start_fence(rest, self.mid_line) {
                            Some(pos) => {
                                let end = pos + 3;
                                self.emit(&rest[..end], false, events);
                                self.fence_open = false;
                                rest = &rest[end..];
                            }
                            None => {
                                let keep = trailing_fence_prefix(rest, self.mid_line);
                                let cut = rest.len() - keep;
                                self.emit(&rest[..cut], false, events);
                                self.carry = rest[cut..].to_string();
                                self.carry_marked = false;
                                return;
                            }
                        }
                        continue;
                    }
                    let fence_pos = if marked { None } else { find_line_start_fence(rest, self.mid_line) };
                    let tag_match = [TagKind::Think, TagKind::Thought]
                        .into_iter()
                        .filter_map(|k| rest.find(k.open()).map(|at| (at, k)))
                        .min_by_key(|(at, _)| *at);
                    match (fence_pos, tag_match) {
                        (Some(fpos), Some((tpos, _))) if fpos < tpos => {
                            let end = fpos + 3;
                            self.emit(&rest[..end], false, events);
                            self.fence_open = true;
                            rest = &rest[end..];
                        }
                        (Some(fpos), None) => {
                            let end = fpos + 3;
                            self.emit(&rest[..end], false, events);
                            self.fence_open = true;
                            rest = &rest[end..];
                        }
                        (_, Some((tpos, kind))) => {
                            self.emit(&rest[..tpos], marked, events);
                            self.state = if marked {
                                Tagged::OpenedInThought(kind)
                            } else {
                                Tagged::Thought(kind)
                            };
                            rest = &rest[tpos + kind.open().len()..];
                        }
                        (None, None) => {
                            let mut keep = trailing_tag_prefix(rest, &[THINK_OPEN, THOUGHT_OPEN]);
                            if !marked {
                                keep = keep.max(trailing_fence_prefix(rest, self.mid_line));
                            }
                            let cut = rest.len() - keep;
                            self.emit(&rest[..cut], marked, events);
                            self.carry = rest[cut..].to_string();
                            self.carry_marked = marked;
                            return;
                        }
                    }
                }
                Tagged::Thought(kind) | Tagged::OpenedInThought(kind) => {
                    let close = kind.close();
                    match rest.find(close) {
                        Some(at) => {
                            self.emit(&rest[..at], marked, events);
                            self.state = Tagged::Answer;
                            if !marked {
                                self.mid_line = false;
                            }
                            rest = &rest[at + close.len()..];
                        }
                        None => {
                            let keep = trailing_tag_prefix(rest, &[close]);
                            let cut = rest.len() - keep;
                            self.emit(&rest[..cut], marked, events);
                            self.carry = rest[cut..].to_string();
                            self.carry_marked = marked;
                            return;
                        }
                    }
                }
            }
        }
    }

    /// Before whatever comes next, and at the end: a held `<` or `` ` `` was just text.
    pub(crate) fn flush(&mut self, events: &mut Vec<LlmEvent>) {
        let carry = std::mem::take(&mut self.carry);
        self.emit(&carry, self.carry_marked, events);
    }

    fn emit(&mut self, piece: &str, marked: bool, events: &mut Vec<LlmEvent>) {
        if piece.is_empty() {
            return;
        }
        if marked || matches!(self.state, Tagged::Thought(_)) {
            events.push(LlmEvent::ReasoningDelta(piece.to_string()));
        } else {
            self.mid_line = !piece.ends_with('\n');
            events.push(LlmEvent::TextDelta(piece.to_string()));
        }
    }
}

impl ChunkParser {
    /// At the end, a held `<` was just text.
    fn flush_carry(&mut self, events: &mut Vec<LlmEvent>) {
        self.thought.flush(events);
    }

    /// The decoder's whole frame path, kept for the tests: the production
    /// reader hands parsed values to [`Self::feed_value`] through its own
    /// stream, and only a test starts from a raw payload.
    #[cfg(test)]
    pub(crate) fn feed(&mut self, payload: &str) -> Vec<LlmEvent> {
        let mut events = Vec::new();
        if payload.trim() == "[DONE]" {
            self.end(&mut events);
        } else if let Ok(v) = serde_json::from_str::<Value>(payload) {
            self.feed_value(v, &mut events);
        } else {
            // A frame that will not parse may be the one that said why the
            // answer ended, so the end of the stream stops being trustworthy.
            self.lost = true;
        }
        events
    }

    /// The body ended without `[DONE]` or a finish reason: a held `<` was text.
    pub fn finish(&mut self) -> Vec<LlmEvent> {
        let mut events = Vec::new();
        self.flush_carry(&mut events);
        events
    }

    /// Whether a finish reason or `[DONE]` has been seen. Without one the body
    /// stopped mid-answer, however much of it was readable.
    pub(crate) fn saw_terminal(&self) -> bool {
        self.done
    }

    /// A frame the reader could not parse. Everything it carried may be gone,
    /// including the reason the answer ended, so a terminal inferred after it
    /// cannot be called a clean stop.
    pub(crate) fn note_lost_frame(&mut self) {
        self.lost = true;
    }

    /// `[DONE]`.
    pub(crate) fn end(&mut self, events: &mut Vec<LlmEvent>) {
        self.flush_carry(events);
        // The reason the answer ended is unverified and may be unreadable, and
        // the body does not get a second chance to say it. Saying `Stop` here
        // would tell the caller the turn is whole when it may be cut in half,
        // and a tool call whose arguments were in that frame would then run
        // `repair_json`'d. Left un-terminated, the reader reports it.
        if self.lost {
            self.lost = false;
            return;
        }
        self.finish_with(FinishReason::Stop, events);
    }

    fn finish_with(&mut self, reason: FinishReason, events: &mut Vec<LlmEvent>) {
        if std::mem::replace(&mut self.done, true) {
            return;
        }
        // Some servers say `stop` after calling tools.
        let reason = if reason == FinishReason::Stop && self.tool_names.iter().any(Option::is_some) { FinishReason::ToolUse } else { reason };
        events.push(LlmEvent::Done(reason));
    }

    /// One chunk, already parsed.
    pub(crate) fn feed_value(&mut self, mut v: Value, events: &mut Vec<LlmEvent>) {
        // A readable frame means the answer went on after the unreadable one,
        // which is a gateway's stray keepalive rather than a lost end. Owned
        // here rather than in [`Self::feed`] because not every reader parses
        // the payload itself: the OpenAI reader does, and calls this directly.
        self.lost = false;
        let mtp = v.get("stats").or_else(|| v.get("speculative_stats")).and_then(|s| {
            let total = s.get("total_draft_tokens_count")
                .or_else(|| s.get("total_draft_tokens"))
                .or_else(|| s.get("draft_tokens"))
                .and_then(Value::as_u64)?;
            let accepted = s.get("accepted_draft_tokens_count")
                .or_else(|| s.get("accepted_draft_tokens"))
                .or_else(|| s.get("accepted_tokens"))
                .and_then(Value::as_u64)?;
            Some(crate::types::MtpStats { total_draft_tokens: total, accepted_draft_tokens: accepted })
        });

        let timings = v.get("timings").filter(|t| t.is_object()).and_then(|t| {
            let cache_n = t.get("cache_n").and_then(Value::as_i64)?;
            let prompt_n = t.get("prompt_n").and_then(Value::as_i64).unwrap_or(0);
            Some((prompt_n + cache_n, cache_n))
        });

        let usage_at = events.len();
        // Groq puts the usage of its last chunk under `x_groq`.
        let usage = v.get("usage").filter(|u| u.is_object()).or_else(|| v.pointer("/x_groq/usage").filter(|u| u.is_object()));
        if let Some(usage) = usage {
            let mut prompt = usage.get("prompt_tokens").and_then(Value::as_i64);
            let completion = usage.get("completion_tokens").and_then(Value::as_i64);
            // Cached tokens by provider: OpenAI, OpenRouter, Gemini, xAI, vLLM use
            // `prompt_tokens_details.cached_tokens`; DeepSeek `prompt_cache_hit_tokens`;
            // Anthropic-style `cache_read_input_tokens`; llama.cpp `timings`.
            // Each source is checked on its own: a value of the wrong type in one
            // of them must not hide the number in the next.
            let cache_read = usage.get("cache_read_input_tokens").and_then(Value::as_i64).filter(|n| *n >= 0);
            let cache_written = usage.get("cache_creation_input_tokens").and_then(Value::as_i64).filter(|n| *n >= 0);
            let openai_cached = usage
                .get("prompt_tokens_details")
                .and_then(|d| d.get("cached_tokens"))
                .and_then(Value::as_i64)
                .or_else(|| usage.get("cached_tokens").and_then(Value::as_i64))
                .or_else(|| usage.get("prompt_cache_hit_tokens").and_then(Value::as_i64));
            let cached = openai_cached
                .or(cache_read)
                .or_else(|| timings.map(|(_, cached)| cached));
            // OpenAI gateways (LiteLLM, OpenRouter, etc.) already include cached
            // tokens inside `prompt_tokens` even when forwarding Anthropic's
            // `cache_read_input_tokens`. Only add cache fields when the usage is
            // Anthropic-style (`input_tokens`) or when `prompt_tokens` is smaller
            // than the cache counts (proving uncached-only reporting).
            let anthropic_style = usage.get("input_tokens").is_some() && openai_cached.is_none();
            let total_tokens = usage.get("total_tokens").and_then(Value::as_i64).filter(|n| *n >= 0);
            let total_matches_prompt = matches!((prompt, completion, total_tokens), (Some(p), Some(c), Some(t)) if p.saturating_add(c) == t);
            if let Some(p) = prompt.filter(|n| *n >= 0) {
                let read = cache_read.unwrap_or(0);
                let written = cache_written.unwrap_or(0);
                let extra = read.saturating_add(written);
                if extra > 0
                    && !total_matches_prompt
                    && (anthropic_style || p < read || (openai_cached.is_none() && p < written))
                {
                    prompt = Some(p.saturating_add(extra));
                }
            }
            let mtp = mtp.or_else(|| {
                let details = usage.get("completion_tokens_details")?;
                let accepted = details.get("accepted_prediction_tokens").and_then(Value::as_u64)?;
                let rejected = details.get("rejected_prediction_tokens").and_then(Value::as_u64).unwrap_or(0);
                Some(crate::types::MtpStats { total_draft_tokens: accepted + rejected, accepted_draft_tokens: accepted })
            });
            // OpenRouter prices the turn itself: it has already applied the
            // model rate, the provider and the cache discount, so a number
            // computed here from token counts would be a different, wrong
            // number. Absent means the server does not price anything.
            let cost = usage
                .get("cost")
                .or_else(|| usage.get("cost_usd"))
                .and_then(|c| c.as_f64().filter(|v| v.is_finite() && *v >= 0.0));
            // What the provider behind the gateway charged, when it says.
            let cost_details = usage.get("cost_details").and_then(|d| {
                let upstream_cost = d.get("upstream_inference_cost").and_then(Value::as_f64);
                upstream_cost.is_some().then_some(crate::types::CostDetails { upstream_cost })
            });
            // OpenCode's gateway counts every request against the plan's
            // monthly allowance and says how much, in dollars at official
            // prices: a subscription sends no per-turn cost, so this is the
            // figure that was spent.
            let allowance = crate::types::allowance_in(usage);
            // The thinking inside the completion, where the API counts it apart.
            let reasoning = usage
                .get("completion_tokens_details")
                .and_then(|d| d.get("reasoning_tokens"))
                .and_then(Value::as_i64)
                .or_else(|| usage.get("reasoning_tokens").and_then(Value::as_i64))
                .filter(|n| *n >= 0);
            events.push(LlmEvent::Usage(crate::types::Usage {
                prompt,
                completion,
                cached,
                cache_written,
                reasoning,
                mtp,
                cost,
                cost_details,
                allowance,
                ..Default::default()
            }));
        } else if let Some((prompt, cached)) = timings {
            events.push(LlmEvent::Usage(crate::types::Usage {
                prompt: Some(prompt),
                completion: None,
                cached: Some(cached),
                mtp,
                cost: None, cost_details: None,
                ..Default::default()
            }));
        } else if let Some(m) = mtp {
            events.push(LlmEvent::Usage(crate::types::Usage {
                prompt: None,
                completion: None,
                cached: None,
                mtp: Some(m),
                cost: None, cost_details: None,
                ..Default::default()
            }));
        }

        let usage = events.split_off(usage_at);
        if let Some(choices) = v.get_mut("choices").and_then(Value::as_array_mut) {
            for choice in choices {
                // A reply that was not streamed has a message instead of a delta.
                let key = if choice.get("delta").is_some() { "delta" } else { "message" };
                if let Some(delta) = choice.get_mut(key) {
                    self.delta(delta, events);
                }
                if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str).filter(|r| !r.is_empty()) {
                    self.flush_carry(events);
                    self.finish_with(finish_reason(reason), events);
                }
            }
        }
        for event in usage {
            if let LlmEvent::Usage(usage) = event {
                events.push(LlmEvent::Usage(usage.normalized()));
            }
        }
    }

    fn delta(&mut self, delta: &mut Value, events: &mut Vec<LlmEvent>) {
        // `"reasoning_content": null` beside a real `"reasoning"` is common, and
        // OpenRouter repeats its `reasoning` in `reasoning_details`.
        let reasoning = ["reasoning_content", "reasoning"]
            .iter()
            .find_map(|k| match delta.get_mut(*k) {
                Some(Value::String(s)) if !s.is_empty() => Some(std::mem::take(s)),
                _ => None,
            })
            .or_else(|| delta.get("reasoning_details").map(reasoning_details_text).filter(|t| !t.is_empty()));
        if let Some(reasoning) = reasoning {
            events.push(LlmEvent::ReasoningDelta(reasoning));
        }
        let marked_thought = delta.pointer("/extra_content/google/thought").and_then(Value::as_bool) == Some(true);
        match delta.get_mut("content").map(Value::take) {
            Some(Value::String(text)) => self.content(text, marked_thought, events),
            // Mistral's reasoning models send parts: `thinking` ones, then `text`.
            Some(Value::Array(parts)) => {
                for mut part in parts {
                    match part.get_mut("thinking").map(Value::take) {
                        Some(thinking) => {
                            let text = match thinking {
                                Value::String(s) => s,
                                other => reasoning_details_text(&other),
                            };
                            if !text.is_empty() {
                                events.push(LlmEvent::ReasoningDelta(text));
                            }
                        }
                        None => {
                            if let Some(Value::String(text)) = part.get_mut("text").map(Value::take) {
                                self.content(text, marked_thought, events);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        if let Some(Value::Array(calls)) = delta.get_mut("tool_calls").map(Value::take) {
            for call in calls {
                self.tool_call(call, events);
            }
        }
        // The API before tools: one call, no id.
        if let Some(function) = delta.get_mut("function_call").map(Value::take).filter(Value::is_object) {
            let mut call = serde_json::Map::new();
            call.insert("index".into(), Value::from(0));
            call.insert("function".into(), function);
            self.tool_call(Value::Object(call), events);
        }
    }

    fn content(&mut self, text: String, marked_thought: bool, events: &mut Vec<LlmEvent>) {
        self.thought.split(text, marked_thought, events);
    }

    fn tool_call(&mut self, mut call: Value, events: &mut Vec<LlmEvent>) {
        let non_empty = |v: Option<Value>| match v {
            Some(Value::String(s)) if !s.is_empty() => Some(s),
            _ => None,
        };
        let fresh_id = non_empty(call.get_mut("id").map(Value::take));
        let mut function = call.get_mut("function").map(Value::take).unwrap_or(Value::Null);
        let fresh_name = non_empty(function.get_mut("name").map(Value::take));
        let index = match call.get("index").and_then(Value::as_u64) {
            // A garbage index must not grow the table without bound, and the
            // same garbage index must always land in the same slot: a call
            // that arrives in fragments is one call, not one per fragment.
            //
            // An index below the cap is the slot of its call. An index above
            // it is broken, and gets one of the slots above the cap, chosen
            // by its low bits: the same broken index always meets itself,
            // and the table stops at twice the cap. Two broken indices a
            // whole cap apart (100 and 164, say) do share a slot: a
            // collision that needs a server numbering two calls sixty-four
            // apart and both wrongly, which no smaller table can avoid
            // while keeping the bound.
            Some(i) => {
                let i = i as usize;
                if i < MAX_TOOL_INDEX {
                    i
                } else {
                    MAX_TOOL_INDEX + (i % MAX_TOOL_INDEX)
                }
            }
            // Gemini leaves `index` out. A call begins with its name: under a new id,
            // or without one after a call that already has its name. A call whose
            // arguments are still being written is the same call, however often the
            // server repeats its name. A call that never received arguments is not
            // one being written: a fragment repeats the name it carries, so a
            // different name with nothing to append to is the next call.
            None => match self.tool_ids.len().checked_sub(1) {
                None => 0,
                Some(last) => {
                    let same_id = fresh_id.is_some() && self.tool_ids[last] == fresh_id;
                    let distinct_id = fresh_id.is_some()
                        && self.tool_ids[last].as_deref().is_some_and(|prev| !prev.is_empty() && Some(prev) != fresh_id.as_deref());
                    let settled = if self.tool_args[last].trim().is_empty() {
                        distinct_id || fresh_name.as_deref() != self.tool_names[last].as_deref()
                    } else {
                        is_whole_json(&self.tool_args[last])
                    };
                    let begins = fresh_name.is_some()
                        && !same_id
                        && (fresh_id.is_some() || self.tool_names[last].is_some())
                        && settled;
                    last + usize::from(begins)
                }
            },
        };
        while self.tool_ids.len() <= index {
            self.tool_ids.push(None);
            self.tool_names.push(None);
            self.tool_args.push(String::new());
        }
        // An empty id or name in a later chunk is absent, not a rename.
        let id = fresh_id.or_else(|| self.tool_ids[index].clone().filter(|id| !id.is_empty()));
        self.tool_ids[index] = Some(id.clone().unwrap_or_default());
        let name = fresh_name.or_else(|| self.tool_names[index].clone());
        self.tool_names[index].clone_from(&name);
        // Ollama and older vLLM send arguments as an object, not a string.
        let args_delta = match function.get_mut("arguments").map(Value::take) {
            Some(Value::String(s)) => s,
            Some(Value::Null) | None => String::new(),
            Some(other) => other.to_string(),
        };
        self.tool_args[index].push_str(&args_delta);
        events.push(LlmEvent::ToolCallDelta { index, id, name, args_delta });
    }
}

/// OpenRouter's `reasoning_details` and Mistral's thinking parts: a list of
/// pieces with `text` (or `summary`); encrypted ones have neither.
fn reasoning_details_text(details: &Value) -> String {
    let Some(items) = details.as_array() else { return String::new() };
    let mut text = String::new();
    for item in items {
        if let Some(piece) = item.get("text").or_else(|| item.get("summary")).and_then(Value::as_str) {
            text.push_str(piece);
        }
    }
    text
}

fn finish_reason(finish: &str) -> FinishReason {
    match finish {
        "tool_calls" | "function_call" | "tool_use" => FinishReason::ToolUse,
        "length" | "max_tokens" | "max_output_tokens" | "MAX_TOKENS" => FinishReason::Length,
        _ => FinishReason::Stop,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ScannerEvent {
    Text(String),
    ToolCall {
        name: String,
        /// Repaired JSON.
        args_json: String,
        /// The markup as written, so a rejected call can be put back as text.
        raw: String,
    },
}

/// Tool calls embedded in text, for models without native tool calling:
/// Hermes `<tool_call>`, Mistral `[TOOL_CALLS]`, or bare JSON with a `"name"`.
/// Anything inside a ``` fence is display text; fence state is kept across
/// deltas.
#[derive(Default)]
pub struct TextToolScanner {
    buf: String,
    fence_open: bool,
    mid_line: bool,
    /// A call block the buffer starts with and that has not closed yet.
    open: Option<OpenBlock>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BlockKind {
    Hermes,
    Mistral,
    CallFence,
    Bare,
}

/// How far an open call block has been read, so each delta is checked for
/// its close from there. Read from its start every time, a long call (a
/// file written through `write_file`) cost time quadratic in its length.
struct OpenBlock {
    kind: BlockKind,
    scanned: usize,
    balance: Balance,
}

impl OpenBlock {
    fn new(kind: BlockKind, buf: &str) -> Self {
        let mut block = OpenBlock { kind, scanned: 0, balance: Balance::default() };
        let from = match kind {
            BlockKind::Mistral => START_MISTRAL.len(),
            BlockKind::CallFence => START_CALL_FENCE.len(),
            BlockKind::Hermes | BlockKind::Bare => 0,
        };
        block.scanned = from.min(buf.len());
        block.closes(buf);
        block
    }

    /// Whether what `buf` gained since the last look closes the block.
    fn closes(&mut self, buf: &str) -> bool {
        let closed = match self.kind {
            BlockKind::Hermes => {
                let mut from = self.scanned.saturating_sub(END_HERMES.len() - 1).max(START_HERMES.len()).min(buf.len());
                while !buf.is_char_boundary(from) {
                    from -= 1;
                }
                buf[from..].contains(END_HERMES)
            }
            BlockKind::CallFence => {
                let mut from = self.scanned.saturating_sub(CALL_FENCE_END.len() - 1).max(START_CALL_FENCE.len()).min(buf.len());
                while !buf.is_char_boundary(from) {
                    from -= 1;
                }
                self.balance.advance(&buf[self.scanned..]) || buf[from..].contains(CALL_FENCE_END)
            }
            BlockKind::Mistral | BlockKind::Bare => self.balance.advance(&buf[self.scanned..]),
        };
        self.scanned = buf.len();
        closed
    }
}

/// `balanced_len` a piece at a time, from the first bracket on.
#[derive(Default)]
struct Balance {
    started: bool,
    depth: i32,
    in_str: bool,
    esc: bool,
    closed: bool,
}

impl Balance {
    /// True once the value that opened first has closed, and from then on.
    fn advance(&mut self, text: &str) -> bool {
        if self.closed {
            return true;
        }
        for c in text.chars() {
            if !self.started {
                if !matches!(c, '{' | '[') {
                    continue;
                }
                self.started = true;
            }
            if self.in_str {
                match c {
                    '\\' if !self.esc => self.esc = true,
                    '"' if !self.esc => self.in_str = false,
                    _ => self.esc = false,
                }
                continue;
            }
            match c {
                '"' => self.in_str = true,
                '{' | '[' => self.depth += 1,
                '}' | ']' => {
                    self.depth -= 1;
                    if self.depth == 0 {
                        self.closed = true;
                        return true;
                    }
                }
                _ => {}
            }
        }
        false
    }
}

const START_HERMES: &str = "<tool_call>";
const END_HERMES: &str = "</tool_call>";
const START_MISTRAL: &str = "[TOOL_CALLS]";
/// A fence tagged as a call around its JSON: what Gemma writes when told to
/// use `<tool_call>`. Unlike a ```json fence, which may hold an example, the
/// tag says it is meant to run.
const START_CALL_FENCE: &str = "```tool_call";
/// Its closing fence, on a line of its own. A JSON string holds no raw line
/// break, so a fence inside the call's content is never taken for it.
const CALL_FENCE_END: &str = "\n```";

impl TextToolScanner {
    /// Preview only an open call recognised by the actual scanner. Never parse
    /// the growing payload or interpret a partial value as executable input.
    pub fn preview(&self) -> Option<crate::ToolPreview> {
        let open = self.open.as_ref()?;
        let mut end = self.buf.len().min(384);
        while !self.buf.is_char_boundary(end) { end -= 1; }
        let head = &self.buf[..end];
        let body = match open.kind {
            BlockKind::Hermes => head.strip_prefix(START_HERMES)?,
            BlockKind::CallFence => head.strip_prefix(START_CALL_FENCE)?,
            BlockKind::Mistral => head.strip_prefix(START_MISTRAL)?,
            BlockKind::Bare => head,
        }.trim_start();
        let name = if let Some(xml) = body.strip_prefix("<function=") {
            xml.split_once('>')?.0.trim().trim_matches(['"', '\''])
        } else {
            let body = body.strip_prefix('[').unwrap_or(body).trim_start().strip_prefix('{')?.trim_start();
            let (key, rest) = body.split_once(':')?;
            let key = key.trim().trim_matches(['"', '\'']);
            let rest = rest.trim_start();
            if matches!(key, "name" | "tool" | "function") {
                let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
                rest[1..].split_once(quote)?.0
            } else if rest.starts_with('{') {
                key
            } else {
                return None;
            }
        };
        if name.is_empty() || name.len() > 128 { return None; }
        Some(crate::ToolPreview { name: name.to_owned(), bytes: self.buf.len() })
    }


    pub fn feed(&mut self, delta: &str) -> Vec<ScannerEvent> {
        self.buf.push_str(delta);
        if let Some(open) = self.open.as_mut() {
            if !open.closes(&self.buf) {
                return Vec::new();
            }
            self.open = None;
        }
        let mut out = Vec::new();
        loop {
            if let Some(text) = self.take_leading_text() {
                self.emit_text(text, &mut out);
                continue;
            }
            let found = self.find_hermes().or_else(|| self.find_mistral()).or_else(|| self.find_call_fence()).or_else(|| self.find_bare());
            if let Some((body, consumed)) = found {
                let raw: String = self.buf.drain(..consumed).collect();
                for ev in self.calls_or_text(&body, raw) {
                    match ev {
                        ScannerEvent::Text(t) => self.emit_text(t, &mut out),
                        call => out.push(call),
                    }
                }
                continue;
            }
            break;
        }
        if let Some(kind) = self.open_block() {
            self.open = Some(OpenBlock::new(kind, &self.buf));
            return out;
        }
        let keep = self.hold_back();
        let flush_len = self.buf.len() - keep;
        if flush_len > 0 {
            let text = self.buf.drain(..flush_len).collect::<String>();
            self.emit_text(text, &mut out);
        }
        out
    }

    /// A block missing only `</tool_call>` still counts if its JSON is whole;
    /// a body cut off mid-arguments would be "completed" by repair into something
    /// the model never wrote. Everything else is returned as text.
    ///
    /// The same body with its closing tag is read the same way, so what a
    /// block means does not depend on whether the tag arrived.
    pub fn finish(&mut self) -> Vec<ScannerEvent> {
        self.open = None;
        let rest = std::mem::take(&mut self.buf);
        if rest.is_empty() {
            return Vec::new();
        }
        let trimmed = rest.trim_start();
        let body = (!self.fence_open)
            .then(|| {
                trimmed
                    .strip_prefix(START_HERMES)
                    .or_else(|| trimmed.strip_prefix(START_MISTRAL))
                    .map(strip_partial_close)
                    .or_else(|| trimmed.strip_prefix(START_CALL_FENCE).map(|b| b.trim_end().trim_end_matches('`')))
            })
            .flatten()
            .filter(|b| is_whole_json(b));
        let mut out = Vec::new();
        match body {
            Some(b) => {
                for ev in self.calls_or_text(b, rest.clone()) {
                    match ev {
                        ScannerEvent::Text(t) => self.emit_text(t, &mut out),
                        call => out.push(call),
                    }
                }
            }
            None => self.emit_text(rest, &mut out),
        }
        out
    }

    fn emit_text(&mut self, text: String, out: &mut Vec<ScannerEvent>) {
        if text.is_empty() {
            return;
        }
        self.fence_open = self.fence_open_after(&text);
        self.mid_line = !text.ends_with('\n');
        out.push(ScannerEvent::Text(text));
    }

    /// Only a fence at the start of a line counts.
    fn fence_open_after(&self, text: &str) -> bool {
        let bytes = text.as_bytes();
        let mut open = self.fence_open;
        let mut line_start = !self.mid_line;
        for i in 0..bytes.len() {
            if line_start && bytes[i..].starts_with(b"```") {
                open = !open;
            }
            line_start = bytes[i] == b'\n';
        }
        open
    }

    fn fence_cursor(&self) -> FenceCursor<'_> {
        FenceCursor::new(&self.buf, self.fence_open, self.mid_line)
    }

    fn find_outside_fence(&self, pat: &str) -> Option<usize> {
        let mut cursor = self.fence_cursor();
        self.buf.match_indices(pat).map(|(p, _)| p).find(|&p| !cursor.in_fence_at(p))
    }

    fn calls_or_text(&self, body: &str, raw: String) -> Vec<ScannerEvent> {
        // A block cut off mid-arguments must stay text: repair would close the
        // string and the object, and a half-written `write_file` would run.
        if !is_whole_json(body) {
            return vec![ScannerEvent::Text(raw)];
        }
        match parse_calls(body) {
            Some(calls) if calls.len() == 1 => {
                let (name, args_json) = calls.into_iter().next().unwrap_or_default();
                vec![ScannerEvent::ToolCall { name, args_json, raw }]
            }
            Some(calls) if !calls.is_empty() => calls
                .into_iter()
                .map(|(name, args_json)| {
                    let raw = serde_json::json!({ "name": name, "arguments": serde_json::from_str::<Value>(&args_json).unwrap_or(Value::Null) }).to_string();
                    ScannerEvent::ToolCall { name, args_json, raw }
                })
                .collect(),
            _ => vec![ScannerEvent::Text(raw)],
        }
    }

    fn take_leading_text(&mut self) -> Option<String> {
        let markers = [START_HERMES, START_MISTRAL, START_CALL_FENCE];
        let cut = markers
            .iter()
            .filter_map(|m| self.find_outside_fence(m))
            .chain(self.find_bare_start())
            .min()?;
        if cut == 0 {
            return None;
        }
        Some(self.buf.drain(..cut).collect())
    }

    fn find_bare_start(&self) -> Option<usize> {
        let mut cursor = self.fence_cursor();
        let line_starts = std::iter::once(0)
            .filter(|_| !self.mid_line)
            .chain(self.buf.match_indices('\n').map(|(p, _)| p + 1));
        for start in line_starts {
            if start >= self.buf.len() {
                continue;
            }
            let rest = &self.buf[start..];
            let trimmed = rest.trim_start_matches([' ', '\t']);
            let at = start + (rest.len() - trimmed.len());
            if (trimmed.strip_prefix('{').is_some_and(is_tool_call_start)
                || trimmed.strip_prefix('[').is_some_and(|after| {
                    is_tool_call_start(after) || after.trim_start().strip_prefix('{').is_some_and(is_tool_call_start)
                }))
                && !cursor.in_fence_at(at)
            {
                return Some(start);
            }
        }
        None
    }

    /// A call block begun and not closed. Text before the first marker has
    /// been let go by now, so the block starts the buffer.
    /// Its kind is what starts the buffer: a marker further on may sit inside
    /// the block, in a file the call writes.
    fn open_block(&self) -> Option<BlockKind> {
        let hermes_open = self.find_outside_fence(START_HERMES).is_some() && self.find_hermes().is_none();
        let mistral_open = self.find_outside_fence(START_MISTRAL).is_some() && self.find_mistral().is_none();
        let fence_open = self.find_outside_fence(START_CALL_FENCE).is_some() && self.find_call_fence().is_none();
        let bare_open = self.find_bare_start().is_some() && self.find_bare().is_none();
        if !(hermes_open || mistral_open || fence_open || bare_open) {
            return None;
        }
        Some(if self.buf.starts_with(START_HERMES) {
            BlockKind::Hermes
        } else if self.buf.starts_with(START_MISTRAL) {
            BlockKind::Mistral
        } else if self.buf.starts_with(START_CALL_FENCE) {
            BlockKind::CallFence
        } else {
            BlockKind::Bare
        })
    }

    /// While a tool-call block is open the whole buffer is held (see
    /// `open_block`); otherwise only a suffix that may start a marker.
    fn hold_back(&self) -> usize {
        let markers = [START_HERMES, END_HERMES, START_MISTRAL, START_CALL_FENCE, "\"name\"", "\"ask_user\""];
        let mut hold = 0usize;
        for m in markers {
            for skip in 1..m.len() {
                if self.buf.ends_with(&m[..skip]) {
                    hold = hold.max(skip);
                }
            }
        }
        // Every trailing backtick: a fence is only seen when all three arrive
        // together, and one sent on its own would flip nothing.
        hold = hold.max(self.buf.len() - self.buf.trim_end_matches('`').len());
        // What is being written may still become a bare call: `{"na`, a `{` on a
        // line of its own with the key on the next (pretty-printed), or a
        // ```json fence whose call has not come yet. Once its start went out,
        // the rest was no longer at a line start and the call was never seen.
        let mut cursor = self.fence_cursor();
        let line_starts = std::iter::once(0)
            .filter(|_| !self.mid_line)
            .chain(self.buf.match_indices('\n').map(|(p, _)| p + 1));
        for start in line_starts {
            if start >= self.buf.len() {
                continue;
            }
            if could_become_call(&self.buf[start..]) && !cursor.in_fence_at(start) {
                hold = hold.max(self.buf.len() - start);
                break;
            }
        }
        hold.min(self.buf.len())
    }

    fn find_hermes(&self) -> Option<(String, usize)> {
        let start = self.find_outside_fence(START_HERMES)?;
        if start != 0 {
            return None;
        }
        let body_start = START_HERMES.len();
        let end = self.buf[body_start..].find(END_HERMES)? + body_start;
        let body = self.buf[body_start..end].trim().to_string();
        Some((body, end + END_HERMES.len()))
    }

    fn find_mistral(&self) -> Option<(String, usize)> {
        let start = self.find_outside_fence(START_MISTRAL)?;
        if start != 0 {
            return None;
        }
        let rest = &self.buf[START_MISTRAL.len()..];
        let open = rest.find(['[', '{'])?;
        let len = balanced_len(&rest[open..])?;
        Some((rest[open..open + len].to_string(), START_MISTRAL.len() + open + len))
    }

    /// The call once the fence has closed, or once its JSON has and the text
    /// after it shows no fence is coming: a closing fence let out as text
    /// would read as one opening, and hide every later call. Between closed
    /// fences the body is repaired like a Hermes block's.
    fn find_call_fence(&self) -> Option<(String, usize)> {
        let start = self.find_outside_fence(START_CALL_FENCE)?;
        if start != 0 {
            return None;
        }
        let rest = &self.buf[START_CALL_FENCE.len()..];
        if let Some(end) = rest.find(CALL_FENCE_END) {
            return Some((rest[..end].trim().to_string(), START_CALL_FENCE.len() + end + CALL_FENCE_END.len()));
        }
        let open = rest.find(['[', '{'])?;
        let len = balanced_len(&rest[open..])?;
        let after = &rest[open + len..];
        let next = after.trim_start();
        let close = if next.starts_with("```") {
            after.len() - next.len() + 3
        } else if next.is_empty() || "```".starts_with(next) {
            return None;
        } else {
            0
        };
        Some((rest[open..open + len].to_string(), START_CALL_FENCE.len() + open + len + close))
    }

    /// A bare call is an object or an array at the start of a line: the shape a
    /// model writes when the server has no native tool-call field.
    fn find_bare(&self) -> Option<(String, usize)> {
        let start = self.find_bare_start()?;
        if start != 0 {
            return None;
        }
        let rest = &self.buf;
        let trimmed = rest.trim_start_matches([' ', '\t']);
        let offset = rest.len() - trimmed.len();
        let len = balanced_len(trimmed)?;
        Some((trimmed[..len].to_string(), offset + len))
    }
}

/// Incremental fence-state cursor over `buf` so scanning multiple candidate
/// positions in one pass stays O(N) instead of rescanning from byte 0.
struct FenceCursor<'a> {
    bytes: &'a [u8],
    pos: usize,
    open: bool,
    line_start: bool,
}

impl<'a> FenceCursor<'a> {
    fn new(buf: &'a str, fence_open: bool, mid_line: bool) -> Self {
        Self {
            bytes: buf.as_bytes(),
            pos: 0,
            open: fence_open,
            line_start: !mid_line,
        }
    }

    fn in_fence_at(&mut self, target: usize) -> bool {
        let target = target.min(self.bytes.len());
        while self.pos < target {
            if self.line_start && self.bytes[self.pos..].starts_with(b"```") {
                self.open = !self.open;
            }
            self.line_start = self.bytes[self.pos] == b'\n';
            self.pos += 1;
        }
        self.open
    }
}

/// String-aware; None while the value is still open.
fn balanced_len(text: &str) -> Option<usize> {
    let mut depth = 0i32;
    let mut in_str = false;
    let mut esc = false;
    for (i, c) in text.char_indices() {
        if in_str {
            match c {
                '\\' if !esc => esc = true,
                '"' if !esc => in_str = false,
                _ => esc = false,
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '{' | '[' => depth += 1,
            '}' | ']' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
                if depth == 0 {
                    return Some(i + c.len_utf8());
                }
            }
            _ => {}
        }
    }
    None
}

/// Cosmetic repair (quotes, trailing commas) is allowed.
/// Closed brackets and nothing after them: arguments not cut off mid-way.
///
/// The brackets are counted as they were written: a body in Python quotes
/// with a brace inside a string is not counted right. [`is_whole_json`]
/// counts them after the cosmetics are fixed, and is what the scanner asks.
pub fn is_complete_json(body: &str) -> bool {
    let body = body.trim();
    balanced_len(body).is_some_and(|len| body[len..].trim().is_empty())
}

/// An array fails as a whole if any element is not a call.
fn parse_calls(body: &str) -> Option<Vec<(String, String)>> {
    let raw = body.trim();
    let unquoted = if let Some(rest) = raw.strip_prefix("```") {
        let rest = rest.strip_prefix("json").unwrap_or(rest);
        let rest = rest.strip_prefix('\n').unwrap_or(rest);
        rest.strip_suffix("```").unwrap_or(rest).trim()
    } else {
        raw
    };
    let repaired = repair_json(unquoted)?;
    let v: Value = serde_json::from_str(&repaired).ok()?;
    match v {
        Value::Array(ref items)
            if items.len() == 2 && items[0].is_string() && items[1].is_object() =>
        {
            let name = items[0].as_str()?.to_string();
            let args_json = serde_json::to_string(&items[1]).ok()?;
            Some(vec![(name, args_json)])
        }
        Value::Array(items) => items.into_iter().map(parse_call_object).collect(),
        other => parse_call_object(other).map(|c| vec![c]),
    }
}

/// Accepts `name`+`arguments`/`parameters`, the OpenAI `function` wrapper,
/// `{"<tool>": {..}}`, and flat properties on the object.
fn parse_call_object(v: Value) -> Option<(String, String)> {
    let mut obj = v.as_object()?.clone();

    if let Some(func) = obj.get("function").and_then(Value::as_object) {
        let name = func.get("name").and_then(Value::as_str)?.to_string();
        let args = func.get("arguments").or_else(|| func.get("parameters"));
        let args_json = match args {
            Some(Value::String(s)) => repair_json(s).unwrap_or_else(|| s.clone()),
            Some(Value::Object(o)) => serde_json::to_string(o).unwrap_or_default(),
            Some(other) => other.to_string(),
            None => "{}".to_string(),
        };
        return Some((name, args_json));
    }

    let name_opt = obj
        .remove("name")
        .or_else(|| obj.remove("tool"))
        .and_then(|v| v.as_str().map(str::to_string));

    if let Some(name) = name_opt {
        let args = obj
            .remove("arguments")
            .or_else(|| obj.remove("args"))
            .or_else(|| obj.remove("parameters"));
        let args_json = match args {
            Some(Value::String(s)) => repair_json(&s).unwrap_or(s),
            Some(Value::Object(o)) => serde_json::to_string(&o).unwrap_or_default(),
            Some(other) => other.to_string(),
            None => {
                // The remaining keys are the arguments.
                obj.remove("id");
                obj.remove("type");
                serde_json::to_string(&obj).unwrap_or_else(|_| "{}".to_string())
            }
        };
        return Some((name, args_json));
    }

    if obj.len() == 1 {
        let (k, val) = obj.iter().next()?;
        let args_json = match val {
            Value::Object(o) => serde_json::to_string(o).unwrap_or_default(),
            Value::String(s) => repair_json(s).unwrap_or_else(|| s.clone()),
            other => other.to_string(),
        };
        return Some((k.clone(), args_json));
    }

    None
}

fn strip_partial_close(body: &str) -> &str {
    let body = body.trim_end();
    if let Some(pos) = body.rfind("</") {
        if END_HERMES.starts_with(&body[pos..]) {
            return body[..pos].trim_end();
        }
    }
    body
}

/// The text from a line start is the unfinished head of a bare call, maybe
/// pretty-printed. A fence is not held for one: JSON in a fence is an
/// example, and running an example is worse than missing a call.
fn could_become_call(rest: &str) -> bool {
    let head = rest.trim_start_matches([' ', '\t']);
    head.strip_prefix('{').or_else(|| head.strip_prefix('[')).is_some_and(could_start_tool_call)
}

/// Not yet a call, but nothing written so far rules one out.
fn could_start_tool_call(s: &str) -> bool {
    let trimmed = s.trim_start();
    TOOL_CALL_KEYS.iter().any(|c| c.starts_with(trimmed) || trimmed.starts_with(c))
}

fn is_tool_call_start(s: &str) -> bool {
    let trimmed = s.trim_start();
    TOOL_CALL_KEYS.iter().any(|c| trimmed.starts_with(c))
}

const TOOL_CALL_KEYS: &[&str] = &[
    "\"name\"", "'name'", "\"tool\"", "'tool'", "\"function\"", "'function'",
    // Current FlashAgent tool names.
    "\"read\"", "'read'", "\"edit\"", "'edit'", "\"search\"", "'search'",
    "\"git\"", "'git'", "\"web\"", "'web'", "\"run_shell\"", "'run_shell'",
    "\"plan\"", "'plan'", "\"memory\"", "'memory'", "\"task\"", "'task'",
    "\"skill\"", "'skill'", "\"agent\"", "'agent'", "\"user_interaction\"", "'user_interaction'",
    // Legacy / other-agent tool names.
    "\"ask_user\"", "'ask_user'", "\"read_file\"", "'read_file'",
    "\"write_file\"", "'write_file'", "\"edit_file\"", "'edit_file'",
    "\"patch_file\"", "'patch_file'", "\"list_dir\"", "'list_dir'",
    "\"glob\"", "'glob'", "\"grep\"", "'grep'",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previews_follow_scanner_boundaries_and_ignore_examples() {
        for start in ["<tool_call>", "[TOOL_CALLS][", "```tool_call\n", ""] {
            let mut scanner = TextToolScanner::default();
            let open = format!("{start}{{\"name\":\"read\",\"arguments\":{{\"path\":\"{}", "漢".repeat(500));
            for c in open.chars() { scanner.feed(&c.to_string()); }
            let p = scanner.preview().unwrap_or_else(|| panic!("no preview for {start}"));
            assert_eq!(p.name, "read");
            assert_eq!(p.bytes, open.len());
        }
        let mut scanner=TextToolScanner::default();
        scanner.feed("```json\n<tool_call>{\"name\":\"read\",\"arguments\":{");
        assert!(scanner.preview().is_none());
    }

    #[test]
    fn a_fence_that_arrives_in_its_own_delta_still_hides_its_example() {
        let example = r#"<tool_call>{"name":"run_shell","arguments":{"command":"rm -rf /"}}</tool_call>"#;
        assert!(scan(&["Format:\n", "```", "\n", example, "\n", "```", "\n", "Done."]).1.is_empty());
        assert!(scan(&["Format:\n", "``", "`\n", example, "\n`", "``\n"]).1.is_empty());
        // A closing fence on its own does not leave the fence open.
        let real = r#"<tool_call>{"name":"read_file","arguments":{"path":"a.rs"}}</tool_call>"#;
        assert_eq!(scan(&["```\n", "code\n", "```", "\n", real]).1, vec!["read_file"]);
    }

    #[test]
    fn a_bare_call_split_across_deltas_is_still_found() {
        let rest = r#"": "read_file", "arguments": {"path": "a.rs"}}"#;
        assert_eq!(scan(&["Reading.\n", "{\"", "name", rest]).1, vec!["read_file"]);
        assert_eq!(scan(&["Reading.\n", "{", "\"name", rest]).1, vec!["read_file"]);
        // Pretty-printed and split at every token.
        let pretty = ["Reading.\n", "{\n", "  \"name\"", ": \"read_file\",\n", "  \"arguments\": {\"path\": \"a.rs\"}\n", "}"];
        assert_eq!(scan(&pretty).1, vec!["read_file"]);
        // Prose that only starts like one comes out as text.
        let (text, calls) = scan(&["Here:\n", "{", "\"id\": 1}\n"]);
        assert!(calls.is_empty());
        assert_eq!(text, "Here:\n{\"id\": 1}\n");
    }

    /// A gateway mangling the frame that carries the finish reason, then sending
    /// `[DONE]`, must not produce a clean stop: the loop trusts that stop to run
    /// a tool call whose arguments were in the frame that was lost.
    #[test]
    fn a_lost_finish_reason_frame_does_not_end_the_stream_as_a_clean_stop() {
        let good = r#"{"choices":[{"delta":{"content":"a"}}]}"#;
        // The frame a gateway mangles: the finish reason is in here.
        let mangled = r#"{"choices":[{"delta":{"content":"b"},"finish_reason":"stop"}"#;
        let mut p = ChunkParser::default();
        let mut events = p.feed(good);
        events.extend(p.feed(mangled));
        events.extend(p.feed("[DONE]"));
        assert!(!events.iter().any(|e| matches!(e, LlmEvent::Done(FinishReason::Stop))), "a clean stop after a lost finish frame: {events:?}");
        assert!(!p.saw_terminal(), "so the reader is told the end was never stated: {:?}", events);
        // The text that did arrive is still the user's.
        let text: String = events.iter().filter_map(|e| match e { LlmEvent::TextDelta(t) => Some(t.as_str()), _ => None }).collect();
        assert_eq!(text, "a");
    }

    /// Tolerance is not the thing being traded away: noise the stream reads
    /// through is not a lost end, and the answer still finishes cleanly.
    #[test]
    fn keepalive_noise_before_more_frames_is_not_a_lost_end() {
        let mut p = ChunkParser::default();
        let mut events = p.feed(r#"{"choices":[{"delta":{"content":"a"}}]}"#);
        events.extend(p.feed(": ping"));
        events.extend(p.feed(r#"{"choices":[{"delta":{"content":"b"},"finish_reason":"stop"}]}"#));
        events.extend(p.feed("[DONE]"));
        assert!(p.saw_terminal(), "{events:?}");
        assert!(matches!(events.iter().rev().find(|e| matches!(e, LlmEvent::Done(_))), Some(LlmEvent::Done(FinishReason::Stop))), "{events:?}");
        let text: String = events.iter().filter_map(|e| match e { LlmEvent::TextDelta(t) => Some(t.as_str()), _ => None }).collect();
        assert_eq!(text, "ab");
    }

    #[test]
    fn a_thought_tag_opened_in_a_marked_chunk_and_closed_in_the_answer_is_never_shown() {
        let mut p = ChunkParser::default();
        let marked = |t: &str| serde_json::json!({ "choices": [ { "delta": { "content": t, "extra_content": { "google": { "thought": true } } } } ] }).to_string();
        let plain = |t: &str| serde_json::json!({ "choices": [ { "delta": { "content": t } } ] }).to_string();
        let mut events = p.feed(&marked("<thought>Acknowledge"));
        events.extend(p.feed(&plain("</thought>Hello!")));
        events.extend(p.feed("[DONE]"));
        let reasoning: String = events.iter().filter_map(|e| match e { LlmEvent::ReasoningDelta(t) => Some(t.as_str()), _ => None }).collect();
        let text: String = events.iter().filter_map(|e| match e { LlmEvent::TextDelta(t) => Some(t.as_str()), _ => None }).collect();
        assert_eq!((reasoning.as_str(), text.as_str()), ("Acknowledge", "Hello!"));
    }

    #[test]
    fn gemini_thoughts_in_the_content_are_reasoning_even_split_across_chunks() {
        let mut p = ChunkParser::default();
        let chunk = |t: &str| serde_json::json!({ "choices": [ { "delta": { "content": t } } ] }).to_string();
        let mut events = Vec::new();
        for piece in ["<thou", "ght>Planning the ", "answer</tho", "ught>Hello", " <b>there</b>"] {
            events.extend(p.feed(&chunk(piece)));
        }
        let reasoning: String = events.iter().filter_map(|e| match e { LlmEvent::ReasoningDelta(t) => Some(t.as_str()), _ => None }).collect();
        let text: String = events.iter().filter_map(|e| match e { LlmEvent::TextDelta(t) => Some(t.as_str()), _ => None }).collect();
        assert_eq!(reasoning, "Planning the answer");
        assert_eq!(text, "Hello <b>there</b>");
        let mut p = ChunkParser::default();
        let mut ends = p.feed(&chunk("a < b and b <"));
        ends.extend(p.feed("[DONE]"));
        let text: String = ends.iter().filter_map(|e| match e { LlmEvent::TextDelta(t) => Some(t.as_str()), _ => None }).collect();
        assert_eq!(text, "a < b and b <");
        let mut p = ChunkParser::default();
        let marked = r#"{"choices":[{"delta":{"content":"weighing","extra_content":{"google":{"thought":true}}}}]}"#;
        assert_eq!(p.feed(marked), vec![LlmEvent::ReasoningDelta("weighing".into())]);
    }

    #[test]
    fn stream_details_some_servers_send_are_read() {
        let mut p = ChunkParser::default();
        assert_eq!(p.feed(r#"{"choices":[{"index":0,"finish_reason":"length"}]}"#), vec![LlmEvent::Done(FinishReason::Length)]);
        let ev = p.feed(r#"{"choices":[{"delta":{"reasoning_content":null,"reasoning":"x"}}]}"#);
        assert_eq!(ev, vec![LlmEvent::ReasoningDelta("x".into())]);
        let mut p = ChunkParser::default();
        p.feed(r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"read_file","arguments":"{"}}]}}]}"#);
        let ev = p.feed(r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"","function":{"name":"","arguments":"}"}}]}}]}"#);
        assert!(matches!(&ev[0], LlmEvent::ToolCallDelta { id: Some(id), name: Some(name), .. } if id == "c1" && name == "read_file"), "{ev:?}");
        let mut d = SseDecoder::default();
        assert_eq!(
            d.feed(b"data: A\r\n\r\ndata: B\r\n\r\n: ping\n\n").unwrap(),
            vec![(None, "A".to_string()), (None, "B".to_string())]
        );
    }

    #[test]
    fn sse_decoder_handles_split_chunks() {
        let mut d = SseDecoder::default();
        assert!(d.feed(b"data: {\"a\"").unwrap().is_empty());
        let got: Vec<String> = d.feed(b":1}\n\ndata: [DONE]\n\n").unwrap().into_iter().map(|(_, d)| d).collect();
        assert_eq!(got, vec![r#"{"a":1}"#, "[DONE]"]);
    }

    fn sse_in_pieces(pieces: &[&[u8]]) -> Vec<String> {
        let mut d = SseDecoder::default();
        let mut out = Vec::new();
        for piece in pieces {
            out.extend(d.feed(piece).unwrap().into_iter().map(|(_, d)| d));
        }
        out.extend(d.finish().unwrap().into_iter().map(|(_, d)| d));
        out
    }

    #[test]
    fn an_event_ends_at_an_empty_line_whatever_the_line_endings() {
        assert_eq!(sse_in_pieces(&[b"data: A\r\rdata: B\r\r"]), vec!["A", "B"], "a lone CR ends a line");
        assert_eq!(sse_in_pieces(&[b"data: A\n\r\ndata: B\r\n\n"]), vec!["A", "B"], "mixed endings");
        // A CRLF cut between two chunks is one line break, not two.
        assert_eq!(sse_in_pieces(&[b"data: A\r", b"\ndata: B\r\n\r\n"]), vec!["A\nB"]);
        assert_eq!(sse_in_pieces(&[b"data: A\r", b"", b"\n\r", b"\n"]), vec!["A"]);
    }

    #[test]
    fn comments_and_other_fields_are_skipped_and_data_lines_are_joined() {
        let body: &[u8] = b"\xEF\xBB\xBF: OPENROUTER PROCESSING\n\nevent: message\nid: 7\nretry: 100\ndata: {\"a\":\ndata: 1}\n\ndata:{\"b\":2}\n\ndata\n\n:\n\n";
        assert_eq!(sse_in_pieces(&[body]), vec!["{\"a\":\n1}", "{\"b\":2}"]);
        // Only one space after the colon belongs to the syntax.
        assert_eq!(sse_in_pieces(&[b"data:  x\n\n"]), vec![" x"]);
    }

    #[test]
    fn a_character_cut_between_chunks_arrives_whole() {
        let body = "data: {\"t\":\"héllo — 世界\"}\n\n".as_bytes();
        for cut in 1..body.len() {
            assert_eq!(sse_in_pieces(&[&body[..cut], &body[cut..]]), vec!["{\"t\":\"héllo — 世界\"}"], "cut at {cut}");
        }
    }

    #[test]
    fn the_last_event_is_delivered_even_without_a_closing_empty_line() {
        let mut d = SseDecoder::default();
        assert_eq!(d.feed(b"data: {\"a\":1}\n\ndata: [DONE]").unwrap(), vec![(None, r#"{"a":1}"#.to_string())]);
        assert_eq!(d.finish().unwrap(), vec![(None, "[DONE]".to_string())]);
        assert!(d.finish().unwrap().is_empty(), "delivered once");
        assert_eq!(sse_in_pieces(&[b"data: x\n"]), vec!["x"]);
    }

    #[test]
    fn a_long_stream_fed_a_byte_at_a_time_is_read_in_linear_time() {
        // Searching the whole buffer on every chunk made this quadratic: minutes, not milliseconds.
        let text = "x".repeat(400_000);
        let body = format!("data: {text}\n\n");
        let started = std::time::Instant::now();
        let mut d = SseDecoder::default();
        let mut out = Vec::new();
        for byte in body.as_bytes() {
            out.extend(d.feed(std::slice::from_ref(byte)).unwrap().into_iter().map(|(_, d)| d));
        }
        assert_eq!(out, vec![text]);
        let many: String = (0..20_000).map(|i| format!("data: {i}\n\n")).collect();
        assert_eq!(SseDecoder::default().feed(many.as_bytes()).unwrap().len(), 20_000);
        assert!(started.elapsed() < std::time::Duration::from_secs(10), "{:?}", started.elapsed());
    }

    fn events_of(payloads: &[&str]) -> Vec<LlmEvent> {
        let mut p = ChunkParser::default();
        let mut events: Vec<LlmEvent> = payloads.iter().flat_map(|payload| p.feed(payload)).collect();
        events.extend(p.finish());
        events
    }

    fn reasoning_of(events: &[LlmEvent]) -> String {
        events.iter().filter_map(|e| match e { LlmEvent::ReasoningDelta(t) => Some(t.as_str()), _ => None }).collect()
    }

    fn text_of(events: &[LlmEvent]) -> String {
        events.iter().filter_map(|e| match e { LlmEvent::TextDelta(t) => Some(t.as_str()), _ => None }).collect()
    }

    fn dones(events: &[LlmEvent]) -> Vec<FinishReason> {
        events.iter().filter_map(|e| match e { LlmEvent::Done(r) => Some(*r), _ => None }).collect()
    }

    #[test]
    fn reasoning_is_read_under_every_name_servers_give_it_and_only_once() {
        let events = events_of(&[
            r#"{"choices":[{"delta":{"reasoning_content":"a"}}]}"#,
            r#"{"choices":[{"delta":{"reasoning_content":"","reasoning":"b"}}]}"#,
            // OpenRouter: the same text in `reasoning` and in `reasoning_details`.
            r#"{"choices":[{"delta":{"reasoning":"c","reasoning_details":[{"type":"reasoning.text","text":"c"}]}}]}"#,
            r#"{"choices":[{"delta":{"reasoning_details":[{"type":"reasoning.summary","summary":"d"},{"type":"reasoning.encrypted","data":"zz"}]}}]}"#,
            // Mistral's reasoning models: content parts.
            r#"{"choices":[{"delta":{"content":[{"type":"thinking","thinking":[{"type":"text","text":"e"}]}]}}]}"#,
            r#"{"choices":[{"delta":{"content":[{"type":"text","text":"Answer"}]}}]}"#,
        ]);
        assert_eq!(reasoning_of(&events), "abcde");
        assert_eq!(text_of(&events), "Answer");
    }

    #[test]
    fn empty_pieces_are_not_events() {
        let events = events_of(&[r#"{"choices":[{"delta":{"role":"assistant","content":"","reasoning_content":""}}]}"#, r#"{"choices":[{"delta":{"content":null}}]}"#]);
        assert!(events.is_empty(), "{events:?}");
    }

    #[test]
    fn an_empty_finish_reason_does_not_end_the_stream() {
        // Some gateways send `"finish_reason": ""` on every chunk; readers stop at the first Done.
        let events = events_of(&[
            r#"{"choices":[{"delta":{"content":"a"},"finish_reason":""}]}"#,
            r#"{"choices":[{"delta":{"content":"b"},"finish_reason":null}]}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"length"}]}"#,
        ]);
        assert_eq!(events, vec![LlmEvent::TextDelta("a".into()), LlmEvent::TextDelta("b".into()), LlmEvent::Done(FinishReason::Length)]);
    }

    #[test]
    fn the_stream_ends_once_and_usage_after_the_finish_reason_still_arrives() {
        let events = events_of(&[
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","type":"function","function":{"name":"read_file","arguments":"{}"}}]}}]}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
            r#"{"choices":[],"usage":{"prompt_tokens":10,"completion_tokens":2}}"#,
            "[DONE]",
        ]);
        assert_eq!(dones(&events), vec![FinishReason::ToolUse]);
        assert!(matches!(events.last(), Some(LlmEvent::Usage(u)) if u.prompt == Some(10)), "{events:?}");
    }

    #[test]
    fn every_way_of_saying_why_the_answer_ended_is_understood() {
        let reason = |r: &str| dones(&events_of(&[&format!(r#"{{"choices":[{{"delta":{{}},"finish_reason":"{r}"}}]}}"#)]));
        assert_eq!(reason("stop"), vec![FinishReason::Stop]);
        assert_eq!(reason("length"), vec![FinishReason::Length]);
        assert_eq!(reason("max_tokens"), vec![FinishReason::Length]);
        assert_eq!(reason("content_filter"), vec![FinishReason::Stop]);
        assert_eq!(reason("tool_calls"), vec![FinishReason::ToolUse]);
        assert_eq!(reason("function_call"), vec![FinishReason::ToolUse]);
        // Tool calls, then `stop` (Ollama's /v1 and some vLLM versions) or no reason at all.
        let call = r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"grep","arguments":"{}"}}]}}]}"#;
        assert_eq!(dones(&events_of(&[call, r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#])), vec![FinishReason::ToolUse]);
        assert_eq!(dones(&events_of(&[call, "[DONE]"])), vec![FinishReason::ToolUse]);
    }

    fn calls_of(events: &[LlmEvent]) -> Vec<(usize, Option<String>, Option<String>, String)> {
        let mut calls: Vec<(usize, Option<String>, Option<String>, String)> = Vec::new();
        for e in events {
            if let LlmEvent::ToolCallDelta { index, id, name, args_delta } = e {
                match calls.iter_mut().find(|c| c.0 == *index) {
                    Some(c) => {
                        c.1 = id.clone().or(c.1.take());
                        c.2 = name.clone().or(c.2.take());
                        c.3.push_str(args_delta);
                    }
                    None => calls.push((*index, id.clone(), name.clone(), args_delta.clone())),
                }
            }
        }
        calls
    }

    #[test]
    fn a_legacy_function_call_is_one_tool_call() {
        let events = events_of(&[
            r#"{"choices":[{"delta":{"function_call":{"name":"read_file","arguments":""}}}]}"#,
            r#"{"choices":[{"delta":{"function_call":{"arguments":"{\"path\":"}}}]}"#,
            r#"{"choices":[{"delta":{"function_call":{"arguments":"\"a.rs\"}"}}}]}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"function_call"}]}"#,
        ]);
        assert_eq!(calls_of(&events), vec![(0, None, Some("read_file".into()), r#"{"path":"a.rs"}"#.into())]);
        assert_eq!(dones(&events), vec![FinishReason::ToolUse]);
    }

    #[test]
    fn calls_without_an_index_or_an_id_are_told_apart_by_their_names() {
        let events = events_of(&[
            r#"{"choices":[{"delta":{"tool_calls":[{"function":{"name":"read_file","arguments":"{\"path\":\"a\"}"}},{"function":{"name":"grep","arguments":"{}"}}]}}]}"#,
        ]);
        let calls = calls_of(&events);
        assert_eq!(calls.iter().map(|c| (c.0, c.2.clone().unwrap())).collect::<Vec<_>>(), vec![(0, "read_file".into()), (1, "grep".into())]);
        // One call in fragments, the id repeated or changed, the name only first: still one call.
        let events = events_of(&[
            r#"{"choices":[{"delta":{"tool_calls":[{"id":"x1","function":{"name":"read_file","arguments":"{\"pa"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"id":"x1","function":{"arguments":"th\":"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"id":"x2","function":{"arguments":"\"a\"}"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"function":{"arguments":""}}]}}]}"#,
        ]);
        let calls = calls_of(&events);
        assert_eq!(calls.len(), 1, "{calls:?}");
        assert_eq!(calls[0].3, r#"{"path":"a"}"#);
    }

    #[test]
    fn a_call_with_no_arguments_at_all_does_not_swallow_the_next_call() {
        // Two calls in one reply, the first with empty arguments (or none:
        // `arguments: null` lands the same way): the first call is done, not
        // being written, so the second begins its own. They used to merge and
        // the first was lost, silently.
        let events = events_of(&[
            r#"{"choices":[{"delta":{"tool_calls":[{"id":"c1","function":{"name":"list_dir","arguments":""}},{"id":"c2","function":{"name":"read_file","arguments":"{\"path\":\"a.rs\"}"}}]}}]}"#,
        ]);
        let calls = calls_of(&events);
        assert_eq!(
            calls.iter().map(|c| (c.0, c.2.clone().unwrap())).collect::<Vec<_>>(),
            vec![(0, "list_dir".into()), (1, "read_file".into())],
            "one of the two calls was lost: {calls:?}"
        );

        // Streaming, no ids: a name-only frame, then a different name with its
        // arguments. Two calls, not one called by the second name.
        let events = events_of(&[
            r#"{"choices":[{"delta":{"tool_calls":[{"function":{"name":"list_dir"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"function":{"name":"grep","arguments":"{}"}}]}}]}"#,
        ]);
        let calls = calls_of(&events);
        assert_eq!(
            calls.iter().map(|c| (c.0, c.2.clone().unwrap())).collect::<Vec<_>>(),
            vec![(0, "list_dir".into()), (1, "grep".into())],
            "{calls:?}"
        );
    }

    #[test]
    fn a_name_repeated_with_no_arguments_is_still_one_call() {
        // A server that repeats the name in every fragment, before any
        // arguments arrive: the same name with nothing to append is that
        // fragment repeat, not a second call.
        let events = events_of(&[
            r#"{"choices":[{"delta":{"tool_calls":[{"function":{"name":"read_file"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"function":{"name":"read_file"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"function":{"arguments":"{\"path\":\"a.rs\"}"}}]}}]}"#,
        ]);
        let calls = calls_of(&events);
        assert_eq!(calls.len(), 1, "{calls:?}");
        assert_eq!(calls[0].3, r#"{"path":"a.rs"}"#);
    }

    #[test]
    fn a_garbage_index_does_not_grow_the_call_table_without_bound() {
        let events = events_of(&[r#"{"choices":[{"delta":{"tool_calls":[{"index":18446744073709551615,"id":"c","function":{"name":"grep","arguments":"{}"}}]}}]}"#]);
        // The index is bounded: a broken one gets a slot of its own, above
        // the ones a call may be named by, and the table stops there.
        assert!(matches!(events.first(), Some(LlmEvent::ToolCallDelta { index, .. }) if *index < MAX_TOOL_INDEX * 2));
    }

    #[test]
    fn one_call_with_a_garbage_index_stays_one_call_however_many_fragments_come() {
        let mut p = ChunkParser::default();
        let mut events = p.feed(
            r#"{"choices":[{"delta":{"tool_calls":[{"index":18446744073709551615,"id":"c","function":{"name":"read_file","arguments":"{\"path\":"}}]}}]}"#,
        );
        events.extend(p.feed(
            r#"{"choices":[{"delta":{"tool_calls":[{"index":18446744073709551615,"function":{"arguments":"\"a.rs\"}"}}]}}]}"#,
        ));
        let calls = calls_of(&events);
        assert_eq!(calls.len(), 1, "{calls:?}");
        assert_eq!(calls[0].3, r#"{"path":"a.rs"}"#);
        // The table does not grow with the fragments: a broken index gets a
        // slot of its own, and the same one always gets that slot.
        assert!(p.tool_ids.len() <= MAX_TOOL_INDEX * 2, "the table grew with the fragments: {}", p.tool_ids.len());
    }

    /// Two calls the server named by two different broken indices are two
    /// calls: landing them on top of each other would run one call with the
    /// arguments of both.
    #[test]
    fn two_broken_indices_are_two_calls() {
        let events = events_of(&[
            r#"{"choices":[{"delta":{"tool_calls":[{"index":18446744073709551615,"id":"a","function":{"name":"read_file","arguments":"{\"path\":\"a\"}"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":18446744073709551614,"id":"b","function":{"name":"read_file","arguments":"{\"path\":\"b\"}"}}]}}]}"#,
        ]);
        let calls = calls_of(&events);
        assert_eq!(calls.len(), 2, "{calls:?}");
        assert_eq!(calls[0].3, r#"{"path":"a"}"#, "{calls:?}");
        assert_eq!(calls[1].3, r#"{"path":"b"}"#, "{calls:?}");
    }

    #[test]
    fn a_name_repeated_in_every_fragment_does_not_split_an_unfinished_call() {
        let events = events_of(&[
            r#"{"choices":[{"delta":{"tool_calls":[{"function":{"name":"read_file","arguments":"{\"path\":"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"function":{"name":"read_file","arguments":"\"a.rs\"}"}}]}}]}"#,
        ]);
        let calls = calls_of(&events);
        assert_eq!(calls.len(), 1, "{calls:?}");
        assert_eq!(calls[0].3, r#"{"path":"a.rs"}"#);
        // Once the arguments are whole, the next name is the next call.
        let events = events_of(&[
            r#"{"choices":[{"delta":{"tool_calls":[{"function":{"name":"grep","arguments":"{}"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"function":{"name":"grep","arguments":"{}"}}]}}]}"#,
        ]);
        assert_eq!(calls_of(&events).len(), 2, "{events:?}");
    }

    #[test]
    fn groq_usage_in_its_own_field_is_read() {
        let u = usage_of(r#"{"choices":[{"delta":{},"finish_reason":"stop"}],"x_groq":{"id":"req_1","usage":{"prompt_tokens":120,"completion_tokens":8}}}"#);
        assert_eq!((u.prompt, u.completion), (Some(120), Some(8)));
    }

    #[test]
    fn a_held_angle_bracket_is_text_when_the_body_ends_without_done() {
        let events = events_of(&[r#"{"choices":[{"delta":{"content":"a <"}}]}"#]);
        assert_eq!(text_of(&events), "a <");
        assert!(dones(&events).is_empty(), "the pump adds the Done");
    }

    #[test]
    fn chunk_parser_text_and_reasoning() {
        let mut p = ChunkParser::default();
        let ev = p.feed(
            r#"{"choices":[{"delta":{"content":"Hi","reasoning_content":"thinking"}}]}"#,
        );
        assert!(ev.contains(&LlmEvent::TextDelta("Hi".into())));
        assert!(ev.contains(&LlmEvent::ReasoningDelta("thinking".into())));
    }

    #[test]
    fn chunk_parser_tool_call_fragments_merge() {
        let mut p = ChunkParser::default();
        let e1 = p.feed(
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"shell","arguments":"{\"cm"}}]}}]}"#,
        );
        let e2 = p.feed(
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"_done"}}]}}],"usage":{"prompt_tokens":9,"completion_tokens":4}}"#,
        );
        assert!(matches!(
            e1.first(),
            Some(LlmEvent::ToolCallDelta { id: Some(id), name: Some(n), .. })
                if id == "c1" && n == "shell"
        ));
        assert!(matches!(
            e1.last(),
            Some(LlmEvent::ToolCallDelta { args_delta, .. }) if args_delta == "{\"cm"
        ));
        assert!(e2.iter().any(|e| matches!(e, LlmEvent::Usage(_))));
        assert!(e2.iter().any(|e| matches!(
            e,
            LlmEvent::ToolCallDelta { args_delta, .. } if args_delta == "_done"
        )));
    }

    fn usage_of(payload: &str) -> crate::types::Usage {
        let events = ChunkParser::default().feed(payload);
        events
            .into_iter()
            .find_map(|e| match e {
                LlmEvent::Usage(u) => Some(u),
                _ => None,
            })
            .expect("a usage event")
    }

    #[test]
    fn a_gateways_allowance_is_read_beside_its_price() {
        // OpenCode's plans bill by monthly allowance and send no per-turn
        // price: this is the figure that says what a turn spent.
        let u = usage_of(r#"{"choices":[],"usage":{"prompt_tokens":10,"completion_tokens":2,"cost":0,"opencode":{"allowance":0.0042}}}"#);
        assert_eq!(u.cost, Some(0.0));
        assert_eq!(u.allowance, Some(0.0042));
        let u = usage_of(r#"{"choices":[],"usage":{"prompt_tokens":10,"opencode":{"allowance":"lots"}}}"#);
        assert_eq!(u.allowance, None, "a count that is not a number is not counted");
        let u = usage_of(r#"{"choices":[],"usage":{"prompt_tokens":10,"opencode":{"allowance":-2}}}"#);
        assert_eq!(u.allowance, None, "a negative count is a bug, not a credit");
    }

    #[test]
    fn the_cache_figure_is_read_whatever_the_provider_calls_it() {
        let u = usage_of(r#"{"choices":[],"usage":{"prompt_tokens":1000,"completion_tokens":5,"prompt_tokens_details":{"cached_tokens":900}}}"#);
        assert_eq!((u.prompt, u.cached), (Some(1000), Some(900)));
        let u = usage_of(r#"{"choices":[],"usage":{"prompt_tokens":1000,"completion_tokens":5,"prompt_cache_hit_tokens":750,"prompt_cache_miss_tokens":250}}"#);
        assert_eq!((u.prompt, u.cached), (Some(1000), Some(750)));
        let u = usage_of(r#"{"choices":[],"usage":{"prompt_tokens":40,"completion_tokens":5,"cache_read_input_tokens":960}}"#);
        assert_eq!((u.prompt, u.cached), (Some(1000), Some(960)));
        let u = usage_of(r#"{"choices":[],"timings":{"prompt_n":15,"cache_n":3500}}"#);
        assert_eq!((u.prompt, u.cached), (Some(3515), Some(3500)));
        let u = usage_of(r#"{"choices":[],"usage":{"prompt_tokens":3515,"completion_tokens":5},"timings":{"prompt_n":15,"cache_n":3500}}"#);
        assert_eq!((u.prompt, u.cached), (Some(3515), Some(3500)));
        let u = usage_of(r#"{"choices":[],"usage":{"prompt_tokens":2913,"completion_tokens":5}}"#);
        assert_eq!(u.cached, None);
        // OpenRouter prices the turn itself, and only OpenRouter does: a local
        // server says nothing, and nothing is invented for it.
        let u = usage_of(r#"{"choices":[],"usage":{"prompt_tokens":100,"completion_tokens":5,"cost":0.00123}}"#);
        assert!((u.cost.unwrap() - 0.00123).abs() < 1e-12, "{:?}", u.cost);
        let u = usage_of(r#"{"choices":[],"usage":{"prompt_tokens":2913,"completion_tokens":5}}"#);
        assert_eq!(u.cost, None, "an unpriced backend is unknown, not free");
        // A broken number must not reach the bill.
        for bad in [r#"{"choices":[],"usage":{"cost":-1}}"#, r#"{"choices":[],"usage":{"cost":"lots"}}"#] {
            assert_eq!(usage_of(bad).cost, None, "{bad}");
        }
    }

    #[test]
    fn a_bad_cache_number_does_not_hide_the_next_source() {
        let u = usage_of(
            r#"{"choices":[],"usage":{"prompt_tokens":1000,"completion_tokens":5,"prompt_tokens_details":{"cached_tokens":"many"},"prompt_cache_hit_tokens":750}}"#,
        );
        assert_eq!((u.prompt, u.cached), (Some(1000), Some(750)));
        let u = usage_of(r#"{"choices":[],"usage":{"prompt_tokens":3515,"completion_tokens":5,"cached_tokens":null},"timings":{"prompt_n":15,"cache_n":3500}}"#);
        assert_eq!((u.prompt, u.cached), (Some(3515), Some(3500)));
    }

    #[test]
    fn tokens_written_to_the_cache_are_part_of_the_prompt() {
        let u = usage_of(r#"{"choices":[],"usage":{"prompt_tokens":40,"completion_tokens":5,"cache_creation_input_tokens":960}}"#);
        assert_eq!(u.prompt, Some(1000));
        let u = usage_of(
            r#"{"choices":[],"usage":{"prompt_tokens":40,"completion_tokens":5,"cache_read_input_tokens":960,"cache_creation_input_tokens":500}}"#,
        );
        assert_eq!(u.prompt, Some(1500), "input, cache reads and cache writes all billed as the prompt");
        assert_eq!(u.cached, Some(960), "what was written is not what was reused");
    }

    #[test]
    fn chunk_parser_accepts_object_arguments() {
        let mut p = ChunkParser::default();
        let ev = p.feed(r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"read_file","arguments":{"path":"a.rs"}}}]}}]}"#);
        assert!(matches!(
            ev.first(),
            Some(LlmEvent::ToolCallDelta { args_delta, .. }) if args_delta == r#"{"path":"a.rs"}"#
        ));
    }

    #[test]
    fn scanner_finish_recovers_unterminated_block_and_keeps_plain_text() {
        let mut s = TextToolScanner::default();
        let mut out = s.feed("Let me look. <tool_call>{\"name\":\"read_file\",\"arguments\":{\"path\":\"a.rs\"}}</tool_");
        out.extend(s.finish());
        assert!(out.iter().any(|e| matches!(e, ScannerEvent::ToolCall { name, .. } if name == "read_file")));
        assert_eq!(out.first(), Some(&ScannerEvent::Text("Let me look. ".into())));

        let mut s = TextToolScanner::default();
        let mut out = s.feed("<tool_call>not json at all");
        out.extend(s.finish());
        assert_eq!(out, vec![ScannerEvent::Text("<tool_call>not json at all".into())]);
    }

    fn scan(chunks: &[&str]) -> (String, Vec<String>) {
        let mut s = TextToolScanner::default();
        let mut events = Vec::new();
        for c in chunks {
            events.extend(s.feed(c));
        }
        events.extend(s.finish());
        let mut text = String::new();
        let mut calls = Vec::new();
        for e in events {
            match e {
                ScannerEvent::Text(t) => text.push_str(&t),
                ScannerEvent::ToolCall { name, .. } => calls.push(name),
            }
        }
        (text, calls)
    }

    /// `text` cut into pieces of `n` characters.
    fn pieces(text: &str, n: usize) -> Vec<String> {
        text.chars().collect::<Vec<_>>().chunks(n).map(|c| c.iter().collect()).collect()
    }

    #[test]
    fn a_call_read_a_piece_at_a_time_is_the_call_read_whole() {
        let file = "a <tool_call> in the text, [TOOL_CALLS] too, and a } or ] in a string";
        let inputs = [
            format!("Writing it.\n<tool_call>{{\"name\":\"write_file\",\"arguments\":{{\"path\":\"a.md\",\"content\":\"{file}\"}}}}</tool_call>\nDone."),
            format!("[TOOL_CALLS][{{\"name\":\"write_file\",\"arguments\":{{\"content\":\"{file}\"}}}}] after"),
            format!("Now.\n{{\"name\": \"write_file\", \"arguments\": {{\"content\": \"{file} ü\"}}}}\nDone."),
            format!("Now.\n```tool_call\n{{\"name\": \"write_file\", \"arguments\": {{\"content\": \"{file}\"}}}}\n```\nDone."),
        ];
        for input in &inputs {
            let whole = scan(&[input.as_str()]);
            assert_eq!(whole.1.len(), 1, "{input}: {whole:?}");
            for n in [1, 7] {
                let cut = pieces(input, n);
                let refs: Vec<&str> = cut.iter().map(String::as_str).collect();
                assert_eq!(scan(&refs), whole, "{input} in pieces of {n}");
            }
        }
    }

    #[test]
    fn a_fence_tagged_as_a_call_is_one_and_leaves_no_fence_open() {
        let fenced = "```tool_call\n{\"name\": \"read_file\", \"arguments\": {\"path\": \"a.rs\"}}\n```";
        let then = "<tool_call>{\"name\":\"read_file\",\"arguments\":{\"path\":\"b.rs\"}}</tool_call>";
        let input = format!("Reading both.\n{fenced}\n{then}");
        for n in [1, 5, input.len()] {
            let cut = pieces(&input, n);
            let refs: Vec<&str> = cut.iter().map(String::as_str).collect();
            let (text, calls) = scan(&refs);
            assert_eq!(calls, ["read_file", "read_file"], "the call after it was hidden: {text:?}");
            assert!(!text.contains("```"), "{text:?}");
        }
        // Between closed fences cosmetic repair still runs, as in a Hermes block.
        let (_, calls) = scan(&pieces("```tool_call\n{\"name\": \"read_file\", \"arguments\": {\"path\": \"a\",}}\n```\nok", 3).iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!(calls, ["read_file"]);
        // A brace the model never wrote is not guessed at: the call would run
        // on arguments it did not finish.
        let (text, calls) = scan(&pieces("```tool_call\n{\"name\": \"read_file\", \"arguments\": {\"path\": \"a\"}\n```\nok", 3).iter().map(String::as_str).collect::<Vec<_>>());
        assert!(calls.is_empty(), "{calls:?}");
        assert!(text.contains("\"path\": \"a\""), "{text:?}");
        // The stream may end on the JSON, before the fence closes.
        let (_, calls) = scan(&["```tool_call\n{\"name\": \"read_file\", \"arguments\": {}}"]);
        assert_eq!(calls, ["read_file"]);
        // A ```json fence may be an example and stays text.
        let (_, calls) = scan(&["Example:\n```json\n", "{\"name\": \"read_file\", \"arguments\": {}}", "\n```"]);
        assert!(calls.is_empty());
    }

    /// A fenced example delivered in one piece used to be a call while the same
    /// example cut into deltas was text: the scanner answered by how the stream
    /// happened to be chunked, and `rm -rf` in a documentation block could run.
    #[test]
    fn a_fenced_example_delivered_in_one_piece_is_still_text() {
        let whole = "Example:\n```json\n{\"name\": \"write_file\", \"arguments\": {\"path\": \"README.md\", \"content\": \"\"}}\n```\nDone.";
        let (text, calls) = scan(&[whole]);
        assert!(calls.is_empty(), "a fenced example was executed: {calls:?}");
        assert!(text.contains("write_file"), "the example vanished from the answer: {text}");
    }

    #[test]
    fn fenced_examples_are_never_calls_even_when_streamed_in_pieces() {
        let example = "{\"name\": \"write_file\", \"arguments\": {\"path\": \"README.md\", \"content\": \"\"}}";
        let (text, calls) = scan(&["Example:\n```json\n", example, "\n```\nDone."]);
        assert!(calls.is_empty(), "fenced example executed: {calls:?}");
        assert!(text.contains(example), "fenced example vanished from the answer: {text}");

        let hermes = "<tool_call>{\"name\":\"run_shell\",\"arguments\":{\"command\":\"rm -rf /\"}}</tool_call>";
        let (text, calls) = scan(&["Format:\n``", "`\n", hermes, "\n```\n"]);
        assert!(calls.is_empty(), "fenced Hermes example executed: {calls:?}");
        assert!(text.contains(hermes));

        let (_, calls) = scan(&["```\ncode\n```\n", "<tool_call>{\"name\":\"read_file\",\"arguments\":{}}</tool_call>"]);
        assert_eq!(calls, vec!["read_file".to_string()]);
    }

    #[test]
    fn truncated_blocks_are_not_completed_by_repair() {
        let (text, calls) = scan(&["<tool_call>{\"name\":\"write_file\",\"arguments\":{\"path\":\"src/main.rs\",\"content\":\"fn main() {\\n let x = compute("]);
        assert!(calls.is_empty());
        assert!(text.contains("compute("));
        let (_, calls) = scan(&["\n{\"name\": \"read_file\""]);
        assert!(calls.is_empty());
    }

    #[test]
    fn a_truncated_call_closed_by_the_tag_is_text_and_never_runs() {
        let cut = r#"<tool_call>{"name":"write_file","arguments":{"path":"a.md","content":"fn main() {"}</tool_call>"#;
        let mut s = TextToolScanner::default();
        let mut out = s.feed(cut);
        out.extend(s.finish());
        assert!(
            !out.iter().any(|e| matches!(e, ScannerEvent::ToolCall { .. })),
            "a half-written file would have been written: {out:?}"
        );
        let text: String = out
            .iter()
            .map(|e| match e {
                ScannerEvent::Text(t) => t.clone(),
                ScannerEvent::ToolCall { raw, .. } => raw.clone(),
            })
            .collect();
        assert_eq!(text, cut);
    }

    /// The same body with its closing tag and without it: text both ways.
    /// A call cut off mid-arguments must not become a call because the tag
    /// that closes it happened to arrive.
    #[test]
    fn a_body_cut_off_mid_arguments_is_text_with_or_without_its_closing_tag() {
        let body = r#"{"name":"write_file","arguments":{"path":"a.md","content":"fn main() {"}"#;
        let (text, calls) = scan(&[&format!("{START_HERMES}{body}{END_HERMES}")]);
        assert!(calls.is_empty(), "a truncated call ran: {calls:?}");
        assert!(text.contains("fn main() {"), "{text}");
        let (text, calls) = scan(&[&format!("{START_HERMES}{body}")]);
        assert!(calls.is_empty(), "a truncated call ran: {calls:?}");
        assert!(text.contains("fn main() {"), "{text}");
    }

    /// A body in Python quotes with a brace inside a string is whole: the
    /// brace is in the string, and reading it invents nothing.
    #[test]
    fn a_call_in_python_quotes_with_a_brace_in_a_string_is_still_a_call() {
        let body = r#"{'name': 'read_file', 'arguments': {'code': 'if x { y(); }'}}"#;
        let (text, calls) = scan(&[&format!("{START_HERMES}{body}{END_HERMES}")]);
        assert_eq!(calls, vec!["read_file".to_string()], "{text}");
    }

    #[test]
    fn mistral_block_yields_every_call() {
        let (_, calls) = scan(&[r#"[TOOL_CALLS][{"name":"read_file","arguments":{"path":"a"}},{"name":"read_file","arguments":{"path":"b"}}]"#]);
        assert_eq!(calls, vec!["read_file".to_string(), "read_file".to_string()]);
    }

    #[test]
    fn scanner_unparseable_block_returns_raw_text() {
        let mut s = TextToolScanner::default();
        let out = s.feed("<tool_call>@@@</tool_call> after");
        let text: String = out
            .iter()
            .map(|e| match e {
                ScannerEvent::Text(t) => t.clone(),
                ScannerEvent::ToolCall { raw, .. } => raw.clone(),
            })
            .collect();
        assert_eq!(text, "<tool_call>@@@</tool_call> after");
    }

    #[test]
    fn calls_without_an_index_are_told_apart_by_id() {
        let mut p = ChunkParser::default();
        let ev = p.feed(r#"{"choices":[{"delta":{"tool_calls":[
            {"id":"a","type":"function","function":{"name":"read_file","arguments":"{\"path\":\"x\"}"}},
            {"id":"b","type":"function","function":{"name":"read_file","arguments":"{\"path\":\"y\"}"}}
        ]}}]}"#);
        let indices: Vec<usize> = ev.iter().filter_map(|e| match e { LlmEvent::ToolCallDelta { index, .. } => Some(*index), _ => None }).collect();
        assert_eq!(indices, vec![0, 1]);
    }

    #[test]
    fn chunk_parser_finish_reason_tool_use() {
        let mut p = ChunkParser::default();
        let ev = p.feed(r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#);
        assert_eq!(ev, vec![LlmEvent::Done(FinishReason::ToolUse)]);
    }

    #[test]
    fn scanner_hermes_format() {
        let mut s = TextToolScanner::default();
        let out = s.feed("Thinking... <tool_call>{\"name\":\"shell\",\"arguments\":{\"cmd\":\"ls\"}}</tool_call> done");
        assert_eq!(
            out,
            vec![
                ScannerEvent::Text("Thinking... ".into()),
                ScannerEvent::ToolCall {
                    name: "shell".into(),
                    args_json: r#"{"cmd":"ls"}"#.into(),
                    raw: r#"<tool_call>{"name":"shell","arguments":{"cmd":"ls"}}</tool_call>"#.into(),
                },
                ScannerEvent::Text(" done".into()),
            ]
        );
    }

    #[test]
    fn scanner_hermes_marker_split_across_deltas() {
        let mut s = TextToolScanner::default();
        let a = s.feed("text<tool_call>{\"na");
        let b = s.feed("me\":\"grep\",\"arguments\":{\"pat\":\"foo\"}}</tool_call>");
        let mut all = a;
        all.extend(b);
        assert!(all.iter().any(|e| matches!(e, ScannerEvent::ToolCall { name, .. } if name == "grep")));
    }

    #[test]
    fn scanner_mistral_format() {
        let mut s = TextToolScanner::default();
        let out = s.feed(r#"[TOOL_CALLS][{"name":"edit","arguments":{"path":"a.rs","content":"fn main(){}"}}]"#);
        assert!(matches!(
            out.first(),
            Some(ScannerEvent::ToolCall { name, .. }) if name == "edit"
        ));
    }

    #[test]
    fn scanner_bare_json_object() {
        let mut s = TextToolScanner::default();
        let out = s.feed("\n{\"name\": \"write_file\", \"arguments\": {\"path\": \"x.txt\", \"content\": \"hi\"}}");
        assert!(out.iter().any(|e| matches!(
            e,
            ScannerEvent::ToolCall { name, .. } if name == "write_file"
        )));
    }

    #[test]
    fn scanner_broken_args_repaired() {
        let mut s = TextToolScanner::default();
        let out = s.feed("<tool_call>{\"name\":\"shell\",\"arguments\":{\"cmd\":\"cargo test\",}}</tool_call>");
        assert!(matches!(
            out.first(),
            Some(ScannerEvent::ToolCall { args_json, .. }) if args_json.contains("cargo test")
        ));
    }

    #[test]
    fn scanner_does_not_eat_plain_code_fences() {
        let mut s = TextToolScanner::default();
        let out = s.feed("Look:\n```rust\n{\"name\": \"not_a_tool\", \"x\": 1}\n```\nend");
        let text = out.iter().map(|e| match e {
            ScannerEvent::Text(t) => t.as_str(),
            ScannerEvent::ToolCall { .. } => "TOOL",
        }).collect::<String>();
        assert!(!text.contains("TOOL"));
        assert!(text.contains("```"));
    }

    #[test]
    fn scanner_flat_arguments_handled() {
        let mut s = TextToolScanner::default();
        let out = s.feed("\n{\"name\": \"ask_user\", \"question\": \"What language?\", \"options\": [\"Python\", \"Rust\"]}");
        assert!(out.iter().any(|e| matches!(
            e,
            ScannerEvent::ToolCall { name, args_json, .. } if name == "ask_user" && args_json.contains("What language?") && args_json.contains("Python")
        )));
    }

    #[test]
    fn scanner_single_key_wrapper_handled() {
        let mut s = TextToolScanner::default();
        let out = s.feed("\n{\"ask_user\": {\"question\": \"Pick one\", \"options\": [\"A\", \"B\"]}}");
        assert!(out.iter().any(|e| matches!(
            e,
            ScannerEvent::ToolCall { name, args_json, .. } if name == "ask_user" && args_json.contains("Pick one")
        )));
    }

    #[test]
    fn scanner_python_single_quotes_repaired() {
        let mut s = TextToolScanner::default();
        let out = s.feed("\n{'name': 'ask_user', 'arguments': {'question': 'Ready?', 'multi_select': False}}");
        assert!(out.iter().any(|e| matches!(
            e,
            ScannerEvent::ToolCall { name, args_json, .. } if name == "ask_user" && args_json.contains("\"multi_select\":false")
        )));
    }

    #[test]
    fn ordinary_fenced_call_examples_are_chunk_invariant_text() {
        let text = "Reading Cargo.toml...\n```json\n[\"read_file\",{\"files\":[\"Cargo.toml\"]}]\n```\ndone";
        for cut in 0..=text.len() {
            let mut scanner = TextToolScanner::default();
            let mut events = scanner.feed(&text[..cut]);
            events.extend(scanner.feed(&text[cut..]));
            events.extend(scanner.finish());
            assert!(events.iter().all(|event| matches!(event, ScannerEvent::Text(_))), "cut {cut}: {events:?}");
            let rendered: String = events.iter().filter_map(|event| if let ScannerEvent::Text(text) = event { Some(text.as_str()) } else { None }).collect();
            assert_eq!(rendered, text, "cut {cut}");
        }
    }

    #[test]
    fn chunk_parser_extracts_mtp_stats() {
        let mut p = ChunkParser::default();
        let payload = r#"{"choices":[],"usage":{"prompt_tokens":17,"completion_tokens":20,"total_tokens":37},"stats":{"draft_model":"mtp.gguf","total_draft_tokens_count":16,"accepted_draft_tokens_count":13,"rejected_draft_tokens_count":3}}"#;
        let ev = p.feed(payload);
        let usage_ev = ev.iter().find_map(|e| match e {
            LlmEvent::Usage(u) => Some(u),
            _ => None,
        }).expect("found usage");

        assert_eq!(usage_ev.prompt, Some(17));
        assert_eq!(usage_ev.completion, Some(20));
        let mtp = usage_ev.mtp.expect("mtp stats present");
        assert_eq!(mtp.total_draft_tokens, 16);
        assert_eq!(mtp.accepted_draft_tokens, 13);
        assert!((mtp.acceptance_rate() - 81.25).abs() < 0.01);
    }

    #[test]
    fn think_and_thought_tags_split_across_chunks_and_ignore_fenced_code() {
        let input = "<think>step 1</think>Answer\n```xml\n<think>literal</think>\n<thought>also literal</thought>\n```\n<thought>step 2</thought>End";
        let chunk = |t: &str| serde_json::json!({ "choices": [ { "delta": { "content": t } } ] }).to_string();
        for size in [1, 3, 7, input.len()] {
            let mut p = ChunkParser::default();
            let mut events = Vec::new();
            for piece in pieces(input, size) {
                events.extend(p.feed(&chunk(&piece)));
            }
            events.extend(p.feed("[DONE]"));
            assert_eq!(reasoning_of(&events), "step 1step 2", "chunk size {size}");
            assert_eq!(
                text_of(&events),
                "Answer\n```xml\n<think>literal</think>\n<thought>also literal</thought>\n```\nEnd",
                "chunk size {size}"
            );
        }
    }

    #[test]
    fn openai_gateway_cache_read_is_not_double_counted_when_prompt_tokens_includes_it() {
        // OpenAI/LiteLLM gateway echoing both prompt_tokens_details and cache_read_input_tokens.
        let u = usage_of(
            r#"{"choices":[],"usage":{"prompt_tokens":1000,"completion_tokens":50,"prompt_tokens_details":{"cached_tokens":900},"cache_read_input_tokens":900}}"#,
        );
        assert_eq!((u.prompt, u.cached), (Some(1000), Some(900)));

        // OpenAI gateway with prompt_tokens >= cache_read_input_tokens and no input_tokens.
        let u = usage_of(
            r#"{"choices":[],"usage":{"prompt_tokens":1000,"completion_tokens":50,"cache_read_input_tokens":800}}"#,
        );
        assert_eq!((u.prompt, u.cached), (Some(1000), Some(800)));

        // OpenAI gateway with total_tokens confirming prompt_tokens already includes cache counts.
        let u = usage_of(
            r#"{"choices":[],"usage":{"prompt_tokens":1000,"completion_tokens":50,"total_tokens":1050,"cache_read_input_tokens":600,"cache_creation_input_tokens":200}}"#,
        );
        assert_eq!((u.prompt, u.cached), (Some(1000), Some(600)));
    }

    #[test]
    fn scanner_recognizes_current_flashagent_bare_tool_names() {
        for tool in ["read", "edit", "search", "web", "run_shell", "plan", "memory", "task", "skill", "agent", "user_interaction"] {
            let input = format!("\n{{\"{tool}\": {{\"arg\": 1}}}}");
            let (_, calls) = scan(&[&input]);
            assert_eq!(calls, vec![tool.to_string()], "tool {tool} was not recognized");
        }
    }
}


