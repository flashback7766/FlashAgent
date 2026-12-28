//! Windows consoles draw with Consolas or Cascadia Mono and, outside Windows
//! Terminal, fall back to no other font: a symbol missing from them shows as a
//! box. Every symbol the UI draws must be in both.

use std::path::Path;

#[path = "support/ui_source.rs"]
mod ui_source;

/// Checked against the character maps of consola.ttf and CascadiaMono.ttf.
const IN_BOTH_FONTS: &str = "«»¶·×—•…›←↑→↓∙√─│┌┐└┘├┤┬┴┼╭╮╯╰▀▄█▌■□▪▲▸►▼▾◊○●◦♦";

/// `\u{2423}` in a string is drawn as the character it names.
fn unescape(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        if let Some(escaped) = after.strip_prefix('\\') {
            // `\\u{…}` is a backslash followed by text.
            out.push_str("\\\\");
            rest = escaped;
            continue;
        }
        let decoded = after
            .strip_prefix("u{")
            .and_then(|hex| hex.split_once('}'))
            .and_then(|(hex, tail)| Some((char::from_u32(u32::from_str_radix(hex, 16).ok()?)?, tail)));
        match decoded {
            Some((c, tail)) => {
                out.push(c);
                rest = tail;
            }
            None => {
                out.push('\\');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn drawn_symbols(path: &Path, found: &mut Vec<(char, String)>) {
    let text = std::fs::read_to_string(path).unwrap();
    // Tests may use anything; they are not drawn.
    let code = ui_source::without_tests(&text);
    for (i, line) in code.lines().enumerate() {
        if line.trim_start().starts_with("//") {
            continue;
        }
        let line = unescape(line.split(" // ").next().unwrap_or_default());
        for c in line.chars().filter(|c| !c.is_ascii() && !c.is_alphabetic()) {
            if !IN_BOTH_FONTS.contains(c) {
                found.push((c, format!("{}:{}", path.display(), i + 1)));
            }
        }
    }
}

#[test]
fn escapes_are_read_as_the_characters_they_name() {
    assert_eq!(unescape(r#"format!(" \u{2423}x{n} ")"#), r#"format!(" ␣x{n} ")"#);
    assert_eq!(unescape(r#"'\u{fffd}' \n \x1b"#), r#"'�' \n \x1b"#);
    assert_eq!(unescape(r#""\\u{2423}""#), r#""\\u{2423}""#);
}

#[test]
fn every_symbol_the_ui_draws_is_in_the_windows_console_fonts() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut found = Vec::new();
    for path in ui_source::sources() {
        // The translation collector is itself a test-only module.
        if path != root.join("src/untranslated.rs") {
            drawn_symbols(&path, &mut found);
        }
    }
    drawn_symbols(&root.join("../core/src/context_usage.rs"), &mut found);
    // Tool glyphs live in the tools crate and are drawn into the same transcript.
    // They went unchecked here, which is how a plan step could be marked with a
    // character that renders as a box on half the terminals the app supports.
    drawn_symbols(&root.join("../tools/src/plan_tool.rs"), &mut found);
    assert!(found.is_empty(), "shown as a box in Consolas or Cascadia Mono: {found:?}");
}

#[test]
fn guards_reach_live_text_after_test_modules_and_report_the_original_line() {
    let code = r###"#[cfg(test)]
mod earlier;
fn visible() { say("alive"); }
// #[cfg(test)] is only an example.
#[cfg(test)]
mod private { const TEXT: &str = r#"test" } quote"#; }
fn later() { say("last"); }"###;
    let filtered = ui_source::without_tests(code);
    assert!(filtered.contains("alive"));
    assert!(!filtered.contains("earlier") && !filtered.contains("private"));
    assert!(filtered.lines().nth(6).unwrap().contains("last"));
}
