//! Command-specific search and shortcuts. Model and session pickers keep
//! their own ordering and preserve the current selection while filtering.

use super::{Noun, SelectItem, SelectMenu};
use crate::autocomplete::{builtin_commands, load_skills, needs_argument};
use std::path::Path;

impl SelectMenu<String> {
    pub fn command_palette(cwd: &Path) -> Self {
        let items = builtin_commands().into_iter().chain(load_skills(cwd)).map(|c| {
            let mut value = c.trigger.clone();
            if needs_argument(&value) {
                value.push(' ');
            }
            SelectItem::with_description(c.trigger, c.description, value)
        }).collect();
        let mut menu = Self::new(crate::i18n::tr("Command palette"), items).with_noun(Noun::COMMANDS);
        menu.palette = true;
        menu
    }
}

pub(super) fn shortcut(trigger: &str) -> &'static str {
    match trigger {
        "/context" => "F1",
        "/verbose" => "F2",
        "/model" => "F3",
        "/effort" => "F4",
        "/mode" => "Shift+Tab",
        "/settings" => "Tab",
        "/regenerate" => "Ctrl+R",
        "/editor" => "Ctrl+X Ctrl+E",
        "/exit" => "Ctrl+D",
        _ => "",
    }
}

pub(super) fn ranked<T>(items: &[SelectItem<T>], filter: &str) -> Vec<usize> {
    let query = filter.trim().to_lowercase();
    let name = query.strip_prefix('/').unwrap_or(&query);
    // Keep the advertised order within a rank. For example, "mode" should
    // select /mode even though /model and several descriptions match too.
    let mut groups = [const { Vec::new() }; 5];
    for (idx, item) in items.iter().enumerate() {
        let trigger = item.label.trim_start_matches('/').to_lowercase();
        let key = shortcut(&item.label);
        let rank = if name.is_empty() || trigger == name {
            0
        } else if key.eq_ignore_ascii_case(&query) {
            1
        } else if trigger.starts_with(name) {
            2
        } else if trigger.contains(name) {
            3
        } else if crate::matches_words(&format!("{} {key} {}", item.label, item.description.as_deref().unwrap_or("")), &query) {
            4
        } else {
            continue;
        };
        groups[rank].push(idx);
    }
    groups.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{strip_ansi, visible_width};
    use crate::select::MenuClick;

    #[test]
    fn names_then_prefixes_then_descriptions_and_explicit_navigation() {
        let mut menu = SelectMenu::command_palette(tempfile::tempdir().unwrap().path());
        menu.push_filter("MoDe");
        assert_eq!(menu.selected_value().unwrap(), "/mode");
        menu.down();
        assert_eq!(menu.selected_value().unwrap(), "/model");
        menu.push_filter_char('l');
        menu.pop_filter_char();
        assert_eq!(menu.selected_value().unwrap(), "/mode");
        assert_eq!(menu.click(2), MenuClick::Select);
        assert_eq!(menu.selected_value().unwrap(), "/model");
    }

    #[test]
    fn shortcuts_and_localized_descriptions_remain_searchable() {
        let mut menu = SelectMenu::command_palette(tempfile::tempdir().unwrap().path());
        for (query, expected) in [("/MODE", "/mode"), ("tab", "/settings"), ("f3", "/model"), ("ctrl+e", "/editor")] {
            menu.filter.clear();
            menu.push_filter(query);
            assert_eq!(menu.selected_value().unwrap(), expected);
            for cols in [36, 80, 120] {
                let rows = menu.render_in(cols, 14, None, None);
                assert!(rows.iter().all(|(_, line)| visible_width(line) <= cols));
                assert!(strip_ansi(&rows[1].1).contains(shortcut(expected)));
            }
        }
        menu.items[0].description = Some("Поиск по справке".into());
        menu.filter.clear();
        menu.push_filter("СПРАВ поиск");
        assert_eq!(menu.selected_value().unwrap(), "/help");
        menu.push_filter(" zzzzzz");
        assert!(menu.selected_value().is_none());
    }
}
