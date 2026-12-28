//! Selection and menu primitives: settings, model picker, questions, approvals.

mod palette;

use flashagent_core::Decision;

use crate::{visible_width, LineKind, RenderLine};

/// The approval card's buttons, left to right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConfirmChoice {
    #[default]
    Allow,
    /// Allow, and the same kind of call from now on.
    Always,
    Deny,
}

/// Horizontal Allow / Always / Deny selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ConfirmSelect {
    pub selected: ConfirmChoice,
}

impl ConfirmSelect {
    /// Starts on Allow.
    pub fn new() -> Self {
        Self::default()
    }

    pub fn toggle(&mut self) {
        self.selected = match self.selected {
            ConfirmChoice::Allow => ConfirmChoice::Always,
            ConfirmChoice::Always => ConfirmChoice::Deny,
            ConfirmChoice::Deny => ConfirmChoice::Allow,
        };
    }

    pub fn left(&mut self) {
        self.selected = match self.selected {
            ConfirmChoice::Deny => ConfirmChoice::Always,
            _ => ConfirmChoice::Allow,
        };
    }

    pub fn right(&mut self) {
        self.selected = match self.selected {
            ConfirmChoice::Allow => ConfirmChoice::Always,
            _ => ConfirmChoice::Deny,
        };
    }

    pub fn choice(self) -> ConfirmChoice {
        self.selected
    }

    pub fn decision(self) -> Decision {
        match self.selected {
            ConfirmChoice::Allow | ConfirmChoice::Always => Decision::Allow,
            ConfirmChoice::Deny => Decision::Deny,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectItem<T> {
    pub label: String,
    pub description: Option<String>,
    pub value: T,
    /// Searched by typing but not shown, e.g. a whole saved conversation.
    pub search_text: Option<String>,
}

impl<T> SelectItem<T> {
    pub fn new(label: impl Into<String>, value: T) -> Self {
        Self {
            label: label.into(),
            description: None,
            value,
            search_text: None,
        }
    }

    pub fn with_description(label: impl Into<String>, desc: impl Into<String>, value: T) -> Self {
        Self {
            label: label.into(),
            description: Some(desc.into()),
            value,
            search_text: None,
        }
    }

    pub fn with_search_text(mut self, text: impl Into<String>) -> Self {
        self.search_text = Some(text.into());
        self
    }

    /// A one-line piece around `query` (lower-case) when it matches only hidden text.
    fn hidden_match(&self, query: &str) -> Option<String> {
        if query.is_empty()
            || self.label.to_lowercase().contains(query)
            || self.description.as_ref().is_some_and(|d| d.to_lowercase().contains(query))
        {
            return None;
        }
        let text = self.search_text.as_deref()?;
        let lower = text.to_lowercase();
        let at = lower.find(query)?;
        // The piece is cut from the string the offset was found in. Lower-casing
        // keeps the byte offsets for nearly every script; where it does not,
        // the piece is shown lower-cased rather than cut wrongly. "İaẞ" is the
        // case that got through: it lower-cases to the same number of bytes
        // and a different number of characters, so the offset sat inside a
        // character and the slice panicked.
        let same_shape = lower.len() == text.len()
            && lower.chars().count() == text.chars().count()
            && text.is_char_boundary(at);
        let source = if same_shape { text } else { lower.as_str() };
        let chars_before = source[..at].chars().count();
        let start = chars_before.saturating_sub(25);
        let piece: String = source.chars().skip(start).take(query.chars().count() + 50).collect();
        let piece = piece.split_whitespace().collect::<Vec<_>>().join(" ");
        Some(format!("{}{piece}\u{2026}", if start > 0 { "\u{2026}" } else { "" }))
    }
}

/// The word the count and the empty states use.
///
/// The Russian forms live in the translation table, like every other word
/// the user reads: the pair of English words is the key, the three Russian
/// forms are the value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Noun {
    pub one: &'static str,
    pub many: &'static str,
}

impl Noun {
    pub const COMMANDS: Self = Self { one: "command", many: "commands" };
    pub const PROVIDERS: Self = Self { one: "provider", many: "providers" };
    pub const MODELS: Self = Self { one: "model", many: "models" };
    pub const OPTIONS: Self = Self { one: "option", many: "options" };
    pub const SESSIONS: Self = Self { one: "session", many: "sessions" };
    pub const ITEMS: Self = Self { one: "item", many: "items" };

    /// The word as the current language says it, in the singular.
    pub fn one(&self) -> String {
        crate::text::singular(self.one, self.many)
    }

    /// The word with the number in front of it, in the form the number wants.
    pub fn counted(&self, n: u64) -> String {
        crate::text::plural(n as usize, self.one, self.many)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuClick {
    None,
    Select,
    Page,
}

/// Up / Down / Enter / Esc, a 10-item scrolling window, paging and live search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectMenu<T> {
    pub title: String,
    pub noun: Option<Noun>,
    pub items: Vec<SelectItem<T>>,
    pub selected: usize,
    pub filter: String,
    pub page_size: usize,
    /// Items at the end that are actions ("Add a provider"), left out of the count.
    pub uncounted: usize,
    /// How many items the last frame had room for: a page is what the user saw.
    shown: std::cell::Cell<usize>,
    /// What is typed can be chosen as it stands: a model the server did not list.
    pub custom_entry: bool,
    /// Index of the first shortcut in help. Empty search browses only
    /// the selected section. A query searches the entire reference.
    pub shortcuts: Option<usize>,
    palette: bool,
    detail_rows: std::cell::Cell<usize>,
}

impl<T> SelectMenu<T> {
    pub fn new(title: impl Into<String>, items: Vec<SelectItem<T>>) -> Self {
        Self {
            title: title.into(),
            noun: None,
            items,
            selected: 0,
            filter: String::new(),
            page_size: 10,
            uncounted: 0,
            shown: std::cell::Cell::new(10),
            custom_entry: false,
            shortcuts: None,
            palette: false,
            detail_rows: std::cell::Cell::new(1),
        }
    }

    pub fn with_custom_entry(mut self) -> Self {
        self.custom_entry = true;
        self
    }

    /// The typed text, when nothing matches it and the menu takes such text.
    pub fn custom_choice(&self) -> Option<&str> {
        let typed = self.filter.trim();
        (self.custom_entry && !typed.is_empty() && self.filtered_indices().is_empty()).then_some(typed)
    }

    /// E.g. the options or the models.
    pub fn with_noun(mut self, noun: Noun) -> Self {
        self.noun = Some(noun);
        self
    }

    pub fn filtered_indices(&self) -> Vec<usize> {
        if self.filter.is_empty() {
            let range = match self.shortcuts.map(|n| n.min(self.items.len())) {
                Some(mid) if self.selected >= mid => mid..self.items.len(),
                Some(mid) => 0..mid,
                None => 0..self.items.len(),
            };
            return range.collect();
        }
        if self.palette {
            return palette::ranked(&self.items, &self.filter);
        }
        self.items
            .iter()
            .enumerate()
            .filter(|(_, it)| {
                let text = format!("{}\n{}\n{}", it.label, it.description.as_deref().unwrap_or(""), it.search_text.as_deref().unwrap_or(""));
                crate::matches_words(&text, &self.filter)
            })
            .map(|(idx, _)| idx)
            .collect()
    }

    /// Wraps around.
    pub fn up(&mut self) {
        let matches = self.filtered_indices();
        if matches.is_empty() {
            return;
        }
        let pos = matches.iter().position(|&idx| idx == self.selected).unwrap_or(0);
        let new_pos = if pos == 0 { matches.len() - 1 } else { pos - 1 };
        self.selected = matches[new_pos];
    }

    /// Wraps around.
    pub fn down(&mut self) {
        let matches = self.filtered_indices();
        if matches.is_empty() {
            return;
        }
        let pos = matches.iter().position(|&idx| idx == self.selected).unwrap_or(0);
        let new_pos = (pos + 1) % matches.len();
        self.selected = matches[new_pos];
    }

    pub fn page_up(&mut self) {
        let matches = self.filtered_indices();
        if matches.is_empty() {
            return;
        }
        let pos = matches.iter().position(|&idx| idx == self.selected).unwrap_or(0);
        let new_pos = pos.saturating_sub(self.page());
        self.selected = matches[new_pos];
    }

    pub fn page_down(&mut self) {
        let matches = self.filtered_indices();
        if matches.is_empty() {
            return;
        }
        let pos = matches.iter().position(|&idx| idx == self.selected).unwrap_or(0);
        let new_pos = (pos + self.page()).min(matches.len() - 1);
        self.selected = matches[new_pos];
    }

    fn page(&self) -> usize {
        self.shown.get().clamp(1, self.page_size.max(1))
    }

    /// The wheel moves the selection the way the arrows do, but stopping at
    /// the ends rather than wrapping: a list spun past its end reads as a
    /// wheel the menu ignored. True when the selection moved.
    pub fn wheel(&mut self, dir: i32) -> bool {
        let matches = self.filtered_indices();
        if matches.is_empty() {
            return false;
        }
        let pos = matches.iter().position(|&idx| idx == self.selected).unwrap_or(0);
        let new_pos = if dir > 0 {
            (pos + 1).min(matches.len() - 1)
        } else if dir < 0 {
            pos.saturating_sub(1)
        } else {
            pos
        };
        if new_pos == pos {
            return false;
        }
        self.selected = matches[new_pos];
        true
    }

    fn card_width(width: usize) -> usize {
        width.min(100)
    }

    pub fn contains_column(width: usize, column: usize) -> bool {
        let card = Self::card_width(width);
        let left = (width - card) / 2;
        column > left && column < (left + card).saturating_sub(1)
    }

    pub fn click_at(&mut self, line: usize, column: usize, width: usize) -> MenuClick {
        if !Self::contains_column(width, column) {
            return MenuClick::None;
        }
        self.click(line)
    }

    /// Paging moves the list but must never confirm the item it reveals.
    pub fn click(&mut self, line: usize) -> MenuClick {
        // Line 0 is the title; below the items the border and hints sit.
        if line == 0 {
            return MenuClick::None;
        }
        let matches = self.filtered_indices();
        if matches.is_empty() {
            return MenuClick::None;
        }
        let cur_pos = matches.iter().position(|&idx| idx == self.selected).unwrap_or(0);
        let page_size = self.page();
        let start = if cur_pos < page_size { 0 } else { (cur_pos + 1).saturating_sub(page_size) };
        let end = (start + page_size).min(matches.len());
        let mut row = 1;
        if start > 0 {
            if line == row {
                self.page_up();
                return MenuClick::Page;
            }
            row += 1;
        }
        for &idx in &matches[start..end] {
            if row == line {
                // The row under the pointer is the pick: the already-selected
                // one included, so the second click confirms as Enter would.
                self.selected = idx;
                return MenuClick::Select;
            }
            row += 1;
        }
        row += self.detail_rows.get();
        if end < matches.len() && line == row {
            self.page_down();
            return MenuClick::Page;
        }
        MenuClick::None
    }

    pub fn push_filter_char(&mut self, c: char) {
        self.filter.push(c);
        self.ensure_selection();
    }

    /// One pass over the index for an entire paste. A session's searchable
    /// text may include many long messages.
    pub fn push_filter(&mut self, text: &str) {
        self.filter.push_str(text);
        self.ensure_selection();
    }

    pub fn pop_filter_char(&mut self) {
        use unicode_segmentation::UnicodeSegmentation;
        if let Some((at, _)) = self.filter.grapheme_indices(true).next_back() {
            self.filter.truncate(at);
        }
        self.ensure_selection();
    }

    fn ensure_selection(&mut self) {
        let matches = self.filtered_indices();
        if let Some(&first) = matches.first().filter(|_| self.palette || !matches.contains(&self.selected)) {
            self.selected = first;
        }
    }

    pub fn selected_value(&self) -> Option<&T> {
        let item = self.items.get(self.selected)?;
        if self.filter.is_empty() || self.filtered_indices().contains(&self.selected) {
            Some(&item.value)
        } else {
            None
        }
    }

    pub fn select_by_value(&mut self, val: &T)
    where
        T: PartialEq,
    {
        if let Some(idx) = self.items.iter().position(|it| &it.value == val) {
            self.selected = idx;
        }
    }

    pub fn render(&self, width: usize) -> Vec<RenderLine> {
        self.render_in(width, usize::MAX, None, None)
    }

    /// In at most `max_rows` rows, so the title and the selected item stay on
    /// a short screen: at 80x24 ten two-row items did not fit.
    pub fn render_in(&self, width: usize, max_rows: usize, hover: Option<usize>, flash: Option<usize>) -> Vec<RenderLine> {
        let card_w = Self::card_width(width);
        let indent = " ".repeat((width - card_w) / 2);
        let inner_w = card_w.saturating_sub(2);
        let border_color = "\x1b[38;2;95;90;85m";
        let reset = "\x1b[0m";

        let pad_row = |content: &str| -> String {
            let clipped = crate::tool_views::clip_ellipsis(content, inner_w);
            let clipped_vis = visible_width(&clipped);
            let pad = inner_w.saturating_sub(clipped_vis);
            format!("{border_color}│{reset}{clipped}{}{border_color}│{reset}", " ".repeat(pad))
        };

        let mut lines = Vec::new();
        let matches = self.filtered_indices();
        let total_matches = matches.len();

        let item_noun = self.noun.unwrap_or_else(|| {
            if self.title.to_lowercase().contains("model") {
                Noun::MODELS
            } else if self.title.to_lowercase().contains("effort") {
                Noun::OPTIONS
            } else {
                Noun::ITEMS
            }
        });

        let reference = self.shortcuts.is_some();
        let title = match self.shortcuts {
            Some(split) if self.filter.is_empty() => {
                let section = if self.selected < split { "Commands" } else { "Keys" };
                format!("{} · {}", self.title, crate::i18n::tr(section))
            }
            _ => self.title.clone(),
        };
        let counted = if reference && self.filter.is_empty() { total_matches } else { self.items.len().saturating_sub(self.uncounted) };
        let count_str = if self.filter.is_empty() {
            format!("({})", item_noun.counted(counted as u64))
        } else {
            format!("({}/{counted} · \"{}\")", matches.iter().filter(|&&i| i < counted).count(), self.filter)
        };
        let title_styled = crate::tool_views::clip_ellipsis(
            &if !self.filter.is_empty() && visible_width(&title) + visible_width(&count_str) + 6 > inner_w {
                format!(" \x1b[1;38;2;225;175;95m{count_str}\x1b[0m ")
            } else {
                format!(" \x1b[1;38;2;225;175;95m{title}\x1b[0m \x1b[38;2;160;155;145m{count_str}\x1b[0m ")
            },
            inner_w.saturating_sub(3),
        );
        let title_vis = visible_width(&title_styled);
        let border_dashes = inner_w.saturating_sub(title_vis);
        lines.push((
            LineKind::System,
            format!("{border_color}╭─{title_styled}{border_color}{}╮{reset}", "─".repeat(border_dashes.saturating_sub(1))),
        ));

        if matches.is_empty() {
            let said = match (self.custom_entry, self.filter.trim()) {
                (true, "") => crate::i18n::tr_with("(No {noun} listed \u{b7} type an id and press Enter)", &item_noun.one()),
                (true, typed) => {
                    // The name is not in the list: the closest one that is, so
                    // a typo costs a keystroke instead of a search.
                    let closest = crate::autocomplete::closest_match(
                        typed,
                        self.items.iter().map(|i| i.label.as_str()).filter(|l| !l.is_empty()),
                    );
                    match closest {
                        Some(near) => crate::i18n::tr_with("(Not listed \u{b7} did you mean \"{near}\"? \u{b7} Enter uses \"{typed}\")", &item_noun.one())
                            .replace("{near}", near)
                            .replace("{typed}", typed),
                        None => crate::i18n::tr_with("(Not listed \u{b7} Enter uses \"{typed}\")", &item_noun.one()).replace("{typed}", typed),
                    }
                }
                (false, _) => crate::i18n::tr_with("(No matching {noun} found)", &item_noun.one()),
            };
            lines.push((LineKind::System, pad_row(&format!("  \x1b[38;2;135;130;125m{said}\x1b[0m"))));
        } else {
            let cur_pos = matches.iter().position(|&idx| idx == self.selected).unwrap_or(0);
            // Title, the paging rows, the reserved description row and the
            // bottom border: the rest is one row per item.
            // Long identifiers and hidden search matches get a second row
            // when space allows. Reserve it for the whole list so moving
            // the cursor does not shift the sheet.
            let detail_rows = if max_rows >= 14 && (self.custom_entry || reference) { 2 } else { 1 };
            self.detail_rows.set(detail_rows);
            let fit = max_rows.saturating_sub(5 + detail_rows).max(1);
            let page_size = self.page_size.max(1).min(fit);
            self.shown.set(page_size);
            let start = if cur_pos < page_size {
                0
            } else {
                (cur_pos + 1).saturating_sub(page_size)
            };
            let end = (start + page_size).min(total_matches);

            let pad_row_bg = |content: &str| -> String {
                const ROW_BG: &str = "\x1b[48;2;38;36;33m";
                let clipped = crate::tool_views::clip_ellipsis(content, inner_w);
                let pad = inner_w.saturating_sub(visible_width(&clipped));
                // Inner resets (`\x1b[0m`) clear the background too; restore the
                // highlight fill after each reset so the whole selected row stays lit.
                let kept = clipped.replace("\x1b[0m", &format!("\x1b[0m{ROW_BG}"));
                format!("{border_color}│{reset}{ROW_BG}{kept}{}\x1b[49m{border_color}│{reset}", " ".repeat(pad))
            };

            if start > 0 {
                let ink = paging_ink(lines.len(), hover, flash);
                lines.push((
                    LineKind::System,
                    pad_row(&format!(
                        "  {ink}{}\x1b[0m",
                        crate::i18n::tr_fill("↑ {n} more above", &[("n", &start.to_string())])
                    )),
                ));
            }

            // Show what the other options mean before the user has to
            // arrow through them. A tight pane still has a detail row.
            let widest = matches[start..end].iter().map(|&i| visible_width(&self.items[i].label)).max().unwrap_or(0);
            let max_column = if self.custom_entry { inner_w.saturating_sub(45).min(inner_w / 2) } else { inner_w / 2 };
            let column = if self.palette { widest.clamp(15, max_column.clamp(15, 24)) } else { widest.clamp(9, max_column.max(9)) };
            let key_for = |item: &SelectItem<T>| {
                if self.palette { palette::shortcut(&item.label) } else { "" }
            };
            let description_room = |item: &SelectItem<T>| {
                let key = key_for(item);
                let reserve = if key.is_empty() { 0 } else { key.len() + 2 };
                inner_w.saturating_sub(column + 7 + reserve)
            };
            for &idx in &matches[start..end] {
                let item = &self.items[idx];
                let is_cur = idx == matches[cur_pos];
                let item_line = lines.len();
                let is_hover = !is_cur && hover == Some(item_line) && flash != Some(item_line);
                let is_press = flash == Some(item_line);
                let (cursor, label_styled) = if is_press || is_cur {
                    (" \x1b[1;38;2;225;175;95m›\x1b[0m", format!("\x1b[1;38;2;232;227;218m{}\x1b[0m", item.label))
                } else if is_hover {
                    ("  ", format!("\x1b[38;2;232;227;218m{}\x1b[0m", item.label))
                } else {
                    ("  ", format!("\x1b[38;2;160;155;145m{}\x1b[0m", item.label))
                };
                let mut line = if let Some(desc) = item.description.as_ref().filter(|_| {
                    inner_w >= 44 && visible_width(&item.label) <= column && description_room(item) > 0
                }) {
                    let spaces = " ".repeat(column.saturating_sub(visible_width(&item.label)) + 3);
                    let info = crate::tool_views::clip_ellipsis(desc, description_room(item));
                    let ink = if is_cur { "\x1b[38;2;158;203;230m" } else { "\x1b[38;2;135;130;125m" };
                    format!("{cursor} {label_styled}{spaces}{ink}{info}{reset}")
                } else {
                    format!("{cursor} {label_styled}")
                };
                let key = key_for(item);
                if !key.is_empty() {
                    let gap = inner_w.saturating_sub(visible_width(&line) + key.len() + 1);
                    if gap >= 2 {
                        let ink = if is_cur { "\x1b[1;38;2;225;175;95m" } else { "\x1b[38;2;160;155;145m" };
                        line.push_str(&format!("{}{ink}{key}{reset}", " ".repeat(gap)));
                    }
                }
                lines.push((
                    LineKind::System,
                    if is_cur { pad_row_bg(&line) } else { pad_row(&line) },
                ));
            }

            let item = &self.items[matches[cur_pos]];
            let hidden = if self.custom_entry { None } else { item.hidden_match(&self.filter.to_lowercase()) };
            let details = match (&item.description, hidden) {
                (Some(desc), Some(piece)) => format!("{piece} · {desc}"),
                (_, Some(piece)) => piece.to_owned(),
                (Some(desc), _) if self.custom_entry && item.search_text.is_some() => {
                    let id = item.search_text.as_deref().unwrap_or_default();
                    if inner_w < 44 || visible_width(&item.label) > column || visible_width(desc) + column + 7 > inner_w {
                        format!("{id}  ·  {desc}")
                    } else {
                        id.to_owned()
                    }
                }
                (Some(desc), _) if visible_width(&item.label) + 4 > inner_w => format!("{}  ·  {desc}", item.label),
                (Some(desc), _) if visible_width(&item.label) > column => desc.clone(),
                (Some(desc), _) if inner_w < 44 || visible_width(desc) > description_room(item) => desc.clone(),
                _ => String::new(),
            };
            let wrapped = crate::wrap_styled(&details, inner_w.saturating_sub(4).max(1));
            let detail_rows = if reference || self.custom_entry {
                if details.is_empty() { 0 } else { detail_rows.min(wrapped.len()) }
            } else {
                detail_rows
            };
            self.detail_rows.set(detail_rows);
            let mut detail = wrapped.into_iter();
            for i in 0..detail_rows {
                let mut part = detail.next().unwrap_or_default();
                if i + 1 == detail_rows && detail.next().is_some() {
                    part.push('…');
                }
                lines.push((LineKind::System, pad_row(&format!("  \x1b[38;2;160;155;145m{part}{reset}"))));
            }

            if end < total_matches {
                let ink = paging_ink(lines.len(), hover, flash);
                lines.push((
                    LineKind::System,
                    pad_row(&format!(
                        "  {ink}{}\x1b[0m",
                        crate::i18n::tr_fill("↓ {n} more below", &[("n", &(total_matches - end).to_string())])
                    )),
                ));
            }
        }

        lines.push((
            LineKind::System,
            format!("{border_color}╰{}╯{reset}", "─".repeat(inner_w)),
        ));
        let mut hints = if reference {
            let target = if self.shortcuts.is_some_and(|mid| self.selected < mid) { "Keys" } else { "Commands" };
            vec![("Tab", target), ("↑/↓", "move"), (crate::i18n::tr("type"), "to filter")]
        } else if self.palette && !self.filter.is_empty() {
            vec![("↑/↓", "move"), ("Enter", "select"), ("Ctrl+U", "clear search")]
        } else {
            vec![("↑/↓", "move"), ("Enter", "select"), (crate::i18n::tr("type"), if self.custom_entry { "to filter or enter an id" } else { "to filter" })]
        };
        if total_matches > self.page() {
            hints.push(("PgUp/PgDn", "page"));
        }
        hints.push(("Esc", if reference { "close" } else { "cancel" }));
        lines.push((LineKind::System, format!("  {}", crate::key_hints(&hints, card_w.saturating_sub(2)))));
        if !indent.is_empty() {
            for (_, line) in &mut lines {
                line.insert_str(0, &indent);
            }
        }
        lines
    }
}

fn paging_ink(row: usize, hover: Option<usize>, flash: Option<usize>) -> &'static str {
    if flash == Some(row) {
        "\x1b[1;38;2;225;175;95m"
    } else if hover == Some(row) {
        "\x1b[1;38;2;232;227;218m"
    } else {
        "\x1b[38;2;135;130;125m"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hidden_match_is_cut_on_a_character_boundary() {
        // "İaẞ" lower-cases to the same number of bytes and a different number
        // of characters, so the offset found in the lower-cased text is not a
        // boundary in the original: the slice panicked.
        let mut item = SelectItem::new("session", 0usize);
        item.search_text = Some("İaẞ".into());
        assert!(item.hidden_match("ß").is_some(), "the hidden match was not found");
        // The label must not hold the query itself: a visible match needs no
        // hidden piece, and the piece is only cut for what the label hides.
        let mut item = SelectItem::new("session", 0usize);
        item.search_text = Some("İaẞ".into());
        assert!(item.hidden_match("a").is_some(), "the hidden match was not found");
    }

    #[test]
    fn a_search_of_several_words_finds_them_in_any_order() {
        let items: Vec<SelectItem<usize>> = ["anthropic/claude-sonnet-5", "anthropic/claude-opus-5", "openai/gpt-5"]
            .iter()
            .enumerate()
            .map(|(i, m)| SelectItem::new(*m, i))
            .collect();
        let mut menu = SelectMenu::new("Select model", items);
        for query in ["claude son", "sonnet 5", "SON claude"] {
            menu.filter = query.into();
            assert_eq!(menu.filtered_indices(), vec![0], "{query}");
        }
        menu.filter = "claude".into();
        assert_eq!(menu.filtered_indices(), vec![0, 1]);
        menu.filter = "claude gpt".into();
        assert!(menu.filtered_indices().is_empty());
    }

    #[test]
    fn a_menu_keeps_its_title_and_selection_on_a_short_screen() {
        let items: Vec<SelectItem<usize>> = (0..28).map(|i| SelectItem::with_description(format!("/cmd{i}"), "what it does", i)).collect();
        let mut menu = SelectMenu::new("Command palette", items);
        let rows = menu.render_in(80, 19, None, None);
        assert!(rows.len() <= 19, "{} rows", rows.len());
        assert!(crate::strip_ansi(&rows[0].1).contains("Command palette"));
        assert!(rows.iter().any(|(_, r)| crate::strip_ansi(r).contains("› /cmd0")));
        // A page is what was on screen.
        menu.page_down();
        let rows = menu.render_in(80, 19, None, None);
        assert!(rows.len() <= 19);
        assert!(rows.iter().any(|(_, r)| crate::strip_ansi(r).contains("› /cmd10")), "{:?}", rows.iter().map(|r| crate::strip_ansi(&r.1)).collect::<Vec<_>>());
        // With room, the page stays ten items.
        assert!(menu.render_in(80, 100, None, None).len() >= 15);
    }

    #[test]
    fn hidden_identifier_matches_fit_the_menu_height_and_page_by_visible_items() {
        let items = (0..12).map(|i| {
            SelectItem::new(format!("Тема {i}"), i).with_search_text(format!("palette_{i}"))
        }).collect();
        let mut menu = SelectMenu::new("Color theme", items);
        "palette".chars().for_each(|c| menu.push_filter_char(c));
        let rows = menu.render_in(60, 8, None, None);
        assert!(rows.len() <= 8, "hidden match rows count towards the limit: {}", rows.len());
        assert_eq!(menu.page(), 2);
        menu.page_down();
        assert_eq!(menu.selected_value(), Some(&2));
        assert!(menu.render_in(60, 8, None, None).len() <= 8);
    }

    #[test]
    fn typing_finds_an_item_by_its_hidden_text_and_shows_where() {
        let items = vec![
            SelectItem::with_description("fix the build", "2 min ago", 1).with_search_text("fix the build\nThe linker needed libssl."),
            SelectItem::with_description("write docs", "1 h ago", 2).with_search_text("write docs\nDone."),
        ];
        let mut menu = SelectMenu::new("Resume a Session", items);
        for c in "LIBSSL".chars() {
            menu.push_filter_char(c);
        }
        assert_eq!(menu.filtered_indices(), [0]);
        let screen: Vec<String> = menu.render(80).into_iter().map(|(_, l)| crate::strip_ansi(&l)).collect();
        assert!(screen.iter().any(|l| l.contains("linker needed libssl")), "{screen:#?}");
    }

    #[test]
    fn typed_text_that_matches_nothing_is_a_choice_only_where_the_menu_takes_it() {
        let items = vec![SelectItem::new("model-a", 1), SelectItem::new("model-b", 2)];
        let mut open = SelectMenu::new("Select model", items.clone()).with_custom_entry();
        let mut closed = SelectMenu::new("Select model", items);
        for menu in [&mut open, &mut closed] {
            "vendor/new-model".chars().for_each(|c| menu.push_filter_char(c));
        }
        assert_eq!(open.custom_choice(), Some("vendor/new-model"));
        assert_eq!(closed.custom_choice(), None);
        // A filter that still matches something is a filter.
        let mut narrowing = SelectMenu::new("Select model", vec![SelectItem::new("model-a", 1)]).with_custom_entry();
        "model".chars().for_each(|c| narrowing.push_filter_char(c));
        assert_eq!(narrowing.custom_choice(), None);
        let screen: Vec<String> = open.render(80).into_iter().map(|(_, l)| crate::strip_ansi(&l)).collect();
        assert!(screen.iter().any(|l| l.contains("Enter uses \"vendor/new-model\"")), "{screen:#?}");
    }

    #[test]
    fn confirm_select_navigation() {
        let mut cs = ConfirmSelect::new();
        assert_eq!(cs.choice(), ConfirmChoice::Allow);

        // Every button can be reached, Always included.
        cs.right();
        assert_eq!(cs.choice(), ConfirmChoice::Always);
        assert_eq!(cs.decision(), Decision::Allow);
        cs.right();
        assert_eq!(cs.decision(), Decision::Deny);
        cs.right();
        assert_eq!(cs.decision(), Decision::Deny);

        cs.left();
        assert_eq!(cs.choice(), ConfirmChoice::Always);
        cs.left();
        assert_eq!(cs.choice(), ConfirmChoice::Allow);

        cs.toggle();
        cs.toggle();
        assert_eq!(cs.choice(), ConfirmChoice::Deny);
        cs.toggle();
        assert_eq!(cs.choice(), ConfirmChoice::Allow);
    }

    #[test]
    fn select_menu_navigation_and_render() {
        let items = vec![
            SelectItem::with_description("Model A", "Small local model", "a"),
            SelectItem::with_description("Model B", "Large reasoning model", "b"),
            SelectItem::new("Model C", "c"),
        ];
        let mut menu = SelectMenu::new("Select Model", items);
        assert_eq!(menu.selected_value(), Some(&"a"));

        menu.down();
        assert_eq!(menu.selected_value(), Some(&"b"));

        menu.down();
        assert_eq!(menu.selected_value(), Some(&"c"));

        menu.down(); // wraps around to 0
        assert_eq!(menu.selected_value(), Some(&"a"));

        menu.up(); // wraps around to last
        assert_eq!(menu.selected_value(), Some(&"c"));

        menu.select_by_value(&"b");
        assert_eq!(menu.selected_value(), Some(&"b"));

        let lines = menu.render(80);
        assert!(lines.iter().any(|(_, t)| t.contains("Select Model")));
        assert!(lines.iter().any(|(_, t)| t.contains("Model A")));
        assert!(lines.iter().any(|(_, t)| t.contains("Model B")));
        assert!(lines.iter().any(|(_, t)| t.contains("↑/↓")));
    }

    #[test]
    fn test_select_menu_scrolling_and_search() {
        let items: Vec<_> = (0..50)
            .map(|i| SelectItem::new(format!("model-{i:02}"), format!("m{i}")))
            .collect();
        let mut menu = SelectMenu::new("Models", items);
        assert_eq!(menu.page_size, 10);

        let lines = menu.render(80);
        assert!(lines.iter().any(|(_, t)| t.contains("↓ 40 more below")));
        let hint = crate::strip_ansi(&lines.last().unwrap().1);
        assert!(hint.contains("PgUp/PgDn page") && hint.trim_end().ends_with("Esc cancel"), "{hint:?}");
        menu.selected = 49;
        assert!(menu.render(80).iter().any(|(_, t)| t.contains("↑ 40 more above")));
        menu.selected = 0;

        menu.push_filter_char('4');
        let filtered = menu.filtered_indices();
        assert!(filtered.len() >= 5);
        menu.pop_filter_char();
        menu.selected = 0;
        menu.page_down();
        assert_eq!(menu.selected, 10);
        menu.page_up();
        assert_eq!(menu.selected, 0);
    }

    #[test]
    fn select_menu_noun_formatting() {
        let effort_menu = SelectMenu::new(
            "Select Thinking Effort",
            vec![
                SelectItem::new("auto", "auto"),
                SelectItem::new("low", "low"),
            ],
        );
        let effort_lines = effort_menu.render(80);
        assert!(effort_lines.iter().any(|(_, t)| t.contains("(2 options)")));
    }

    #[test]
    fn a_click_selects_the_row_under_the_pointer_and_the_row_is_where_it_was_drawn() {
        let menu: SelectMenu<usize> = SelectMenu::new(
            "Pick",
            ["first", "second", "third"].iter().enumerate().map(|(i, s)| SelectItem::new((*s).to_string(), i)).collect(),
        );
        // The rows the menu paints: item `i` sits on card row 1 + i here (a
        // title, then one line per item -- no descriptions, no filter).
        let lines = menu.render(80);
        assert_eq!(lines.len(), 7, "title, three items, description row, border, hints: {lines:?}");

        let mut menu = menu;
        // The second row of the card is the second item's line.
        assert_eq!(menu.click(2), MenuClick::Select, "a click on a drawn row lands");
        assert_eq!(menu.items[menu.selected].label, "second");
        // The title row belongs to the card, not to an item.
        assert_eq!(menu.click(0), MenuClick::None);
        // Below the items (border, hints) nothing answers either.
        assert_eq!(menu.click(lines.len() + 3), MenuClick::None);

        // A click on the selected row still reports a hit: confirming is the
        // caller's half of the same gesture.
        assert_eq!(menu.click(2), MenuClick::Select);
        assert_eq!(menu.items[menu.selected].label, "second");
    }

    #[test]
    fn the_wheel_stops_at_the_ends_of_a_menu_instead_of_wrapping() {
        let mut menu: SelectMenu<usize> = SelectMenu::new(
            "Pick",
            ["first", "second", "third"].iter().enumerate().map(|(i, s)| SelectItem::new((*s).to_string(), i)).collect(),
        );
        assert_eq!(menu.items[menu.selected].label, "first");
        assert!(!menu.wheel(-1), "spun up at the top: nothing moved");
        assert!(menu.wheel(1));
        assert_eq!(menu.items[menu.selected].label, "second");
        for _ in 0..10 {
            menu.wheel(1);
        }
        assert_eq!(menu.items[menu.selected].label, "third", "the end holds, however far the hand spins");
        assert!(menu.wheel(-1));
        assert_eq!(menu.items[menu.selected].label, "second");
    }

    #[test]
    fn a_hovered_item_points_at_itself_and_a_pressed_one_glows() {
        let menu: SelectMenu<usize> = SelectMenu::new(
            "Pick",
            ["first", "second", "third"].iter().enumerate().map(|(i, s)| SelectItem::new((*s).to_string(), i)).collect(),
        );
        let plain = menu.render(80);
        // The second item sits on card row 2 (title above it).
        let hovered = menu.render_in(80, 100, Some(2), None);
        let pressed = menu.render_in(80, 100, Some(2), Some(2));
        let strip = |rows: &Vec<RenderLine>| rows.iter().map(|(_, t)| crate::strip_ansi(t)).collect::<Vec<_>>();
        let (plain, _hovered, pressed) = (strip(&plain), strip(&hovered), strip(&pressed));
        assert!(!plain[2].contains("232;227;218"), "nothing brightens an unhovered row: {}", plain[2]);
        assert!(menu.render_in(80, 100, Some(2), None)[2].1.contains("232;227;218"), "the hover brightens its row");
        assert!(pressed[2].contains("› second"), "the press keeps the selection's pointer: {}", pressed[2]);
        // The pressed row is the amber the other screens' presses wear.
        assert!(menu.render_in(80, 100, Some(2), Some(2))[2].1.contains("225;175;95"));
        // The selected row never loses its own pointer to a hover.
        let hovered_selected = menu.render_in(80, 100, Some(1), None);
        assert!(strip(&vec![hovered_selected[1].clone()])[0].contains("› first"));
    }

    #[test]
    fn a_click_on_a_more_row_pages_the_menu() {
        let items: Vec<SelectItem<usize>> = (0..30).map(|i| SelectItem::new(format!("item {i}"), i)).collect();
        let mut menu = SelectMenu::<usize>::new("Pick", items);
        let _ = menu.render(80);
        // The ▼ more row: below it the list continues. Its card row is 1 (no
        // more-above row while the top is shown) + the page of items.
        let page = menu.page();
        // Title, the page of items, the reserved description row, then the more row.
        let more_row = 2 + page;
        let plain = menu.render_in(80, 100, None, None);
        let hovered = menu.render_in(80, 100, Some(more_row), None);
        let pressed = menu.render_in(80, 100, Some(more_row), Some(more_row));
        assert_ne!(plain[more_row].1, hovered[more_row].1);
        assert_ne!(hovered[more_row].1, pressed[more_row].1);
        assert_eq!(crate::strip_ansi(&plain[more_row].1), crate::strip_ansi(&pressed[more_row].1));
        assert_eq!(menu.click(more_row), MenuClick::Page, "paging must not be mistaken for confirmation");
        assert_eq!(menu.items[menu.selected].label, format!("item {}", page.min(29)));
    }
}
