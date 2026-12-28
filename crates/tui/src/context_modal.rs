//! `/context` breakdown modal.

use flashagent_core::ContextUsage;
use crate::RenderLine;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutorContextInfo {
    pub model: String,
    pub mode: String,
    pub used: usize,
    pub capacity: usize,
}

pub struct ContextModal {
    pub usage: ContextUsage,
    pub executor: Option<ExecutorContextInfo>,
    known_limit: bool,
    offset: usize,
    range: std::cell::Cell<(usize, usize)>,
}

impl ContextModal {
    pub fn new(usage: ContextUsage) -> Self {
        Self { usage, executor: None, known_limit: true, offset: 0, range: std::cell::Cell::new((0, 1)) }
    }

    pub fn with_executor(mut self, executor: Option<ExecutorContextInfo>) -> Self {
        self.executor = executor;
        self
    }

    /// A missing limit is not a zero-token window. F1 and the meter in
    /// the status line must agree even before discovery finishes.
    pub fn with_known_limit(mut self, known: bool) -> Self {
        self.known_limit = known;
        self
    }

    pub fn scroll(&mut self, delta: isize) -> bool {
        let (limit, _) = self.range.get();
        let before = self.offset.min(limit);
        self.offset = before.saturating_add_signed(delta).min(limit);
        before != self.offset
    }

    pub fn handle_key(&mut self, code: crossterm::event::KeyCode) {
        use crossterm::event::KeyCode::*;
        let (_, page) = self.range.get();
        let step = match code {
            Up => -1,
            Down => 1,
            Home => isize::MIN,
            End => isize::MAX,
            PageUp => -(page as isize),
            PageDown => page as isize,
            _ => return,
        };
        self.scroll(step);
    }

    pub fn render(&self, width: usize) -> Vec<RenderLine> {
        self.render_in(width, usize::MAX)
    }

    pub fn render_in(&self, width: usize, height: usize) -> Vec<RenderLine> {
        use crate::panel::{padded, Panel, ACCENT, KEY, MUTED, RESET, RULE, TEXT};
        use crate::i18n::tr;
        use crate::visible_width;

        let panel = Panel::new(width, 86);
        let used = self.usage.total_used();
        let cap = self.usage.total_capacity;
        let known = self.known_limit && cap > 0;
        let pct = self.usage.percentage();
        let remaining = self.usage.remaining();
        let mut items = vec![
            (tr("System prompt"), self.usage.system_tokens),
            (tr("Memory and project"), self.usage.memory_tokens),
            (tr("Tool definitions"), self.usage.tools_tokens),
            (tr("User prompts"), self.usage.user_tokens),
            (tr("Assistant replies"), self.usage.assistant_tokens),
            (tr("Reasoning content"), self.usage.reasoning_tokens),
            (tr("Tool outputs"), self.usage.tool_output_tokens),
        ];
        if self.usage.image_tokens > 0 {
            items.push((tr("Images"), self.usage.image_tokens));
        }
        // A proxy or the chat template can consume tokens the client never
        // sees. Include that difference so the parts still add up.
        let unseen = used.saturating_sub(self.usage.local_used());
        if unseen > 0 {
            items.push((tr("Read by the server"), unseen));
        }

        let mut lines = vec![panel.top(tr("Context usage"))];
        let full = height >= 14;
        let reading = if known {
            let headline = format!("{used} / {cap}  ·  {pct:.1}%");
            if visible_width(&headline) > panel.inner {
                format!("{}/{} {:.0}%", ContextUsage::format_tokens(used), ContextUsage::format_tokens(cap), pct)
            } else {
                headline
            }
        } else {
            format!("{}  ·  {}", crate::plural(used, "token", "tokens"), tr("context unknown"))
        };
        let space = panel.inner.saturating_sub(visible_width(&reading) + 2);
        let gauge = if known && space >= 6 {
            let filled = (space as f32 * pct.clamp(0.0, 100.0) / 100.0).round() as usize;
            let ink = if pct >= 90.0 { "\x1b[1;38;2;230;110;95m" } else { ACCENT };
            format!("  {ink}{}{RULE}{}{RESET}", "█".repeat(filled), "─".repeat(space - filled))
        } else {
            String::new()
        };
        lines.push(panel.row(&format!("{TEXT}{reading}{RESET}{gauge}")));
        if known && (full || height >= 9) {
            let window = format!("{} {cap}   ·   ", tr("Total window:"));
            let free = format!("{} {remaining}", tr("Remaining free:"));
            let show_window = full && visible_width(&window) + visible_width(&free) <= panel.inner;
            let extra = if show_window { window.as_str() } else { "" };
            lines.push(panel.row(&format!("{MUTED}{extra}{KEY}{free}{RESET}")));
        }
        if let Some(exec) = &self.executor {
            let limit = if exec.capacity > 0 { ContextUsage::format_tokens(exec.capacity) } else { "?".to_owned() };
            lines.push(panel.row(&format!("{MUTED}{}  {TEXT}{}/{}  {MUTED}{} · {}{RESET}",
                tr("Executor window"), ContextUsage::format_tokens(exec.used), limit, exec.model, exec.mode)));
        }
        if height >= 10 {
            lines.push(panel.divider());
        }

        let slots = height.saturating_sub(lines.len() + 2).max(1);
        let limit = items.len().saturating_sub(slots);
        self.range.set((limit, slots.min(items.len())));
        let from = self.offset.min(limit);
        let to = (from + slots.min(items.len())).min(items.len());
        let digits = items.iter().map(|(_, n)| n.to_string().len()).max().unwrap_or(1).max(5);
        let share = known && panel.inner >= digits + 23;
        let label_width = items.iter().map(|(s, _)| visible_width(s)).max().unwrap_or(0)
            .min(panel.inner.saturating_sub(digits + 2 + if share { 9 } else { 0 }));
        let bar_width = panel.inner.saturating_sub(label_width + digits + 13).min(28);
        for &(label, n) in &items[from..to] {
            let label = padded(label, label_width);
            let ink = if n == 0 { MUTED } else { TEXT };
            let mut row = format!("{ink}{label}  {n:>digits$}{RESET}");
            if share {
                let percent = 100.0 * n as f32 / cap as f32;
                row.push_str(&format!("  {MUTED}{percent:>6.1}%{RESET}"));
                if bar_width >= 5 && n > 0 {
                    let fill = ((bar_width as f32 * percent / 100.0).round() as usize).clamp(1, bar_width);
                    row.push_str(&format!("  {KEY}{}{RESET}", "█".repeat(fill)));
                }
            }
            lines.push(panel.row(&row));
        }
        let pagination = if limit > 0 { format!("{KEY}{}-{}/{}{RESET}   ", from + 1, to, items.len()) } else { String::new() };
        let keys: &[(&str, &str)] = if limit > 0 { &[("↑/↓", "scroll"), ("Esc", "close")] } else { &[("Esc", "close")] };
        let hints = crate::key_hints(keys, panel.inner.saturating_sub(visible_width(&pagination)));
        lines.push(panel.row(&format!("{pagination}{hints}")));
        lines.push(panel.bottom());
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_context_modal_render() {
        let mut usage = ContextUsage::new(128_000);
        usage.system_tokens = 1_000;
        usage.user_tokens = 5_000;
        let modal = ContextModal::new(usage);
        let lines = modal.render(80);
        assert!(!lines.is_empty());
        let joined = lines.iter().map(|l| &l.1).cloned().collect::<Vec<_>>().join("\n");
        assert!(joined.contains("Context usage"));
        assert!(joined.contains("Total window:"));
        assert!(joined.contains("System prompt"));
        assert!(crate::strip_ansi(&joined).contains("Esc close"));
    }

    #[test]
    fn the_components_add_up_to_the_total_the_box_names() {
        // The column used to be short by whatever the server read and the app
        // could not see, and pictures were missing from it entirely.
        let mut usage = ContextUsage::new(1_000_000);
        usage.system_tokens = 1_000;
        usage.user_tokens = 4_952;
        usage.image_tokens = 2_048;
        usage.server_seen = Some(300_000);
        usage.server_baseline = Some(8_000);
        let modal = ContextModal::new(usage.clone());
        let text = modal.render(80).iter().map(|l| crate::strip_ansi(&l.1)).collect::<Vec<_>>().join("\n");
        assert!(text.contains("Images"), "{text}");
        assert!(text.contains("Read by the server"), "{text}");
        assert_eq!(usage.total_used(), 300_000, "the server's count is the floor");
        assert!(text.contains("292000"), "the unseen share is named with its size: {text}");

        // A purely local count leaves no share to explain.
        let mut local = ContextUsage::new(1_000_000);
        local.system_tokens = 1_000;
        local.user_tokens = 4_000;
        let text = ContextModal::new(local).render(80).iter()
            .map(|l| crate::strip_ansi(&l.1)).collect::<Vec<_>>().join("\n");
        assert!(!text.contains("Read by the server"), "{text}");
    }

    #[test]
    fn every_row_of_the_box_is_as_wide_as_its_top() {
        // The top border used to be one column short.
        let mut usage = ContextUsage::new(128_000);
        // A full bar on a narrow window pushed its row past the frame.
        usage.tool_output_tokens = 120_000;
        let modal = ContextModal::new(usage);
        for width in [40usize, 60, 80, 110, 140] {
            let widths: std::collections::BTreeSet<usize> =
                modal.render(width).iter().map(|l| crate::visible_width(&l.1)).filter(|w| *w > 0).collect();
            assert_eq!(widths.len(), 1, "{width} columns: rows of widths {widths:?}");
        }
    }
}
