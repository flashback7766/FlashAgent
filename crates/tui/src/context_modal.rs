//! `/context` breakdown modal.

use flashagent_core::ContextUsage;
use crate::{LineKind, RenderLine};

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
}

impl ContextModal {
    pub fn new(usage: ContextUsage) -> Self {
        Self { usage, executor: None }
    }

    pub fn with_executor(mut self, executor: Option<ExecutorContextInfo>) -> Self {
        self.executor = executor;
        self
    }

    pub fn render(&self, width: usize) -> Vec<RenderLine> {
        let mut lines = Vec::new();
        let border_color = "\x1b[38;2;95;90;85m";
        let reset = "\x1b[0m";
        let inner_w = width.saturating_sub(6).min(76);

        let title = format!(" {} ", crate::i18n::tr("Context usage"));
        let dash_count = inner_w.saturating_sub(title.chars().count() + 1);
        lines.push((
            LineKind::System,
            format!("  {border_color}╭─\x1b[1;38;2;225;175;95m{title}{border_color}{}╮{reset}", "─".repeat(dash_count)),
        ));

        let used = self.usage.total_used();
        let cap = self.usage.total_capacity;
        let pct = self.usage.percentage();
        let rem = self.usage.remaining();

        let pad_row = |content: &str| -> String {
            let clipped = crate::tool_views::clip_ellipsis(content, inner_w.saturating_sub(2));
            let pad = " ".repeat(inner_w.saturating_sub(crate::visible_width(&clipped) + 2));
            format!("  {border_color}│{reset} {clipped}{pad} {border_color}│{reset}")
        };

        // The labels are a column of their own, so the numbers line up in
        // either language.
        let label = |text: &str| format!("{:<16}", crate::i18n::tr(text));
        let tokens = crate::i18n::tr("tokens");
        lines.push((LineKind::System, pad_row(&format!(
            "\x1b[1;38;2;232;227;218m{}\x1b[0m\x1b[38;2;232;227;218m{:>7} {}\x1b[0m ({})",
            label("Total window:"),
            cap,
            tokens,
            ContextUsage::format_tokens(cap)
        ))));
        lines.push((LineKind::System, pad_row(&format!(
            "\x1b[1;38;2;232;227;218m{}\x1b[0m\x1b[38;2;225;175;95m{:>7} {}\x1b[0m ({:.1}%)",
            label("Total used:"),
            used,
            tokens,
            pct
        ))));
        lines.push((LineKind::System, pad_row(&format!(
            "\x1b[1;38;2;232;227;218m{}\x1b[0m\x1b[38;2;145;205;140m{:>7} {}\x1b[0m ({:.1}%)",
            label("Remaining free:"),
            rem,
            tokens,
            (100.0 - pct).max(0.0)
        ))));

        lines.push((LineKind::System, pad_row("")));
        lines.push((LineKind::System, pad_row(&format!("\x1b[1;38;2;232;227;218m{}\x1b[0m", crate::i18n::tr("By component")))));

        let mut items = vec![
            (crate::i18n::tr("System prompt"), self.usage.system_tokens),
            (crate::i18n::tr("Memory and project"), self.usage.memory_tokens),
            (crate::i18n::tr("Tool definitions"), self.usage.tools_tokens),
            (crate::i18n::tr("User prompts"), self.usage.user_tokens),
            (crate::i18n::tr("Assistant replies"), self.usage.assistant_tokens),
            (crate::i18n::tr("Reasoning content"), self.usage.reasoning_tokens),
            (crate::i18n::tr("Tool outputs"), self.usage.tool_output_tokens),
        ];
        if self.usage.image_tokens > 0 {
            items.push((crate::i18n::tr("Images"), self.usage.image_tokens));
        }
        // The parts have to add up to the total above them: what the server
        // read beyond anything the app can count (a proxy's own prompt, the
        // chat template) used to make the column silently short.
        let unseen = used.saturating_sub(self.usage.local_used());
        if unseen > 0 {
            items.push((crate::i18n::tr("Read by the server"), unseen));
        }

        // Label, count and share take 45 columns; the bar gets what is left, up to 16.
        let bar_w = inner_w.saturating_sub(2 + 45).min(16);
        for (label, count) in items {
            let item_pct = if cap > 0 { (count as f32 / cap as f32) * 100.0 } else { 0.0 };
            let bar_len = ((item_pct / 100.0) * bar_w as f32).round() as usize;
            let bar = "█".repeat(bar_len.min(bar_w));
            lines.push((LineKind::System, pad_row(&format!(
                "  \x1b[38;2;160;155;145m{:<22}\x1b[0m {:>6} {}  \x1b[38;2;135;130;125m({:>4.1}%)\x1b[0m  \x1b[38;2;160;155;145m{bar}\x1b[0m",
                label,
                count,
                tokens,
                item_pct
            ))));
        }

        if let Some(exec) = &self.executor {
            lines.push((LineKind::System, pad_row("")));
            lines.push((
                LineKind::System,
                pad_row(&format!(
                    "\x1b[1;38;2;232;227;218m{}\x1b[0m \x1b[38;2;135;130;125m({} \u{b7} {})\x1b[0m",
                    crate::i18n::tr("Executor window"),
                    exec.model,
                    exec.mode
                )),
            ));
            let exec_pct = if exec.capacity > 0 {
                (exec.used as f32 / exec.capacity as f32) * 100.0
            } else {
                0.0
            };
            lines.push((
                LineKind::System,
                pad_row(&format!(
                    "  \x1b[38;2;160;155;145m{}\x1b[0m {} / {} ({:.1}%)",
                    label("Executor used:"),
                    ContextUsage::format_tokens(exec.used),
                    if exec.capacity > 0 { ContextUsage::format_tokens(exec.capacity) } else { "?".to_string() },
                    exec_pct
                )),
            ));
        }

        lines.push((LineKind::System, pad_row("")));
        let gauge = self.usage.format_compact_gauge(20);
        lines.push((LineKind::System, pad_row(&format!("{} {gauge}", crate::i18n::tr("Gauge:")))));
        lines.push((LineKind::System, pad_row(&crate::key_hints(&[("Esc", "close")], inner_w.saturating_sub(2)))));

        lines.push((
            LineKind::System,
            format!("  {border_color}╰{}╯{reset}", "─".repeat(inner_w)),
        ));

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
