//! Shared source traversal for the translation and terminal font checks.
use std::path::{Path, PathBuf};

/// The sources of the interface, and the table of translations.
pub fn sources() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut dirs = vec![dir];
    let mut files = Vec::new();
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).expect("read TUI sources") {
            let entry = entry.expect("read source entry");
            let kind = entry.file_type().expect("source file type");
            let path = entry.path();
            if kind.is_dir() {
                dirs.push(path);
            } else if kind.is_file() && path.extension().is_some_and(|e| e == "rs") {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

/// The source without its test modules: a phrase in a test never reaches the
/// screen.
///
/// The whole module is taken out, not everything after the first
/// `#[cfg(test)]`: a file may hold a test module in the middle and the
/// interface after it, and that part used to go unread.
pub fn without_tests(text: &str) -> String {
    const MARK: &str = "#[cfg(test)]";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(MARK) {
        let before = &rest[..at];
        out.push_str(before);
        let after = &rest[at + MARK.len()..];
        // An example in a comment or a literal is not an attribute.
        if !before.rsplit('\n').next().unwrap_or_default().trim().is_empty() {
            out.push_str(MARK);
            rest = after;
            continue;
        }
        let Some(open) = after.find(['{', ';']) else {
            out.push_str(&rest[at..]);
            return out;
        };
        // An out-of-line module ends at the semicolon. Taking the next
        // brace instead silently swallowed the first real item after it.
        let end = if after.as_bytes()[open] == b';' {
            open + 1
        } else if let Some(len) = block_len(&after[open..]) {
            open + len
        } else {
            // Unrecognised syntax should expose more code to the guards.
            out.push_str(&rest[at..]);
            return out;
        };
        // Preserve line numbers for a useful test failure.
        out.extend(after[..end].chars().filter(|c| *c == '\n'));
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

/// The end of the character literal or of the lifetime that starts at the
/// quote.
///
/// A lifetime (`'a`, `'static`) is not a character: treating it as one
/// swallows everything up to the next quote, and the phrases in between go
/// unread.
pub fn char_end(text: &str, quote_at: usize) -> usize {
    let bytes = text.as_bytes();
    if let Some(next) = bytes.get(quote_at + 1) {
        if next.is_ascii_alphabetic() || *next == b'_' {
            let mut j = quote_at + 1;
            while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                j += 1;
            }
            if bytes.get(j) != Some(&b'\'') {
                return quote_at + 1;
            }
        }
    }
    let mut j = quote_at + 1;
    while j < bytes.len() {
        match bytes[j] {
            b'\\' => j += 2,
            b'\'' => return j + 1,
            _ => j += 1,
        }
    }
    bytes.len()
}

/// The length of the block that opens at the start of the text.
///
/// The braces are counted; the ones inside a string, a character or a comment
/// are not. The answer is where the block ends, so the code after it can be
/// read again.
fn block_len(text: &str) -> Option<usize> {
    bracket_len(text, 0, b'{', b'}')
}

/// The length of the bracketed run that opens at `open`: the place where the
/// bracket that closes it stands.
///
/// The same counting as the block above, with the brackets of the call: the
/// ones inside a string, a character or a comment are not counted, so a
/// bracket in a phrase does not end the call early.
pub fn bracket_len(text: &str, open: usize, open_ch: u8, close_ch: u8) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        match bytes[i] {
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(bytes.len());
            }
            b'\'' => {
                i = char_end(text, i);
            }
            b'"' => {
                i = string_end(text, i);
            }
            _ if bytes[i] == open_ch => {
                depth += 1;
                i += 1;
            }
            _ if bytes[i] == close_ch => {
                depth -= 1;
                i += 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => i += 1,
        }
    }
    None
}

/// Prefix, unescaped contents and end offset. The hashes of a raw
/// string come before its opening quote and after its closing quote.
pub fn raw_literal(text: &str, quote_at: usize) -> Option<(usize, &str, usize)> {
    let before = &text[..quote_at];
    let prefix = before.trim_end_matches('#');
    let code = prefix.strip_suffix("br").or_else(|| prefix.strip_suffix("cr")).or_else(|| prefix.strip_suffix('r'))?;
    if code.chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    let hashes = &before[prefix.len()..];
    let closing = format!("\"{hashes}");
    let tail = &text[quote_at + 1..];
    let Some(pos) = tail.find(&closing) else { return Some((code.len(), tail, text.len())) };
    Some((code.len(), &tail[..pos], quote_at + 1 + pos + closing.len()))
}

/// The end of the string literal that starts at the opening quote.
pub fn string_end(text: &str, quote_at: usize) -> usize {
    let bytes = text.as_bytes();
    if let Some((_, _, end)) = raw_literal(text, quote_at) {
        return end;
    }
    let mut j = quote_at + 1;
    while j < bytes.len() {
        match bytes[j] {
            b'\\' => j += 2,
            b'"' => return j + 1,
            _ => j += 1,
        }
    }
    bytes.len()
}
