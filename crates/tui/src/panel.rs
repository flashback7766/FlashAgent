//! Common geometry for keyboard panels. Widths and hit targets are in
//! terminal cells. Border, padding and the actual content share one origin.
use crate::{tool_views::clip_ellipsis, visible_width, LineKind, RenderLine};

pub(crate) const RULE: &str = "\x1b[38;2;95;90;85m";
pub(crate) const TEXT: &str = "\x1b[38;2;232;227;218m";
pub(crate) const MUTED: &str = "\x1b[38;2;160;155;145m";
pub(crate) const ACCENT: &str = "\x1b[1;38;2;225;175;95m";
pub(crate) const KEY: &str = "\x1b[38;2;138;180;248m";
pub(crate) const RESET: &str = "\x1b[0m";

#[derive(Clone, Copy)]
pub(crate) struct Panel {
    pub(crate) x: usize,
    pub(crate) inner: usize,
}

impl Panel {
    pub(crate) fn new(width: usize, limit: usize) -> Self {
        let margin = if width >= 90 { 2 } else { 0 };
        let panel = width.saturating_sub(margin * 2).min(limit);
        Self { x: (width - panel) / 2 + 2, inner: panel.saturating_sub(4) }
    }

    pub(crate) fn row(&self, text: &str) -> RenderLine {
        let left = " ".repeat(self.x - 2);
        let content = padded(text, self.inner);
        (LineKind::System, format!("{left}{RULE}│{RESET} {content}{RESET} {RULE}│{RESET}"))
    }

    pub(crate) fn top(&self, heading: &str) -> RenderLine {
        let title = clip_ellipsis(heading, self.inner.saturating_sub(3));
        let label = format!("─ {ACCENT}{title}{RESET}{RULE} ");
        self.rule('╭', '╮', &label)
    }

    pub(crate) fn divider(&self) -> RenderLine {
        self.rule('├', '┤', "")
    }

    pub(crate) fn bottom(&self) -> RenderLine {
        self.rule('╰', '╯', "")
    }

    fn rule(&self, start: char, end: char, label: &str) -> RenderLine {
        let left = " ".repeat(self.x - 2);
        let line = "─".repeat((self.inner + 2).saturating_sub(visible_width(label)));
        (LineKind::System, format!("{left}{RULE}{start}{label}{line}{end}{RESET}"))
    }
}

pub(crate) fn padded(text: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    let shown = clip_ellipsis(text, width);
    let spaces = width.saturating_sub(visible_width(&shown));
    format!("{shown}{}", " ".repeat(spaces))
}

/// Keep the selection near the middle until the list reaches either end.
pub(crate) fn window(total: usize, at: usize, slots: usize) -> std::ops::Range<usize> {
    let count = slots.min(total);
    let first = at.saturating_sub(count / 2).min(total - count);
    first..first + count
}

/// Field viewport, with the insertion point always in view. Byte offsets
/// come from the editor. Reserve an extra cell for the cursor at the end.
pub(crate) fn input_view(value: &str, at: usize, width: usize) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    let Some(left) = value.get(..at) else { return String::new() };
    let mut tail = value[at..].graphemes(true);
    let cursor = tail.next().unwrap_or(" ");
    let right = tail.as_str();
    let available = width.saturating_sub(visible_width(cursor));
    let mut start = left.len();
    let mut used = 0;
    for (idx, g) in left.grapheme_indices(true).rev() {
        let cells = visible_width(g);
        if used + cells + usize::from(idx != 0) > available {
            break;
        }
        start = idx;
        used += cells;
    }
    let prefix = if start > 0 && available > 0 { "…" } else { "" };
    let next = clip_ellipsis(right, available.saturating_sub(used + prefix.chars().count()));
    format!("{prefix}{}\x1b[7m{cursor}\x1b[27m{next}", &left[start..])
}
