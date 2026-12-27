//! Filesystem tools over a fixed working directory. Sandboxing is the
//! permission layer's job, not this module's.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::ToolError;

#[derive(Debug, Deserialize)]
#[derive(Default)]
pub struct EditChunk {
    /// The text to replace, exactly as in the file. Not needed when the edit
    /// names lines.
    #[serde(default)]
    pub old_string: String,
    /// The text that replaces it. With a line range it replaces those lines
    /// whole, with the indentation it should have.
    #[serde(default)]
    pub new_string: String,
    /// Every occurrence instead of exactly one.
    #[serde(default)]
    pub replace_all: bool,
    /// `old_string` is a regular expression, and `new_string` may use `$1` and
    /// `${name}` to put the matched parts back.
    #[serde(default)]
    pub regex: bool,
    /// The first line to replace, counted from 1.
    #[serde(default)]
    pub start_line: Option<usize>,
    /// The last line to replace, counted from 1 and included.
    #[serde(default)]
    pub end_line: Option<usize>,
}

fn resolve(cwd: &Path, path: &str) -> PathBuf {
    flashagent_core::resolve_path(cwd, path)
}

/// How an io failure is put to the model.
///
/// A file that is not there is not a dead end, and a model handed "No such file
/// or directory (os error 2)" answers it the way a person does: with a sentence
/// about the file, or by asking which one. A model handed the near miss makes
/// the corrected call without being told to. In `docs/tool-calling.md` this one
/// scenario is what a small local model either recovers from or does not, and it
/// is the reason for this shape rather than the raw error.
fn io_error(action: &str, cwd: &Path, path: &str, e: &std::io::Error) -> ToolError {
    if e.kind() != std::io::ErrorKind::NotFound {
        return ToolError::Other(format!("{action} {path}: {e}"));
    }
    match nearest_sibling(cwd, path) {
        Some(near) => ToolError::Other(format!("{action} {path}: no such file (did you mean {near}?)")),
        None => ToolError::Other(format!("{action} {path}: no such file")),
    }
}

fn nearest_sibling(cwd: &Path, path: &str) -> Option<String> {
    nearest_sibling_of(&resolve(cwd, path), path)
}

/// The nearest name in the same directory, if one is close enough to be a
/// misspelling rather than a different file.
fn nearest_sibling_of(full: &Path, written: &str) -> Option<String> {
    let wanted = full.file_name()?.to_string_lossy().to_string();
    let mut best: Option<(usize, String)> = None;
    for entry in std::fs::read_dir(full.parent()?).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        // Half the word apart is a different name; a typo is closer than that.
        let distance = edit_distance(&wanted.to_lowercase(), &name.to_lowercase());
        if distance * 2 >= wanted.len().max(name.len()) + 2 {
            continue;
        }
        if best.as_ref().is_none_or(|(best, _)| distance < *best) {
            best = Some((distance, name));
        }
    }
    // Answered in the shape the model wrote the path, so the corrected call is
    // a paste rather than something to reformat. The separators follow the
    // written shape too: the platform's own join would turn the written
    // `src/config.rs` into `src\config.rs` on Windows.
    let name = best?.1;
    Some(match Path::new(written).parent() {
        Some(dir) if !dir.as_os_str().is_empty() => {
            join_in_written_shape(dir.to_string_lossy(), &name, written)
        }
        _ => name,
    })
}

/// The directory and the corrected name put back together with the separator
/// the written path used: a path with `/` keeps `/`, one with `\` keeps `\`.
fn join_in_written_shape(dir: std::borrow::Cow<'_, str>, name: &str, written: &str) -> String {
    let sep = if written.contains('/') {
        '/'
    } else if written.contains('\\') {
        '\\'
    } else {
        '/'
    };
    let dir = dir.trim_end_matches(['/', '\\']);
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}{sep}{name}")
    }
}

/// [`io_error`] for a caller that already resolved the path.
fn io_error_at(action: &str, full: &Path, written: &str, e: &std::io::Error) -> ToolError {
    if e.kind() != std::io::ErrorKind::NotFound {
        return ToolError::Other(format!("{action} {written}: {e}"));
    }
    match nearest_sibling_of(full, written) {
        Some(near) => ToolError::Other(format!("{action} {written}: no such file (did you mean {near}?)")),
        None => ToolError::Other(format!("{action} {written}: no such file")),
    }
}

fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut next = vec![i + 1];
        for (j, &cb) in b.iter().enumerate() {
            next.push((row[j] + usize::from(ca != cb)).min(row[j + 1] + 1).min(next[j] + 1));
        }
        row = next;
    }
    row.last().copied().unwrap_or(0)
}

/// Drains one line in fixed-size pieces and retains only its bounded prefix.
fn read_line_capped(
    reader: &mut impl std::io::BufRead,
    line: &mut Vec<u8>,
    cap: usize,
) -> std::io::Result<(usize, bool)> {
    let mut total = 0usize;
    loop {
        let bytes = reader.fill_buf()?;
        if bytes.is_empty() {
            return Ok((total, total > line.len()));
        }
        let end = bytes.iter().position(|b| *b == b'\n').map(|at| at + 1);
        let used = end.unwrap_or(bytes.len());
        let keep = used.min(cap.saturating_sub(line.len()));
        line.extend_from_slice(&bytes[..keep]);
        total = total.saturating_add(used);
        reader.consume(used);
        if end.is_some() {
            return Ok((total, total > line.len()));
        }
    }
}

/// Returns 1-based numbered lines without retaining a whole log or long line.
pub(crate) fn read_file(cwd: &Path, path: &str, offset: usize, limit: usize) -> Result<String, ToolError> {
    use std::io::{BufRead, BufReader};

    let file = std::fs::File::open(resolve(cwd, path))
        .map_err(|e| io_error("read", cwd, path, &e))?;
    let mut reader = BufReader::new(file);
    let mut out = String::new();
    let mut line = Vec::new();
    let mut number = 0usize;
    let mut hit_byte_cap = false;
    while number < offset.saturating_add(limit) {
        if number >= offset && out.len() >= crate::MAX_OUTPUT_BYTES {
            out.push_str(&format!("\n...[truncated at {} bytes]", crate::MAX_OUTPUT_BYTES));
            hit_byte_cap = true;
            break;
        }
        line.clear();
        let cap = if number < offset { 0 } else { crate::MAX_LINE_BYTES.min(crate::MAX_OUTPUT_BYTES.saturating_sub(out.len())) };
        let (read, truncated) = read_line_capped(&mut reader, &mut line, cap)
            .map_err(|e| ToolError::Other(format!("read {path}: {e}")))?;
        if read == 0 {
            break;
        }
        number += 1;
        if number <= offset {
            continue;
        }
        let text = match std::str::from_utf8(&line) {
            Ok(text) => text,
            // A capped prefix may end in the middle of the last character.
            Err(e) if truncated && e.error_len().is_none() => std::str::from_utf8(&line[..e.valid_up_to()]).unwrap_or_default(),
            Err(_) => return Err(ToolError::Other(format!(
                "read {path}: this is not a text file (line {number} is not valid UTF-8). \
                 Use read with mode: image for a picture, or run_shell with a tool that reads this format."
            ))),
        };
        let header = format!("{number:>6}\t");
        let complete = crate::push_capped(&mut out, &header, crate::MAX_OUTPUT_BYTES)
            && crate::push_capped(&mut out, text.trim_end_matches(['\n', '\r']), crate::MAX_OUTPUT_BYTES)
            && crate::push_capped(&mut out, "\n", crate::MAX_OUTPUT_BYTES);
        if truncated || !complete {
            out.push_str(&format!("\n...[truncated at {} bytes; line {number} was cut]", crate::MAX_OUTPUT_BYTES));
            hit_byte_cap = true;
            break;
        }
    }
    if !hit_byte_cap
        && limit >= 200
        && number == offset.saturating_add(limit)
        && reader.fill_buf().is_ok_and(|b| !b.is_empty())
    {
        let next = number.saturating_add(1);
        out.push_str(&format!("\n...[more lines follow; call read with offset: {next} to continue]"));
    }
    Ok(if out.is_empty() { "(empty or past end of file)".into() } else { out })
}

/// Creates parent directories as needed.
pub(crate) fn write_file(cwd: &Path, path: &str, content: &str) -> Result<String, ToolError> {
    let file = resolve(cwd, path);
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    write_atomic(&file, content)?;
    Ok(format!("wrote {} bytes to {path}", content.len()))
}

/// Writes a file in one step: the new text goes into a temporary file beside
/// it and is renamed over the old one.
///
/// `std::fs::write` truncates the file first and writes afterwards, so a
/// failure in between (a full disk, a quota, a killed process) left a
/// truncated file behind and the old text was gone for good. Here the old
/// file is whole until the moment it is replaced, and it is replaced in one
/// step, so a reader never sees half of it.
pub(crate) fn write_atomic(file: &Path, content: &str) -> std::io::Result<()> {
    // Write through a live symlink, never replace a dangling one.
    if std::fs::canonicalize(file).is_err() && std::fs::symlink_metadata(file).is_ok_and(|m| m.is_symlink()) {
        return Err(std::io::Error::other(format!(
            "{path:?} is a symlink to a file that does not exist; write the file it points at instead",
            path = file.display()
        )));
    }
    let target = std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    write_atomic_checked(&target, content, || Ok(())).map(|_| ())
}

/// Checks the prepared version after staging the bytes, just before the rename.
/// A failed check has not modified the target, so it must not be rolled back.
fn write_atomic_checked(
    target: &Path,
    content: &str,
    check: impl FnOnce() -> std::io::Result<()>,
) -> std::io::Result<Option<FileVersion>> {
    use std::io::Write;

    let dir = target.parent().unwrap_or_else(|| Path::new("."));
    let name = target.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let mut cut = name.len().min(96);
    while cut > 0 && !name.is_char_boundary(cut) {
        cut -= 1;
    }
    let temp = dir.join(format!(".{}.flashagent-{}-{}.tmp", &name[..cut], std::process::id(), next_temp_id()));
    let mut created = false;
    let result = (|| -> std::io::Result<Option<FileVersion>> {
        let meta = std::fs::metadata(target).ok();
        // Rename alone would bypass the file's read-only permission. Check metadata
        // without opening `target` in write mode (which triggers ERROR_SHARING_VIOLATION
        // on Windows when paired with rename).
        if meta.as_ref().is_some_and(|m| m.is_file() && m.permissions().readonly()) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "cannot overwrite read-only file",
            ));
        }
        #[cfg(unix)]
        let temp_id = {
            use std::os::unix::fs::MetadataExt;
            let mut handle = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
            created = true;
            handle.write_all(content.as_bytes())?;
            handle.sync_all()?;
            if let Some(meta) = meta {
                std::fs::set_permissions(&temp, meta.permissions())?;
            }
            handle.metadata().ok().map(|m| (m.dev(), m.ino()))
        };
        #[cfg(not(unix))]
        {
            let mut handle = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
            created = true;
            handle.write_all(content.as_bytes())?;
            handle.sync_all()?;
            if let Some(meta) = meta {
                std::fs::set_permissions(&temp, meta.permissions())?;
            }
            // Drop `handle` before rename so Windows does not fail with ERROR_SHARING_VIOLATION.
        }
        check()?;
        std::fs::rename(&temp, target)?;
        // Capture post-rename metadata (rename updates ctime on Unix). On Unix,
        // confirm the path still names our inode so a racing external writer
        // forbids a later rollback.
        #[cfg(unix)]
        let version = std::fs::symlink_metadata(target).ok().and_then(|meta| {
            use std::os::unix::fs::MetadataExt;
            (temp_id == Some((meta.dev(), meta.ino()))).then(|| FileVersion::of(&meta))
        });
        #[cfg(not(unix))]
        let version = std::fs::symlink_metadata(target).ok().map(|meta| FileVersion::of(&meta));
        Ok(version)
    })();
    if result.is_err() && created {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

/// A number that tells two temporary files of the same process apart.
fn next_temp_id() -> u64 {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    COUNTER.fetch_add(1, Ordering::Relaxed)
}

/// No line numbers; used for diff previews.
pub(crate) fn read_raw(cwd: &Path, path: &str) -> Option<String> {
    std::fs::read_to_string(resolve(cwd, path)).ok()
}

fn normalize_line(s: &str) -> String {
    s.trim_start_matches('\u{feff}')
        .trim_end_matches(&['\r', '\n', ' ', '\t'][..])
        .replace(['‘', '’'], "'")
        .replace(['“', '”'], "\"")
}

/// Leading indentation is dropped. A model transcribes a block from what it
/// read and routinely loses or invents leading spaces; that is a mistake about
/// layout, not about the code being edited, and refusing the edit over it sends
/// the model round again to no purpose.
fn normalize_line_loose(s: &str) -> String {
    normalize_line(s).trim_start().to_string()
}

enum MatchResult {
    Found(String, Vec<String>),
    Ambiguous(usize),
    NotFound,
}

/// Tolerates CRLF/LF, curly quotes and trailing whitespace differences, and
/// the line numbers read puts in front of each line when a model copies
/// them into old_string.
fn find_actual_string(text: &str, needle: &str) -> MatchResult {
    if text.contains(needle) {
        return MatchResult::Found(needle.to_string(), Vec::new());
    }
    if let Some(unnumbered) = without_read_file_numbers(needle) {
        let res = find_actual_string(text, &unnumbered);
        if !matches!(res, MatchResult::NotFound) {
            return res;
        }
    }
    match match_lines(text, needle, false) {
        MatchResult::NotFound => match_lines(text, needle, true),
        other => other,
    }
}

/// The one run of lines `needle` describes, `Ambiguous(n)` if it matches
/// multiple distinct runs, or `NotFound` if it matches none. `loose` stops
/// insisting on leading whitespace.
///
/// When it is set, the file's own indentation of the matched lines comes back
/// with the match. A model that under-indents its `old_string` would
/// otherwise under-indent the `new_string` too, and in Python or YAML that
/// silently changes what the code means, worse than refusing the edit.
fn match_lines(text: &str, needle: &str, loose: bool) -> MatchResult {
    let line_of = |s: &str| if loose { normalize_line_loose(s) } else { normalize_line(s) };
    let indents_of = |s: &str| {
        let body = s.trim_end_matches(['\r', '\n']);
        if body.trim().is_empty() {
            None
        } else {
            let n = body.len() - body.trim_start().len();
            Some(body[..n].to_string())
        }
    };

    let needle_lines: Vec<String> = needle.lines().map(line_of).collect();
    if needle_lines.is_empty() {
        return MatchResult::NotFound;
    }

    let mut text_line_spans = Vec::new();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let len = line.len();
        text_line_spans.push((offset, offset + len, line_of(line), indents_of(line)));
        offset += len;
    }

    let k = needle_lines.len();
    if text_line_spans.len() < k {
        return MatchResult::NotFound;
    }

    let mut matches: Vec<(String, Vec<String>)> = Vec::new();
    for i in 0..=(text_line_spans.len() - k) {
        let mut all_match = true;
        for j in 0..k {
            if text_line_spans[i + j].2 != needle_lines[j] {
                all_match = false;
                break;
            }
        }
        if all_match {
            // The BOM stays where it is; it is not the model's to replace.
            let start = if i == 0 && text.starts_with('\u{feff}') { '\u{feff}'.len_utf8() } else { text_line_spans[i].0 };
            let end = text_line_spans[i + k - 1].1;
            let span_str = &text[start..end];
            let target_str = if !needle.ends_with('\n') && span_str.ends_with('\n') {
                span_str.trim_end_matches(&['\r', '\n'][..])
            } else {
                span_str
            };
            let indents = if loose {
                (0..k).filter_map(|j| text_line_spans[i + j].3.clone()).collect()
            } else {
                Vec::new()
            };
            matches.push((target_str.to_string(), indents));
        }
    }

    let total_matches = matches.len();
    // The same block twice is one text: the caller counts it and asks for
    // replace_all, instead of saying it is not there.
    matches.sort();
    matches.dedup();
    if matches.len() == 1 {
        MatchResult::Found(matches[0].0.clone(), matches.remove(0).1)
    } else if matches.len() >= 2 {
        MatchResult::Ambiguous(total_matches)
    } else {
        MatchResult::NotFound
    }
}

/// A loose match shifts the whole replacement into the file's indentation.
/// The replacement's relative indentation, including inserted nested blocks,
/// belongs to the new text, not to the old line at the same index.
fn with_file_indent(new: &str, indents: &[String]) -> String {
    let Some(file_base) = indents.first() else { return new.to_string() };
    let model_base = new
        .lines()
        .find(|line| !line.trim().is_empty())
        .map_or(0, |line| line.chars().take_while(|c| c.is_whitespace()).count());
    let mut out = String::with_capacity(new.len());
    for line in new.split_inclusive('\n') {
        let body = line.trim_end_matches(['\r', '\n']);
        let ending = &line[body.len()..];
        if body.trim().is_empty() {
            out.push_str(line);
            continue;
        }
        let prefix = &body[..body.len() - body.trim_start().len()];
        let own = prefix.chars().count();
        if own >= model_base {
            out.push_str(file_base);
            let from = prefix.char_indices().nth(model_base).map_or(prefix.len(), |(at, _)| at);
            out.push_str(&prefix[from..]);
        } else {
            let want = file_base.chars().count().saturating_sub(model_base - own);
            let to = file_base.char_indices().nth(want).map_or(file_base.len(), |(at, _)| at);
            out.push_str(&file_base[..to]);
        }
        out.push_str(body.trim_start());
        out.push_str(ending);
    }
    out
}

/// new_string in the file's own line endings: models write `\n`, and a CRLF
/// file must not end up with both.
fn in_line_endings_of<'a>(text: &str, new: &'a str) -> std::borrow::Cow<'a, str> {
    let lines = text.matches('\n').count();
    let crlf = text.matches("\r\n").count();
    if lines > 0 && crlf * 2 > lines && new.contains('\n') && !new.contains('\r') {
        std::borrow::Cow::Owned(new.replace('\n', "\r\n"))
    } else {
        std::borrow::Cow::Borrowed(new)
    }
}

/// `     12\tcode` on every line, as read_file prints it; `None` otherwise.
fn without_read_file_numbers(needle: &str) -> Option<String> {
    let mut out = Vec::new();
    for line in needle.lines() {
        let (number, rest) = line.split_once('\t')?;
        if number.trim().is_empty() || !number.trim().chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        out.push(rest);
    }
    (!out.is_empty()).then(|| out.join("\n"))
}

/// Said when old_string is not in the file: the line most like its first
/// line, so a model can copy the exact text instead of guessing again.
fn not_found(path: &str, text: &str, needle: &str) -> ToolError {
    let first = needle.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    let bigrams = |s: &str| -> Vec<(char, char)> {
        let chars: Vec<char> = s.chars().filter(|c| !c.is_whitespace()).collect();
        chars.windows(2).map(|w| (w[0], w[1])).collect()
    };
    let want = bigrams(first);
    let closest = text
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
        .map(|(i, l)| {
            let have = bigrams(l.trim());
            let shared = want.iter().filter(|b| have.contains(b)).count();
            let score = 2.0 * shared as f32 / (want.len() + have.len()).max(1) as f32;
            (score, i + 1, l)
        })
        .max_by(|a, b| a.0.total_cmp(&b.0));
    let mut message = format!("edit: old_string not found in {path}");
    if let Some((_score, line_no, line)) = closest.filter(|c| c.0 >= 0.5) {
        message.push_str(&format!(
            ". The closest line is {line_no}: `{}`",
            line.trim_end()
        ));
        // A near miss is worth naming: the model wrote a line it believes is
        // in the file, and being told what it got wrong beats being told to
        // try again.
        if let Some(differs) = first_difference(first, line.trim()) {
            message.push_str(&format!(". You wrote {differs}"));
        }
        message.push_str(". Copy old_string verbatim without line numbers, or pass start_line/end_line.");
        let all_lines: Vec<&str> = text.lines().collect();
        let start = line_no.saturating_sub(2);
        let end = (line_no + 1).min(all_lines.len());
        if end > start + 1 {
            message.push_str("\nNearby lines:");
            for (idx, l) in all_lines[start..end].iter().enumerate() {
                let _ = write!(message, "\n{:>6}\t{}", start + idx + 1, l.trim_end_matches('\r'));
            }
        }
    } else {
        message.push_str(". Read the file again and copy old_string verbatim without line numbers, or pass start_line/end_line.");
    }
    ToolError::Other(message)
}

/// The first word of `want` that is not in `have`, named so the model can see
/// what it got wrong; `None` when the lines are different lines rather than one
/// misremembered one. One added, dropped or swapped word is the case worth
/// naming (`pub` that the file does not have), and anything further off is
/// noise that would send the model guessing again.
fn first_difference(want: &str, have: &str) -> Option<String> {
    let w: Vec<&str> = want.split_whitespace().collect();
    let h: Vec<&str> = have.split_whitespace().collect();
    if w.is_empty() || h.is_empty() {
        return None;
    }
    if w.len() == h.len() {
        let differing: Vec<usize> = (0..w.len()).filter(|i| w[*i] != h[*i]).collect();
        let [i] = differing[..] else { return None };
        return Some(format!("`{}` where the file has `{}`", w[i], h[i]));
    }
    // A word added or dropped: the rest has to line up exactly, or these are
    // simply different lines.
    let (longer, shorter, mine_is_longer) = if w.len() > h.len() { (&w, &h, true) } else { (&h, &w, false) };
    if longer.len() != shorter.len() + 1 {
        return None;
    }
    let rest_matches_without = |skip: usize| {
        longer
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != skip)
            .map(|(_, word)| *word)
            .eq(shorter.iter().copied())
    };
    let skip = (0..=shorter.len()).find(|skip| rest_matches_without(*skip))?;
    let extra = longer[skip];
    if mine_is_longer {
        Some(format!("`{extra}` on a line the file has without it"))
    } else {
        Some(format!("the file has `{extra}` on this line"))
    }
}

/// The text with every edit applied in order, and how many replacements that
/// made; `path` only names the file in errors. Ambiguity is an error, not a
/// guess. Shared by the edit tools, the diff preview and the check made before
/// anyone is asked to approve an edit.
pub(crate) fn apply_edits(path: &str, mut text: String, edits: &[EditChunk]) -> Result<(String, usize), ToolError> {
    // Several cursors in one call: every edit is found in the text as it was,
    // and the edits are then applied from the last to the first. A line number
    // or a match found earlier keeps its place while the ones after it change,
    // and one edit that shifts the file cannot move the next.
    if let Some(planned) = plan_all_edits(path, &text, edits) {
        // Two edits that cover the same bytes would each overwrite the other,
        // and the second one to be applied would win while the first was lost
        // without a word. That is a silent loss, so it is refused instead.
        if let Some((a, b, at)) = overlapping_places(&planned) {
            return Err(ToolError::Other(format!(
                "edit: two edits in this call cover the same part of {path} \
                 (edit {} and edit {}, at line {}); apply them one at a time, \
                 or make them cover different text",
                a + 1,
                b + 1,
                line_of(&text, at),
            )));
        }
        let mut applied = 0usize;
        // The edits are applied from the end of the file towards its start,
        // whatever order the model listed them in. Every edit was planned
        // against the text as it was, so an edit that makes the file longer
        // must not move the ones before it, and the order in the list says
        // nothing about where in the file the edits are.
        let mut places: Vec<(usize, usize, String)> =
            planned.iter().flat_map(|edit| edit.places.iter().cloned()).collect();
        places.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
        for (from, to, new_text) in places {
            text.replace_range(from..to, &new_text);
            applied += 1;
        }
        return Ok((text, applied));
    }
    // An edit that cannot be found in the text as it was depends on the one
    // before it -- the second edit renames what the first wrote. Those are
    // applied one after another, as they always were.
    let mut applied = 0usize;
    for edit in edits {
        let planned = plan_one_edit(path, &text, edit)?;
        for (from, to, new_text) in planned.places.into_iter().rev() {
            text.replace_range(from..to, &new_text);
            applied += 1;
        }
    }
    Ok((text, applied))
}

/// Every edit resolved against the text as it was, or `None` when one of them
/// cannot be found that way.
fn plan_all_edits(path: &str, text: &str, edits: &[EditChunk]) -> Option<Vec<PlannedEdit>> {
    let mut planned = Vec::with_capacity(edits.len());
    for edit in edits {
        planned.push(plan_one_edit(path, text, edit).ok()?);
    }
    Some(planned)
}

/// Two edits that would write over the same bytes, and where they meet.
///
/// The edits of one call are all planned against the text as it was, and then
/// applied from the last to the first. That is what makes several cursors
/// possible, and it is also what makes two edits over the same text lose one
/// of them: the one applied later wins and the other is gone without a word.
/// The file is left in a state nobody asked for, and the model is told the
/// edits were applied. So they are found here instead, and refused.
fn overlapping_places(planned: &[PlannedEdit]) -> Option<(usize, usize, usize)> {
    // Each place with the edit it belongs to, so a match inside one edit (the
    // several places `replace_all` makes) is not mistaken for a conflict.
    let mut all: Vec<(usize, usize, usize)> = Vec::new();
    for (n, edit) in planned.iter().enumerate() {
        for (from, to, _) in &edit.places {
            all.push((*from, *to, n));
        }
    }
    all.sort_unstable();
    for pair in all.windows(2) {
        let (_from_a, to_a, edit_a) = pair[0];
        let (from_b, _to_b, edit_b) = pair[1];
        // Sorted by start, so the second starts no earlier than the first.
        // The bytes they share are the overlap.
        if edit_a != edit_b && to_a > from_b {
            return Some((edit_a, edit_b, from_b));
        }
    }
    None
}

/// The line a byte offset falls on, counted from 1.
fn line_of(text: &str, at: usize) -> usize {
    text[..at.min(text.len())].matches('\n').count() + 1
}

/// One edit, resolved against the text as it was before any edit.
struct PlannedEdit {
    /// Where the text goes and what goes there: the bytes it replaces and the
    /// text that takes their place.
    places: Vec<(usize, usize, String)>,
}

/// What one edit does to the file.
fn plan_one_edit(path: &str, text: &str, edit: &EditChunk) -> Result<PlannedEdit, ToolError> {
    // By line numbers: the lines themselves, counted from 1, the last one
    // included.
    if edit.start_line.is_some() || edit.end_line.is_some() {
        let start = edit.start_line.unwrap_or(1);
        let end = edit.end_line.unwrap_or(start);
        if start == 0 {
            return Err(ToolError::Other("edit: lines are counted from 1".into()));
        }
        if end < start {
            return Err(ToolError::Other(format!("edit: line {end} is before line {start}")));
        }
        let Some((from, to)) = line_span(text, start, end) else {
            return Err(ToolError::Other(format!("edit: lines {start}-{end} are not in {path}")));
        };
        // The text the model wrote carries the indentation it wants: the lines
        // it replaces are known by number, not by a match.
        let mut new_text = in_line_endings_of(text, &edit.new_string).into_owned();
        // The lines that went had a line ending after them; the text that
        // takes their place needs one too, or the next line joins it. A
        // deletion writes nothing and must not leave the ending behind as an
        // empty line.
        let replaced = &text[from..to];
        if !new_text.is_empty() && replaced.ends_with('\n') && !new_text.ends_with('\n') {
            let ending = if replaced.ends_with("\r\n") { "\r\n" } else { "\n" };
            new_text.push_str(ending);
        }
        return Ok(PlannedEdit { places: vec![(from, to, new_text)] });
    }
    if edit.old_string.is_empty() {
        return Err(ToolError::Other("edit: old_string must not be empty".into()));
    }
    if edit.regex {
        return plan_regex_edit(path, text, edit);
    }
    let (target, indents) = match find_actual_string(text, &edit.old_string) {
        MatchResult::Found(target, indents) => (target, indents),
        MatchResult::Ambiguous(count) => {
            return Err(ToolError::Other(format!(
                "edit: old_string matches {count} times in {path} (with different indentation or whitespace); add more surrounding context"
            )));
        }
        MatchResult::NotFound => return Err(not_found(path, text, &edit.old_string)),
    };
    let count = text.matches(target.as_str()).count();
    if count > 1 && !edit.replace_all {
        let match_lines: Vec<String> = text
            .match_indices(target.as_str())
            .take(10)
            .map(|(at, _)| line_of(text, at).to_string())
            .collect();
        let more = if count > match_lines.len() { ", …" } else { "" };
        return Err(ToolError::Other(format!(
            "edit: old_string matches {count} times in {path} (at lines {}{more}); add more context, use start_line/end_line, or set replace_all",
            match_lines.join(", ")
        )));
    }
    let reindented = with_file_indent(&edit.new_string, &indents);
    let new_text = in_line_endings_of(text, &reindented).into_owned();
    let places = if edit.replace_all {
        text.match_indices(target.as_str())
            .map(|(at, _)| (at, at + target.len(), new_text.clone()))
            .collect()
    } else {
        // The match was found a moment ago; if it is not there now, the text
        // said one thing and the model another, and that is an error to report
        // rather than a panic to hand the model.
        let at = text.find(target.as_str()).ok_or_else(|| {
            ToolError::Other(format!("edit: the text to replace is not in {path}"))
        })?;
        vec![(at, at + target.len(), new_text)]
    };
    Ok(PlannedEdit { places })
}

/// A regular expression: every match, or the first one, with the groups put
/// back where the replacement says.
fn plan_regex_edit(path: &str, text: &str, edit: &EditChunk) -> Result<PlannedEdit, ToolError> {
    let re = regex::Regex::new(&edit.old_string)
        .map_err(|e| ToolError::Other(format!("edit: the pattern is not a regular expression: {e}")))?;
    let mut places: Vec<(usize, usize, String)> = Vec::new();
    for m in re.find_iter(text) {
        let Some(caps) = re.captures_at(text, m.start()) else { continue };
        let mut buf = String::new();
        caps.expand(&edit.new_string, &mut buf);
        let expanded = in_line_endings_of(text, &buf).into_owned();
        places.push((m.start(), m.end(), expanded));
    }
    if places.is_empty() {
        return Err(not_found(path, text, &edit.old_string));
    }
    if places.len() > 1 && !edit.replace_all {
        return Err(ToolError::Other(format!(
            "edit: the pattern matches {} times in {path}; set replace_all",
            places.len()
        )));
    }
    Ok(PlannedEdit { places })
}

/// The bytes of the lines `start..=end`, counted from 1. The last line's own
/// line ending goes with it, so a replacement does not eat it.
fn line_span(text: &str, start: usize, end: usize) -> Option<(usize, usize)> {
    let mut offset = 0;
    let mut begin = None;
    for (n, line) in text.split_inclusive('\n').enumerate() {
        let n = n + 1;
        if n == start {
            begin = Some(offset);
        }
        if n == end {
            return Some((begin?, offset + line.len()));
        }
        offset += line.len();
    }
    None
}

#[cfg(test)]
fn edit_file(cwd: &Path, path: &str, edits: &[EditChunk]) -> Result<String, ToolError> {
    let planned = plan_edit(cwd, path, edits)?;
    write_planned(&planned)?;
    Ok(format!("applied {} to {path}", edits_phrase(planned[0].replacements)))
}

/// A batch is for a handful of related files, not the whole project.
const MAX_BATCH_FILES: usize = 20;

/// An unreadable file is reported in its place; only a call where none could
/// be read is an error.
pub(crate) fn read_files(cwd: &Path, files: &[(String, usize, usize)]) -> Result<String, ToolError> {
    if files.is_empty() {
        return Err(ToolError::Other("read: files is empty".into()));
    }
    if files.len() > MAX_BATCH_FILES {
        return Err(ToolError::Other(format!("read: at most {MAX_BATCH_FILES} files per call, got {}", files.len())));
    }
    let mut out = String::new();
    let mut failed = 0usize;
    let mut processed = 0usize;
    for (path, offset, limit) in files {
        processed += 1;
        let header = format!("=== {path} ===\n");
        let (text, error) = match read_file(cwd, path, offset.saturating_sub(1), *limit) {
            Ok(text) => (text, false),
            Err(e) => (format!("error: {e}"), true),
        };
        failed += usize::from(error);
        let complete = crate::push_capped(&mut out, &header, crate::MAX_OUTPUT_BYTES)
            && crate::push_capped(&mut out, &text, crate::MAX_OUTPUT_BYTES)
            && crate::push_capped(&mut out, "\n\n", crate::MAX_OUTPUT_BYTES);
        if !complete {
            out.push_str(&format!("\n...[truncated at {} bytes; remaining files not shown]", crate::MAX_OUTPUT_BYTES));
            break;
        }
    }
    let out = out.trim_end().to_string();
    if failed == processed {
        return Err(ToolError::Other(out));
    }
    Ok(out)
}

/// All edits are applied in memory first; if any does not fit, no file is
/// written. A half-made change across files is worse than none.
#[cfg(test)]
fn edit_files(cwd: &Path, files: &[(String, Vec<EditChunk>)]) -> Result<String, ToolError> {
    write_planned(&plan_edits(cwd, files)?)
}

/// One file of a batch edit, changed in memory and not yet written.
pub(crate) struct PlannedFile {
    pub(crate) path: String,
    file: PathBuf,
    aliases: Vec<PathBuf>,
    version: FileVersion,
    pub(crate) original: String,
    pub(crate) new: String,
    edits: usize,
    pub(crate) replacements: usize,
}

#[derive(Debug, PartialEq, Eq)]
struct FileVersion {
    len: u64,
    modified: Option<std::time::SystemTime>,
    created: Option<std::time::SystemTime>,
    readonly: bool,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64, u32),
}

impl FileVersion {
    fn of(meta: &std::fs::Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Self {
            len: meta.len(),
            modified: meta.modified().ok(),
            created: meta.created().ok(),
            readonly: meta.permissions().readonly(),
            #[cfg(unix)]
            identity: (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec(), meta.mode()),
        }
    }
}

fn changed_file() -> std::io::Error {
    std::io::Error::other("file changed since the edit was prepared; read it again and prepare a new edit")
}

fn read_versioned(file: &Path) -> std::io::Result<(String, FileVersion)> {
    use std::io::Read;
    let mut handle = std::fs::File::open(file)?;
    let version = FileVersion::of(&handle.metadata()?);
    let mut text = String::new();
    handle.read_to_string(&mut text)?;
    if version != FileVersion::of(&handle.metadata()?) || version != FileVersion::of(&std::fs::symlink_metadata(file)?) {
        return Err(changed_file());
    }
    Ok((text, version))
}

/// Compare in fixed-size pieces: an external writer may have replaced the
/// prepared file with something much larger than the original.
fn verify_file(file: &Path, version: &FileVersion, text: &str) -> std::io::Result<()> {
    use std::io::Read;
    let meta = std::fs::symlink_metadata(file)?;
    if !meta.is_file() || FileVersion::of(&meta) != *version {
        return Err(changed_file());
    }
    let mut handle = std::fs::File::open(file)?;
    if FileVersion::of(&handle.metadata()?) != *version {
        return Err(changed_file());
    }
    let mut buffer = [0u8; 8192];
    for expected in text.as_bytes().chunks(buffer.len()) {
        handle.read_exact(&mut buffer[..expected.len()])?;
        if buffer[..expected.len()] != *expected {
            return Err(changed_file());
        }
    }
    if handle.read(&mut buffer[..1])? != 0
        || FileVersion::of(&handle.metadata()?) != *version
        || FileVersion::of(&std::fs::symlink_metadata(file)?) != *version
    {
        return Err(changed_file());
    }
    Ok(())
}

impl PlannedFile {
    fn verify_original(&self) -> std::io::Result<()> {
        for alias in &self.aliases {
            if std::fs::canonicalize(alias)? != self.file {
                return Err(changed_file());
            }
        }
        verify_file(&self.file, &self.version, &self.original)
    }
}

pub(crate) fn plan_edit(cwd: &Path, path: &str, edits: &[EditChunk]) -> Result<Vec<PlannedFile>, ToolError> {
    prepare_targets(cwd, &[(path, edits)], false)
}

pub(crate) fn plan_edits(cwd: &Path, files: &[(String, Vec<EditChunk>)]) -> Result<Vec<PlannedFile>, ToolError> {
    let targets: Vec<_> = files.iter().map(|(path, edits)| (path.as_str(), edits.as_slice())).collect();
    prepare_targets(cwd, &targets, true)
}

fn prepare_targets(cwd: &Path, files: &[(&str, &[EditChunk])], batch: bool) -> Result<Vec<PlannedFile>, ToolError> {
    if files.is_empty() {
        return Err(ToolError::Other("edit: files is empty".into()));
    }
    if files.len() > MAX_BATCH_FILES {
        return Err(ToolError::Other(format!("edit: at most {MAX_BATCH_FILES} files per call, got {}", files.len())));
    }
    let mut planned: Vec<PlannedFile> = Vec::new();
    for &(path, edits) in files {
        if batch && edits.is_empty() {
            return Err(ToolError::Other(format!("nothing was changed: {path} has no edits")));
        }
        let alias = resolve(cwd, path);
        let read_error = |e: std::io::Error| {
            if batch {
                ToolError::Other(format!("nothing was changed: read {path}: {e}"))
            } else {
                io_error("read", cwd, path, &e)
            }
        };
        let file = alias.canonicalize().map_err(read_error)?;
        let edit_error = |e: ToolError| {
            if batch { ToolError::Other(format!("nothing was changed: {path}: {e}")) } else { e }
        };
        // Canonical aliases share one original and one final preview.
        match planned.iter_mut().find(|p| p.file == file) {
            Some(earlier) => {
                let text = std::mem::take(&mut earlier.new);
                let (new, replacements) = apply_edits(path, text, edits).map_err(edit_error)?;
                earlier.new = new;
                earlier.edits += edits.len();
                earlier.replacements += replacements;
                earlier.aliases.push(alias);
            }
            None => {
                let (original, version) = read_versioned(&file).map_err(read_error)?;
                let (new, replacements) = apply_edits(path, original.clone(), edits).map_err(edit_error)?;
                planned.push(PlannedFile {
                    path: path.to_string(), file, aliases: vec![alias], version,
                    original, new, edits: edits.len(), replacements,
                });
            }
        }
    }
    Ok(planned)
}

/// All versions are checked before the first write, then again immediately
/// before each atomic rename. Only our successful, still-unchanged writes may
/// be rolled back; neither the failed target nor another writer's work is ours.
pub(crate) fn write_planned(planned: &[PlannedFile]) -> Result<String, ToolError> {
    write_planned_with(planned, |target| {
        write_atomic_checked(&target.file, &target.new, || target.verify_original())
    })
}

fn write_planned_with(
    planned: &[PlannedFile],
    mut write: impl FnMut(&PlannedFile) -> std::io::Result<Option<FileVersion>>,
) -> Result<String, ToolError> {
    for target in planned {
        target.verify_original().map_err(|e| {
            ToolError::Other(format!("nothing was changed: {}: {e}", target.path))
        })?;
    }
    let mut written: Vec<(&PlannedFile, Option<FileVersion>)> = Vec::new();
    for target in planned {
        if target.original == target.new {
            continue;
        }
        match write(target) {
            Ok(version) => written.push((target, version)),
            Err(e) => {
                let mut rollback_failed = Vec::new();
                for (done, version) in written.iter().rev() {
                    let rollback = || {
                        let version = version.as_ref().ok_or_else(changed_file)?;
                        verify_file(&done.file, version, &done.new)
                    };
                    if let Err(err) = write_atomic_checked(&done.file, &done.original, rollback) {
                        rollback_failed.push(format!("{} (not restored): {err}", done.path));
                    }
                }
                let done = if rollback_failed.is_empty() {
                    format!("rolled back {} earlier file(s)", written.len())
                } else {
                    format!("rollback failed for {}", rollback_failed.join(", "))
                };
                return Err(match io_error_at("write", &target.file, &target.path, &e) {
                    ToolError::Other(mut message) => {
                        let _ = write!(message, "; {done}");
                        ToolError::Other(message)
                    }
                    other => other,
                });
            }
        }
    }
    let total: usize = planned.iter().map(|p| p.edits).sum();
    let list = planned.iter().map(|p| format!("{} ({})", p.path, p.edits)).collect::<Vec<_>>().join(", ");
    Ok(format!("applied {} to {}: {list}", edits_phrase(total), files_phrase(planned.len())))
}

/// Directories are suffixed with `/`.
pub(crate) fn list_dir(cwd: &Path, path: &str) -> Result<String, ToolError> {
    let dir = resolve(cwd, path);
    let mut entries: Vec<String> = Vec::new();
    let rd = std::fs::read_dir(&dir).map_err(|e| io_error("list", cwd, path, &e))?;
    for entry in rd {
        let entry = entry.map_err(|e| ToolError::Other(format!("entry: {e}")))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.path().is_dir() {
            entries.push(format!("{name}/"));
        } else {
            entries.push(name);
        }
    }
    entries.sort();
    Ok(if entries.is_empty() { "(empty)".into() } else { entries.join("\n") })
}

struct GitignoreRule {
    negated: bool,
    dir_only: bool,
    anchored: bool,
    regex: regex::Regex,
}

fn load_gitignore(dir: &Path) -> Vec<GitignoreRule> {
    let Ok(content) = std::fs::read_to_string(dir.join(".gitignore")) else {
        return Vec::new();
    };
    let mut rules = Vec::new();
    for raw in content.lines() {
        let line = raw.trim_end_matches('\r');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (negated, rest) = match line.strip_prefix('!') {
            Some(r) => (true, r),
            None => (false, line),
        };
        if rest.is_empty() {
            continue;
        }
        let (dir_only, rest) = match rest.strip_suffix('/') {
            Some(r) => (true, r),
            None => (false, rest),
        };
        let anchored = rest.contains('/');
        let pat = rest.strip_prefix('/').unwrap_or(rest);
        if pat.is_empty() {
            continue;
        }
        if let Ok(regex) = glob_to_regex(pat) {
            rules.push(GitignoreRule { negated, dir_only, anchored, regex });
        }
    }
    rules
}

fn is_gitignored(rules: &[GitignoreRule], rel: &str, name: &str, is_dir: bool) -> bool {
    let mut ignored = false;
    for rule in rules {
        if rule.dir_only && !is_dir {
            continue;
        }
        let matched = if rule.anchored {
            rule.regex.is_match(rel)
        } else {
            rule.regex.is_match(name) || rule.regex.is_match(rel)
        };
        if matched {
            ignored = !rule.negated;
        }
    }
    ignored
}

/// Converts a validated glob pattern into a `Regex` supporting `**/`, `/**`,
/// `*`, `?`, and `[...]` character classes.
fn glob_to_regex(pattern: &str) -> Result<regex::Regex, ToolError> {
    let mut re = String::with_capacity(pattern.len() * 2 + 4);
    re.push('^');
    let chars: Vec<char> = pattern.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '*' => {
                if i + 1 < chars.len() && chars[i + 1] == '*' {
                    // Collapse consecutive `*` runs.
                    while i + 1 < chars.len() && chars[i + 1] == '*' {
                        i += 1;
                    }
                    if i + 1 < chars.len() && chars[i + 1] == '/' {
                        // `**/` matches zero or more directory segments.
                        re.push_str("(?:.*/)?");
                        i += 2;
                    } else {
                        re.push_str(".*");
                        i += 1;
                    }
                } else {
                    re.push_str("[^/]*");
                    i += 1;
                }
            }
            '?' => {
                re.push_str("[^/]");
                i += 1;
            }
            '[' => {
                let mut j = i + 1;
                let mut negated = false;
                if j < chars.len() && (chars[j] == '!' || chars[j] == '^') {
                    negated = true;
                    j += 1;
                }
                if j < chars.len() && chars[j] == ']' {
                    j += 1;
                }
                while j < chars.len() && chars[j] != ']' {
                    j += 1;
                }
                if j < chars.len() {
                    re.push('[');
                    if negated {
                        re.push('^');
                    }
                    let start = i + 1 + usize::from(negated);
                    for &c in &chars[start..j] {
                        if matches!(c, '\\' | '^' | '[') {
                            re.push('\\');
                        }
                        re.push(c);
                    }
                    re.push(']');
                    i = j + 1;
                } else {
                    re.push_str("\\[");
                    i += 1;
                }
            }
            c => {
                if matches!(c, '.' | '+' | '(' | ')' | '|' | '^' | '$' | '{' | '}' | '\\') {
                    re.push('\\');
                }
                re.push(c);
                i += 1;
            }
        }
    }
    re.push('$');
    let mut builder = regex::RegexBuilder::new(&re);
    if cfg!(windows) {
        builder.case_insensitive(true);
    }
    builder.build().map_err(|e| ToolError::Other(format!("bad pattern: {e}")))
}

fn has_glob_meta(segment: &str) -> bool {
    segment.contains(['*', '?', '['])
}

/// Splits a glob pattern into `(literal_base_dir, remaining_glob_pattern)` so
/// walking starts as deep as possible and never scans unrelated directories.
fn split_glob_prefix(cwd: &Path, pattern: &str, absolute: bool) -> (PathBuf, String) {
    let normalized = if cfg!(windows) { pattern.replace('\\', "/") } else { pattern.to_string() };
    let parts: Vec<&str> = normalized.split('/').collect();
    let mut literal_count = 0usize;
    // Leave at least the last segment in the pattern so exact-file patterns
    // still match cleanly against the parent directory.
    while literal_count + 1 < parts.len() && !has_glob_meta(parts[literal_count]) {
        literal_count += 1;
    }
    let prefix = parts[..literal_count].join("/");
    let rest = parts[literal_count..].join("/");
    let base = if absolute {
        if prefix.is_empty() {
            PathBuf::from("/")
        } else {
            PathBuf::from(&prefix)
        }
    } else if prefix.is_empty() {
        cwd.to_path_buf()
    } else {
        cwd.join(&prefix)
    };
    (base, rest)
}

/// Relative to the cwd, capped at 500 results. Prunes `SKIPPED_DIRS`,
/// respects root `.gitignore`, never follows symlinks, and avoids per-file
/// `canonicalize()` syscalls.
pub(crate) fn glob_files(cwd: &Path, pattern: &str) -> Result<String, ToolError> {
    // glob does not expand `~` itself.
    let pattern = flashagent_core::expand_home(pattern);
    let pattern = pattern.as_ref();
    // Validate glob syntax upfront so malformed patterns like `[` fail cleanly.
    glob::Pattern::new(pattern).map_err(|e| ToolError::Other(format!("bad pattern: {e}")))?;

    let absolute = Path::new(pattern).is_absolute();
    let confine = !absolute;
    let (base_dir, rel_pattern) = split_glob_prefix(cwd, pattern, absolute);
    let re = glob_to_regex(&rel_pattern)?;

    if !base_dir.exists() {
        return Ok("no matches".into());
    }
    let root = cwd.canonicalize().unwrap_or_else(|_| cwd.to_path_buf());
    if confine {
        let Ok(canon_base) = base_dir.canonicalize() else {
            return Ok("no matches".into());
        };
        if !canon_base.starts_with(&root) {
            return Ok("no matches".into());
        }
    }

    // Exact literal path with no wildcards (e.g. `sub/code.rs` or `../outside/secret.txt`).
    if !has_glob_meta(&rel_pattern) {
        let candidate = base_dir.join(&rel_pattern);
        if candidate.exists() {
            if confine && !candidate.canonicalize().is_ok_and(|r| r.starts_with(&root)) {
                return Ok("no matches".into());
            }
            return Ok(candidate.display().to_string());
        }
        return Ok("no matches".into());
    }

    let max_depth = if rel_pattern.contains("**") {
        32
    } else {
        rel_pattern.matches('/').count()
    };
    let gitignore = load_gitignore(&root);
    let deadline = Instant::now() + SEARCH_BUDGET;
    let mut out: Vec<String> = Vec::new();
    let mut stack: Vec<(Vec<(PathBuf, bool)>, usize)> = vec![(Walk::entries(&base_dir), 0)];
    let mut timed_out = false;

    while let Some((entries, at)) = stack.last_mut() {
        let Some((path, is_dir)) = entries.get(*at).cloned() else {
            stack.pop();
            continue;
        };
        *at += 1;
        if Instant::now() > deadline {
            timed_out = true;
            break;
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if is_dir && skipped_dir(name) {
            continue;
        }
        let rel_to_root = path
            .strip_prefix(cwd)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        if !gitignore.is_empty() && is_gitignored(&gitignore, &rel_to_root, name, is_dir) {
            continue;
        }
        let rel_to_base = path
            .strip_prefix(&base_dir)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        if re.is_match(&rel_to_base) {
            out.push(path.display().to_string());
            if out.len() >= 500 {
                out.push("...[limit 500 reached]".into());
                break;
            }
        }
        if is_dir && stack.len() <= max_depth {
            stack.push((Walk::entries(&path), 0));
        }
    }

    if timed_out {
        out.push(format!(
            "...[stopped at the {}s search budget: this tree is larger than one search may read; name the folder in the pattern]",
            SEARCH_BUDGET.as_secs()
        ));
    }
    Ok(if out.is_empty() { "no matches".into() } else { out.join("\n") })
}

/// How long one search may look before it reports what it has. A project is
/// answered in milliseconds; a search started in a home directory with more
/// than a million files under it used to walk the whole tree and read every
/// file in it, which pegged every core and read as a hang.
const SEARCH_BUDGET: Duration = Duration::from_secs(8);

/// Directories that hold no source. A search that descends into them spends
/// the whole budget on files nobody meant to search.
const SKIPPED_DIRS: &[&str] = &[
    ".git", "target", "node_modules", ".venv", "venv", "__pycache__", ".cache", "dist", "build", ".cargo",
    ".rustup", ".local", ".npm", ".pnpm-store", ".yarn", ".gradle", ".m2", ".terraform", ".tox",
    ".mypy_cache", ".pytest_cache", ".ruff_cache", "snap", "DerivedData",
];

fn skipped_dir(name: &str) -> bool {
    // A vendored environment is named after its tool, not always exactly:
    // `.venv-test` beside `.venv` is the same wall of files.
    SKIPPED_DIRS.contains(&name) || name.starts_with(".venv")
}

fn entry_matches(cwd: &Path, file: &Path, matcher: &glob::Pattern) -> bool {
    let rel = file.strip_prefix(cwd).unwrap_or(file);
    matcher.matches(&rel.to_string_lossy()) || file.file_name().is_some_and(|n| matcher.matches(&n.to_string_lossy()))
}

/// One sorted level of the tree: its entries and how far the walk has come.
type Level = (Vec<(PathBuf, bool)>, usize);

/// A walk that hands out one file at a time and can be cut off at any moment:
/// the search looks at a chunk of files and comes back for the next one, so a
/// tree with a million files in it costs what the answer costs instead of what
/// the whole tree costs. Entries are sorted, so the same tree answers the same
/// search in the same order.
struct Walk {
    levels: Vec<Level>,
    /// Left behind when the deadline cut the walk short, so the answer can say
    /// that more files were never looked at.
    stopped: bool,
}

impl Walk {
    fn new(root: &Path) -> Self {
        if std::fs::symlink_metadata(root).is_ok_and(|m| m.file_type().is_file()) {
            return Walk { levels: vec![(vec![(root.to_path_buf(), false)], 0)], stopped: false };
        }
        Walk { levels: vec![(Self::entries(root), 0)], stopped: false }
    }

    fn entries(dir: &Path) -> Vec<(PathBuf, bool)> {
        let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
        let mut entries: Vec<(PathBuf, bool)> = read
            .flatten()
            .filter_map(|entry| {
                // Only regular files and real dirs: symlinks, FIFOs and sockets are skipped.
                let ft = entry.file_type().ok()?;
                (ft.is_dir() || ft.is_file()).then(|| (entry.path(), ft.is_dir()))
            })
            .collect();
        entries.sort();
        entries
    }

    /// The next file in path order. A directory is descended into, not handed
    /// out, and a symlink is neither: `file_type` does not follow one, so the
    /// walk cannot be led out of the tree or into a loop.
    fn next_file(&mut self, deadline: Instant) -> Option<PathBuf> {
        while let Some((entries, at)) = self.levels.last_mut() {
            let Some((path, is_dir)) = entries.get(*at).cloned() else {
                self.levels.pop();
                continue;
            };
            *at += 1;
            if Instant::now() > deadline {
                self.stopped = true;
                return None;
            }
            if is_dir {
                let skip = path.file_name().and_then(|n| n.to_str()).is_some_and(skipped_dir);
                if !skip && self.levels.len() < 33 {
                    self.levels.push((Self::entries(&path), 0));
                }
            } else {
                return Some(path);
            }
        }
        None
    }
}

use rayon::prelude::*;

const MAX_GREP_HITS: usize = 200;
const MAX_GREP_HITS_PER_FILE: usize = 50;
const MAX_GREP_HIT_BYTES: usize = 4096;
const MAX_GREP_FILE_BYTES: u64 = 10 * 1024 * 1024;
/// At most two MiB of hit text is retained across one parallel chunk.
const GREP_CHUNK: usize = 16;

/// Returns `path:line:text`, up to 200 matches, in path and line order: the
/// same search always gives the same answer, and it gives it within the search
/// budget whatever the tree looks like.
pub(crate) fn grep(
    cwd: &Path,
    root: Option<&str>,
    pattern: &str,
    glob_filter: Option<&str>,
    case_insensitive: bool,
) -> Result<String, ToolError> {
    let mut builder = regex::RegexBuilder::new(pattern);
    builder.case_insensitive(case_insensitive);
    let re = builder.build().map_err(|e| ToolError::Other(format!("bad regex: {e}")))?;
    let matcher = glob_filter
        .map(glob::Pattern::new)
        .transpose()
        .map_err(|e| ToolError::Other(format!("bad glob: {e}")))?;

    let deadline = Instant::now() + SEARCH_BUDGET;
    // A path says where to look. It used to be read for `list` alone, so a
    // search asked for inside a folder quietly searched the whole tree.
    let start = root.map(|r| resolve(cwd, r)).unwrap_or_else(|| cwd.to_path_buf());
    let mut walk = Walk::new(&start);
    // Cut like the other capped paths: the note names the cap, and the model
    // can then ask for the rest instead of believing nothing more was found.
    let mut out = String::new();
    let mut hits = 0usize;
    let mut hit_the_global_cap = false;
    let mut per_file_capped = false;
    let mut byte_capped = false;
    let mut line_capped = false;
    let mut chunk: Vec<PathBuf> = Vec::with_capacity(GREP_CHUNK);
    'chunks: loop {
        chunk.clear();
        while chunk.len() < GREP_CHUNK {
            let Some(file) = walk.next_file(deadline) else { break };
            // The filter keeps a file out of the search, not out of the walk.
            if matcher.as_ref().is_none_or(|m| entry_matches(cwd, &file, m)) {
                chunk.push(file);
            }
        }
        if chunk.is_empty() {
            break;
        }
        let walked = chunk.par_iter().map(|file| grep_file(cwd, file, &re)).collect::<Vec<_>>();
        for found in walked {
            per_file_capped |= found.hits.len() == MAX_GREP_HITS_PER_FILE;
            byte_capped |= found.byte_capped;
            line_capped |= found.line_capped;
            for hit in found.hits {
                let complete = (out.is_empty() || crate::push_capped(&mut out, "\n", crate::MAX_OUTPUT_BYTES))
                    && crate::push_capped(&mut out, &hit, crate::MAX_OUTPUT_BYTES);
                hits += 1;
                if !complete {
                    byte_capped = true;
                    break 'chunks;
                }
                if hits >= MAX_GREP_HITS {
                    hit_the_global_cap = true;
                    break 'chunks;
                }
            }
        }
        if walk.stopped || Instant::now() > deadline {
            break;
        }
    }
    let stopped = walk.stopped || Instant::now() > deadline;
    if out.is_empty() {
        out.push_str("no matches");
    }
    if stopped {
        out.push_str(&format!(
            "\n...[stopped at the {}s search budget: this tree is larger than one search may read; narrow it with a glob or search a smaller directory]",
            SEARCH_BUDGET.as_secs()
        ));
    }
    if hit_the_global_cap {
        out.push_str(&format!("\n...[limit {MAX_GREP_HITS} reached]"));
    }
    if per_file_capped {
        out.push_str(&format!("\n...[limit {MAX_GREP_HITS_PER_FILE} per file]"));
    }
    if byte_capped {
        out.push_str(&format!("\n...[truncated: hit/file output byte cap; at most {} bytes shown]", crate::MAX_OUTPUT_BYTES));
    }
    if line_capped {
        out.push_str(&format!("\n...[truncated: lines over {} bytes were not searched]", crate::MAX_LINE_BYTES));
    }
    Ok(out)
}

#[derive(Default)]
struct GrepMatches {
    hits: Vec<String>,
    byte_capped: bool,
    line_capped: bool,
}

/// Files over 10 MiB and binary files are data, not something to search.
/// Both file reads and retained hits are bounded, including after a file grows.
fn grep_file(cwd: &Path, file: &Path, re: &regex::Regex) -> GrepMatches {
    use std::io::Read;

    let empty = GrepMatches::default;
    if std::fs::metadata(file).is_ok_and(|meta| meta.len() > MAX_GREP_FILE_BYTES) {
        return empty();
    }
    let Ok(handle) = std::fs::File::open(file) else { return empty() };
    let mut bytes = Vec::new();
    if handle.take(MAX_GREP_FILE_BYTES + 1).read_to_end(&mut bytes).is_err() || bytes.len() as u64 > MAX_GREP_FILE_BYTES {
        return empty();
    }
    if bytes[..bytes.len().min(1024)].contains(&0) {
        return empty();
    }
    let Ok(text) = std::str::from_utf8(&bytes) else { return empty() };
    let mut found = GrepMatches::default();
    let mut shown: Option<String> = None;
    let mut output_bytes = 0usize;
    for (i, line) in text.lines().enumerate() {
        if line.len() > crate::MAX_LINE_BYTES {
            found.line_capped = true;
            continue;
        }
        if !re.is_match(line) {
            continue;
        }
        let path = shown.get_or_insert_with(|| file.strip_prefix(cwd).unwrap_or(file).to_string_lossy().replace('\\', "/"));
        let mut hit = String::new();
        let header = format!("{path}:{}:", i + 1);
        let complete = crate::push_capped(&mut hit, &header, MAX_GREP_HIT_BYTES)
            && crate::push_capped(&mut hit, line.trim(), MAX_GREP_HIT_BYTES);
        if !complete {
            hit.push_str("...[truncated hit]");
            found.byte_capped = true;
        }
        output_bytes += hit.len();
        found.hits.push(hit);
        if found.hits.len() >= MAX_GREP_HITS_PER_FILE {
            break;
        }
        if output_bytes >= crate::MAX_OUTPUT_BYTES {
            found.byte_capped = true;
            break;
        }
    }
    found
}


fn edits_phrase(n: usize) -> String {
    if n == 1 { "1 edit".to_string() } else { format!("{n} edits") }
}

fn files_phrase(n: usize) -> String {
    if n == 1 { "1 file".to_string() } else { format!("{n} files") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::tempdir;

    #[test]
    fn deleting_lines_by_number_leaves_no_blank_line() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "one\ntwo\nthree\n").unwrap();
        let edit = EditChunk { start_line: Some(2), end_line: Some(2), new_string: String::new(), ..Default::default() };
        edit_file(dir.path(), "a.txt", &[edit]).unwrap();
        assert_eq!(std::fs::read_to_string(dir.path().join("a.txt")).unwrap(), "one\nthree\n");
    }

    fn chunk(old: &str, new: &str, replace_all: bool) -> EditChunk {
        EditChunk { old_string: old.into(), new_string: new.into(), replace_all, ..Default::default() }
    }

    /// Lines are counted from 1 and the last one is included: the model reads
    /// the file with those numbers and names them back.
    #[test]
    fn an_edit_can_name_its_lines() {
        let text = "one\ntwo\nthree\nfour\n";
        let edit = EditChunk {
            start_line: Some(2),
            end_line: Some(3),
            new_string: "TWO\nTHREE".into(),
            ..Default::default()
        };
        let (out, applied) = apply_edits("f", text.into(), &[edit]).unwrap();
        assert_eq!(out, "one\nTWO\nTHREE\nfour\n");
        assert_eq!(applied, 1);
    }

    /// One line is one edit: the range that names it.
    #[test]
    fn a_single_line_can_be_replaced() {
        let text = "one\ntwo\nthree\n";
        let edit = EditChunk { start_line: Some(3), end_line: Some(3), new_string: "THREE".into(), ..Default::default() };
        let (out, _) = apply_edits("f", text.into(), &[edit]).unwrap();
        assert_eq!(out, "one\ntwo\nTHREE\n");
    }

    /// A line that is not in the file is refused, not silently guessed at.
    #[test]
    fn lines_that_are_not_in_the_file_are_refused() {
        let text = "one\ntwo\n";
        let edit = EditChunk { start_line: Some(5), end_line: Some(6), new_string: "x".into(), ..Default::default() };
        let err = apply_edits("f", text.into(), &[edit]).unwrap_err().to_string();
        assert!(err.contains("not in"), "{err}");
        let zero = EditChunk { start_line: Some(0), new_string: "x".into(), ..Default::default() };
        assert!(apply_edits("f", text.into(), &[zero]).is_err(), "lines are counted from 1");
    }

    /// A regular expression, with the matched part put back.
    #[test]
    fn a_regular_expression_can_replace_and_keep_the_groups() {
        let text = "let a = 1;\nlet b = 2;\n";
        let edit = EditChunk {
            old_string: r"let (\w) = (\d);".into(),
            new_string: "let $1 = $2 + 1;".into(),
            regex: true,
            replace_all: true,
            ..Default::default()
        };
        let (out, applied) = apply_edits("f", text.into(), &[edit]).unwrap();
        assert_eq!(out, "let a = 1 + 1;\nlet b = 2 + 1;\n");
        assert_eq!(applied, 2);
    }

    /// One match is replaced; the groups go back where the replacement says.
    #[test]
    fn a_regular_expression_replaces_one_match() {
        let text = "value = 1;\n";
        let edit = EditChunk {
            old_string: r"value = (\d);".into(),
            new_string: "value = $1 + 1;".into(),
            regex: true,
            ..Default::default()
        };
        let (out, applied) = apply_edits("f", text.into(), &[edit]).unwrap();
        assert_eq!(out, "value = 1 + 1;\n");
        assert_eq!(applied, 1);
    }

    /// A pattern that matches many times is refused unless it says so.
    #[test]
    fn a_pattern_that_matches_many_times_needs_replace_all() {
        let text = "x\nx\n";
        let edit = EditChunk { old_string: "x".into(), new_string: "y".into(), regex: true, ..Default::default() };
        let err = apply_edits("f", text.into(), &[edit]).unwrap_err().to_string();
        assert!(err.contains("replace_all"), "{err}");
        let all = EditChunk { old_string: "x".into(), new_string: "y".into(), regex: true, replace_all: true, ..Default::default() };
        let (out, applied) = apply_edits("f", text.into(), &[all]).unwrap();
        assert_eq!(out, "y\ny\n");
        assert_eq!(applied, 2);
    }

    /// Several cursors: the line numbers count the file as it was, so an edit
    /// that changes the lines before another does not move it.
    #[test]
    fn several_cursors_do_not_move_each_other() {
        let text = "one\ntwo\nthree\nfour\n";
        let edits = [
            EditChunk { start_line: Some(1), end_line: Some(1), new_string: "ONE\nONE-AND-A-HALF".into(), ..Default::default() },
            EditChunk { start_line: Some(4), end_line: Some(4), new_string: "FOUR".into(), ..Default::default() },
        ];
        let (out, applied) = apply_edits("f", text.into(), &edits).unwrap();
        assert_eq!(out, "ONE\nONE-AND-A-HALF\ntwo\nthree\nFOUR\n");
        assert_eq!(applied, 2);
    }

    /// Two edits over the same text would each overwrite the other, and the
    /// one applied later would win while the other was lost without a word.
    /// The file was left in a state nobody asked for, and the model was told
    /// both edits were applied. They are refused instead.
    #[test]
    fn two_edits_over_the_same_text_are_refused() {
        let text = "x = foo()\n";
        let edits = [
            EditChunk { old_string: "foo".into(), new_string: "bar".into(), ..Default::default() },
            EditChunk { old_string: "foo()".into(), new_string: "qux()".into(), ..Default::default() },
        ];
        let err = apply_edits("f", text.into(), &edits).unwrap_err().to_string();
        assert!(err.contains("cover the same part"), "{err}");
        assert!(err.contains("edit 1 and edit 2"), "the model must know which two: {err}");
        assert!(err.contains("line 1"), "the model must know where: {err}");
    }

    /// The same text twice is the same conflict, and it used to cut the file
    /// in half: "one" replaced by "A" and then "one" by "B" left "Awo".
    #[test]
    fn two_edits_over_the_same_words_are_refused() {
        let text = "one\ntwo\n";
        let edits = [
            EditChunk { old_string: "one".into(), new_string: "A".into(), ..Default::default() },
            EditChunk { old_string: "one".into(), new_string: "B".into(), ..Default::default() },
        ];
        let err = apply_edits("f", text.into(), &edits).unwrap_err().to_string();
        assert!(err.contains("cover the same part"), "{err}");
    }

    /// The same text inside one edit is not a conflict: `replace_all` means
    /// every occurrence, and that has to keep working.
    #[test]
    fn one_edit_over_many_places_is_not_a_conflict() {
        let text = "x\nx\n";
        let edit = EditChunk {
            old_string: "x".into(),
            new_string: "y".into(),
            replace_all: true,
            ..Default::default()
        };
        let (out, applied) = apply_edits("f", text.into(), &[edit]).unwrap();
        assert_eq!(out, "y\ny\n");
        assert_eq!(applied, 2);
    }

    /// A line and a word inside it are a conflict too, and the same one: the
    /// word's place is inside the line's.
    #[test]
    fn a_line_and_a_word_inside_it_are_refused() {
        let text = "one\ntwo\nthree\n";
        let edits = [
            EditChunk { start_line: Some(1), end_line: Some(2), new_string: "ONE TWO".into(), ..Default::default() },
            EditChunk { old_string: "two".into(), new_string: "TWO".into(), ..Default::default() },
        ];
        let err = apply_edits("f", text.into(), &edits).unwrap_err().to_string();
        assert!(err.contains("cover the same part"), "{err}");
    }

    /// Edits that do not touch each other still go through as several
    /// cursors: this is the case the check must not break.
    #[test]
    fn edits_that_do_not_touch_each_other_are_still_applied() {
        let text = "one\ntwo\nthree\n";
        let edits = [
            EditChunk { old_string: "one".into(), new_string: "ONE".into(), ..Default::default() },
            EditChunk { old_string: "three".into(), new_string: "THREE".into(), ..Default::default() },
        ];
        let (out, applied) = apply_edits("f", text.into(), &edits).unwrap();
        assert_eq!(out, "ONE\ntwo\nTHREE\n");
        assert_eq!(applied, 2);
    }

    /// The order the model lists the edits in says nothing about where in the
    /// file they are. A model that lists them bottom-up used to make the tool
    /// write over the wrong bytes: the offsets were right for the text as it
    /// was, but they were applied in the order of the list.
    #[test]
    fn edits_listed_bottom_up_are_applied_in_text_order() {
        let text = "one\ntwo\nthree\n";
        // Bottom-up, and the first edit makes the file longer: applied in the
        // order of the list, the second edit would land three bytes too far.
        let edits = [
            EditChunk { old_string: "three".into(), new_string: "3".into(), ..Default::default() },
            EditChunk { old_string: "one".into(), new_string: "ONE-TWO".into(), ..Default::default() },
        ];
        let (out, applied) = apply_edits("f", text.into(), &edits).unwrap();
        assert_eq!(out, "ONE-TWO\ntwo\n3\n");
        assert_eq!(applied, 2);
    }

    /// The same edits, the other way round: the answer must not depend on the
    /// order of the list.
    #[test]
    fn the_order_of_the_list_does_not_change_the_result() {
        let text = "one\ntwo\nthree\n";
        let bottom_up = [
            EditChunk { old_string: "three".into(), new_string: "3".into(), ..Default::default() },
            EditChunk { old_string: "one".into(), new_string: "ONE-TWO".into(), ..Default::default() },
        ];
        let top_down = [
            EditChunk { old_string: "one".into(), new_string: "ONE-TWO".into(), ..Default::default() },
            EditChunk { old_string: "three".into(), new_string: "3".into(), ..Default::default() },
        ];
        let (a, _) = apply_edits("f", text.into(), &bottom_up).unwrap();
        let (b, _) = apply_edits("f", text.into(), &top_down).unwrap();
        assert_eq!(a, b);
    }

    /// Edits by line number, listed bottom-up: the same rule applies.
    #[test]
    fn lines_listed_bottom_up_are_applied_in_text_order() {
        let text = "one\ntwo\nthree\nfour\n";
        let edits = [
            EditChunk { start_line: Some(4), end_line: Some(4), new_string: "FOUR".into(), ..Default::default() },
            EditChunk { start_line: Some(1), end_line: Some(1), new_string: "ONE\nONE-AND-A-HALF".into(), ..Default::default() },
        ];
        let (out, applied) = apply_edits("f", text.into(), &edits).unwrap();
        assert_eq!(out, "ONE\nONE-AND-A-HALF\ntwo\nthree\nFOUR\n");
        assert_eq!(applied, 2);
    }

    /// The file is replaced, not written over: a reader never sees half of the
    /// new text, and a failure cannot leave a truncated file behind.
    #[test]
    #[cfg(unix)]
    fn a_written_file_is_replaced_in_one_step() {
        use std::os::unix::fs::MetadataExt;
        let dir = tempdir();
        let file = dir.join("a.txt");
        std::fs::write(&file, "one\n").unwrap();
        let before = std::fs::metadata(&file).unwrap().ino();
        write_file(&dir, "a.txt", "two\n").unwrap();
        let after = std::fs::metadata(&file).unwrap().ino();
        assert_ne!(before, after, "the file was written in place instead of being replaced");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "two\n");
    }

    /// A write that fails leaves nothing of its own behind.
    #[test]
    fn a_failed_write_leaves_no_temporary_file_behind() {
        let dir = tempdir();
        // A folder where the file should be: the rename cannot replace it.
        let file = dir.join("a.txt");
        std::fs::create_dir(&file).unwrap();
        let err = write_atomic(&file, "content").unwrap_err();
        assert!(err.raw_os_error().is_some(), "the failure must be the system's: {err}");
        assert!(file.is_dir(), "the folder was replaced by a file");
        let leftovers: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|name| name != "a.txt")
            .collect();
        assert!(leftovers.is_empty(), "a temporary file was left behind: {leftovers:?}");
    }

    /// A file the owner made read-only is not replaced: the rename would
    /// replace it whatever its permissions say.
    #[test]
    #[cfg(unix)]
    fn a_read_only_file_is_not_replaced() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempdir();
        let file = dir.join("a.txt");
        std::fs::write(&file, "one\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o444)).unwrap();
        let err = write_atomic(&file, "two\n").unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied, "{err}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "one\n");
        // The permissions are kept when the write does go through.
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        write_atomic(&file, "two\n").unwrap();
        let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755, "the file lost its permissions");
    }

    /// A link to a file that does not exist yet must not be quietly replaced
    /// by a regular file: the link is the owner's setup, and where it points
    /// is not this call's to decide.
    #[test]
    #[cfg(unix)]
    fn a_dangling_symlink_is_refused_not_replaced() {
        let dir = tempdir();
        let link = dir.join("latest");
        std::os::unix::fs::symlink("releases/gone", &link).unwrap();
        let err = write_atomic(&link, "x").unwrap_err().to_string();
        assert!(err.contains("symlink"), "{err}");
        // The link itself is untouched, and nothing was dropped in its place.
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "the link was replaced");
        assert!(!std::fs::metadata(&link).is_ok(), "a regular file appeared where the link stood");
    }

    /// A name long enough that the temporary sibling's name would not fit
    /// NAME_MAX: the write still happens, cut to a hint.
    #[test]
    fn a_file_with_a_very_long_name_is_still_written() {
        let dir = tempdir();
        // Legal on the filesystem (under NAME_MAX), but a temporary sibling
        // carrying the whole name would not be.
        let name = format!("{}.txt", "n".repeat(240));
        let file = dir.join(&name);
        std::fs::write(&file, "one\n").unwrap();
        write_atomic(&file, "two\n").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "two\n");
        let files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(files.len(), 1, "a temporary file was left behind: {files:?}");
    }

    /// Nothing of a failed batch is left changed: not the files written
    /// before the failure, and not the file whose write failed.
    #[test]
    fn a_batch_that_fails_leaves_every_file_as_it_was() {
        let dir = tempdir();
        let first = dir.join("first.txt");
        let blocked = dir.join("blocked.txt");
        std::fs::write(&first, "old first\n").unwrap();
        std::fs::write(&blocked, "old blocked\n").unwrap();

        let planned = plan_edits(
            &dir,
            &[
                ("first.txt".into(), vec![chunk("old first", "new first", false)]),
                ("blocked.txt".into(), vec![chunk("old blocked", "new blocked", false)]),
            ],
        )
        .unwrap();
        // A folder where the second file was read: no write gets through that.
        std::fs::remove_file(&blocked).unwrap();
        std::fs::create_dir(&blocked).unwrap();
        let err = write_planned(&planned).unwrap_err().to_string();

        assert!(err.contains("blocked.txt"), "{err}");
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "old first\n", "the first file was not put back");
        assert!(blocked.is_dir(), "nothing was written in place of the folder");
        let leftovers: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|name| name != "first.txt" && name != "blocked.txt")
            .collect();
        assert!(leftovers.is_empty(), "a temporary file was left behind: {leftovers:?}");
    }

    #[test]
    fn a_file_that_is_not_there_names_the_one_that_is() {
        // The scenario `docs/tool-calling.md` measures: handed a bare "no such
        // file", a small model explains it in prose and leaves the next step to
        // the user. Handed the near miss, it calls again.
        let dir = tempdir();
        write_file(&dir, "src/config.rs", "x").unwrap();
        let err = read_file(&dir, "src/confg.rs", 0, 10).unwrap_err().to_string();
        assert!(err.contains("no such file"), "{err}");
        assert!(err.contains("did you mean src/config.rs"), "{err}");
        assert!(!err.contains("os error"), "the raw io error says nothing the model can use: {err}");
    }

    #[test]
    fn a_file_with_nearby_name_but_no_near_match_is_not_a_typo() {
        let dir = tempdir();
        write_file(&dir, "src/config.rs", "x").unwrap();
        let err = read_file(&dir, "src/completely_different.rs", 0, 10).unwrap_err().to_string();
        assert!(err.contains("no such file"), "{err}");
        assert!(!err.contains("did you mean"), "a different file is not a misspelling: {err}");
    }

    #[test]
    fn the_suggestion_keeps_the_shape_the_model_wrote() {
        let dir = tempdir();
        write_file(&dir, "README.md", "x").unwrap();
        for written in ["READM.md", "./READM.md"] {
            let err = read_file(&dir, written, 0, 10).unwrap_err().to_string();
            assert!(err.contains("did you mean"), "{written}: {err}");
            let shape: &str = match written {
                "READM.md" => "README.md",
                "./READM.md" => "./README.md",
                _ => unreachable!(),
            };
            assert!(err.contains(shape), "{written}: {err}");
        }
    }

    #[test]
    fn a_directory_nobody_wrote_has_nothing_to_suggest() {
        let dir = tempdir();
        let err = read_file(&dir, "nothing-here.rs", 0, 10).unwrap_err().to_string();
        assert_eq!(err, "read nothing-here.rs: no such file");
    }

    #[test]
    fn an_edit_of_a_misspelled_file_says_which_one_it_meant() {
        let dir = tempdir();
        write_file(&dir, "lib.rs", "fn a() {}").unwrap();
        let err = edit_file(&dir, "lib.rss", &[chunk("fn a() {}", "fn b() {}", false)]).unwrap_err().to_string();
        assert!(err.contains("did you mean lib.rs"), "{err}");
    }

    #[test]
    fn an_edit_keeps_a_crlf_file_in_crlf() {
        let dir = tempdir();
        write_file(&dir, "w.txt", "one\r\ntwo\r\nthree\r\n").unwrap();
        edit_file(&dir, "w.txt", &[chunk("one\ntwo", "ONE\nTWO\nextra", false)]).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("w.txt")).unwrap(), "ONE\r\nTWO\r\nextra\r\nthree\r\n");
        // An LF file stays LF.
        write_file(&dir, "u.txt", "a\nb\n").unwrap();
        edit_file(&dir, "u.txt", &[chunk("a", "a\nx", false)]).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("u.txt")).unwrap(), "a\nx\nb\n");
    }

    #[test]
    fn a_block_found_twice_by_the_tolerant_match_is_counted_not_lost() {
        let dir = tempdir();
        write_file(&dir, "d.txt", "x = 1\r\ny = 2\r\nz\r\nx = 1\r\ny = 2\r\n").unwrap();
        let err = edit_file(&dir, "d.txt", &[chunk("x = 1\ny = 2", "q", false)]).unwrap_err().to_string();
        assert!(err.contains("2 times"), "{err}");
        edit_file(&dir, "d.txt", &[chunk("x = 1\ny = 2", "q", true)]).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("d.txt")).unwrap(), "q\r\nz\r\nq\r\n");
    }

    #[test]
    fn a_byte_order_mark_neither_hides_line_one_nor_is_lost() {
        let dir = tempdir();
        write_file(&dir, "p.cs", "\u{feff}using A;\r\nusing B;\r\nclass C {}\r\n").unwrap();
        edit_file(&dir, "p.cs", &[chunk("using A;\nusing B;", "using A;\nusing B;\nusing D;", false)]).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("p.cs")).unwrap(), "\u{feff}using A;\r\nusing B;\r\nusing D;\r\nclass C {}\r\n");
    }

    #[test]
    fn a_huge_limit_reads_to_the_end_instead_of_overflowing() {
        let dir = tempdir();
        write_file(&dir, "l.txt", "one\ntwo\n").unwrap();
        assert!(read_file(&dir, "l.txt", 1, usize::MAX).unwrap().contains("two"));
    }

    #[test]
    fn read_write_edit_roundtrip() {
        let dir = tempdir();
        write_file(&dir, "a.txt", "one\ntwo\nthree\n").unwrap();

        let text = read_file(&dir, "a.txt", 0, 2000).unwrap();
        assert!(text.contains("     1\tone"));
        let sliced = read_file(&dir, "a.txt", 1, 1).unwrap();
        assert!(sliced.contains("two"));
        assert!(!sliced.contains("one"));

        edit_file(
            &dir,
            "a.txt",
            &[EditChunk { old_string: "two".into(), new_string: "dos".into(), replace_all: false, ..Default::default() }],
        )
        .unwrap();
        assert!(std::fs::read_to_string(dir.join("a.txt")).unwrap().contains("dos"));

        let err = edit_file(
            &dir,
            "a.txt",
            &[EditChunk { old_string: "zzz".into(), new_string: "y".into(), replace_all: false, ..Default::default() }],
        )
        .unwrap_err();
        assert!(err.to_string().contains("not found"));

        std::fs::write(dir.join("a.txt"), "x x x\n").unwrap();
        let err = edit_file(
            &dir,
            "a.txt",
            &[EditChunk { old_string: "x".into(), new_string: "y".into(), replace_all: false, ..Default::default() }],
        )
        .unwrap_err();
        assert!(err.to_string().contains("3 times"));
    }

    #[test]
    fn edit_file_applies_edits_in_sequence() {
        let dir = tempdir();
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();

        edit_file(
            &dir,
            "a.txt",
            &[
                EditChunk { old_string: "one".into(), new_string: "two".into(), replace_all: false, ..Default::default() },
                EditChunk { old_string: "two".into(), new_string: "three".into(), replace_all: false, ..Default::default() },
            ],
        )
        .unwrap();

        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "three\n");
    }

    #[test]
    fn batch_edit_rolls_back_files_written_before_a_later_write_fails() {
        let dir = tempdir();
        let first = dir.join("first.txt");
        let blocked = dir.join("blocked.txt");
        std::fs::write(&first, "old first\n").unwrap();
        std::fs::write(&blocked, "old blocked\n").unwrap();

        let planned = plan_edits(
            &dir,
            &[
                ("first.txt".into(), vec![chunk("old first", "new first", false)]),
                ("blocked.txt".into(), vec![chunk("old blocked", "new blocked", false)]),
            ],
        )
        .unwrap();
        let err = write_planned_with(&planned, |target| {
            if target.path == "blocked.txt" {
                Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "write blocked"))
            } else {
                write_atomic_checked(&target.file, &target.new, || target.verify_original())
            }
        }).unwrap_err().to_string();

        assert!(err.contains("blocked.txt") && err.contains("rolled back 1 earlier file(s)"), "{err}");
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "old first\n");
        assert_eq!(std::fs::read_to_string(&blocked).unwrap(), "old blocked\n");
    }

    #[test]
    fn a_changed_batch_target_is_not_overwritten_or_rolled_back() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first.txt");
        let changed = dir.path().join("changed.txt");
        std::fs::write(&first, "one\n").unwrap();
        std::fs::write(&changed, "two\n").unwrap();
        let planned = plan_edits(dir.path(), &[
            ("first.txt".into(), vec![chunk("one", "ONE", false)]),
            ("changed.txt".into(), vec![chunk("two", "TWO", false)]),
        ]).unwrap();
        std::fs::write(&changed, "someone else's edit\n").unwrap();
        let err = write_planned(&planned).unwrap_err().to_string();
        assert!(err.contains("nothing was changed") && err.contains("changed.txt"), "{err}");
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "one\n");
        assert_eq!(std::fs::read_to_string(&changed).unwrap(), "someone else's edit\n");
    }

    #[test]
    #[cfg(unix)]
    fn replacing_a_file_with_identical_bytes_invalidates_a_prepared_edit() {
        use std::os::unix::fs::MetadataExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "one\n").unwrap();
        let planned = plan_edits(dir.path(), &[("a.txt".into(), vec![chunk("one", "ONE", false)])]).unwrap();
        let before = std::fs::metadata(&file).unwrap().ino();
        let replacement = dir.path().join("replacement");
        std::fs::write(&replacement, "one\n").unwrap();
        std::fs::rename(&replacement, &file).unwrap();
        assert_ne!(before, std::fs::metadata(&file).unwrap().ino());
        assert!(write_planned(&planned).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "one\n");
    }

    #[test]
    #[cfg(unix)]
    fn a_retargeted_symlink_invalidates_the_prepared_batch() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "one\n").unwrap();
        std::fs::write(dir.path().join("b.txt"), "other\n").unwrap();
        let alias = dir.path().join("alias.txt");
        std::os::unix::fs::symlink("a.txt", &alias).unwrap();
        let planned = plan_edits(dir.path(), &[("alias.txt".into(), vec![chunk("one", "ONE", false)])]).unwrap();
        std::fs::remove_file(&alias).unwrap();
        std::os::unix::fs::symlink("b.txt", &alias).unwrap();
        assert!(write_planned(&planned).is_err());
        assert_eq!(std::fs::read_to_string(dir.path().join("a.txt")).unwrap(), "one\n");
        assert_eq!(std::fs::read_to_string(&alias).unwrap(), "other\n");
    }

    #[test]
    fn rollback_leaves_external_changes_and_the_failed_target_alone() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first.txt");
        let failed = dir.path().join("failed.txt");
        std::fs::write(&first, "one\n").unwrap();
        std::fs::write(&failed, "two\n").unwrap();
        let planned = plan_edits(dir.path(), &[
            ("first.txt".into(), vec![chunk("one", "ONE", false)]),
            ("failed.txt".into(), vec![chunk("two", "TWO", false)]),
        ]).unwrap();
        let err = write_planned_with(&planned, |target| {
            if target.path == "failed.txt" {
                std::fs::write(&first, "external first\n")?;
                std::fs::write(&failed, "external failed\n")?;
                Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "blocked"))
            } else {
                write_atomic_checked(&target.file, &target.new, || target.verify_original())
            }
        }).unwrap_err().to_string();
        assert!(err.contains("not restored"), "{err}");
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "external first\n");
        assert_eq!(std::fs::read_to_string(&failed).unwrap(), "external failed\n");
    }

    #[test]
    fn a_noop_edit_does_not_replace_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "one\n").unwrap();
        let planned = plan_edits(dir.path(), &[("a.txt".into(), vec![chunk("one", "one", false)])]).unwrap();
        let before = FileVersion::of(&std::fs::metadata(&file).unwrap());
        write_planned(&planned).unwrap();
        assert_eq!(FileVersion::of(&std::fs::metadata(&file).unwrap()), before);
    }

    #[test]
    fn a_batch_edit_that_does_not_fit_says_where_the_text_is_closest() {
        let dir = tempdir();
        write_file(&dir, "a.rs", "fn one() {}\n").unwrap();
        write_file(&dir, "b.rs", "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n").unwrap();
        let err = edit_files(
            &dir,
            &[
                ("a.rs".into(), vec![chunk("fn one() {}", "fn uno() {}", false)]),
                ("b.rs".into(), vec![chunk("pub fn add(a: u32, b: u32) -> u32 {", "x", false)]),
            ],
        )
        .unwrap_err()
        .to_string();
        assert!(err.starts_with("nothing was changed: b.rs"), "{err}");
        assert!(err.contains("closest line is 1"), "{err}");
        assert_eq!(std::fs::read_to_string(dir.join("a.rs")).unwrap(), "fn one() {}\n");
    }

    #[test]
    fn replacements_are_counted_as_made() {
        let (text, applied) = apply_edits("f", "a a b".into(), &[chunk("a", "x", true), chunk("b", "y", false)]).unwrap();
        assert_eq!((text.as_str(), applied), ("x x y", 3));
        let err = apply_edits("f.txt", "a a".into(), &[chunk("a", "x", false)]).unwrap_err().to_string();
        assert!(err.contains("2 times in f.txt"), "{err}");
        assert!(apply_edits("f", "a".into(), &[chunk("", "x", false)]).is_err());
    }

    #[test]
    #[cfg(unix)]
    fn batch_edit_treats_symlink_aliases_as_one_file() {
        let dir = tempdir();
        std::fs::write(dir.join("actual.txt"), "one\n").unwrap();
        std::os::unix::fs::symlink(dir.join("actual.txt"), dir.join("alias.txt")).unwrap();

        edit_files(
            &dir,
            &[
                (
                    "actual.txt".into(),
                    vec![EditChunk { old_string: "one".into(), new_string: "two".into(), replace_all: false, ..Default::default() }],
                ),
                (
                    "alias.txt".into(),
                    vec![EditChunk { old_string: "two".into(), new_string: "three".into(), replace_all: false, ..Default::default() }],
                ),
            ],
        )
        .unwrap();

        assert_eq!(std::fs::read_to_string(dir.join("actual.txt")).unwrap(), "three\n");
    }

    #[test]
    fn glob_and_grep_work() {
        let dir = tempdir();
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/code.rs"), "fn main() {}\nhello world\n").unwrap();
        std::fs::write(dir.join("top.txt"), "needle here\n").unwrap();

        let globs = glob_files(&dir, "**/*.rs").unwrap();
        assert!(globs.contains("code.rs"));

        let hits = grep(&dir, None, "hello", None, false).unwrap();
        assert!(hits.contains("sub/code.rs:2"));

        let hits = grep(&dir, None, "NEEDLE", Some("*.txt"), true).unwrap();
        assert!(hits.contains("top.txt:1"));
    }

    #[test]
    fn grep_answers_in_path_and_line_order_and_keeps_the_first_hits() {
        let dir = tempdir();
        std::fs::create_dir_all(dir.join("b")).unwrap();
        let hits = |n: usize| (1..=n).map(|i| format!("hit {i}\nmiss\n")).collect::<String>();
        for (name, n) in [("c.txt", 2), ("a.txt", 2), ("b/z.txt", 60), ("b/a.txt", 60), ("d.txt", 60), ("e.txt", 60)] {
            std::fs::write(dir.join(name), hits(n)).unwrap();
        }
        let out = grep(&dir, None, "^hit", None, false).unwrap();
        let lines: Vec<&str> = out.lines().collect();
        // The hits and the two notes that say where they stop.
        assert_eq!(lines.len(), MAX_GREP_HITS + 2);
        assert_eq!(&lines[..3], ["a.txt:1:hit 1", "a.txt:3:hit 2", "b/a.txt:1:hit 1"]);
        // Fifty per file at most, and the cap falls inside the last file.
        assert_eq!(lines.iter().filter(|l| l.starts_with("b/z.txt:")).count(), MAX_GREP_HITS_PER_FILE);
        assert_eq!(lines[MAX_GREP_HITS - 1], "e.txt:91:hit 46");
        assert!(out.contains("...[limit 200 reached]"), "the cap says its name: {out}");
        assert!(out.contains("...[limit 50 per file]"), "the per-file cap says its name: {out}");
        assert_eq!(grep(&dir, None, "^hit", None, false).unwrap(), out, "the same search gave another answer");
    }

    #[test]
    fn a_content_search_can_be_asked_for_inside_one_folder() {
        let dir = tempdir();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/a.rs"), "needle\n").unwrap();
        std::fs::write(dir.join("b.md"), "needle\n").unwrap();
        let out = grep(&dir, Some("src"), "needle", None, false).unwrap();
        assert!(out.contains("src/a.rs"), "{out}");
        assert!(!out.contains("b.md"), "the search left the folder it was given: {out}");
    }

    #[test]
    fn long_grep_hits_and_parallel_chunk_output_stay_bounded() {        let dir = tempfile::tempdir().unwrap();
        let long = format!("hit {}\n", "界".repeat(MAX_GREP_HIT_BYTES));
        let body = long.repeat(MAX_GREP_HITS_PER_FILE);
        for n in 0..GREP_CHUNK {
            std::fs::write(dir.path().join(format!("{n:02}.txt")), &body).unwrap();
        }
        let re = regex::Regex::new("^hit").unwrap();
        let found = grep_file(dir.path(), &dir.path().join("00.txt"), &re);
        assert!(found.byte_capped);
        assert!(found.hits.iter().all(|hit| hit.len() <= MAX_GREP_HIT_BYTES + 30));
        assert!(found.hits.iter().map(String::len).sum::<usize>() < crate::MAX_OUTPUT_BYTES + MAX_GREP_HIT_BYTES + 30);
        let out = grep(dir.path(), None, "^hit", None, false).unwrap();
        assert!(out.len() < crate::MAX_OUTPUT_BYTES + 300);
        assert!(out.contains("truncated"));
        assert!(out.starts_with("00.txt:1:hit"), "path order changed");
    }

    #[test]
    fn a_search_that_asks_for_one_file_only_can_still_say_its_cap() {
        let dir = tempdir();
        let hits = (1..=50).map(|i| format!("hit {i}\nmiss\n")).collect::<String>();
        std::fs::write(dir.join("a.txt"), &hits).unwrap();
        std::fs::write(dir.join("b.txt"), &hits).unwrap();
        let out = grep(&dir, None, "^hit", None, false).unwrap();
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 2 * MAX_GREP_HITS_PER_FILE + 1, "{out}");
        assert!(out.contains("...[limit 50 per file]"), "{out}");
        assert!(!out.contains("...[limit 200"), "the total cap was not hit: {out}");
    }

    #[test]
    #[cfg(unix)]
    fn searches_do_not_follow_a_directory_symlink_outside_the_project() {
        let dir = tempdir();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), "outside-only-marker\n").unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.join("linked-outside")).unwrap();

        assert_eq!(grep(&dir, None, "outside-only-marker", None, false).unwrap(), "no matches");
        assert!(!glob_files(&dir, "**/*").unwrap().contains("secret.txt"));
        // The same rule as `grep`: a symlink out of the project is not
        // followed, so the file behind it is not part of the project.
        assert!(!glob_files(&dir, "linked-outside/*.txt").unwrap().contains("secret.txt"));
    }

    #[test]
    fn a_glob_pattern_that_climbs_out_of_the_project_finds_nothing() {
        let dir = tempdir();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), "secret\n").unwrap();
        let pattern = format!("../{}/secret.txt", outside.path().file_name().unwrap().to_string_lossy());
        let out = glob_files(&dir, &pattern).unwrap();
        assert!(!out.contains("secret.txt"), "the project filter was switched off: {out}");
    }

    #[test]
    fn list_dir_marks_directories() {
        let dir = tempdir();
        std::fs::create_dir_all(dir.join("inner")).unwrap();
        std::fs::write(dir.join("f.txt"), "x").unwrap();
        let out = list_dir(&dir, ".").unwrap();
        assert!(out.contains("inner/"));
        assert!(out.lines().all(|l| l != "f.txt/"));
    }

    #[test]
    fn line_numbers_copied_from_read_file_still_match() {
        let text = "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n";
        let copied = "     1\tpub fn add(a: i32, b: i32) -> i32 {\n     2\t    a + b";
        match find_actual_string(text, copied) {
            MatchResult::Found(found, _) => assert_eq!(found, "pub fn add(a: i32, b: i32) -> i32 {\n    a + b"),
            _ => panic!("expected MatchResult::Found"),
        }
    }

    #[test]
    fn loose_match_with_multiple_distinct_indents_reports_ambiguous_count() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("a.rs"),
            "fn a() {\n    if ok {\n        work();\n    }\n}\nfn b() {\n        if ok {\n            work();\n        }\n}\n",
        )
        .unwrap();
        let err = edit_file(dir.path(), "a.rs", &[chunk("if ok {\n    work();\n}", "done();", false)])
            .unwrap_err()
            .to_string();
        assert!(err.contains("matches 2 times"), "expected ambiguous match count, got: {err}");
        assert!(!err.contains("not found"), "must not lie 'not found': {err}");
    }

    #[test]
    fn glob_skips_skipped_dirs_and_respects_gitignore() {
        let dir = tempdir();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join("target/debug")).unwrap();
        std::fs::create_dir_all(dir.join(".git/objects")).unwrap();
        std::fs::create_dir_all(dir.join("ignored_dir")).unwrap();
        std::fs::write(dir.join(".gitignore"), "*.log\nignored_dir/\n").unwrap();
        std::fs::write(dir.join("src/main.rs"), "fn main() {}").unwrap();
        std::fs::write(dir.join("target/debug/gen.rs"), "fn gen() {}").unwrap();
        std::fs::write(dir.join(".git/objects/x.rs"), "x").unwrap();
        std::fs::write(dir.join("app.log"), "log").unwrap();
        std::fs::write(dir.join("ignored_dir/secret.rs"), "s").unwrap();

        let rs = glob_files(&dir, "**/*.rs").unwrap();
        assert!(rs.contains("main.rs"), "{rs}");
        assert!(!rs.contains("gen.rs"), "target/ was not skipped: {rs}");
        assert!(!rs.contains(".git"), ".git/ was not skipped: {rs}");
        assert!(!rs.contains("secret.rs"), "ignored_dir/ was not skipped: {rs}");

        let all = glob_files(&dir, "**/*").unwrap();
        assert!(!all.contains("app.log"), "*.log in .gitignore was not skipped: {all}");
    }

    #[test]
    fn a_missing_old_string_points_at_the_closest_line() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lib.rs"), "use std::io;\n\npub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n").unwrap();
        let edits = [EditChunk { old_string: "pub fn add(a: u32, b: u32) -> u32 {".into(), new_string: "x".into(), replace_all: false, ..Default::default() }];
        let err = edit_file(dir.path(), "lib.rs", &edits).unwrap_err().to_string();
        assert!(err.contains("closest line is 3: `pub fn add(a: i32, b: i32) -> i32 {`"), "{err}");
    }

    #[test]
    fn an_edit_lands_even_when_the_model_lost_the_indentation() {
        // Measured: models routinely send `if media:` with 4 spaces for a line
        // the file indents by 8, or drop a method's indent entirely. Refusing
        // the edit over layout sends the model round again for nothing.
        let dir = tempfile::tempdir().unwrap();
        let body = "async def handle(self):\n        if media:\n            return await send(event)\n";
        std::fs::write(dir.path().join("a.py"), body).unwrap();

        let under_indented = "    if media:\n        return await send(event)";
        edit_file(dir.path(), "a.py", &[chunk(under_indented, "if media:\n    return None", false)]).unwrap();

        let no_indent = "async def handle(self):";
        edit_file(dir.path(), "a.py", &[chunk(no_indent, "async def handle(self, q):", false)]).unwrap();

        let out = std::fs::read_to_string(dir.path().join("a.py")).unwrap();
        assert_eq!(out, "async def handle(self, q):\n        if media:\n            return None\n");
    }

    #[test]
    fn a_loose_match_reindents_every_line_the_edit_adds() {
        // The model dropped the indent on both sides and added a line. That line
        // used to keep its own zero indent and land outside the block.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.py"), "def f():\n    if media:\n        return 1\n").unwrap();
        edit_file(
            dir.path(),
            "a.py",
            &[chunk("if media:\n    return 1", "if media:\n    return 1\nreturn 2", false)],
        )
        .unwrap();
        let out = std::fs::read_to_string(dir.path().join("a.py")).unwrap();
        assert_eq!(out, "def f():\n    if media:\n        return 1\n    return 2\n");
    }

    #[test]
    fn a_loose_replacement_keeps_inserted_nested_blocks_and_new_dedents() {
        let old = "def f():\n    if ready:\n        work()\n        finish()\n    after()\n";
        let edit = chunk(
            "if ready:\n    work()\n    finish()\nafter()",
            "if ready:\n    if retry:\n        work()\n    finish()\nafter()",
            false,
        );
        let (out, _) = apply_edits("a.py", old.into(), &[edit]).unwrap();
        assert_eq!(out, "def f():\n    if ready:\n        if retry:\n            work()\n        finish()\n    after()\n");
    }

    #[test]
    fn a_loose_replacement_preserves_tab_relative_indentation_and_crlf() {
        let old = "def f():\r\n\tif ready:\r\n\t\twork()\r\n\t\tafter()\r\n";
        let edit = chunk("if ready:\n\twork()\n\tafter()", "if ready:\n\tif retry:\n\t\twork()\n\tafter()", false);
        let (out, _) = apply_edits("a.py", old.into(), &[edit]).unwrap();
        assert_eq!(out, "def f():\r\n\tif ready:\r\n\t\tif retry:\r\n\t\t\twork()\r\n\t\tafter()\r\n");
        assert_eq!(with_file_indent("\u{2003}a\n\u{2003}\u{2003}b\n", &[" ".into()]), " a\n \u{2003}b\n");
    }

    #[test]
    fn losing_the_indentation_does_not_make_a_match_ambiguous() {
        // Tolerance must not turn into a guess: two lines differing only by
        // indentation are still two, and the count is what asks for context.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.rs"), "fn a() {\n    call();\n}\nfn b() {\n    call();\n}\n").unwrap();
        let err = edit_file(dir.path(), "a.rs", &[chunk("call();", "call(1);", false)]).unwrap_err().to_string();
        assert!(err.contains("matches 2 times"), "{err}");
    }

    #[test]
    fn an_invented_keyword_is_named_rather_than_guessed_at() {
        // Measured: `pub plan: Vec<..>` sent against a field the file declares
        // without `pub`. No tolerance can absorb that, so the error has to say
        // what was wrong instead of only "copy it exactly".
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("goal.rs"), "struct S {\n    plan: Vec<PlanStep>,\n}\n").unwrap();
        let err = edit_file(dir.path(), "goal.rs", &[chunk("    pub plan: Vec<PlanStep>,", "    pub plan: Vec<Step>,", false)])
            .unwrap_err()
            .to_string();
        assert!(err.contains("closest line is 2: `    plan: Vec<PlanStep>,`"), "{err}");
        assert!(err.contains("`pub` on a line the file has without it"), "{err}");
    }

    #[test]
    fn a_different_line_is_not_reported_as_a_word_mistake() {
        // The word hint is only for near misses; on an unrelated line it would
        // be noise, and the closest-line hint already answers it.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.rs"), "fn a() {\n    let x = compute(1, 2);\n}\n").unwrap();
        let err = edit_file(dir.path(), "a.rs", &[chunk("    let x = totally_different(9);", "y", false)]).unwrap_err().to_string();
        assert!(!err.contains("You wrote"), "{err}");
    }

    #[test]
    fn apply_edits_is_pure_and_validates() {
        let (out, _) = apply_edits("f", "one\ntwo\n".into(), &[chunk("two", "dos", false)]).unwrap();
        assert_eq!(out, "one\ndos\n");
        assert!(apply_edits("f", "abc".into(), &[chunk("zzz", "y", false)]).is_err());
        assert_eq!(apply_edits("f", "a".repeat(10), &[]).unwrap(), ("a".repeat(10), 0));
    }

    #[test]
    fn long_lines_are_drained_without_retaining_them() {
        let input = b"abcdefghijklmnop\nnext\n";
        let mut reader = std::io::BufReader::with_capacity(3, &input[..]);
        let mut line = Vec::new();
        assert_eq!(read_line_capped(&mut reader, &mut line, 5).unwrap(), (17, true));
        assert_eq!(line, b"abcde");
        line.clear();
        assert_eq!(read_line_capped(&mut reader, &mut line, 5).unwrap(), (5, false));
        assert_eq!(line, b"next\n");
    }

    #[test]
    fn long_read_lines_and_large_windows_have_a_byte_cap() {
        let dir = tempfile::tempdir().unwrap();
        let long = format!("{}\nshort\n", "a".repeat(crate::MAX_OUTPUT_BYTES + 100));
        std::fs::write(dir.path().join("long.txt"), long).unwrap();
        let out = read_file(dir.path(), "long.txt", 0, 1).unwrap();
        assert!(out.len() < crate::MAX_OUTPUT_BYTES + 200, "{} bytes retained", out.len());
        assert!(out.contains("truncated"));
        assert_eq!(read_file(dir.path(), "long.txt", 1, 1).unwrap(), "     2\tshort\n");
        let many = "row\n".repeat(crate::MAX_OUTPUT_BYTES);
        std::fs::write(dir.path().join("many.txt"), many).unwrap();
        let out = read_file(dir.path(), "many.txt", 0, usize::MAX).unwrap();
        assert!(out.len() < crate::MAX_OUTPUT_BYTES + 200);
        assert!(out.contains("truncated"));
    }

    #[test]
    fn a_capped_read_can_end_inside_utf8_without_claiming_the_file_is_binary() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("utf8.txt"), "界".repeat(crate::MAX_OUTPUT_BYTES / 3 + 5)).unwrap();
        let out = read_file(dir.path(), "utf8.txt", 0, 1).unwrap();
        assert!(out.contains("界") && out.contains("truncated"));
    }

    #[test]
    fn a_window_of_a_file_is_read_without_reading_the_rest() {
        let dir = tempdir();
        let lines: String = (1..=5000).map(|n| format!("line {n}\n")).collect();
        std::fs::write(dir.join("big.txt"), &lines).unwrap();

        let window = read_file(&dir, "big.txt", 10, 3).unwrap();
        assert_eq!(window, "    11\tline 11\n    12\tline 12\n    13\tline 13\n");
        // Numbering counts from the start of the file, not from the window.
        assert!(read_file(&dir, "big.txt", 4999, 5).unwrap().contains("  5000\tline 5000"));
        assert_eq!(read_file(&dir, "big.txt", 9000, 5).unwrap(), "(empty or past end of file)");
    }

    #[test]
    fn line_endings_and_a_last_line_without_one_read_the_same() {
        let dir = tempdir();
        std::fs::write(dir.join("crlf.txt"), "one\r\ntwo\r\nthree").unwrap();
        let text = read_file(&dir, "crlf.txt", 0, 10).unwrap();
        assert_eq!(text, "     1\tone\n     2\ttwo\n     3\tthree\n");
    }

    #[test]
    fn a_file_that_is_not_text_says_so_instead_of_talking_about_utf_8() {
        let dir = tempdir();
        std::fs::write(dir.join("picture.png"), [0x89, b'P', b'N', b'G', 0xff, 0xfe, 0x00, 0x01]).unwrap();
        let err = read_file(&dir, "picture.png", 0, 100).unwrap_err().to_string();
        assert!(err.contains("not a text file"), "{err}");
        assert!(err.contains("read with mode: image"), "the model should be told what to do instead: {err}");
    }

    #[test]
    fn a_path_under_the_home_folder_is_read_from_there_not_from_the_project() {
        let Some(home) = flashagent_core::memory_store::home_dir() else {
            return;
        };
        // `~/x` means the home folder, never `<project>/~/x`.
        assert_eq!(resolve(Path::new("/work/project"), "~/x/main.rs"), home.join("x/main.rs"));
    }

    #[test]
    fn write_preview_produces_diffs_for_write_and_edit() {
        use crate::{BuiltinTools, BuiltinToolsConfig};
        use flashagent_llm::ToolCall;

        let dir = tempdir();
        std::fs::write(dir.join("a.txt"), "one\ntwo\n").unwrap();
        let tools = BuiltinTools::new(BuiltinToolsConfig {
            cwd: dir,
            ..Default::default()
        })
        .unwrap();

        let d = tools
            .preview_for(&ToolCall {
                id: "t".into(),
                name: "edit".into(),
                args_json: r#"{"path":"a.txt","content":"one\nTWO\n"}"#.into(),
            })
            .unwrap();
        assert!(d.contains("-two") && d.contains("+TWO"), "got: {d}");

        let d = tools
            .preview_for(&ToolCall {
                id: "t".into(),
                name: "edit".into(),
                args_json: r#"{"path":"a.txt","edits":[{"old_string":"one","new_string":"ONE"}]}"#.into(),
            })
            .unwrap();
        assert!(d.contains("-one") && d.contains("+ONE"), "got: {d}");

        let d = tools
            .preview_for(&ToolCall {
                id: "t".into(),
                name: "edit".into(),
                args_json: r#"{"path":"new.txt","content":"x"}"#.into(),
            })
            .unwrap();
        assert!(d.contains("/dev/null"));

        assert!(tools
            .preview_for(&ToolCall { id: "t".into(), name: "search".into(), args_json: "{}".into() })
            .is_none());
        // Broken args: approval falls back to no preview.
        assert!(tools
            .preview_for(&ToolCall {
                id: "t".into(),
                name: "edit".into(),
                args_json: "garbage".into(),
            })
            .is_none());
    }

    #[test]
    fn resilient_edits_crlf_and_trailing_whitespace() {
        let text = "fn hello() {\r\n    println!(\"world\");  \r\n}\r\n";
        let edit = EditChunk {
            old_string: "fn hello() {\n    println!(\"world\");\n}".into(),
            new_string: "fn hello() {\n    println!(\"FlashAgent\");\n}".into(),
            replace_all: false,
            ..Default::default()
        };
        let (res, _) = apply_edits("f", text.to_string(), &[edit]).unwrap();
        assert!(res.contains("FlashAgent"));
    }

    #[test]
    fn read_file_notes_remaining_lines_when_large_limit_stops_before_eof() {
        let dir = tempdir();
        let lines: String = (1..=250).map(|n| format!("line {n}\n")).collect();
        std::fs::write(dir.join("long250.txt"), &lines).unwrap();
        let out = read_file(&dir, "long250.txt", 0, 200).unwrap();
        assert!(out.contains("call read with offset: 201 to continue"), "{out}");
    }

    #[test]
    fn edit_errors_include_nearby_context_and_duplicate_line_numbers() {
        let text = "fn a() {\n    let x = 1;\n}\nfn b() {\n    let x = 1;\n}\n";
        let dup_err = apply_edits(
            "demo.rs",
            text.to_string(),
            &[EditChunk { old_string: "    let x = 1;".into(), new_string: "    let x = 2;".into(), ..Default::default() }],
        )
        .unwrap_err()
        .to_string();
        assert!(dup_err.contains("at lines 2, 5"), "{dup_err}");

        let miss_err = apply_edits(
            "demo.rs",
            text.to_string(),
            &[EditChunk { old_string: "    let y = 1;".into(), new_string: "    let y = 2;".into(), ..Default::default() }],
        )
        .unwrap_err()
        .to_string();
        assert!(
            miss_err.contains("closest line is 5:") && miss_err.contains("Nearby lines:") && miss_err.contains("     5\t    let x = 1;"),
            "{miss_err}"
        );
    }
}
