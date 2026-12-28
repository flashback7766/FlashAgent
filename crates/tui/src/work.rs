//! Completed work is a view over the transcript. Nothing is moved out of
//! history, so a folded turn still participates in search, export and replay.

use super::{ChatLine, ChatView, LineKind, ReasoningExpansion, visible_width};
use crate::i18n::{tr, tr_fill};
use crate::{text::plural, tool_cards, tool_views};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// The top-level summary is flush left. Its steps share a single dim
/// vertical line, including the space between a paragraph and a tool.
pub(super) const GUIDE: &str = "\x1b[38;2;95;90;85m│\x1b[0m";

#[derive(Clone, Copy)]
pub(super) struct StepLayout {
    pub width: usize,
    pub inset: usize,
}

impl StepLayout {
    pub fn new(cols: usize, nested: bool, compact: bool) -> Self {
        if !nested { return Self { width: cols, inset: 0 }; }
        // Compact tools and thoughts already start with two spaces.
        // Reserve the guide *inside* the content width so that times
        // and right-hand borders stay aligned on wide terminals.
        let cols = crate::content_width(cols);
        let inset = if compact || cols < 3 { cols.min(1) } else { 3 };
        Self { width: cols - inset, inset }
    }

    pub fn place(self, mut text: String) -> String {
        if self.inset == 0 { return text; }
        // Markdown and thought frames have a minimum layout width.
        if self.width < 21 { text = tool_views::clip_ellipsis(&text, self.width); }
        if self.inset == 3 && !text.is_empty() { text.insert_str(0, "  "); }
        text.insert_str(0, GUIDE);
        text
    }
}

#[derive(Default)]
pub(super) struct WorkLog {
    // Each section contains only indices of rows to hide. A refusal, a broken
    // tool, a steering message or an approval stays where it was in the chat.
    sections: Vec<Section>,
    pending: Option<Pending>,
}

struct Pending {
    first: usize,
    clock: Option<Instant>,
    calls: HashMap<String, ActiveCall>,
    approvals: HashSet<usize>,
}

struct ActiveCall {
    line: usize,
    started: Instant,
}

pub(super) struct Section {
    members: Vec<usize>,
    answer: usize,
    tools: usize,
    edited: usize,
    passed: usize,
    elapsed: Option<Duration>,
    open: Option<bool>,
}

impl Section {
    pub fn first(&self) -> usize {
        self.members[0]
    }

    pub fn open(&self, expansion: ReasoningExpansion, last_user: usize) -> bool {
        self.open.unwrap_or(expansion.all || (expansion.last && self.answer >= last_user))
    }

    pub fn hides(&self, i: usize) -> bool {
        self.members.binary_search(&i).is_ok()
    }

    pub fn header(&self, width: usize, open: bool) -> String {
        let width = crate::content_width(width);
        let arrow = if open { "▾" } else { "›" };
        let short = tr("Work");
        let label = self.elapsed.map(|time| tr_fill("Worked for {time}", &[("time", &duration(time))]));
        let tools = plural(self.tools, "tool", "tools");
        let files = (self.edited > 0).then(|| plural(self.edited, "file edited", "files edited"));
        let tests = (self.passed > 0).then(|| tr_fill("{n} passed", &[("n", &self.passed.to_string())]));
        // Keep fields whole. First tighten the gaps, then drop the clock
        // before omitting counters. No misleading "1 file…" in a narrow pane.
        let mut title = label.as_deref().unwrap_or(short);
        let fields = [Some(&tools), files.as_ref(), tests.as_ref()];
        let required = |gap: usize, title: &str| {
            2 + visible_width(title) + fields.iter().flatten().map(|s| gap + visible_width(s)).sum::<usize>()
        };
        let gap = if required(5, title) <= width { "  ·  " } else { " · " };
        if required(3, title) > width { title = short; }

        let mut row = format!("\x1b[38;2;135;130;125m{arrow}\x1b[0m \x1b[1;38;2;232;227;218m{title}\x1b[0m");
        for (index, field) in fields.into_iter().enumerate() {
            let Some(field) = field else { continue };
            if visible_width(&row) + visible_width(gap) + visible_width(field) > width { continue; }
            row.push_str("\x1b[38;2;160;155;145m");
            row.push_str(gap);
            if index == 2 { row.push_str("\x1b[38;2;145;205;140m"); }
            row.push_str(field);
            row.push_str("\x1b[0m");
        }
        tool_views::clip_ellipsis(&row, width)
    }
}

pub(super) fn duration(d: Duration) -> String {
    let secs = d.as_secs();
    if secs >= 3600 {
        tr_fill("{h}h{m}m", &[("h", &(secs / 3600).to_string()), ("m", &(secs / 60 % 60).to_string())])
    } else if secs >= 60 {
        tr_fill("{m}m{s}s", &[("m", &(secs / 60).to_string()), ("s", &format!("{:02}", secs % 60))])
    } else if secs > 0 {
        let decimal = format!("{:.1}", d.as_secs_f64());
        let n = decimal.strip_suffix(".0").unwrap_or(&decimal);
        tr_fill("{n}s", &[("n", n)])
    } else if d.as_millis() > 0 {
        tr_fill("{n} ms", &[("n", &d.as_millis().to_string())])
    } else {
        tr("<1 ms").to_string()
    }
}

/// A short window gives every available cell to the target and outcome.
/// The time column only exists where it fits without shortening either.
pub(super) fn timed_row(left: &str, width: usize, elapsed: Option<Duration>) -> String {
    let width = crate::content_width(width);
    let mut row = tool_views::clip_ellipsis(left, width);
    if let Some(elapsed) = elapsed {
        let time = duration(elapsed);
        let gap = width.saturating_sub(2 + visible_width(&row) + visible_width(&time));
        if gap >= 2 {
            row.push_str(&format!("{:gap$}\x1b[38;2;160;165;180m{time}\x1b[0m", ""));
        }
    }
    row
}

/// Only a sentence boundary ends a preview. Keep dots in file names,
/// version numbers and colons inside URLs and Windows paths.
pub(super) fn reasoning_preview(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("");
    let end = line.char_indices().find_map(|(i, ch)| {
        (matches!(ch, '.' | '!' | '?' | ':')
            && line[i + 1..].chars().next().is_none_or(char::is_whitespace))
            .then_some(i)
    }).unwrap_or(line.len());
    let clause = line[..end].trim_matches(|c: char| c.is_whitespace() || matches!(c, '*' | '_' | '#' | '\x60'));
    tool_views::clip_ellipsis(clause, 80)
}

pub(super) fn thought_row(text: &str, width: usize, streaming: bool, elapsed: Option<Duration>) -> String {
    let preview = reasoning_preview(text);
    let mut label = String::from("  \x1b[38;2;135;130;125m›\x1b[0m ");
    if streaming {
        let spinner = crate::anim::spinner(crate::anim::now_ms());
        label.push_str(&format!("\x1b[38;2;138;180;248m{spinner}\x1b[0m "));
    }
    let verb = if streaming { tr("Thinking") } else { tr("Thought") };
    label.push_str(&format!("\x1b[38;2;160;165;180m{verb}\x1b[0m"));
    if !preview.is_empty() {
        let gap = if width >= 48 { 14usize.saturating_sub(visible_width(&label)).max(1) } else { 1 };
        label.push_str(&format!("{:gap$}\x1b[38;2;192;193;205m{preview}\x1b[0m", ""));
    }
    timed_row(&label, width, elapsed)
}

// A successful command is not a test result. Accept only the Rust test
// runner's summary for a direct cargo test invocation, including its exit.
pub(super) fn passed_tests(call: &super::ToolCallRecord, args: &serde_json::Value) -> Option<usize> {
    if call.name != "run_shell" || call.is_error || call.is_running { return None; }
    let command = args.get("command")?.as_str()?;
    let mut words = command.split_whitespace();
    if words.next() != Some("cargo") || words.next() != Some("test") || command.contains([';', '|', '&', '\n']) {
        return None;
    }
    let output = call.result.as_deref()?;
    if output.lines().next()?.trim() != "exit code: 0" { return None; }
    let mut total = 0usize;
    for line in output.lines().map(str::trim) {
        if line.starts_with("test result: FAILED") || line.starts_with("[earlier output omitted")
            || line.starts_with("[a background process still holds") || line.starts_with("… [")
        {
            return None;
        }
        if let Some(summary) = line.strip_prefix("test result: ok. ") {
            let (n, _) = summary.split_once(" passed; 0 failed;")?;
            total = total.checked_add(n.parse().ok()?)?;
        }
    }
    (total > 0).then_some(total)
}

impl WorkLog {
    pub fn at(&self, i: usize) -> Option<&Section> {
        let j = self.sections.partition_point(|s| s.answer < i);
        self.sections.get(j).filter(|s| s.first() <= i)
    }

    pub fn turn_start(&self, user: usize) -> usize {
        if let Some(run) = &self.pending {
            return user.min(run.first);
        }
        self.at(user).map_or(user, Section::first)
    }

    pub fn inserted(&mut self, at: usize) {
        for section in self.sections.iter_mut().rev().take_while(|s| s.answer >= at) {
            section.answer += 1;
            for index in &mut section.members {
                if *index >= at { *index += 1; }
            }
        }
        if let Some(pending) = &mut self.pending {
            if pending.first >= at { pending.first += 1; }
            for call in pending.calls.values_mut() {
                if call.line >= at { call.line += 1; }
            }
            if !pending.approvals.is_empty() {
                pending.approvals = pending.approvals.drain().map(|i| if i >= at { i + 1 } else { i }).collect();
            }
        }
    }

    pub fn truncate(&mut self, len: usize) {
        self.pending = None;
        self.sections.truncate(self.sections.partition_point(|s| s.answer < len));
    }

    pub fn tracking(&self) -> bool {
        self.pending.is_some()
    }

    /// An earlier call in a parallel batch may outlive the newest one.
    pub fn first_running(&self) -> Option<usize> {
        self.pending.as_ref()?.calls.values().map(|call| call.line).min()
    }

    pub fn running_time(&self, id: &str) -> Option<Duration> {
        let run = self.pending.as_ref()?;
        let call = run.calls.get(id)?;
        let elapsed = call.started.elapsed();
        (elapsed >= Duration::from_secs(1) && !run.approvals.contains(&call.line)).then_some(elapsed)
    }

    pub fn tool_started(&mut self, id: &str, line: usize) {
        if let Some(run) = self.pending.as_mut().filter(|run| run.clock.is_some()) {
            run.calls.insert(id.to_owned(), ActiveCall { line, started: Instant::now() });
        }
    }

    pub fn tool_elapsed(&mut self, id: &str) -> Option<u64> {
        let run = self.pending.as_mut()?;
        let call = run.calls.remove(id)?;
        // ToolStarted may precede approval. Suppress that call's duration,
        // without losing the clocks of other calls in a parallel batch.
        if run.approvals.contains(&call.line) { return None; }
        Some(call.started.elapsed().as_millis() as u64)
    }

    pub fn waiting(&mut self, i: usize) {
        if let Some(run) = &mut self.pending {
            run.approvals.insert(i);
        }
    }
}

impl ChatView {
    /// Only the main terminal starts these sections. Subagent panels have
    /// independent, bounded transcripts. Replays have no wall clock.
    pub fn begin_work(&mut self, clock: Option<Instant>) {
        self.work.pending = Some(Pending {
            first: self.lines.len(), clock, calls: HashMap::new(), approvals: HashSet::new(),
        });
    }

    /// Called after the whole turn has returned, never between model steps.
    pub fn finish_work(&mut self, completed: bool) {
        let Some(run) = self.work.pending.take() else { return };
        if !completed {
            // Cancellation can abort a task before it emits ToolFinished.
            // No stale spinner or claim that the command succeeded.
            for id in run.calls.keys() {
                self.tool_finished_id(id, true, Some(flashagent_core::STOPPED_RESULT));
            }
            self.set_waiting_line(None);
            return;
        }
        if self.lines.len() <= run.first { return; }
        let Some(answer) = self.lines[run.first..].iter().rposition(|l| {
            matches!(l.kind, LineKind::Assistant | LineKind::Reasoning | LineKind::Tool | LineKind::ToolError)
        }).map(|n| n + run.first) else { return };
        let last = &self.lines[answer];
        if last.kind != LineKind::Assistant || super::extract_thinking_from_text(&last.text).1.trim().is_empty() { return; }

        let mut members = Vec::new();
        let mut tools = 0;
        let mut edited = HashSet::new();
        let mut passed = 0usize;
        // A provider may stream <think> and the answer on the same
        // assistant line. Only its thought has a clickable header.
        let mut open = last.is_expanded == Some(true);
        for (offset, line) in self.lines[run.first..answer].iter().enumerate() {
            let i = run.first + offset;
            if run.approvals.contains(&i) { continue; }
            match line.kind {
                LineKind::Reasoning | LineKind::Assistant => {}
                LineKind::Tool if foldable_tool(line) => {
                    tools += line.tool_calls.len();
                    for call in &line.tool_calls {
                        match call.name.as_str() {
                            "edit" | "edit_file" | "write_file" | "patch_file" => {
                                edited.extend(super::call_paths(&tool_cards::arguments(call)));
                            }
                            "run_shell" => {
                                passed = passed.saturating_add(passed_tests(call, &tool_cards::arguments(call)).unwrap_or(0));
                            }
                            _ => {}
                        }
                    }
                }
                _ => continue,
            }
            open |= line.is_expanded == Some(true);
            members.push(i);
        }
        if tools == 0 { return; }
        self.invalidate_from(members[0]);
        self.work.sections.push(Section {
            members, answer, tools, edited: edited.len(), passed,
            elapsed: run.clock.map(|start| start.elapsed()), open: open.then_some(true),
        });
        self.needs_reprint = true;
    }

    pub fn toggle_work(&mut self, first: usize, expansion: ReasoningExpansion) -> bool {
        let last_user = self.lines.iter().rposition(|l| l.kind == LineKind::User).unwrap_or(0);
        let Ok(index) = self.work.sections.binary_search_by_key(&first, Section::first) else { return false };
        let section = &mut self.work.sections[index];
        section.open = Some(!section.open(expansion, last_user));
        self.invalidate_from(first);
        true
    }
}

fn foldable_tool(line: &ChatLine) -> bool {
    !line.tool_calls.is_empty() && line.tool_calls.iter().all(|call| {
        !call.is_running && !tool_cards::has_problem(call)
            && !matches!(call.name.as_str(), "user_interaction" | "ask_user")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{strip_ansi, Click};
    use flashagent_core::{DoneReason, LoopEvent};

    fn rows(chat: &ChatView, width: usize, expansion: ReasoningExpansion) -> Vec<String> {
        let (settled, live) = chat.render_split(width, expansion);
        settled.iter().chain(&live).map(|(_, text)| strip_ansi(text)).collect()
    }

    fn screen(chat: &ChatView) -> String {
        rows(chat, 92, ReasoningExpansion::none()).join("\n")
    }

    fn read(chat: &mut ChatView, path: &str) {
        let args = serde_json::json!({ "path": path });
        chat.tool_started_id(path, "read", &args.to_string(), None);
        chat.tool_finished_id(path, false, Some(&format!("     1\tbody of {path}")));
    }

    fn answer(chat: &mut ChatView, text: &str) {
        chat.on_event(&LoopEvent::TurnDelta(text.into()));
        chat.on_event(&LoopEvent::Done(DoneReason::Completed));
        chat.finish_work(true);
    }

    #[test]
    fn the_last_answer_folds_all_steps_but_keeps_the_transcript_and_click_targets() {
        let mut chat = ChatView::default();
        chat.push_user("fix it");
        chat.begin_work(Some(Instant::now() - Duration::from_secs(5)));
        chat.on_event(&LoopEvent::ReasoningDelta("Inspecting src/lib.rs. Private detail.".into()));
        read(&mut chat, "src/lib.rs");
        read(&mut chat, "Cargo.toml");
        chat.on_event(&LoopEvent::TurnDelta("Found the issue.".into()));
        for id in ["edit1", "edit2"] {
            chat.tool_started_id(id, "edit", r#"{"path":"src/lib.rs","mode":"replace"}"#, Some("--- a\n+++ b\n-old\n+new".into()));
            chat.tool_finished_id(id, false, Some("applied 1 edit"));
        }
        chat.tool_started_id("run", "run_shell", r#"{"command":"cargo test --offline"}"#, None);
        chat.tool_finished_id("run", false, Some("exit code: 0\noutput:\ntest result: ok. 1 passed; 0 failed; 0 ignored\ntest result: ok. 2 passed; 0 failed; 0 ignored"));
        let live = screen(&chat);
        assert!(!live.contains("Worked for"));
        assert!(live.contains("Inspecting src/lib.rs") && live.contains("Found the issue."), "{live}");
        assert!(live.contains("3 passed") && !live.contains("Edited replace"), "{live}");
        assert_eq!(live.matches("√ Read").count(), 2);
        chat.on_event(&LoopEvent::TurnDelta("Fixed it.".into()));
        chat.on_event(&LoopEvent::Done(DoneReason::Completed));
        assert!(screen(&chat).contains("Cargo.toml"), "a model step is not the whole run");
        let before = chat.transcript().to_owned();
        chat.finish_work(true);
        let folded = screen(&chat);
        assert_eq!(folded.matches("› Worked for").count(), 1, "{folded}");
        assert!(folded.contains("5 tools  ·  1 file edited  ·  3 passed"), "{folded}");
        assert!(!folded.contains("Found the issue") && !folded.contains("src/lib.rs"));
        assert!(folded.contains("Fixed it."));
        assert_eq!(before, chat.transcript());
        for width in [92, 33, 120, 120] {
            let lines = rows(&chat, width, false.into());
            let summary = lines.iter().position(|s| s.contains("› Work")).unwrap();
            let final_line = lines.iter().position(|s| s.contains("Fixed it.")).unwrap();
            assert_eq!(chat.owner_at(final_line), None);
            let Some(Click::Work(first)) = chat.owner_at(summary) else { panic!("{lines:?}") };
            assert!(chat.toggle_work(first, false.into()));
            let opened = rows(&chat, width, false.into());
            assert_eq!(chat.owner_at(summary), Some(Click::Work(first)));
            assert!(opened.iter().any(|l| l.contains("Found the issue")));
            let indexes: Vec<_> = opened.iter().enumerate()
                .filter(|(_, l)| l.contains("√ Read"))
                .map(|(row, _)| chat.owner_at(row)).collect();
            assert_eq!(indexes, [Some(Click::Fold(2)), Some(Click::Fold(3))]);
            assert!(chat.toggle_work(first, false.into()));
        }
    }

    #[test]
    fn a_step_opened_during_generation_stays_open_even_after_closing_and_reopening_the_list() {
        let mut chat = ChatView::default();
        chat.push_user("inspect");
        chat.begin_work(None);
        read(&mut chat, "a.rs");
        read(&mut chat, "b.rs");
        assert!(chat.toggle_line(2, false));
        answer(&mut chat, "Finished");
        let opened = screen(&chat);
        assert!(opened.contains("▾ Work  ·  2 tools"), "{opened}");
        assert!(opened.contains("body of b.rs") && !opened.contains("body of a.rs"), "{opened}");
        assert!(chat.toggle_work(1, false.into()));
        assert!(!screen(&chat).contains("b.rs"));
        assert!(chat.toggle_work(1, false.into()));
        assert_eq!(screen(&chat), opened);
    }

    #[test]
    fn a_thought_opened_inside_the_streaming_answer_keeps_the_work_list_open() {
        let mut chat = ChatView::default();
        chat.push_user("inspect");
        chat.begin_work(None);
        read(&mut chat, "a.rs");
        chat.on_event(&LoopEvent::TurnDelta("<think>Check results. More detail.".into()));
        let live = rows(&chat, 92, false.into());
        let row = live.iter().position(|r| r.contains("Check results")).unwrap();
        let Some(Click::Fold(line)) = chat.owner_at(row) else { panic!("{live:?}") };
        assert!(chat.toggle_line(line, false));
        assert!(screen(&chat).contains("More detail."));
        answer(&mut chat, "</think>Done.");
        let opened = screen(&chat);
        assert!(opened.contains("▾ Work") && opened.contains("More detail."), "{opened}");
        assert!(chat.toggle_work(1, false.into()));
        let closed = screen(&chat);
        assert!(closed.contains("› Work") && !closed.contains("More detail."), "{closed}");
        assert_eq!(closed.matches("Done.").count(), 1);
        assert!(chat.toggle_work(1, false.into()));
        assert_eq!(screen(&chat), opened);
    }

    #[test]
    fn permission_time_and_failures_are_not_hidden_in_a_successful_turn() {
        let mut chat = ChatView::default();
        chat.push_user("try it");
        chat.begin_work(Some(Instant::now()));
        read(&mut chat, "success.rs");
        chat.tool_started_id("approve", "run_shell", r#"{"command":"pwd"}"#, None);
        chat.set_awaiting_user(true);
        assert!(screen(&chat).contains("Waiting to run"));
        chat.set_awaiting_user(false);
        chat.tool_finished_id("approve", false, Some("exit code: 0\noutput:\n/tmp"));
        assert_eq!(chat.lines[2].tool_calls[0].elapsed_ms, None);
        chat.tool_started_id("decline", "edit", r#"{"path":"declined.rs"}"#, None);
        chat.tool_finished_id("decline", true, Some(flashagent_core::permissions::DECLINED));
        chat.tool_started_id("error", "read", r#"{"path":"missing.rs"}"#, None);
        chat.tool_finished_id("error", true, Some("error: no such file"));
        chat.tool_started_id("partial", "read", r#"{"files":[{"path":"ok"},{"path":"nope"}]}"#, None);
        chat.tool_finished_id("partial", false, Some("=== ok ===\n1\tok\n=== nope ===\nerror: oops"));
        chat.push_system("Keep this notice");
        chat.push_user("Only inspect");
        answer(&mut chat, "Nothing changed.");
        let folded = screen(&chat);
        for label in ["1 tool", "pwd", "declined.rs", "missing.rs", "nope", "Keep this notice", "Only inspect", "Nothing changed."] {
            assert!(folded.contains(label), "missing {label}: {folded}");
        }
        assert!(!folded.contains("success.rs") && !folded.contains("file edited"));
    }

    #[test]
    fn no_summary_for_thought_only_incomplete_cancelled_or_answerless_turns() {
        let mut chat = ChatView::default();
        chat.push_user("hi");
        chat.begin_work(Some(Instant::now()));
        chat.on_event(&LoopEvent::ReasoningDelta("Checking the input. Next sentence.".into()));
        answer(&mut chat, "Hello");
        let plain = screen(&chat);
        assert!(plain.contains("› Thought   Checking the input") && !plain.contains("Next sentence."), "{plain}");
        assert!(!plain.contains("Worked for"));
        for (complete, last) in [(false, "partial"), (true, "  "), (true, "<think>not an answer</think>")] {
            chat.push_user("question");
            chat.begin_work(None);
            read(&mut chat, "data");
            chat.on_event(&LoopEvent::TurnDelta(last.into()));
            chat.on_event(&LoopEvent::Done(DoneReason::Cancelled));
            chat.finish_work(complete);
            assert!(chat.work.sections.is_empty());
            assert!(screen(&chat).contains("data"));
        }
    }

    #[test]
    fn a_late_recap_verbose_last_and_rewind_preserve_turn_boundaries() {
        let mut chat = ChatView::default();
        for name in ["one.rs", "two.rs"] {
            chat.push_user("check");
            chat.begin_work(None);
            read(&mut chat, name);
            answer(&mut chat, "Checked.");
            let last = rows(&chat, 90, ReasoningExpansion::last_only()).join("\n");
            assert!(last.contains(&format!("body of {name}")));
            if name == "two.rs" { assert!(!last.contains("one.rs"), "{last}"); }
        }
        chat.attach_turn_recap(1, "recap: first");
        let folded = rows(&chat, 90, false.into());
        let second = folded.iter().rposition(|l| l.contains("› Work")).unwrap();
        let Some(Click::Work(i)) = chat.owner_at(second) else { panic!("{folded:?}") };
        assert!(chat.toggle_work(i, false.into()));
        let opened = screen(&chat);
        assert!(!opened.contains("one.rs") && opened.contains("two.rs"), "{opened}");
        assert_eq!(opened.matches("recap: first").count(), 1);
        assert!(chat.truncate_to_last_user());
        assert_eq!(screen(&chat).matches("› Work").count(), 1);
        assert!(!chat.toggle_work(i, false.into()));
        chat.begin_work(None);
        answer(&mut chat, "Again");
        assert!(chat.truncate_before_nth_last_user(2));
        assert!(chat.work.sections.is_empty());
        assert!(screen(&chat).is_empty());
    }

    #[test]
    fn previews_keep_paths_and_spend_narrow_columns_on_the_target_before_time() {
        assert_eq!(reasoning_preview("Read src/lib.rs at 1.5. Next"), "Read src/lib.rs at 1.5");
        assert_eq!(reasoning_preview("https://example.org/a.b: next"), "https://example.org/a.b");
        let left = "  › √ Edited  crates/tui/src/select.rs · +12 -3";
        let width = visible_width(left);
        assert_eq!(strip_ansi(&timed_row(left, width + 2, Some(Duration::from_millis(16)))), left);
        for width in 0..140 {
            let row = timed_row(left, width, Some(Duration::from_millis(16)));
            assert!(visible_width(&row) <= crate::content_width(width));
            if width > 60 {
                assert_eq!(visible_width(&row), crate::content_width(width) - 2);
                assert!(row.contains("16 ms"));
            }
        }
    }

    #[test]
    fn cancelling_a_batch_leaves_no_running_rows_and_a_stale_id_cannot_stop_another_call() {
        let mut chat = ChatView::default();
        chat.push_user("batch");
        chat.begin_work(Some(Instant::now()));
        chat.tool_started_id("a", "read", r#"{"path":"first"}"#, None);
        chat.tool_started_id("b", "read", r#"{"path":"second"}"#, None);
        chat.tool_finished_id("unrelated", false, Some("late"));
        assert_eq!(chat.settled_boundary(), 1);
        assert!(chat.lines[2].tool_calls[0].is_running);
        chat.tool_finished_id("b", false, Some("second result"));
        assert_eq!(chat.settled_boundary(), 1);
        chat.on_event(&LoopEvent::Done(DoneReason::Cancelled));
        let text = screen(&chat);
        assert!(text.contains("Not run: first") && text.contains("second"), "{text}");
        assert!(!text.contains("Worked for") && !text.contains("Reading"));
        assert_eq!(chat.settled_boundary(), chat.lines.len());
        assert!(!chat.work.tracking());
        chat.push_user("a new question");
        chat.on_event(&LoopEvent::TurnDelta("new".into()));
        chat.tool_finished_id("a", true, Some("old error"));
        chat.on_event(&LoopEvent::TurnDelta(" answer".into()));
        assert_eq!(chat.last_assistant_text().as_deref(), Some("new answer"));
    }

    #[test]
    fn cached_rows_clicks_and_copy_zones_match_a_fresh_render_after_each_fold() {
        let mut chat = ChatView::default();
        for n in 0..12 {
            chat.push_user(&format!("turn {n}"));
            chat.begin_work(None);
            read(&mut chat, &format!("file-{n}.txt"));
            answer(&mut chat, "Done");
        }
        let original = chat.render_split(90, false).0;
        let first = chat.work.sections[0].first();
        let last = chat.work.sections.last().unwrap().first();
        let snapshot = |chat: &ChatView, width| {
            let lines = rows(chat, width, false.into());
            let click: Vec<_> = (0..lines.len()).map(|i| chat.owner_at(i)).collect();
            let zones = chat.row_owners.lock().settled_tool_zones.clone();
            (lines, click, zones)
        };
        for i in [first, last, last, first] {
            assert!(chat.toggle_work(i, false.into()));
            if i == last {
                assert!(chat.settled_cache.lock().boundary > 0, "an old turn was dropped");
            }
            assert!(chat.toggle_line(i, false));
            let hot = snapshot(&chat, 90);
            let _ = snapshot(&chat, 38);
            let cold = snapshot(&chat, 90);
            assert_eq!(hot, cold);
        }
        assert_eq!(original.as_ref(), chat.render_split(90, false).0.as_ref());
    }

    #[test]
    fn a_mixed_provider_keeps_a_later_inline_thought_only_inside_the_open_section() {
        let mut chat = ChatView::default();
        chat.push_user("mixed");
        chat.begin_work(None);
        chat.on_event(&LoopEvent::ReasoningDelta("First explanation.".into()));
        read(&mut chat, "src/lib.rs");
        answer(&mut chat, "<think>Second explanation.</think>Visible answer.");
        let collapsed = screen(&chat);
        assert!(collapsed.contains("Visible answer.") && !collapsed.contains("explanation"), "{collapsed}");
        assert!(chat.toggle_work(1, false.into()));
        let expanded = screen(&chat);
        assert_eq!(expanded.matches("explanation").count(), 2, "{expanded}");
        assert_eq!(expanded.matches("Visible answer.").count(), 1);
    }

    #[test]
    fn open_work_has_one_guide_through_steps_and_prose_but_not_the_answer() {
        let mut chat = ChatView::default();
        chat.push_user("review");
        chat.begin_work(None);
        chat.on_event(&LoopEvent::ReasoningDelta("Inspect files.".into()));
        read(&mut chat, "a.rs");
        chat.on_event(&LoopEvent::TurnDelta("One more check.\n\nFollow up.".into()));
        read(&mut chat, "b.rs");
        assert!(screen(&chat).contains("  › √ Read"));
        answer(&mut chat, "<think>Verify.</think>Done.");
        let folded = screen(&chat);
        assert!(folded.lines().any(|s| s.starts_with("› Work")), "{folded}");
        assert!(!folded.contains("│  ›"));
        assert!(chat.toggle_work(1, false.into()));
        for width in [24, 44, 92, 180] {
            let steps = rows(&chat, width, false.into());
            let header = steps.iter().position(|s| s.starts_with("▾ Work")).unwrap();
            let end = steps.iter().position(|s| s == "Done.").unwrap();
            assert_eq!(chat.owner_at(header), Some(Click::Work(1)));
            assert_eq!(chat.owner_at(end), None);
            assert_eq!(steps[end - 1], "", "{steps:?}");
            let nested = &steps[header + 1..end - 1];
            assert!(nested.iter().all(|s| s.starts_with('│') && visible_width(s) <= crate::content_width(width)), "{steps:?}");
            assert_eq!(nested.iter().filter(|s| s.starts_with("│  › Thought")).count(), 2);
            assert_eq!(nested.iter().filter(|s| s.starts_with("│  › √ Read")).count(), 2);
            assert!(nested.iter().any(|s| s == "│  One more check."), "{steps:?}");
            assert!(nested.iter().any(|s| s == "│  Follow up."));
            assert!(nested.iter().any(|s| s == "│"));
            assert_eq!(chat.owner_at(end - 2), Some(Click::Fold(5)));
        }
        assert!(chat.toggle_work(1, false.into()));
        assert_eq!(screen(&chat), folded);
    }

    #[test]
    fn nested_cards_keep_their_edges_and_buttons_at_the_painted_cells() {
        use crate::ToolAction;
        let mut chat = ChatView::default();
        chat.push_user("read");
        chat.begin_work(None);
        let thought = format!("… actual text\n{}last line", "line\n".repeat(24));
        chat.on_event(&LoopEvent::ReasoningDelta(thought));
        read(&mut chat, "資料.rs");
        answer(&mut chat, "OK");
        for width in [24, 39, 80, 160] {
            let view = rows(&chat, width, true.into());
            let find = |label: &str| view.iter().position(|s| s.contains(label)).unwrap_or_else(|| panic!("{label} in {view:?}"));
            let edge = crate::content_width(width);
            for row in view.iter().filter(|s| s.starts_with("│  ╭") || s.starts_with("│  │") || s.starts_with("│  ╰")) {
                assert_eq!(visible_width(row), edge, "{row:?}");
            }
            let header = find("│  ╭─ √");
            assert_eq!(chat.tool_action_at(header, edge - 3), Some(ToolAction::Close(2)));
            assert_eq!(chat.tool_action_at(header, edge - 4), None);
            for (full, short, action) in [("[copy]", "[c]", ToolAction::Copy(2)), ("[arguments]", "[a]", ToolAction::Arguments(2))] {
                let label = if width == 24 { short } else { full };
                let footer = find(label);
                let from = visible_width(view[footer].split_once(label).unwrap().0);
                assert_eq!(chat.tool_action_at(footer, from - 1), None);
                for cell in from..from + label.len() {
                    assert_eq!(chat.tool_action_at(footer, cell), Some(action));
                }
                assert_eq!(chat.tool_action_at(footer, from + label.len()), None);
            }
            assert_eq!(chat.owner_at(find("actual text")), None);
            assert_eq!(chat.owner_at(find("more lines")), Some(Click::Expand(1)));
        }
        assert!(chat.show_full(1));
        assert!(rows(&chat, 80, true.into()).iter().any(|s| s.starts_with("│  │  last line")));
    }

    #[test]
    fn command_output_is_only_counted_for_complete_successful_test_runs() {
        let output = "exit code: 0\noutput:\ntest result: ok. 2 passed; 0 failed; 0 ignored";
        let count = |cmd: &str, result: &str, error| {
            let mut chat = ChatView::default();
            chat.tool_started("run_shell", &serde_json::json!({"command":cmd}).to_string(), None);
            chat.tool_finished(error, Some(result));
            let call = &chat.lines[0].tool_calls[0];
            passed_tests(call, &tool_cards::arguments(call))
        };
        assert_eq!(count("cargo test", output, false), Some(2));
        assert_eq!(count("cat test.log", output, false), None);
        assert_eq!(count("cargo test || true", output, false), None);
        assert_eq!(count("cargo test", output, true), None);
        assert_eq!(count("cargo test", &output.replace("code: 0", "code: 1"), false), None);
        assert_eq!(count("cargo test", &output.replace("output:", "output:\n[earlier output omitted; the last 100 bytes follow]"), false), None);
        assert_eq!(count("cargo test", &format!("{output}\ntest result: FAILED. 0 passed; 1 failed;"), false), None);
    }

    #[test]
    fn a_narrow_summary_never_shows_half_a_counter() {
        let section = Section {
            members: vec![1, 2, 3], answer: 4, tools: 3, edited: 1, passed: 3,
            elapsed: Some(Duration::from_secs(5)), open: None,
        };
        for width in 12..120 {
            let line = strip_ansi(&section.header(width, false));
            assert!(visible_width(&line) <= width);
            assert!(!line.contains('…') && !line.ends_with('·'), "{line}");
            if width >= 21 { assert!(line.contains("3 tools"), "{line}"); }
        }
        assert_eq!(duration(Duration::from_millis(1200)), "1.2s");
        assert_eq!(duration(Duration::from_secs(75)), "1m15s");
        assert_eq!(duration(Duration::from_secs(3810)), "1h3m");
    }
}
