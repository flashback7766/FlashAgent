//! The edge of the prompt reports activity. The editor stays available
//! throughout a turn, including when a long prompt is still being read.
use super::*;

const RESET: &str = "\x1b[0m";
const DIM: &str = "\x1b[38;2;160;155;145m";
const KEY: &str = "\x1b[38;2;138;180;248m";
const HOT: &str = "\x1b[1;38;2;225;175;95m";
const SEP: &str = " \x1b[38;2;95;90;85m·\x1b[0m ";

/// Parts are measured as painted. A long path, metric or notification
/// never pushes a key past the right edge.
fn left_right(left: &str, right: &str, width: usize) -> String {
    let available = width.saturating_sub(visible_width(right) + 2);
    let left = clip_ansi(left, available);
    let gap = available.saturating_sub(visible_width(&left));
    format!("{left}{}  {right}", " ".repeat(gap))
}

fn phase(st: &FrameState<'_>) -> String {
    if let Some(text) = st.task_activity.filter(|_| !matches!(st.turn_phase, Some(TurnPhase::Stopping))) {
        return format!("{HOT}{text}{RESET}");
    }
    if let Some(secs) = st.rate_limit_wait {
        let wait = tr_fill("waiting {secs}s for the rate limit", &[("secs", &secs.to_string())]);
        return format!("{HOT}{wait}{RESET}");
    }
    if matches!(st.turn_phase, Some(TurnPhase::Waiting | TurnPhase::AfterTool)) {
        if let Some(reading) = st.prefill_status {
            return reading.to_owned();
        }
    }
    let what = st.turn_phase.map_or_else(|| tr("Working on task").to_owned(), TurnPhase::label);
    let color = if matches!(st.turn_phase, Some(TurnPhase::Stopping)) { "\x1b[38;2;230;110;95m" } else { HOT };
    format!("{color}{what}{RESET}")
}

/// Left: project or current activity. Right: the level that will be sent
/// with a new message. Keep the same width while a token counter advances.
pub(super) fn edge(st: &FrameState<'_>, width: usize, border: &str, t: u64) -> (String, Zone) {
    let inner = width.saturating_sub(2);
    if st.home || inner < 12 {
        return (format!("{border}╭{}╮{RESET}", "─".repeat(inner)), None);
    }
    let level = flashagent_tui::truncate_middle(st.effort, 16);
    let effort = format!(" {KEY}F4{RESET} {DIM}{level}{RESET} ");
    let effort_w = visible_width(&effort);
    let show_level = !level.is_empty() && inner >= effort_w + 16;
    let room = inner.saturating_sub(if show_level { effort_w + 5 } else { 4 });
    let left = if st.running {
        let indicator = anim::spinner(t);
        let mut text = phase(st);
        if let Some(label) = st.task_caption {
            if visible_width(&text) + visible_width(label) + 6 <= room {
                text.push_str(&format!("{SEP}{DIM}{label}{RESET}"));
            } else if visible_width(&text) + 16 <= room {
                text.push_str(&format!("{SEP}{DIM}Persistent{RESET}"));
            }
        }
        let available = room.saturating_sub(visible_width(indicator) + 2);
        let text = ellipsis(&text, available);
        format!("{KEY}{indicator}{RESET} {text}")
    } else {
        let path = flashagent_tui::truncate_middle(&flashagent_tui::terminal_safe(st.project), room);
        format!("{DIM}{path}{RESET}")
    };
    let left = format!(" {left} ");
    let used = visible_width(&left) + 1;
    let (right, hit) = if show_level {
        let end = width - 2;
        (format!("{effort}{border}─"), Some((end - effort_w + 1, end - 1)))
    } else {
        (String::new(), None)
    };
    let rule = "─".repeat(inner.saturating_sub(used + visible_width(&right)));
    (format!("{border}╭─{RESET}{left}{border}{rule}{RESET}{right}{border}╮{RESET}"), hit)
}

fn ellipsis(text: &str, width: usize) -> String {
    if visible_width(text) <= width {
        text.to_owned()
    } else if width == 0 {
        String::new()
    } else {
        format!("{}…", clip_ansi(text, width - 1))
    }
}

pub(super) fn running_hint(st: &FrameState<'_>, width: usize) -> String {
    let esc = if st.input.is_empty() { "interrupt" } else { "clear" };
    let mut keys = Vec::with_capacity(3);
    if st.shell_running {
        keys.push(("Ctrl+B", "background"));
    }
    keys.push(("Enter", "steer"));
    keys.push(("Esc", esc));
    let room = width.saturating_sub(3);
    let mut metrics = Vec::with_capacity(5);
    if let Some(text) = st.background {
        metrics.push(st.background_style.paint(text));
    }
    if let Some(speed) = st.tokens_per_sec.filter(|s| *s > 0.0) {
        metrics.push(format!("{KEY}{speed:.1} {}{RESET}", tr("t/s")));
    }
    if let Some(turn) = &st.turn_tokens {
        metrics.push(format!("{DIM}{turn}{RESET}"));
    }
    if let Some(draft) = st.draft_acceptance {
        metrics.push(draft.to_owned());
    }
    if let Some(cache) = st.cache_display {
        metrics.push(cache.to_owned());
    }
    if let Some(ttft) = st.ttft_display.filter(|_| st.nearby_server) {
        metrics.push(ttft.to_owned());
    }

    let essential = metrics.first().map_or(0, |m| visible_width(m).min(room / 2) + 2);
    let hints = key_hints(&keys, room.saturating_sub(essential));
    let budget = room.saturating_sub(visible_width(&hints) + 2);
    let mut shown = String::new();
    for metric in metrics {
        if shown.is_empty() {
            shown = ellipsis(&metric, budget);
        } else if visible_width(&shown) + 3 + visible_width(&metric) <= budget {
            shown.push_str(SEP);
            shown.push_str(&metric);
        }
    }
    if shown.is_empty() {
        format!("  {hints}")
    } else {
        format!("  {}", left_right(&shown, &hints, room))
    }
}
