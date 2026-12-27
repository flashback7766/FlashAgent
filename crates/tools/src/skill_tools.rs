//! `skill`: the model can find and read a project's skills without waiting
//! for the owner to type `/skill:<name>`. A skill is instructions, not code:
//! running one returns its text, and the model follows it in the same turn.

use std::path::{Path, PathBuf};

use crate::ToolError;

fn skill_dirs(cwd: &Path, home: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs = vec![cwd.join(".agents").join("skills")];
    if let Some(home) = home.map(Path::to_path_buf).or_else(flashagent_core::memory_store::home_dir) {
        dirs.push(home.join(".flashagent").join("skills"));
    }
    dirs
}

fn description(text: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        for key in ["description:", "Description:", "Trigger:"] {
            if let Some(rest) = line.strip_prefix(key) {
                let text = rest.trim().trim_matches('"').trim();
                if !text.is_empty() {
                    return Some(text.to_string());
                }
            }
        }
    }
    None
}

const MAX_SKILL_BYTES: u64 = 1024 * 1024;

fn confined_skill_path(dir: &Path, path: &Path) -> bool {
    let Ok(dir_canon) = dir.canonicalize() else { return false };
    let Ok(path_canon) = path.canonicalize() else { return false };
    path_canon.starts_with(&dir_canon) && path_canon.is_file()
}

fn read_skill_bounded(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let file = std::fs::File::open(path)?;
    let mut buf = Vec::new();
    file.take(MAX_SKILL_BYTES + 1).read_to_end(&mut buf)?;
    if buf.len() as u64 > MAX_SKILL_BYTES {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "skill file exceeds 1 MiB limit"));
    }
    String::from_utf8(buf).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

fn find(cwd: &Path, home: Option<&Path>, name: &str) -> Option<PathBuf> {
    let name = name.trim();
    if name.is_empty() || name.contains(['/', '\\']) || name.contains("..") {
        return None;
    }
    let file = format!("{name}.md");
    skill_dirs(cwd, home)
        .into_iter()
        .map(|dir| (dir.clone(), dir.join(&file)))
        .find(|(dir, path)| confined_skill_path(dir, path))
        .map(|(_, path)| path)
}

/// Sorted list of available skill names (workspace, home, and built-in).
pub fn available_skill_names(cwd: &Path, home: Option<&Path>) -> Vec<String> {
    let mut names = Vec::new();
    for dir in skill_dirs(cwd, home) {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("md") || !confined_skill_path(&dir, &path) {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
            if !names.iter().any(|known| known == stem) {
                names.push(stem.to_string());
            }
        }
    }
    for skill in crate::builtin_skills::BUILTIN_SKILLS {
        if !names.iter().any(|known| known == skill.name) {
            names.push(skill.name.to_string());
        }
    }
    names.sort();
    names
}

pub fn skill(cwd: &Path, home: Option<&Path>, action: &str, name: Option<&str>) -> Result<String, ToolError> {
    match action.trim().to_ascii_lowercase().as_str() {
        "list" => {
            let mut rows = Vec::new();
            for dir in skill_dirs(cwd, home) {
                let Ok(entries) = std::fs::read_dir(&dir) else { continue };
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().and_then(|e| e.to_str()) != Some("md") || !confined_skill_path(&dir, &path) {
                        continue;
                    }
                    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
                    if rows.iter().any(|(known, _)| known == stem) {
                        continue;
                    }
                    let text = read_skill_bounded(&path).unwrap_or_default();
                    rows.push((stem.to_string(), description(&text).unwrap_or_default()));
                }
            }
            // What ships in the binary comes last: a file with the same name
            // is the owner's version of it.
            for skill in crate::builtin_skills::BUILTIN_SKILLS {
                if rows.iter().any(|(known, _)| known == skill.name) {
                    continue;
                }
                rows.push((skill.name.to_string(), description(skill.text).unwrap_or_default()));
            }
            rows.sort_by(|a, b| a.0.cmp(&b.0));
            Ok(rows
                .into_iter()
                .map(|(name, what)| if what.is_empty() { format!("- {name}") } else { format!("- {name} — {what}") })
                .collect::<Vec<_>>()
                .join("\n"))
        }
        "run" => {
            let name = name.map(str::trim).filter(|n| !n.is_empty()).ok_or_else(|| {
                ToolError::Other("skill run needs a name; `skill` with action list shows them".into())
            })?;
            let text = match find(cwd, home, name) {
                Some(path) => read_skill_bounded(&path)
                    .map_err(|e| ToolError::Other(format!("skill {name}: {e}")))?,
                None => crate::builtin_skills::builtin_skill(name)
                    .map(str::to_string)
                    .ok_or_else(|| {
                        ToolError::Other(format!("no skill named '{name}'; `skill` with action list shows them"))
                    })?,
            };
            Ok(crate::truncate_output(format!("Execute skill: {name}\n\nSkill Instructions:\n{text}")))
        }
        other => Err(ToolError::Other(format!("skill: unknown action '{other}'; use list or run"))),
    }
}
