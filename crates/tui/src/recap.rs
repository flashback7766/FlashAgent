use super::*;

/// By script, when clearly not English. Crude but reliable for the case that
/// matters: a model answering a Russian conversation in English.
pub(crate) fn script_language(text: &str) -> Option<&'static str> {
    let mut cyrillic = 0usize;
    let mut latin = 0usize;
    let mut cjk = 0usize;
    let mut other = 0usize;
    for c in text.chars().filter(|c| c.is_alphabetic()) {
        match c as u32 {
            0x0400..=0x04FF => cyrillic += 1,
            0x0041..=0x005A | 0x0061..=0x007A => latin += 1,
            0x3040..=0x30FF | 0x4E00..=0x9FFF => cjk += 1,
            _ => other += 1,
        }
    }
    let total = cyrillic + latin + cjk + other;
    if total < 12 {
        return None;
    }
    let share = |n: usize| n as f32 / total as f32;
    // Code and identifiers are Latin even in a Russian conversation.
    if share(cyrillic) > 0.25 {
        Some("Russian")
    } else if share(cjk) > 0.25 {
        Some("Chinese or Japanese, matching the user")
    } else {
        None
    }
}

/// What one background call is asked for and brings back. The title names the
/// session for the picker; it is the last field in the schema, so an answer cut
/// off at the token limit loses the title and keeps the recap.
pub(crate) type RecapAndTitle = (String, Option<String>, Option<String>);

/// The messages one recap call is made of. The opening exchange names the
/// session and the latest exchange is what the recap and the suggestion are
/// about; both are in one request so the extra call a local server pays for
/// happens once, not twice.
pub(crate) fn build_recap_messages(history: &[ChatMessage]) -> Option<Vec<ChatMessage>> {
    let last_user_idx = history.iter().rposition(flashagent_core::is_prompt)?;

    let user_msg = history.get(last_user_idx)?;
    let raw_prompt = extract_user_prompt(&user_msg.content);
    let user_prompt = if raw_prompt.trim().is_empty() && !user_msg.images.is_empty() {
        "[image]"
    } else {
        raw_prompt
    };

    let turn_messages = &history[last_user_idx..];
    let assistant_msg = turn_messages.iter().rev().find(|m| m.role == flashagent_llm::Role::Assistant);
    let asst_text = assistant_msg.map(|m| m.content.as_str()).unwrap_or("");
    if asst_text.trim().is_empty() {
        return None;
    }

    // The title names the conversation from its opening, not from whatever
    // exchange the recap happened to run after: by the time the user has gone
    // quiet enough for this call, they may have sent five prompts, and a name
    // taken from the fifth describes the last thing done rather than the
    // session's subject.
    let first_user_idx = history.iter().position(flashagent_core::is_prompt)?;
    let first_user = history.get(first_user_idx)?;
    let first_raw = extract_user_prompt(&first_user.content);
    let first_prompt = if first_raw.trim().is_empty() && !first_user.images.is_empty() {
        "[image]".to_string()
    } else {
        first_raw.to_string()
    };
    let first_answer = history[first_user_idx + 1..]
        .iter()
        .find(|m| m.role == flashagent_llm::Role::Assistant && !m.content.trim().is_empty())
        .map(|m| m.content.as_str())
        .unwrap_or("");

    let user_snip = flashagent_tui::truncate_middle(user_prompt, 200);
    let asst_snip = flashagent_tui::truncate_middle(asst_text, 600);
    let opening_snip = flashagent_tui::truncate_middle(&first_prompt, 200);
    let opening_answer = flashagent_tui::truncate_middle(first_answer, 400);

    let system_prompt =
        "You are a conversation analyzer. Return strictly JSON with the following fields:\n\
        {\n  \
          \"recap\": \"one concise past-tense sentence of what was explained or done in the latest exchange\",\n  \
          \"suggestion\": \"the next message the USER will send to the assistant, in imperative mood, about the work just done (e.g. 'Show Swift code examples', 'Explain how safety works', 'Run the tests and fix what fails'). It must name a concrete subject that already came up, and the assistant must be able to act on it without asking the user anything back. A message that asks the user to choose, specify or describe what they want is the assistant talking, not the user - never write one. If there is no concrete subject yet (a greeting, small talk), return an empty string. Write it in the language of the conversation. Do not repeat the existing query!\",\n  \
          \"title\": \"a name for this conversation, taken from Conversation opening and not from the latest exchange: 3 to 7 words naming the concrete subject of the opening request, in the language of the conversation. Not a sentence, no quotes around it\"\n\
        }\n\
        Do NOT generate any internal thinking or explanations. Start immediately with { and return only valid JSON.";

    // Small models follow a named language, not "the language of the conversation".
    let language_rule = match script_language(&format!("{user_snip} {asst_snip}")) {
        Some(lang) => format!(
            "\nThe conversation is in {lang}. Write BOTH fields in {lang}, not in English."
        ),
        None => String::new(),
    };
    let user_turn_info = format!(
        "Conversation opening (the title names this, even when later work has moved on):\n\
         User prompt: {opening_snip}\nAssistant response: {opening_answer}{language_rule}\n\n\
         Latest exchange (the recap and suggestion are about this):\n\
         User prompt: {user_snip}\nAssistant response: {asst_snip}"
    );
    let query_messages = vec![
        ChatMessage::system(system_prompt),
        ChatMessage::user(user_turn_info),
    ];
    Some(query_messages)
}

/// Derive a clean zero-LLM session title from the first user prompt (~60 chars).
pub(crate) fn derive_session_title(history: &[ChatMessage]) -> Option<String> {
    let first_user = history.iter().find(|m| flashagent_core::is_prompt(m))?;
    let raw = extract_user_prompt(&first_user.content);
    let cleaned = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        return None;
    }
    let truncated: String = if cleaned.chars().count() > 60 {
        let head: String = cleaned.chars().take(59).collect();
        format!("{}…", head.trim_end())
    } else {
        cleaned.to_string()
    };
    sanitize_session_title(&truncated).or(Some(truncated))
}

#[allow(dead_code)]
pub(crate) async fn generate_llm_recap_and_suggestion(
    source: &BackendSource,
    history: &[ChatMessage],
) -> Option<RecapAndTitle> {
    let query_messages = build_recap_messages(history)?;
    let turn_opts = flashagent_llm::TurnOptions {
        thinking: flashagent_llm::ThinkingEffort::Off,
        custom_effort: Some("none".to_string()),
        temperature: Some(0.2),
        // Models asked not to think often think anyway: one run spent 361 of 512
        // tokens reasoning and never closed the JSON.
        max_tokens: Some(1500),
        ..Default::default()
    };

    let overall_task = async {
        let mut stream = source.turn_with_options(&query_messages, &[], &turn_opts).await.ok()?;
        use futures::StreamExt;
        let mut collected = String::new();
        let mut reasoning_collected = String::new();
        while let Some(ev_res) = stream.next().await {
            if let Ok(ev) = ev_res {
                match ev {
                    flashagent_llm::LlmEvent::TextDelta(delta) => {
                        collected.push_str(&delta);
                    }
                    flashagent_llm::LlmEvent::ReasoningDelta(delta) => {
                        reasoning_collected.push_str(&delta);
                    }
                    flashagent_llm::LlmEvent::Done(_) => break,
                    _ => {}
                }
            }
        }
        if let Some(parsed) = parse_recap_and_suggestion_json(&collected) {
            Some(parsed)
        } else {
            parse_recap_and_suggestion_json(&reasoning_collected)
        }
    };

    // Room for large local models (26B Gemma: ~8 s TTFT plus generation) and slow CPUs.
    tokio::time::timeout(std::time::Duration::from_secs(90), overall_task).await.ok()?
}

pub(crate) fn parse_recap_and_suggestion_json(raw: &str) -> Option<RecapAndTitle> {
    // The reasoning that came in the text stream is cut out. The text is
    // owned, so no borrow can outlive the buffer it points at: the old code
    // pointed at a buffer it overwrote a line later, and it worked only
    // because the borrow was dead by then.
    let mut owned = raw.trim().to_string();
    for (open, close) in [("<thought>", "</thought>"), ("<think>", "</think>")] {
        if let (Some(start), Some(end)) = (owned.find(open), owned.find(close)) {
            if end > start {
                let before = owned[..start].to_string();
                let after = owned[end + close.len()..].to_string();
                owned = format!("{before} {after}").trim().to_string();
            }
        }
    }
    let text = owned.as_str();

    let candidate = if let Some(code_start) = text.find("```") {
        let after_fence = &text[code_start + 3..];
        let content_start = if after_fence.to_lowercase().starts_with("json") {
            &after_fence[4..]
        } else {
            after_fence
        };
        if let Some(code_end) = content_start.find("```") {
            &content_start[..code_end]
        } else {
            content_start
        }
    } else {
        text
    };

    let json_str = if let (Some(first_brace), Some(last_brace)) = (candidate.find('{'), candidate.rfind('}')) {
        if first_brace <= last_brace {
            &candidate[first_brace..=last_brace]
        } else {
            candidate.trim()
        }
    } else {
        candidate.trim()
    };

    // A cut-off answer leaves the object unclosed, and repair would invent the
    // end of a sentence. Fields are read literally instead; an unclosed value is
    // dropped.
    let parsed: serde_json::Value = match serde_json::from_str(json_str) {
        Ok(v) => v,
        Err(_) => flashagent_llm::repair_json(json_str)
            .and_then(|r| serde_json::from_str(&r).ok())
            .filter(|_: &serde_json::Value| !json_str.trim_end().ends_with(|c: char| c != '}'))
            .unwrap_or(serde_json::Value::Null),
    };

    // The recap is asked for first, so it is usually complete even when cut off.
    let recap_raw = match parsed.get("recap").and_then(|s| s.as_str()) {
        Some(found) => found.to_string(),
        None => salvage_json_string_field(json_str, "recap")?,
    };
    let recap = recap_raw.trim().trim_matches('\"').to_string();
    if recap.is_empty() || is_generic_recap(&recap) {
        return None;
    }

    let suggestion = parsed
        .get("suggestion")
        .and_then(|s| s.as_str())
        .map(str::to_string)
        .or_else(|| salvage_json_string_field(json_str, "suggestion"))
        .and_then(|s| sanitize_user_suggestion(&s));

    let title = parsed
        .get("title")
        .and_then(|s| s.as_str())
        .map(str::to_string)
        .or_else(|| salvage_json_string_field(json_str, "title"))
        .and_then(|s| sanitize_session_title(&s));

    Some((recap, suggestion, title))
}

/// The picker shows the name on one line beside a time and a count: the
/// newlines a model puts in the middle become spaces, the quote marks it likes
/// to wrap answers in come off, and a name that runs on is cut. The display
/// cuts it shorter still.
pub(crate) fn sanitize_session_title(s: &str) -> Option<String> {
    let text = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = text.trim_matches(['"', '\'', '«', '»']).trim();
    // The model sometimes dresses a name in status glyphs ("●▶ fix the
    // parser"): the picker shows them as noise before the subject. Words
    // survive, decoration goes — and the spaces between the glyphs go too,
    // or one pass would leave the next glyph behind. The set is written as
    // code points (the geometric-shape block plus the few outside it), so
    // the font test does not take them for symbols the UI draws.
    let is_decoration = |c: char| {
        let n = c as u32;
        matches!(n, 0x25A0..=0x25CF | 0x2022 | 0x25E6 | 0x2726 | 0x2727 | 0x2013 | 0x2014 | 0x203A | 0x00B7 | 0x00BB) || c == '*' || c == ' ' || c == '\t'
    };
    let text = text.trim_start_matches(is_decoration).trim();
    if text.is_empty() || is_generic_recap(text) {
        return None;
    }
    let text = flashagent_tui::truncate_middle(text, 80);
    (!text.is_empty()).then_some(text)
}

/// Takes the text between the quotes after `"field":` up to the first
/// unescaped quote or the end.
///
/// An unclosed value is dropped, not guessed, unless it is long enough and
/// ends like a whole sentence: that is an answer that was cut off at the end,
/// and the words that arrived are complete.
pub(crate) fn salvage_json_string_field(raw: &str, field: &str) -> Option<String> {
    let key = format!("\"{field}\"");
    let after_key = &raw[raw.find(&key)? + key.len()..];
    let after_colon = after_key.trim_start().strip_prefix(':')?.trim_start();
    let body = after_colon.strip_prefix('"')?;

    let mut value = String::new();
    let mut chars = body.chars();
    let mut closed = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n') => value.push('\n'),
                Some('t') => value.push('\t'),
                Some(esc) => value.push(esc),
                None => break,
            },
            '"' => {
                closed = true;
                break;
            }
            other => value.push(other),
        }
    }
    let value = value.trim().to_string();
    // Unclosed: keep only if long enough and ending on a sentence end.
    if !closed && (value.len() < 20 || !value.ends_with(['.', '!', '?'])) {
        return None;
    }
    (!value.is_empty()).then_some(value)
}

pub(crate) fn sanitize_user_suggestion(s: &str) -> Option<String> {
    let mut trimmed = s.trim().trim_matches('"').trim_matches('\'').trim();
    if trimmed.is_empty() || is_generic_suggestion(trimmed) || is_addressed_to_the_user(trimmed) {
        return None;
    }

    trimmed = trimmed
        .trim_matches('«')
        .trim_matches('»')
        .trim_matches('"')
        .trim_matches('\'')
        .trim();

    let mut text = trimmed.to_string();
    let lower = text.to_lowercase();

    // Assistant-style questions become user imperatives.
    if lower.starts_with("would you like to see examples of ") {
        text = format!("Show code examples of {}", &trimmed["would you like to see examples of ".len()..]);
    } else if lower.starts_with("would you like to see ") {
        text = format!("Show {}", &trimmed["would you like to see ".len()..]);
    } else if lower.starts_with("would you like to know more about ") {
        text = format!("Explain more about {}", &trimmed["would you like to know more about ".len()..]);
    } else if lower.starts_with("would you like to know ") {
        text = format!("Explain {}", &trimmed["would you like to know ".len()..]);
    } else if lower.starts_with("do you want to know more about ") {
        text = format!("Explain more about {}", &trimmed["do you want to know more about ".len()..]);
    } else if lower.starts_with("do you want to know ") {
        text = format!("Explain {}", &trimmed["do you want to know ".len()..]);
    } else if lower.starts_with("tell me about ") {
        text = format!("Tell me about {}", &trimmed["tell me about ".len()..]);
    } else if lower.starts_with("show me ") {
        text = format!("Show me {}", &trimmed["show me ".len()..]);
    } else if lower.starts_with("show code examples of ") {
        text = format!("Show code examples of {}", &trimmed["show code examples of ".len()..]);
    } else if lower.starts_with("show examples ") {
        text = format!("Show examples {}", &trimmed["show examples ".len()..]);
    } else if lower.starts_with("explain to me ") {
        text = format!("Explain to me {}", &trimmed["explain to me ".len()..]);
    } else if lower.starts_with("explain ") {
        text = format!("Explain {}", &trimmed["explain ".len()..]);
    } else if lower.starts_with("give examples of ") {
        text = format!("Give examples of {}", &trimmed["give examples of ".len()..]);
    } else if lower.starts_with("learn more about ") {
        text = format!("Explain more about {}", &trimmed["learn more about ".len()..]);
    } else if is_assistant_phrased(&text) {
        return None;
    }

    let mut chars = text.chars();
    let first = chars.next()?;
    let capitalized: String = first.to_uppercase().chain(chars).collect();

    // Drop trailing punctuation so it reads as a prompt to send.
    let clean = capitalized
        .trim_end_matches(['?', '.', '!', ' ', '"', '\'', '»', '«'])
        .to_string();

    if clean.is_empty() || is_generic_suggestion(&clean) {
        None
    } else {
        Some(clean)
    }
}

/// A suggestion is sent by the user to the model. Models often suggest the
/// opposite ("Tell me about your project"), which would send the user their
/// own question back. The object gives it away, not the verb: "tell me about
/// the architecture" is fine. Russian entries recognise the same shapes.
pub(crate) fn is_addressed_to_the_user(text: &str) -> bool {
    let lower = text.to_lowercase();
    // Second-person possessives point at the user here.
    const RU_POSSESSIVE: &[&str] = &[
        "свой", "своё", "свое", "своего", "своей", "своем", "своём", "своих", "свою", "своими",
        "твой", "твоё", "твое", "твоей", "твоем", "твоём", "твои", "твоих",
        "ваш ", "ваша", "ваше", "вашей", "вашем", "ваши", "вашу",
    ];
    // Phrases that only make sense from the assistant.
    const HANDOFF: &[&str] = &[
        "нужна помощь", "нужна ли помощь", "чем помочь", "чем могу помочь", "чем я могу помочь",
        "что тебя интересует", "что вас интересует", "дай знать", "дайте знать", "если хочешь",
        "если хотите", "уточни, что", "уточните, что",
        "your project", "your code", "your task", "your goal", "your setup", "your repo",
        "your codebase", "your use case", "your requirements", "what help", "how can i help",
        "let me know", "feel free to", "if you'd like", "if you would like",
        // The same handoff: naming the category ("a topic") instead of picking one.
        "укажи тему", "задай вопрос", "задай конкретный вопрос", "конкретный вопрос по",
        "сформулируй вопрос", "какой вопрос",
        "specify a topic", "specify the topic", "ask a specific question", "ask a question about",
        // In a user message "you" is the assistant, whose wants never come up; "you"
        // plus a verb of wanting is asking about the user.
        "you need", "you want", "you would like", "you'd like", "you wish", "you are interested",
        "you're interested", "you prefer",
        "тебе нужн", "вам нужн", "ты хочешь", "вы хотите", "хотел бы", "хотела бы", "хотели бы",
        "тебе интересн", "вам интересн",
    ];
    RU_POSSESSIVE.iter().chain(HANDOFF).any(|needle| lower.contains(needle))
}

pub(crate) fn is_assistant_phrased(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower.starts_with("would you ")
        || lower.starts_with("do you want ")
        || lower.starts_with("should i ")
        || lower.starts_with("what examples ")
        || lower.starts_with("which ")
        || lower.starts_with("what would ")
        || lower.ends_with("show?")
}

pub(crate) fn is_generic_recap(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower.contains("response generated")
        || lower.contains("answer provided")
        || lower.contains("what's next")
}

pub(crate) fn is_generic_suggestion(text: &str) -> bool {
    let lower = text.to_lowercase();
    let trimmed = lower.trim_matches(|c: char| c.is_whitespace() || c == '?' || c == '.' || c == '!' || c == '"' || c == '\'');
    trimmed == "what's next"
        || trimmed == "what next"
        || trimmed == "continue"
        || trimmed == "next"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_is_asked_from_the_opening_exchange_even_late_in_the_session() {
        let mut history = vec![
            ChatMessage::system("system"),
            ChatMessage::user("first request: fix the parser"),
            ChatMessage::assistant("The parser is fixed."),
            ChatMessage::user("later: add tests"),
            ChatMessage::assistant("The tests are added."),
        ];
        let messages = build_recap_messages(&history).expect("a recap for the latest answer");
        let body = &messages[1].content;
        let opening = body.find("Conversation opening").expect("the opening is named");
        let latest = body.find("Latest exchange").expect("the latest exchange is named");
        assert!(opening < latest);
        assert!(body[opening..latest].contains("fix the parser"), "the opening request is missing: {body}");
        assert!(body[opening..latest].contains("The parser is fixed."), "the opening answer is missing: {body}");
        assert!(body[latest..].contains("add tests") && body[latest..].contains("The tests are added."));

        // The latest turn has no answer yet: there is no recap to write.
        history.pop();
        assert!(build_recap_messages(&history).is_none());
    }

    #[test]
    fn a_title_keeps_its_words_and_drops_the_model_s_decoration() {
        assert_eq!(sanitize_session_title("●▶ yay -S yersinia").as_deref(), Some("yay -S yersinia"));
        assert_eq!(sanitize_session_title("fix the parser").as_deref(), Some("fix the parser"));
        assert_eq!(sanitize_session_title("— • redo the install").as_deref(), Some("redo the install"));
        assert_eq!(sanitize_session_title("● ● ●"), None, "a title of only glyphs names nothing");
    }
}
