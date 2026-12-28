use super::*;

/// Generation speed (tg_3s) while the model writes, and prefill speed / TTFT
/// once it has read the prompt.
pub(crate) struct TokenTracker {
    pub(crate) model: String,
    pub(crate) total_model_tokens: usize,
    /// What the current request has produced so far. The server counts per
    /// request, not per turn, and a turn with tools is many requests: writing
    /// the server's figure straight into the total made every request erase
    /// the ones before it, so a long turn reported only its last step.
    pub(crate) request_tokens: usize,
    /// What the children of this turn have produced, in the same number as the
    /// parent's own output. Their work is this turn's work: a turn that spent
    /// three agents and reports only its own text hides most of what it cost.
    pub(crate) subagent_tokens: usize,
    /// What this turn produced that stays in the conversation, counted by the
    /// app's own tokenizer: the answer, the thinking and the tool calls. A
    /// server's `completion` also counts what it billed but will not send back
    /// (DeepSeek's reasoning is dropped from the next request), so that figure
    /// can be larger than the window ever holds; this one cannot.
    turn_retained_tokens: usize,
    /// The children's total across the whole session, so a new turn counts only
    /// what its children produced after it started.
    pub(crate) subagent_seen: usize,
    pub(crate) window: std::collections::VecDeque<(std::time::Instant, isize)>,
    stream: flashagent_llm::tokenizer::StreamCount,
    reasoning_stream: bool,
    /// The share of the prompt the last turn read from the server's cache. It
    /// describes that turn and nothing else: kept into the next one it turned a
    /// cold prompt into a borrowed cache hit, and that figure was recorded as a
    /// measurement before the server said anything.
    pub(crate) last_f_keep: Option<f64>,
    /// Whether this server prices its own requests at all. Where it does, the
    /// whole assistant message is billed, tool name and arguments included, so
    /// counting those again locally charged a large write_file twice.
    reported_usage: bool,
    /// The streamed text, paired with usage only when that count covers it.
    request_text: String,
    /// Whether this request carried a tool call. The server counts the call
    /// as part of what the model wrote, and the app has the name and the
    /// arguments but not the framing around them, so such a request is not
    /// a measurement of anything.
    request_had_tool: bool,
    pub(crate) turn_start_time: Option<std::time::Instant>,
    pub(crate) first_token_time: Option<std::time::Instant>,
    pub(crate) prompt_tokens: Option<usize>,
    /// What the server last said it read for a whole request. It is the one
    /// honest size of the prompt: a proxy in front of the model (flashmodeld)
    /// prepends a system prompt, tools and memory of its own, and the chat
    /// template wraps what both wrote, none of it visible to the app's own
    /// counting. The context bar takes this as a floor; it describes the
    /// request it was reported for, so a new turn starts without it.
    pub(crate) server_prompt: Option<usize>,
    pub(crate) last_ttft: Option<std::time::Duration>,
    pub(crate) last_prefill_speed: Option<f64>,
    pub(crate) prefill_tracker: PrefillTracker,
    pub(crate) is_running: bool,
    /// Share of draft tokens the model kept, from a server that decodes with a
    /// draft model or MTP heads (llama.cpp): what the MTP presets are tuned by.
    pub(crate) draft_acceptance: Option<f64>,
}

impl TokenTracker {
    pub(crate) fn new(model: String) -> Self {
        Self {
            model,
            total_model_tokens: 0,
            turn_retained_tokens: 0,
            request_tokens: 0,
            subagent_tokens: 0,
            subagent_seen: 0,
            window: std::collections::VecDeque::new(),
            stream: Default::default(),
            reasoning_stream: false,
            last_f_keep: None,
            reported_usage: false,
            request_text: String::new(),
            request_had_tool: false,
            turn_start_time: None,
            first_token_time: None,
            prompt_tokens: None,
            server_prompt: None,
            last_ttft: None,
            last_prefill_speed: None,
            prefill_tracker: PrefillTracker::load_or_default(),
            is_running: false,
            draft_acceptance: None,
        }
    }

    pub(crate) fn on_turn_start(&mut self, model: String, estimated_prompt_tokens: usize) {
        self.model = model;
        self.total_model_tokens = 0;
        self.turn_retained_tokens = 0;
        self.reported_usage = false;
        self.request_tokens = 0;
        // The children's session total carries over on purpose: a child still
        // running when this turn started keeps its earlier tokens to its earlier
        // turn, and only what it produces from here belongs to this one.
        self.subagent_tokens = 0;
        self.window.clear();
        self.stream.reset();
        // The previous turn's cache share says nothing about this prompt. Carried
        // over it made a cold start look like a nearly-free prefill, live and in
        // the learned prefill stats, before the server reported the real one.
        self.last_f_keep = None;
        self.turn_start_time = Some(std::time::Instant::now());
        self.draft_acceptance = None;
        self.first_token_time = None;
        // The text of the answer before has nothing to do with this turn's
        // request, and a measurement built on both is a measurement of
        // nothing. The first request of a turn used to inherit it: only the
        // second step on cleared the buffer, so a regenerate measured its
        // answer against the answer it replaced and the ratio came out
        // impossible, which is what walked the learned counts off.
        self.request_text.clear();
        self.request_had_tool = false;
        self.server_prompt = None;
        self.prompt_tokens = if estimated_prompt_tokens > 0 {
            Some(estimated_prompt_tokens)
        } else {
            None
        };
        self.last_ttft = None;
        self.last_prefill_speed = None;
        self.is_running = true;
    }

    /// The request produced its first output, text or a tool call. A reply that
    /// is nothing but a tool call used to leave this unset: the prefill line went
    /// on counting through the whole tool, as if a request that had already
    /// answered were still being read.
    pub(crate) fn on_first_output(&mut self) {
        if self.first_token_time.is_some() {
            return;
        }
        let now = std::time::Instant::now();
        self.first_token_time = Some(now);
        if let Some(start) = self.turn_start_time {
            let ttft = now.duration_since(start);
            self.last_ttft = Some(ttft);
            let prompt = self.prompt_tokens.unwrap_or(0);
            // What the server read of this prompt is not known yet, and the
            // last turn's share is not a substitute: a sample recorded with a
            // borrowed cache hit is a wrong measurement that the real usage
            // only corrects afterwards. So the whole prompt is taken as read,
            // and only a server that prices nothing at all gets this recorded.
            let cached = 0;
            let eval = prompt.saturating_sub(cached).max(1);
            let spd = eval as f64 / ttft.as_secs_f64().max(0.001);
            self.last_prefill_speed = Some(spd);
            if !self.reported_usage {
                self.prefill_tracker.record(&self.model, prompt, cached, ttft);
            }
        }
    }

    pub(crate) fn on_delta(&mut self, text: &str) -> isize {
        self.on_stream_delta(text, false)
    }

    pub(crate) fn on_stream_delta(&mut self, text: &str, reasoning: bool) -> isize {
        if text.is_empty() {
            return 0;
        }
        self.request_text.push_str(text);
        let now = std::time::Instant::now();
        self.on_first_output();
        if self.reasoning_stream != reasoning {
            self.stream.reset();
            self.reasoning_stream = reasoning;
        }
        let added = self.stream.push(&self.model, text);
        self.request_tokens = self.request_tokens.saturating_add_signed(added);
        self.turn_retained_tokens = self.turn_retained_tokens.saturating_add_signed(added);
        self.total_model_tokens = self.total_model_tokens.saturating_add_signed(added);
        self.window.push_back((now, added));
        added
    }

    pub(crate) fn on_usage(&mut self, usage: &flashagent_llm::Usage) {
        if usage.completion.is_some_and(|n| n >= 0) {
            self.reported_usage = true;
        }
        // The server counted what the model wrote, and the app has what it
        // wrote. That is a measurement of the model itself, and the counter
        // uses it: the model that is being talked to is the one that decides
        // how many tokens a token is.
        // Responses calibrates its raw text before the loop strips tool markup
        // or repeated continuation tails. Relearning from UI text would undo it.
        let sample = (usage.completion_measurement == flashagent_llm::CompletionMeasurement::Full)
            .then_some(usage.completion).flatten().filter(|c| *c > 0);
        if !self.request_had_tool {
            if let Some(count) = sample {
                flashagent_llm::note_measured(&self.model, &self.request_text, count as usize);
            }
        }
        if let Some(mtp) = usage.mtp.filter(|m| m.total_draft_tokens > 0) {
            self.draft_acceptance = Some(mtp.acceptance_rate());
        }
        if let (Some(c), Some(p)) = (usage.cached.filter(|n| *n >= 0), usage.prompt.filter(|n| *n > 0)) {
            let cached = c.min(p) as usize;
            self.last_f_keep = Some(cached as f64 / p as f64);
            if let Some(ttft) = self.last_ttft {
                self.prefill_tracker.record(&self.model, p as usize, cached, ttft);
                let eval = (p as usize).saturating_sub(cached).max(1);
                self.last_prefill_speed = Some(eval as f64 / ttft.as_secs_f64().max(0.001));
            }
        }
        if let Some(p) = usage.prompt {
            if p > 0 {
                self.prompt_tokens = Some(p as usize);
                self.server_prompt = Some(p as usize);
            }
        }
        // The server's count corrects what the deltas estimated, for this
        // request. It is a difference and not a total: the turn's total already
        // holds every earlier request, and taking the server's figure as the
        // turn's total is what made a long turn report only its last step.
        if let Some(c) = usage.completion.filter(|c| *c >= 0) {
            let comp = c as usize;
            self.total_model_tokens = self.total_model_tokens.saturating_sub(self.request_tokens).saturating_add(comp);
            self.request_tokens = comp;
            // Samples describe visible arrival speed, not a burst of hidden
            // tokens revealed by the final usage frame.
        }
    }

    /// A new request starts. The server's count is per request, so the running
    /// estimate has to start again: without this, the second request's figure is
    /// read as a correction of the first and the turn comes out smaller than the
    /// work it did.
    pub(crate) fn on_request_start(&mut self) {
        self.request_tokens = 0;
        self.request_text.clear();
        self.request_had_tool = false;
        self.reported_usage = false;
        self.first_token_time = None;
        self.turn_start_time = Some(std::time::Instant::now());
        self.window.clear();
        self.stream.reset();
        self.last_f_keep = None;
    }

    pub(crate) fn on_identity_change(&mut self) {
        self.reported_usage = false;
        self.server_prompt = None;
        self.prompt_tokens = None;
        self.last_f_keep = None;
        self.last_ttft = None;
        self.last_prefill_speed = None;
        self.window.clear();
        self.stream.reset();
    }

    /// A tool call's name and arguments. Where the server prices the request it
    /// has already billed them, as part of the assistant message that carried
    /// them, and counting them here charged a 1000-token write_file as 2000. A
    /// local model that reports no usage has nobody to correct it, so there the
    /// estimate is the only figure and its tools must not come out free.
    pub(crate) fn on_tool_call(&mut self, name: &str, args_json: &str) {
        self.request_had_tool = true;
        if self.reported_usage {
            // The server counted the call as part of what the model wrote, so
            // the measurement needs the text of it even where the tokens of
            // it are not counted here.
            self.request_text.push_str(name);
            self.request_text.push_str(args_json);
            // The call itself does stay in the conversation, so it is part of
            // what this turn added to the window.
            let added = flashagent_llm::count_tokens(&self.model, name)
                .saturating_add(flashagent_llm::count_tokens(&self.model, args_json));
            self.turn_retained_tokens = self.turn_retained_tokens.saturating_add(added);
            return;
        }
        self.stream.reset();
        self.on_delta(name);
        self.stream.reset();
        self.on_delta(args_json);
        self.stream.reset();
    }

    /// What every child has produced this session, so the turn can count the
    /// difference since it started and nothing twice.
    pub(crate) fn on_subagent_usage(&mut self, session_total: usize) {
        if session_total > self.subagent_seen {
            self.subagent_tokens = self.subagent_tokens.saturating_add(session_total - self.subagent_seen);
        }
        self.subagent_seen = session_total;
    }

    /// What this turn has generated: the parent's own output and its children's,
    /// summed over every request the turn made. A server's figure, so it can
    /// include what a provider will not send back (reasoning) or what another
    /// window held (children). The status line shows the retained figure below.
    pub(crate) fn turn_output(&self) -> usize {
        self.total_model_tokens.saturating_add(self.subagent_tokens)
    }

    /// What this turn added to the conversation: the answer, the thinking and
    /// the tool calls, counted with the same tokenizer as the context bar. A
    /// server's billed completion is a different figure and lives in `/cost`.
    pub(crate) fn retained_output(&self) -> usize {
        self.turn_retained_tokens
    }

    /// What the children produced this session. Their turns are separate
    /// requests, so their output is shown beside this turn's, not inside it:
    /// a window holds the parent conversation, not the children's.
    pub(crate) fn subagent_output(&self) -> usize {
        self.subagent_tokens
    }

    /// Puts back what the children had already produced, for a turn the app
    /// started for itself rather than one the user asked for.
    ///
    /// `spawn_agent` hands the child a thread and returns, so the parent's turn
    /// is over long before the children are. Each finished child then wakes a
    /// turn of the app's own to carry its report to the model, and
    /// `on_turn_start` -- right for a prompt, wrong here -- zeroed the count
    /// those children had already earned. The tokens were not undercounted by
    /// the delta; they were added and then dropped, once per finished child.
    pub(crate) fn restore_children(&mut self, produced: usize) {
        self.subagent_tokens = produced;
    }

    pub(crate) fn on_finished(&mut self) {
        self.is_running = false;
        self.prefill_tracker.flush_async();
    }

    pub(crate) fn tg_3s(&mut self) -> f64 {
        let now = std::time::Instant::now();
        let cutoff = now.checked_sub(std::time::Duration::from_secs(3)).unwrap_or(now);

        while let Some(&(t, _)) = self.window.front() {
            if t < cutoff {
                self.window.pop_front();
            } else {
                break;
            }
        }

        // Nothing came for a while (a tool runs, the model reads): the rate is not
        // "falling", there is no rate. It would decay to 0.3 t/s on screen.
        if self.window.back().is_none_or(|(t, _)| now.duration_since(*t) > std::time::Duration::from_millis(1500)) {
            return 0.0;
        }

        let sum: isize = self.window.iter().map(|(_, n)| *n).sum();
        let earliest = self.window.front().map(|(t, _)| *t).unwrap_or(now);
        let dt = now.duration_since(earliest).as_secs_f64().max(0.25);
        sum.max(0) as f64 / dt
    }

    pub(crate) fn live_prefill_status(&self, nearby: bool) -> Option<String> {
        if self.is_running && self.first_token_time.is_none() {
            let start = self.turn_start_time?;
            let elapsed = start.elapsed();
            // Only a prediction: nothing measured is written from here, so the
            // last turn's cache share may stand in for this turn's. The prefill
            // tracker is never fed from this line.
            let prompt = self.prompt_tokens.unwrap_or(500);
            let cached = (self.last_f_keep.unwrap_or(0.0) * prompt as f64) as usize;
            Some(self.prefill_tracker.format_live_prefill(&self.model, prompt, cached, elapsed, nearby))
        } else {
            None
        }
    }

    /// The share of the prompt the server read from its cache, which it reports
    /// only once the turn is over. Nothing is said on a turn with no hit: on the
    /// first message there is nothing to have cached, and a 0% would read as a
    /// fault rather than as the first line of a conversation.
    pub(crate) fn cache_display(&self) -> Option<String> {
        let share = self.last_f_keep.filter(|s| *s > 0.0)?;
        Some(format!("\x1b[38;2;160;155;145mcache {:.0}%\x1b[0m", share * 100.0))
    }

    /// E.g. `draft 81%`, while a turn runs on a server that reports it.
    pub(crate) fn draft_display(&self) -> Option<String> {
        let rate = self.draft_acceptance.filter(|_| self.is_running)?;
        Some(format!("\x1b[38;2;160;155;145mdraft {rate:.0}%\x1b[0m"))
    }

    pub(crate) fn ttft_display(&self) -> Option<String> {
        let ttft = self.last_ttft?;
        let spd = self.last_prefill_speed?;
        let speed_str = if spd >= 1000.0 {
            format!("{:.1}k t/s", spd / 1000.0)
        } else {
            format!("{:.0} t/s", spd)
        };
        Some(format!("\x1b[38;2;145;205;140mTTFT {:.2}s ({speed_str})\x1b[0m", ttft.as_secs_f64()))
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qwen4_stream_keeps_fields_and_requests_separate() {
        let model = "Qwen4 Thinking Adapted FFI";
        let mut t = TokenTracker::new(model.into());
        t.on_turn_start(model.into(), 0);
        for part in ["<", "thi", "nk", ">"] {
            t.on_stream_delta(part, true);
        }
        assert_eq!(t.request_tokens, 1);
        for part in ["При", "вет", ", мир!"] { t.on_delta(part); }
        assert_eq!(t.request_tokens, 7);
        assert_eq!(t.window.iter().map(|(_, v)| v).sum::<isize>(), 7);
        t.on_request_start();
        t.on_delta("12345");
        assert_eq!(t.request_tokens, 5);
        assert_eq!(t.total_model_tokens, 12);
    }

    #[tokio::test]
    async fn responses_wire_calibrates_raw_output_before_ui_transformations() {
        use std::io::{BufRead, BufReader, Read, Write};
        use futures::StreamExt;
        use flashagent_llm::{ApiProtocol, Client, Endpoint, LlmBackend, LlmEvent};

        let model = "responses-wire-calibration-integration-test";
        let answer = "The displayed answer contains only the fresh prose from this response. ".repeat(10);
        let raw = "A repeated continuation prefix. ".repeat(8) + &answer
            + "<tool_call>{\"name\":\"read_file\",\"arguments\":{\"path\":\"a.rs\"}}</tool_call>";
        let visible = flashagent_llm::count_tokens(model, &raw) * 3 / 5;
        let total = visible + 2000;
        let reply = serde_json::json!({
            "type":"response", "status":"completed", "output":[
                {"type":"reasoning","summary":[{"type":"summary_text","text":"A short summary of hidden reasoning."}],"encrypted_content":"opaque"},
                {"type":"message","content":[{"type":"output_text","text":raw}]}
            ],
            "usage":{"input_tokens":1000,"input_tokens_details":{"cached_tokens":800},
                "output_tokens":total,"output_tokens_details":{"reasoning_tokens":2000}}
        }).to_string();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/responses", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut connection, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(connection.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert!(line.starts_with("POST /v1/responses "), "{line}");
            let mut length = 0;
            loop {
                line.clear();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() { break; }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse::<usize>().unwrap();
                }
            }
            reader.read_exact(&mut vec![0; length]).unwrap();
            write!(connection, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", reply.len(), reply).unwrap();
        });
        let client = Client::new(Endpoint::new(ApiProtocol::OpenAi, url, None), model);
        let mut stream = client.stream(&[ChatMessage::user("answer")], &[]).await.unwrap();
        let mut tracker = TokenTracker::new(model.into());
        tracker.on_turn_start(model.into(), 0);
        while let Some(event) = stream.next().await {
            match event.unwrap() {
                LlmEvent::TextDelta(text) => {
                    assert_eq!(text, raw);
                    // The core keeps only fresh prose after extracting calls and overlaps.
                    tracker.on_delta(&answer);
                }
                LlmEvent::ReasoningDelta(summary) => {
                    tracker.on_delta(&summary);
                }
                LlmEvent::Usage(usage) => tracker.on_usage(&usage),
                _ => {}
            }
        }
        server.join().unwrap();
        assert_eq!(tracker.turn_output(), total);
        assert_eq!(tracker.server_prompt, Some(1000));
        assert_eq!(tracker.last_f_keep, Some(0.8));
    }

    #[test]
    fn responses_output_is_not_relearned_from_filtered_or_repeated_ui_text() {
        let model = "gpt-6.1-sol.responses-wire-calibration-test";
        let answer = "This is the visible answer after the loop removes repeated prefixes and tool markup. ".repeat(10);
        let raw = "A repeated continuation tail. ".repeat(8) + &answer
            + "<tool_call>{\"name\":\"read_file\",\"arguments\":{\"path\":\"a.rs\"}}</tool_call>";
        let visible = flashagent_llm::count_tokens(model, &raw) * 3 / 5;
        let mut tracker = TokenTracker::new(model.into());
        tracker.on_turn_start(model.into(), 0);
        tracker.on_delta("A summary of hidden reasoning. ");
        tracker.on_delta(&answer);
        let total = visible + 2000;
        tracker.on_usage(&flashagent_llm::Usage {
            prompt: Some(1000), cached: Some(800), completion: Some(total as i64),
            completion_measurement: flashagent_llm::CompletionMeasurement::Text(visible as i64),
            ..Default::default()
        });
        assert_eq!(tracker.turn_output(), total, "hidden reasoning remains billed");
        assert_eq!(tracker.server_prompt, Some(1000));
        assert_eq!(tracker.last_f_keep, Some(0.8));
        tracker.on_tool_call("read_file", "{}");
        tracker.on_request_start();
        tracker.on_delta(&answer);
        tracker.on_usage(&flashagent_llm::Usage {
            completion: Some(visible as i64),
            completion_measurement: flashagent_llm::CompletionMeasurement::Text(visible as i64),
            ..Default::default()
        });
        assert_eq!(tracker.turn_output(), total + visible);
    }

    #[test]
    fn unavailable_responses_measurements_do_not_poison_a_plausible_ratio() {
        let model = "responses-unavailable-calibration-test";
        let answer = "An incomplete measurement can still look like a plausible tokenizer ratio. ".repeat(10);
        let count = flashagent_llm::count_tokens(model, &answer);
        let mut tracker = TokenTracker::new(model.into());
        tracker.on_turn_start(model.into(), 0);
        tracker.on_delta(&answer);
        tracker.on_usage(&flashagent_llm::Usage {
            completion: Some((count + count / 5) as i64),
            completion_measurement: flashagent_llm::CompletionMeasurement::Unavailable,
            ..Default::default()
        });
        assert!(flashagent_llm::measurement_of(model).is_none());
        assert_eq!(tracker.turn_output(), count + count / 5);
    }

    #[test]
    fn full_reasoning_streams_keep_the_existing_calibration_path() {
        let model = "full-reasoning-calibration-test";
        let thought = "All of the reasoning is available on this protocol. ".repeat(8);
        let answer = "And this is the answer that follows it. ".repeat(8);
        let full = thought.clone() + &answer;
        let count = flashagent_llm::count_tokens(model, &full) * 3 / 5;
        let mut tracker = TokenTracker::new(model.into());
        tracker.on_turn_start(model.into(), 0);
        tracker.on_delta(&thought);
        tracker.on_delta(&answer);
        tracker.on_usage(&usage(count));
        assert_eq!(tracker.turn_output(), count);
    }

    #[test]
    fn a_draft_model_s_hit_rate_shows_while_the_turn_runs() {
        let mut t = TokenTracker::new("m".into());
        t.on_turn_start("m".into(), 0);
        assert_eq!(t.draft_display(), None, "a server without a draft model says nothing");
        let mtp = flashagent_llm::MtpStats { total_draft_tokens: 16, accepted_draft_tokens: 13 };
        t.on_usage(&flashagent_llm::Usage { mtp: Some(mtp), ..Default::default() });
        assert!(t.draft_display().is_some_and(|d| d.contains("draft 81%")), "{:?}", t.draft_display());
        t.on_finished();
        assert_eq!(t.draft_display(), None);
        t.on_turn_start("m".into(), 0);
        assert_eq!(t.draft_display(), None, "each turn reports its own");
    }

    fn usage(completion: usize) -> flashagent_llm::Usage {
        flashagent_llm::Usage { completion: Some(completion as i64), ..Default::default() }
    }

    #[test]
    fn children_keep_counting_after_the_turn_that_started_them_has_ended() {
        // The parent stops and the children go on: the work is still this
        // session's work, and a counter that froze at the parent's last word
        // made a background agent look free.
        let mut t = TokenTracker::new("m".into());
        t.on_turn_start("m".into(), 0);
        t.on_usage(&usage(500));
        t.on_subagent_usage(1000);
        assert_eq!(t.turn_output(), 1500);
        t.on_finished();
        // The parent is idle now. Three children carry on.
        t.on_subagent_usage(3400);
        assert_eq!(t.turn_output(), 3900, "500 of parent, 3400 of children, counted while nobody was typing");
        t.on_subagent_usage(4600);
        assert_eq!(t.turn_output(), 5100, "and the next slice, not the whole session total again");
    }

    #[test]
    fn millions_of_tokens_read_as_millions_and_not_as_thousands_of_thousands() {
        // The status bar had its own rule that stopped at `k`, so the same work
        // read as "4621.2k out" there and "4.6M" in /goal.
        assert_eq!(flashagent_tui::goal::human_count(4_621_200), "4.6M");
        assert_eq!(flashagent_tui::goal::human_count(999_999), "1000.0k");
        assert_eq!(flashagent_tui::goal::human_count(1_000_000), "1.0M");
        assert_eq!(flashagent_tui::goal::human_count(12_500), "12.5k");
        assert_eq!(flashagent_tui::goal::human_count(950), "950");
    }

    #[test]
    fn a_turn_with_several_requests_reports_all_of_them_and_not_only_the_last() {
        // The server counts a request, not a turn. A turn that calls tools makes
        // several, and taking each figure as the turn's total made every request
        // erase the ones before it, so a long turn reported only its last step.
        let mut t = TokenTracker::new("m".into());
        t.on_turn_start("m".into(), 0);
        t.on_usage(&usage(300));
        t.on_request_start();
        t.on_usage(&usage(250));
        t.on_request_start();
        t.on_usage(&usage(400));
        assert_eq!(t.turn_output(), 950, "300 + 250 + 400, not 400");
    }

    #[test]
    fn a_turn_counts_what_its_children_wrote_without_counting_it_twice() {
        let mut t = TokenTracker::new("m".into());
        t.on_turn_start("m".into(), 0);
        t.on_usage(&usage(200));
        t.on_subagent_usage(1_000);
        assert_eq!(t.turn_output(), 1_200, "the parent's 200 and the children's 1000");
        // The same total arriving again is the same turn, not more output.
        t.on_subagent_usage(1_000);
        assert_eq!(t.turn_output(), 1_200);
        t.on_subagent_usage(1_400);
        assert_eq!(t.turn_output(), 1_600, "only what came after the last reading");
    }

    #[test]
    fn a_new_turn_does_not_inherit_what_the_last_one_generated() {
        let mut t = TokenTracker::new("m".into());
        t.on_turn_start("m".into(), 0);
        t.on_usage(&usage(500));
        t.on_subagent_usage(800);
        assert_eq!(t.turn_output(), 1_300);
        t.on_turn_start("m".into(), 0);
        assert_eq!(t.turn_output(), 0, "a new turn starts its own count");
        // A child still running keeps counting into the turn that is live now.
        t.on_subagent_usage(950);
        assert_eq!(t.turn_output(), 150, "what it wrote after this turn started");
    }

    #[test]
    fn reasoning_is_generation_and_is_counted_as_such() {
        // Reasoning is tokens the model spent, so it belongs in what a turn
        // generated. It arrives as its own delta and goes through the same path
        // as the answer, which is the point: a thought costs what a sentence
        // costs.
        let mut t = TokenTracker::new("m".into());
        t.on_turn_start("m".into(), 0);
        t.on_delta("the user asked for a plan, so the plan needs");
        t.on_delta(" what it is for, and that is the first clause");
        assert!(t.turn_output() > 0, "a thought is output too");
    }

    #[test]
    fn the_status_output_counts_only_what_the_window_keeps() {
        let mut t = TokenTracker::new("m".into());
        t.on_turn_start("m".into(), 0);
        t.on_delta(&"word ".repeat(100));
        let retained = t.retained_output();
        assert!(retained > 0);
        // A billed completion larger than the text is reasoning the provider
        // will not replay: it was paid for, but it is not in the window, so the
        // status figure does not grow with it.
        t.on_usage(&usage(20_000));
        assert_eq!(t.retained_output(), retained, "billed and retained are different figures");
        assert_eq!(t.turn_output(), 20_000, "the billed figure keeps its own meaning");
        // A tool call does stay in the conversation, so it counts.
        t.on_tool_call("read_file", r#"{"path":"a.rs"}"#);
        assert!(t.retained_output() > retained, "a tool call left out of the conversation");
        // A new turn starts its own count.
        t.on_turn_start("m".into(), 0);
        assert_eq!(t.retained_output(), 0, "the last turn's answer is not this one's output");
    }

    #[test]
    fn a_child_turn_is_named_apart_from_the_parent_turn() {
        let mut t = TokenTracker::new("m".into());
        t.on_turn_start("m".into(), 0);
        t.on_delta("the parent writes its own answer");
        let parent = t.retained_output();
        t.on_subagent_usage(5_000);
        assert_eq!(t.retained_output(), parent, "a child's output is not added to the parent's");
        assert_eq!(t.subagent_output(), 5_000);
        assert_eq!(t.turn_output(), parent + 5_000, "the billed turn figure still carries both");
    }

    #[test]
    fn a_server_count_below_the_deltas_corrects_the_total_down() {
        // A rejected draft makes the server count less than the deltas did. The
        // total follows it rather than being replaced by it, so a later request
        // still adds to what this one really cost.
        let mut t = TokenTracker::new("m".into());
        t.on_turn_start("m".into(), 0);
        t.on_delta(&"word ".repeat(100));
        let estimated = t.turn_output();
        t.on_usage(&usage(20));
        assert_eq!(t.turn_output(), 20, "the server's figure for this request");
        t.on_request_start();
        t.on_usage(&usage(30));
        assert_eq!(t.turn_output(), 50, "20 for the first request plus 30 for the next");
        assert!(estimated > 20, "the deltas had over-counted, which is what made this worth correcting");
    }

    #[test]
    fn a_reply_that_is_only_a_tool_call_ends_the_live_prefill_line() {
        // The line was tied to the first streamed text. A model that answers
        // with a call and no prose left it unset, so the counter ran through the
        // whole tool and the screen claimed a request was still being read.
        let mut t = TokenTracker::new("m".into());
        t.on_turn_start("m".into(), 20_000);
        t.on_request_start();
        assert!(t.live_prefill_status(true).is_some(), "a request that has not answered yet is shown");
        t.on_first_output();
        assert!(t.live_prefill_status(true).is_none(), "the call is the answer: the prefill is over");
    }

    #[test]
    fn a_new_turn_does_not_measure_its_prefill_with_the_last_turns_cache_share() {
        // The learned prefill stats are what the MTP presets are tuned by, and
        // they are written from the first token of a turn, before the server has
        // reported this turn's cache hit. Carrying the previous turn's share
        // into it recorded a 90%-cached sample for a cold prompt, and a cold
        // prompt's real figure (every token evaluated) only corrected it
        // afterwards.
        let mut t = TokenTracker::new("m".into());
        t.on_turn_start("m".into(), 20_000);
        // A turn that ran against a warm prefix: 90% of its prompt came from the
        // cache. `on_usage` is what says so.
        t.on_usage(&flashagent_llm::Usage { prompt: Some(20_000), cached: Some(18_000), ..Default::default() });
        assert_eq!(t.last_f_keep, Some(0.9), "the sample turn really was mostly cached");

        // The next turn starts cold. Nothing of the last one may stand in for it,
        // which is what stopped a 90%-hit figure being read as this prompt's.
        t.on_turn_start("m".into(), 20_000);
        assert_eq!(t.last_f_keep, None, "the previous turn's cache share outlived its turn");

        // And the sample a turn records takes no share at all, however the field
        // came to be set: the whole prompt is taken as read, because the server
        // has not yet said how much of it it had cached. This tracker prices
        // nothing, which is the only case where a sample is taken from the first
        // token here rather than from the server's own report afterwards.
        let mut unpriced = TokenTracker::new("m".into());
        unpriced.prefill_tracker = flashagent_tui::prefill::PrefillTracker::default();
        unpriced.on_turn_start("m".into(), 20_000);
        unpriced.last_f_keep = Some(0.9);
        // A real prompt takes longer than a few milliseconds to read; a sample
        // faster than that is a timer artefact and is dropped, not recorded.
        std::thread::sleep(std::time::Duration::from_millis(20));
        unpriced.on_delta("the first words of a new answer");
        let ttft = unpriced.last_ttft.unwrap().as_secs_f64();
        let recorded = unpriced.prefill_tracker.profiles.get("m").expect("the sample was recorded");
        assert_eq!(recorded.total_samples, 1, "the first token of the turn records a sample");
        let whole_prompt_read = 20_000.0 / ttft;
        assert!(
            (recorded.overall_speed_tok_s - whole_prompt_read).abs() < whole_prompt_read * 0.01,
            "recorded {:?}, which is the whole prompt read; a borrowed 90% hit would read about {:?}",
            recorded.overall_speed_tok_s,
            2_000.0 / ttft
        );
    }

    /// What `App::on_subagent_event` does with one child's event, and what
    /// `App::deliver_task_notices` does when a finished child's report wakes a
    /// turn of the app's own. Spelled out here rather than driven through a live
    /// `App`, because this accounting is the whole of what is under test.
    struct Session {
        tree: flashagent_tui::agents::AgentTree,
        tokens: TokenTracker,
    }

    impl Session {
        fn new() -> Self {
            let mut s = Self { tree: flashagent_tui::agents::AgentTree::default(), tokens: TokenTracker::new("m".into()) };
            s.tokens.on_turn_start("m".into(), 0);
            s
        }

        /// The turn the app starts for itself when a notice is waiting and
        /// nobody is typing.
        fn start_continuation_turn(&mut self) {
            let children_so_far = self.tokens.subagent_tokens;
            self.tokens.on_turn_start("m".into(), 0);
            self.tokens.restore_children(children_so_far);
        }

        fn child_event(&mut self, id: &str, event: flashagent_core::loop_::LoopEvent) {
            let event = flashagent_core::SubagentEvent { id: id.into(), role: "researcher".into(), event, provider: None, model: None };
            if !self.tree.apply(&event) {
                return;
            }
            let spent: usize = self.tree.rows().iter().map(|r| r.usage.completion_tokens as usize).sum();
            self.tokens.on_subagent_usage(spent);
        }

        fn child_step(&mut self, id: &str, completion: i64) {
            self.child_event(
                id,
                flashagent_core::loop_::LoopEvent::Usage(flashagent_llm::Usage {
                    prompt: Some(90_000),
                    completion: Some(completion),
                    cached: Some(85_000),
                    ..Default::default()
                }),
            );
        }

        fn child_finishes(&mut self, id: &str) {
            self.child_event(id, flashagent_core::loop_::LoopEvent::Done(flashagent_core::DoneReason::Completed));
        }
    }

    #[test]
    fn a_turn_the_app_started_for_itself_does_not_take_the_childrens_work_off_the_bar() {
        // A live run against a real model, where the parent delegated and walked
        // away: the rows read 997.0k, 2598.6k, 3224.8k and 1792.9k tokens, and the
        // status bar read 72.1k. The children were not undercounted by the delta
        // the bar adds -- they were counted, and then thrown away.
        //
        // `spawn_agent` hands the child a thread and returns, so the parent's
        // turn ends while the children are still working. When the first of them
        // reports, `deliver_task_notices` finds nobody typing and starts a turn
        // of its own to carry the notice -- and `on_turn_start`, which is right
        // for a new prompt, zeroes what the children had produced. Every child
        // that finished took the bar back to nothing, and the turn that was live
        // when the last one answered held only the parent's own 72.1k.
        let mut s = Session::new();
        let mut children_total = 0i64;

        // Four children, over many steps each, interleaved the way they run.
        for (id, steps) in [("sub1", 20usize), ("sub2", 31), ("sub3", 39), ("sub4", 29)] {
            for _ in 0..steps {
                s.child_step(id, 8_000);
                children_total += 8_000;
            }
        }
        // The parent's own answer to the prompt that started all this.
        s.tokens.on_usage(&usage(20_000));
        assert_eq!(s.tokens.turn_output() as i64, children_total + 20_000, "one turn: every child's output, once");

        // The parent's turn ends; the children go on. Their work is still on the
        // bar, and the rows still say what they spent.
        s.tokens.on_finished();
        for _ in 0..5 {
            s.child_step("sub4", 8_000);
            children_total += 8_000;
        }
        assert_eq!(s.tokens.turn_output() as i64, children_total + 20_000, "the turn is over and the children are still counted");

        // Each finished child wakes a turn of the app's own to carry its report.
        for id in ["sub1", "sub2", "sub3"] {
            s.child_finishes(id);
            s.start_continuation_turn();
        }
        s.child_finishes("sub4");
        s.start_continuation_turn();
        s.tokens.on_usage(&usage(5_000));

        assert_eq!(
            s.tokens.turn_output() as i64,
            children_total + 5_000,
            "four children, four continuation turns, and not one of their tokens off the bar"
        );
        // The parent's own earlier output stays with the earlier turn, which is
        // what `on_turn_start` has always done; only the children are put back.
    }

    #[test]
    fn a_new_prompt_still_starts_the_bar_over() {
        // The fix above must not turn `turn_output` into a session total: a
        // prompt the user typed is a new turn, and the last turn's tokens are
        // not this one's output.
        let mut t = TokenTracker::new("m".into());
        t.on_turn_start("m".into(), 0);
        t.on_usage(&usage(20_000));
        t.on_subagent_usage(500_000);
        t.on_turn_start("m".into(), 0);
        assert_eq!(t.turn_output(), 0, "a new prompt starts its own count");
    }

    #[test]
    fn a_new_turn_does_not_inherit_the_answer_it_replaces() {
        // The first request of a turn never used to clear the text buffer:
        // only the second step on did. A regenerate therefore measured its
        // answer against a text that still held the answer it was replacing.
        // The ratio came out impossible, and the learned correction moved the
        // count with every retry.
        let mut t = TokenTracker::new("m".into());
        t.on_turn_start("m".into(), 0);
        t.on_delta("an answer the user will ask to see again");
        t.on_usage(&usage(30));
        assert!(!t.request_text.is_empty(), "the measurement needs the text while the turn lives");
        t.on_turn_start("m".into(), 0);
        assert!(t.request_text.is_empty(), "the discarded answer is not this turn's text");
        assert!(!t.request_had_tool, "the last turn's tool call is not this turn's either");
        t.on_delta("fresh answer");
        assert_eq!(t.request_text, "fresh answer", "only this turn's words are measured");
    }

    #[test]
    fn the_server_s_prompt_count_stands_until_the_next_turn() {
        // The floor the context bar stands on is the prompt of the request it
        // was reported for: a new turn (a regenerate above all, which just
        // cut the history) estimates fresh until the server speaks again.
        let mut t = TokenTracker::new("m".into());
        t.on_turn_start("m".into(), 0);
        assert_eq!(t.server_prompt, None);
        t.on_usage(&flashagent_llm::Usage { prompt: Some(9_755), completion: Some(4), ..Default::default() });
        assert_eq!(t.server_prompt, Some(9_755));
        t.on_turn_start("m".into(), 0);
        assert_eq!(t.server_prompt, None, "the old request's prompt says nothing about this one");
    }

    #[test]
    fn a_deltas_estimate_is_never_double_counted_when_the_server_agrees() {
        let mut t = TokenTracker::new("m".into());
        t.on_turn_start("m".into(), 0);
        t.on_delta("some words here");
        let before = t.turn_output();
        // The server says what the deltas already counted, as it would for a
        // request whose estimate happened to be right.
        t.on_usage(&usage(before));
        assert_eq!(t.turn_output(), before, "the same figure twice is not twice the output");
        t.on_request_start();
        t.on_usage(&usage(50));
        assert_eq!(t.turn_output(), before + 50, "the next request is added, not folded in");
    }
}
