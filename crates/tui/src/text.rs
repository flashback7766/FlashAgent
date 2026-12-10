use super::*;

/// So a wrap can reopen the colour on the next line and close it at the end.
fn track_style(word: &str, active_style: &mut Option<String>) {
    let b = word.as_bytes();
    let mut j = 0;
    while j < b.len() {
        if b[j] == 0x1b && j + 1 < b.len() && b[j + 1] == b'[' {
            let start = j;
            j += 2;
            while j < b.len() && !('@'..='~').contains(&(b[j] as char)) {
                j += 1;
            }
            if j < b.len() {
                let seq = &word[start..=j];
                if seq == "\x1b[0m" || seq == "\x1b[m" {
                    *active_style = None;
                } else {
                    *active_style = Some(seq.to_string());
                }
                j += 1;
            }
        } else {
            j += 1;
        }
    }
}

/// Text and escape sequences in order, `(true, seq)` for an escape. A CSI
/// sequence ends at its final byte, searched for after `ESC [`: `[` is itself
/// in the final-byte range, and stopping there printed `38;2;232;227;218m`.
pub(crate) fn ansi_pieces(text: &str) -> Vec<(bool, &str)> {
    let mut out = Vec::new();
    let mut plain_from = 0;
    let mut i = 0;
    let bytes = text.as_bytes();
    while i < bytes.len() {
        if bytes[i] != 0x1b {
            i += 1;
            continue;
        }
        if plain_from < i {
            out.push((false, &text[plain_from..i]));
        }
        let end = if bytes.get(i + 1) == Some(&b'[') {
            bytes[i + 2..].iter().position(|b| (0x40..=0x7e).contains(b)).map_or(bytes.len(), |p| i + 2 + p + 1)
        } else if bytes.get(i + 1) == Some(&b']') {
            // An OSC string runs to BEL or ESC \, whichever comes first.
            let body = &bytes[i + 2..];
            let bel = body.iter().position(|b| *b == 0x07).map(|p| i + 2 + p + 1);
            let st = body.windows(2).position(|w| w == b"\x1b\\").map(|p| i + 2 + p + 2);
            match (bel, st) {
                (Some(bel), Some(st)) => bel.min(st),
                (Some(end), None) | (None, Some(end)) => end,
                (None, None) => bytes.len(),
            }
        } else {
            (i + 2).min(bytes.len())
        };
        // Never inside a character: an escape's bytes are ASCII up to its end.
        let end = (end..=bytes.len()).find(|&e| text.is_char_boundary(e)).unwrap_or(bytes.len());
        out.push((true, &text[i..end]));
        i = end;
        plain_from = end;
    }
    if plain_from < bytes.len() {
        out.push((false, &text[plain_from..]));
    }
    out
}

fn cells(grapheme: &str) -> usize {
    unicode_width::UnicodeWidthStr::width(grapheme)
}

/// Measured in cells, grapheme by grapheme: a double-width character or an
/// emoji joined into one symbol is never split, and escape codes travel with
/// their piece without counting towards its width.
fn break_wide_word(word: &str, width: usize) -> Vec<String> {
    use unicode_segmentation::UnicodeSegmentation;
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut cur_vis = 0usize;
    for (escape, piece) in ansi_pieces(word) {
        if escape {
            cur.push_str(piece);
            continue;
        }
        for g in piece.graphemes(true) {
            let w = cells(g);
            if cur_vis > 0 && cur_vis + w > width {
                out.push(std::mem::take(&mut cur));
                cur_vis = 0;
            }
            cur.push_str(g);
            cur_vis += w;
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Text from a tool or the model, as a screen row can hold it: a tab becomes
/// spaces to the next stop of four, colour codes stay, and any other escape
/// or control character is dropped. Printed as they are, `ESC[2J` wiped the
/// screen, a cursor move drew over other rows and a tab jumped over cells
/// nothing painted, leaving old text showing through.
pub fn terminal_safe(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut col = 0usize;
    for (escape, piece) in ansi_pieces(text) {
        if escape {
            // Colour and weight only: `ESC[>4;2m` also ends in `m` and changes
            // how the terminal reports keys.
            let sgr = piece.strip_prefix("\x1b[").and_then(|p| p.strip_suffix('m'));
            if let Some(params) = sgr.filter(|params| params.chars().all(|c| c.is_ascii_digit() || c == ';' || c == ':')) {
                let codes: Vec<&str> = params.split(';').collect();
                let mut i = 0;
                let mut safe = true;
                while i < codes.len() {
                    let code = codes[i].split(':').next().unwrap_or("").parse::<u16>().unwrap_or(0);
                    if matches!(code, 5 | 6 | 8) { safe = false; break; }
                    // Extended colour values are channels, not SGR attributes.
                    if matches!(code, 38 | 48 | 58) && !codes[i].contains(':') {
                        i += match codes.get(i + 1).copied() { Some("2") => 4, Some("5") => 2, _ => 0 };
                    }
                    i += 1;
                }
                if safe { out.push_str(piece); }
            }
            continue;
        }
        for c in piece.chars() {
            match c {
                '\t' => {
                    let n = 4 - col % 4;
                    out.extend(std::iter::repeat_n(' ', n));
                    col += n;
                }
                '\n' | '\r' => {
                    out.push(' ');
                    col += 1;
                }
                c if c.is_control() => {}
                c => {
                    out.push(c);
                    col += c.width().unwrap_or(0);
                }
            }
        }
    }
    out
}

/// The leading spaces of a styled line, and the rest with every escape found
/// among those spaces moved in front of it.
fn split_indent(line: &str) -> (String, String) {
    let mut lead = String::new();
    let mut escapes = String::new();
    let mut rest_at = line.len();
    for (escape, piece) in ansi_pieces(line) {
        if escape {
            escapes.push_str(piece);
            continue;
        }
        let spaces = piece.len() - piece.trim_start_matches(' ').len();
        lead.push_str(&piece[..spaces]);
        if spaces < piece.len() {
            rest_at = piece.as_ptr() as usize - line.as_ptr() as usize + spaces;
            break;
        }
    }
    (lead, format!("{escapes}{}", &line[rest_at.min(line.len())..]))
}

/// Active ANSI styles carry across wraps; each line ends with a reset.
pub fn wrap_styled(text: &str, width: usize) -> Vec<String> {
    // One column is a real window on a phone-sized terminal: widening the ask
    // to ten made every row wider than the screen and the end was clipped off.
    let width = width.max(1);
    let mut out = Vec::new();

    for line in text.lines() {
        if line.is_empty() {
            out.push(String::new());
            continue;
        }
        if visible_width(line) <= width {
            out.push(line.to_string());
            continue;
        }

        // An indented line wraps under its own indent, not at the left edge. The
        // indent is counted past any colour codes in front of it: highlighted code
        // opens with one, and its wrapped lines lost their indentation.
        let (lead, body) = split_indent(line);
        let indent = visible_width(&lead);
        if indent > 0 && indent + 10 <= width {
            let pad = " ".repeat(indent);
            out.extend(wrap_styled(&body, width - indent).into_iter().map(|row| format!("{pad}{row}")));
            continue;
        }

        let mut cur = String::new();
        let mut cur_vis = 0;
        let mut active_style: Option<String> = None;

        for word in line.split(' ') {
            let w_vis = visible_width(word);
            // A word wider than the line (a URL, a path, Chinese text) would otherwise
            // be wrapped by the terminal, which this renderer cannot see, and it would
            // then erase the wrong rows.
            if w_vis > width {
                if cur_vis > 0 {
                    if active_style.is_some() {
                        cur.push_str("\x1b[0m");
                    }
                    out.push(std::mem::take(&mut cur));
                    if let Some(ref style) = active_style {
                        cur.push_str(style);
                    }
                }
                let mut pieces = break_wide_word(word, width);
                let last = pieces.pop().unwrap_or_default();
                // Piece by piece: a colour opened inside the word must close at
                // the end of its row and open again on the next.
                for piece in pieces {
                    cur.push_str(&piece);
                    track_style(&piece, &mut active_style);
                    if active_style.is_some() {
                        cur.push_str("\x1b[0m");
                    }
                    out.push(std::mem::take(&mut cur));
                    if let Some(ref style) = active_style {
                        cur.push_str(style);
                    }
                }
                cur_vis = visible_width(&last);
                cur.push_str(&last);
                track_style(&last, &mut active_style);
                continue;
            }
            // By visible width: counting the carried-over escape as text put a space
            // before the first word of every wrapped styled line.
            let need_space = cur_vis > 0;
            let space_vis = if need_space { 1 } else { 0 };

            if cur_vis > 0 && cur_vis + space_vis + w_vis > width {
                if active_style.is_some() {
                    cur.push_str("\x1b[0m");
                }
                out.push(std::mem::take(&mut cur));
                cur_vis = 0;
                if let Some(ref style) = active_style {
                    cur.push_str(style);
                }
            }

            if cur_vis > 0 {
                cur.push(' ');
                cur_vis += 1;
            }
            cur.push_str(word);
            cur_vis += w_vis;

            track_style(word, &mut active_style);
        }

        if !cur.is_empty() {
            if active_style.is_some() {
                cur.push_str("\x1b[0m");
            }
            out.push(cur);
        }
    }

    out
}

pub(crate) fn wrap(text: &str, width: usize) -> Vec<String> {
    wrap_styled(text, width)
}

/// Every word of `query` is somewhere in `text`, in any order and case:
/// "claude son" finds anthropic/claude-sonnet-5. As one string it found
/// nothing among 458 models.
pub fn matches_words(text: &str, query: &str) -> bool {
    let text = text.to_lowercase();
    query.split_whitespace().all(|word| text.contains(&word.to_lowercase()))
}

/// Models return absolute paths; the part up to the project is noise.
pub fn relative_to_cwd(text: &str) -> String {
    match std::env::current_dir() {
        Ok(cwd) => {
            let cwd = cwd.to_string_lossy().to_string();
            if cwd.is_empty() || !text.contains(&cwd) {
                return text.to_string();
            }
            text.replace(&format!("{cwd}/"), "").replace(&cwd, ".")
        }
        Err(_) => text.to_string(),
    }
}

pub fn format_cmd(cmd: &str) -> String {
    let clean = cmd.trim();
    let first_line = relative_to_cwd(clean.lines().next().unwrap_or(clean).trim());
    let first_line = first_line.as_str();
    let max_len = 70;
    // By cells: a command in a wide script takes two columns a character,
    // and a count of characters let it run past the row it is printed on.
    if visible_width(first_line) > max_len {
        let truncated = clip_ansi(first_line, max_len - 1);
        format!("{truncated}\u{2026}")
    } else {
        first_line.to_string()
    }
}

/// Styled spans end with a full reset that would blank the outer line colour
/// for the rest of the line (seen after `**bold**` in reasoning).
pub fn restore_line_color(text: &str, prefix: &str) -> String {
    text.replace("\x1b[0m", &format!("\x1b[0m{prefix}"))
        .replace("\x1b[39m", &format!("\x1b[39m{prefix}"))
}

/// Escapes are kept whole: cutting inside one prints its tail (`[39m`) and
/// leaks style across lines.
pub fn clip_ansi(text: &str, width: usize) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    let mut out = String::with_capacity(text.len());
    let mut used = 0;
    // Once something does not fit, nothing after it is text: a narrower
    // character later would make the result something other than a prefix.
    let mut full = false;
    for (escape, piece) in ansi_pieces(text) {
        if escape {
            out.push_str(piece);
            continue;
        }
        for g in piece.graphemes(true) {
            let w = cells(g);
            if full || used + w > width {
                full = true;
                continue;
            }
            used += w;
            out.push_str(g);
        }
    }
    out
}

/// Wraps the visible cells in `from..to` with `on`…`off`, leaving escapes and
/// every other cell as they are: a highlight laid over a line that already
/// carries styles of its own. Reverse video (`\x1b[7m`) reads as a selection
/// over any colour the line was drawn in.
pub fn style_span(line: &str, from: usize, to: usize, on: &str, off: &str) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    let to = to.max(from);
    let mut out = String::with_capacity(line.len());
    let mut used = 0usize;
    for (escape, piece) in ansi_pieces(line) {
        if escape {
            out.push_str(piece);
            continue;
        }
        for g in piece.graphemes(true) {
            let start = used;
            used += cells(g);
            if used > from && start < to {
                out.push_str(on);
                out.push_str(g);
                out.push_str(off);
            } else {
                out.push_str(g);
            }
        }
    }
    out
}

/// Rows of at most `width` cells, split anywhere: for a column narrower than
/// `wrap_styled` will work with. Escapes travel with their piece.
pub(crate) fn split_cells_styled(text: &str, width: usize) -> Vec<String> {
    use unicode_segmentation::UnicodeSegmentation;
    let width = width.max(1);
    let mut out = Vec::new();
    let mut row = String::new();
    let mut used = 0usize;
    for (escape, piece) in ansi_pieces(text) {
        if escape {
            row.push_str(piece);
            continue;
        }
        for g in piece.graphemes(true) {
            let w = cells(g);
            if used > 0 && used + w > width {
                out.push(std::mem::take(&mut row));
                used = 0;
            }
            row.push_str(g);
            used += w;
        }
    }
    if !row.is_empty() {
        out.push(row);
    }
    out
}

/// Grapheme by grapheme, as the composer measures, so a joined emoji takes
/// the same cells in both.
pub fn visible_width(text: &str) -> usize {
    use unicode_segmentation::UnicodeSegmentation;
    // Most rows: plain ASCII, one cell a byte.
    if text.is_ascii() && !text.contains('\x1b') {
        return text.bytes().filter(|b| !b.is_ascii_control()).count();
    }
    ansi_pieces(text).into_iter().filter(|(escape, _)| !escape).flat_map(|(_, piece)| piece.graphemes(true)).map(cells).sum()
}

/// With a leading ellipsis when the start had to go. The composer shows the
/// end, where the user is typing. Cut by grapheme cluster: a joined emoji or a
/// letter and its combining mark is one symbol, and half of one is not text.
pub fn tail_window(text: &str, width: usize) -> (String, usize) {
    use unicode_segmentation::UnicodeSegmentation;
    let total = visible_width(text);
    if total <= width {
        return (text.to_string(), total);
    }
    let room = width.saturating_sub(1);
    let mut kept = Vec::new();
    let mut used = 0usize;
    for g in text.graphemes(true).rev() {
        let w = cells(g);
        if used + w > room {
            break;
        }
        used += w;
        kept.push(g);
    }
    let mut out = String::from("\u{2026}");
    for g in kept.into_iter().rev() {
        out.push_str(g);
    }
    (out, used + 1)
}

/// Every escape goes, its payload too: a CSI sequence ends at its final byte,
/// an OSC string at BEL or ST.
pub fn strip_ansi(text: &str) -> String {
    ansi_pieces(text).into_iter().filter(|(escape, _)| !escape).map(|(_, piece)| piece).collect()
}

pub fn pad_box_row(content: &str, width: usize) -> String {
    let inner_w = width.saturating_sub(2);
    let border_color = "\x1b[38;2;95;90;85m";
    let reset = "\x1b[0m";
    let vis = visible_width(content);
    let clipped = if vis > inner_w {
        clip_ansi(content, inner_w)
    } else {
        content.to_string()
    };
    let clipped_vis = visible_width(&clipped);
    let pad = inner_w.saturating_sub(clipped_vis);
    format!("{border_color}│{reset}{clipped}{}{border_color}│{reset}", " ".repeat(pad))
}

/// E.g. "qwen3.6-35b-a3b-uncensored-heretic-native-mtp-preserved-i1" -> "qwen3.6-35b...preserved-i1".
///
/// Measured in cells and cut by grapheme cluster: a name in a wide script
/// takes two columns a character, and half an emoji is not text.
pub fn truncate_middle(s: &str, max_len: usize) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    if visible_width(s) <= max_len {
        return s.to_string();
    }
    if max_len < 5 {
        // Too narrow for an ellipsis between two halves: the head alone.
        return clip_ansi(s, max_len);
    }
    let keep = max_len - 1; // the ellipsis takes one cell
    let left = keep.div_ceil(2);
    let right = keep / 2;

    let mut prefix = String::new();
    let mut used = 0usize;
    for g in s.graphemes(true) {
        let w = cells(g);
        if used + w > left {
            break;
        }
        used += w;
        prefix.push_str(g);
    }
    let mut suffix = String::new();
    let mut used = 0usize;
    for g in s.graphemes(true).rev() {
        let w = cells(g);
        if used + w > right {
            break;
        }
        used += w;
        suffix.insert_str(0, g);
    }
    format!("{prefix}\u{2026}{suffix}")
}

/// `1 line`, `3 lines`.
///
/// The word is translated: the table holds the three Russian forms for the
/// pair of English words, separated by a bar. A pair the table does not hold
/// stays English, which is what a phrase nobody translated looks like.
pub fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", plural_word(n, one, many))
}

/// The singular of a counted word, in the language of the interface. The
/// table holds the three Russian forms; the first of them is the singular.
pub fn singular(one: &str, many: &str) -> String {
    let key = format!("plural: {one}/{many}");
    let forms: Vec<&str> = crate::i18n::tr(&key).split('|').collect();
    if forms.len() == 3 {
        forms[0].to_string()
    } else {
        one.to_string()
    }
}

/// The word that goes with the count. Russian has three forms where English
/// has two, and which one is right depends on the number.
fn plural_word(n: usize, one: &str, many: &str) -> String {
    let key = format!("plural: {one}/{many}");
    let forms: Vec<&str> = crate::i18n::tr(&key).split('|').collect();
    if forms.len() != 3 {
        return if n == 1 { one.to_string() } else { many.to_string() };
    }
    let n10 = n % 10;
    let n100 = n % 100;
    let form = if n10 == 1 && n100 != 11 {
        0
    } else if (2..=4).contains(&n10) && !(12..=14).contains(&n100) {
        1
    } else {
        2
    };
    forms[form].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_coloured_token_wraps_without_printing_its_escapes() {
        let code = "let v = self.config.backend.settings.values.get(key).unwrap_or_default().to_string();";
        let mut carry = crate::highlight::Carry::default();
        let coloured = crate::highlight::highlight_line("rust", code, &mut carry);
        let rows = wrap_styled(&coloured, 40);
        for row in &rows {
            assert!(visible_width(row) <= 40, "{row:?}");
            assert!(!strip_ansi(row).contains("[0m") && !strip_ansi(row).contains(";2;"), "escape printed as text: {row:?}");
        }
        assert_eq!(rows.iter().map(|r| strip_ansi(r)).collect::<String>().replace(' ', ""), code.replace(' ', ""));
    }

    #[test]
    fn highlighted_code_keeps_its_indent_when_wrapped() {
        let code = "        result = compute_the_value(first_argument, second_argument, third)";
        let mut carry = crate::highlight::Carry::default();
        let coloured = crate::highlight::highlight_line("python", code, &mut carry);
        for row in wrap_styled(&coloured, 60) {
            assert!(strip_ansi(&row).starts_with("        "), "{:?}", strip_ansi(&row));
        }
    }

    #[test]
    fn a_clip_is_a_prefix_of_what_it_clips() {
        assert_eq!(clip_ansi("abcd日本語xyz", 5), "abcd");
        assert_eq!(strip_ansi(&clip_ansi("\x1b[1mab\x1b[0m日x", 3)), "ab");
    }

    #[test]
    fn only_text_and_colour_reach_a_row() {
        assert_eq!(terminal_safe("\tfmt"), "    fmt");
        assert_eq!(terminal_safe("ab\tc"), "ab  c");
        assert_eq!(terminal_safe("\x1b[2J\x1b[Hdone\x1b[31m!\x1b[0m"), "done\x1b[31m!\x1b[0m");
        assert_eq!(terminal_safe("title\x1b]0;evil\x07 ok"), "title ok");
        assert_eq!(terminal_safe("a\nb"), "a b");
        assert_eq!(terminal_safe("\x1b[>4;2mkeys"), "keys");
    }

    #[test]
    fn a_joined_emoji_is_as_wide_as_the_composer_measures_it() {
        let family = "hi \u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467} x";
        assert_eq!(visible_width(family), unicode_width::UnicodeWidthStr::width(family));
    }

    #[test]
    fn an_indented_line_wraps_under_its_indent() {
        let rows = wrap_styled("  \x1b[2mstart the server or point it somewhere else with the url\x1b[0m", 24);
        assert!(rows.len() > 2, "{rows:?}");
        for row in &rows {
            assert!(row.starts_with("  ") && !row.starts_with("   "), "{row:?}");
            assert!(visible_width(row) <= 24, "{row:?}");
        }
    }

    #[test]
    fn tail_window_keeps_the_end_and_counts_wide_characters() {
        assert_eq!(tail_window("short", 10), ("short".to_string(), 5));
        assert_eq!(tail_window("abcdefghij", 5), ("\u{2026}ghij".to_string(), 5));
        // Two cells each: only one fits next to the ellipsis in four cells.
        let (shown, cells) = tail_window("日本語テキスト", 4);
        assert_eq!(shown, "\u{2026}ト");
        assert!(cells <= 4);
    }

    #[test]
    fn a_tail_window_keeps_a_joined_emoji_whole() {
        let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}";
        let (shown, cells) = tail_window(&format!("abc{family}"), 3);
        assert_eq!(shown, format!("\u{2026}{family}"), "the family is one symbol and must not be split");
        assert_eq!(cells, 3);

        // A combining mark belongs to its letter and goes with it.
        let (shown, _) = tail_window("abcе\u{0301}", 2);
        assert_eq!(shown, "\u{2026}е\u{0301}");
    }

    #[test]
    fn an_operating_system_sequence_is_not_shown_as_text() {
        assert_eq!(strip_ansi("a\x1b]0;title\x07b"), "ab", "an OSC payload ends at BEL");
        assert_eq!(strip_ansi("a\x1b]8;;https://example.com\x1b\\link\x1b]8;;\x1b\\b"), "alinkb", "ST ends it too");
        assert_eq!(strip_ansi("x\x1b[31mred\x1b[0my"), "xredy");
    }

    #[test]
    fn a_counted_word_takes_the_form_of_the_number() {
        // English has two forms, Russian three: the table holds all of them.
        assert_eq!(plural(1, "task", "tasks"), "1 task");
        assert_eq!(plural(3, "task", "tasks"), "3 tasks");
        assert_eq!(
            crate::i18n::translate(crate::i18n::Lang::Russian, "plural: task/tasks"),
            "задача|задачи|задач",
            "the table holds the three forms"
        );

        // A pair the table does not hold stays English.
        assert_eq!(plural(2, "wombat", "wombats"), "2 wombats");
    }

    #[test]
    fn a_cut_in_the_middle_is_measured_in_cells_and_keeps_an_emoji_whole() {
        // A wide name takes two columns a character: counted in characters,
        // the row came out twice as wide as the box it is printed in.
        let cut = truncate_middle(&"日".repeat(40), 11);
        assert!(visible_width(&cut) <= 11, "{cut:?}");
        assert!(cut.contains('…'), "{cut:?}");

        // A joined emoji is one symbol, and half of one is not text.
        let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}";
        let cut = truncate_middle(&format!("abc{family}"), 5);
        assert!(cut.ends_with(family), "the family is one symbol and must not be split: {cut:?}");
        assert!(visible_width(&cut) <= 5, "{cut:?}");
    }

    #[test]
    fn a_command_is_cut_by_cells_and_not_by_characters() {
        let cmd = format!("echo {}", "日".repeat(80));
        let shown = format_cmd(&cmd);
        assert!(visible_width(&shown) <= 70, "{} cells: {shown}", visible_width(&shown));
        assert!(shown.ends_with('…'), "{shown}");
    }

    #[test]
    fn a_wrapped_styled_line_does_not_start_its_continuation_with_a_space() {        // The carried-over style made every continuation row start one column right.
        let styled = format!("\x1b[38;2;232;227;218m{}\x1b[0m", "alpha beta gamma delta epsilon zeta eta theta");
        let rows = wrap_styled(&styled, 12);
        assert!(rows.len() > 1, "{rows:?}");
        for row in &rows[1..] {
            assert!(!strip_ansi(row).starts_with(' '), "continuation starts with a space: {:?}", strip_ansi(row));
        }
        let plain: Vec<String> = rows.iter().map(|r| strip_ansi(r)).collect();
        assert_eq!(plain.join(" "), "alpha beta gamma delta epsilon zeta eta theta", "no word lost or doubled");
    }
}

#[cfg(test)]
mod style_span_tests {
    use super::*;

    #[test]
    fn the_highlight_covers_its_cells_and_nothing_else() {
        let out = style_span("hello world", 2, 7, "\x1b[7m", "\x1b[27m");
        assert_eq!(visible_width(&out), 11, "the line keeps its width");
        // The two highlighted cells sit where they were.
        let plain = strip_ansi(&out);
        assert_eq!(plain, "hello world");
        assert_eq!(out.matches("\x1b[7m").count(), 5, "each of the five covered cells");
    }

    #[test]
    fn a_highlight_over_styled_text_keeps_both() {
        let line = "\x1b[38;2;232;227;218mслово и ещё\x1b[0m";
        let out = style_span(line, 0, 5, "\x1b[7m", "\x1b[27m");
        assert_eq!(strip_ansi(&out), "слово и ещё", "the text is untouched");
        assert!(out.contains("\x1b[38;2;232;227;218m"), "the line's own colour survives");
        assert!(out.contains("\x1b[7m"), "the highlight rides on top");
    }

    #[test]
    fn a_span_past_the_line_is_clamped() {
        let out = style_span("hi", 5, 100, "\x1b[7m", "\x1b[27m");
        assert_eq!(strip_ansi(&out), "hi", "nothing to cover past the end");
        let out = style_span("hi", 1, 0, "\x1b[7m", "\x1b[27m");
        assert_eq!(strip_ansi(&out), "hi", "an empty span covers nothing");
    }
}

/// Control characters, ANSI escapes included, are shown, not executed: in
/// caret notation as `cat -v` writes them, so ESC reads `^[`.
pub fn shown_controls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if !c.is_control() || c == '\n' {
            out.push(c);
            continue;
        }
        let code = c as u32;
        if code >= 0x80 {
            out.push_str("M-");
        }
        out.push('^');
        out.push(match code & 0x7f {
            0x7f => '?',
            low => char::from_u32(low + 0x40).unwrap_or('?'),
        });
    }
    out
}

/// A model id the way its maker writes it in prose: `deepseek-v4.1-flash`
/// reads as "DeepSeek V4.1 Flash". A server that names its models itself
/// outranks this — the id is only prettified when nothing better was said.
/// Display only: every API call keeps the raw id.
pub fn prettify_model_id(raw: &str) -> String {
    // Families whose spelling is one word, not a capital + lowercase tail.
    const BRANDS: &[(&str, &str)] = &[("deepseek", "DeepSeek"), ("chatglm", "ChatGLM"), ("opencode", "OpenCode"), ("openai", "OpenAI")];
    const ACRONYMS: &[&str] = &["gpt", "glm", "mtp", "moe", "vl", "it", "ocr", "tts", "vlm", "api"];
    let raw = raw.trim();
    let (base, quant) = match raw.split_once('@') {
        Some((base, quant)) => (base, Some(quant)),
        None => (raw, None),
    };
    let mut out = Vec::new();
    for token in base.split(['-', '_']) {
        if token.is_empty() {
            continue;
        }
        // A version with a leading v keeps its shape and gains a capital:
        // "v4.1" reads as "V4.1".
        let number = token.strip_prefix('v').filter(|rest| rest.chars().all(|c| c.is_ascii_digit() || c == '.'));
        if let Some(number) = number {
            out.push(format!("V{number}"));
            continue;
        }
        if let Some((_, brand)) = BRANDS.iter().find(|(low, _)| token.eq_ignore_ascii_case(low)) {
            out.push((*brand).to_string());
            continue;
        }
        // OpenAI names the o-series by a bare letter and a number ("o3",
        // "4o"): that is a name, not a size, and it stands as written.
        let looks_like_o_series = (token.starts_with(['o', 'O']) && token[1..].chars().all(|c| c.is_ascii_digit()))
            || (token.ends_with(['o', 'O']) && token[..token.len() - 1].chars().all(|c| c.is_ascii_digit()));
        if looks_like_o_series {
            out.push(token.to_string());
            continue;
        }
        // A size ("35b") or a shape ("a3b"): the letters are units, and units
        // are written in capitals.
        let letters_end = token.find(|c: char| !c.is_ascii_digit()).unwrap_or(token.len());
        let (digits, tail) = token.split_at(letters_end);
        if !digits.is_empty() && tail.chars().all(|c| c.is_ascii_alphabetic()) && !tail.is_empty() {
            out.push(format!("{digits}{}", tail.to_uppercase()));
            continue;
        }
        if ACRONYMS.iter().any(|a| token.eq_ignore_ascii_case(a)) {
            out.push(token.to_uppercase());
            continue;
        }
        // A short shape code — "a3b", "e4b" — is shouted whole, like a size.
        if token.len() <= 4 && token.starts_with(|c: char| c.is_ascii_alphabetic()) && token.contains(|c: char| c.is_ascii_digit()) {
            out.push(token.to_uppercase());
            continue;
        }
        // A token that starts with a digit ("4o", "3.6") stands as it is;
        // everything else takes a capital and keeps the rest.
        let mut chars = token.chars();
        match chars.next() {
            Some(first) if first.is_ascii_digit() => out.push(token.to_string()),
            Some(first) => {
                let mut word = first.to_uppercase().collect::<String>();
                word.push_str(chars.as_str());
                out.push(word);
            }
            None => {}
        }
    }
    let mut text = out.join(" ");
    if let Some(quant) = quant {
        // A quantization tag is a code, and codes are shouted: iq3_xxs reads
        // as IQ3_XXS.
        if !text.is_empty() {
            text.push_str(" @ ");
        }
        text.push_str(&quant.to_uppercase());
    }
    text
}

#[cfg(test)]
mod prettify_tests {
    use super::*;

    #[test]
    fn ids_read_as_their_makers_write_them() {
        assert_eq!(prettify_model_id("deepseek-v4.1-flash"), "DeepSeek V4.1 Flash");
        assert_eq!(prettify_model_id("qwen3.6-35b-a3b-mtp@iq3_xxs"), "Qwen3.6 35B A3B MTP @ IQ3_XXS");
        assert_eq!(prettify_model_id("qwen3-coder-30b"), "Qwen3 Coder 30B");
        assert_eq!(prettify_model_id("gpt-4o"), "GPT 4o");
        assert_eq!(prettify_model_id("gemma-4-e4b-it"), "Gemma 4 E4B IT");
        assert_eq!(prettify_model_id("mock-model"), "Mock Model");
        // A name the server wrote itself survives untouched, capital letters
        // and all.
        assert_eq!(prettify_model_id("DeepSeek V4.1 Flash"), "DeepSeek V4.1 Flash");
        assert_eq!(prettify_model_id(""), "");
    }
}
