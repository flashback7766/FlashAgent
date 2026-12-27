//! `view_image`: the result is the picture itself, so a vision model can read
//! a diagram, screenshot or mockup in the project.

use std::path::{Path, PathBuf};

use flashagent_core::base64_encode;
use flashagent_core::ToolOutput;

/// Base64 adds a third, and a model's image budget is hundreds of tokens.
const MAX_BYTES: usize = 8 * 1024 * 1024;

fn media_type(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

/// From the file header, for the line the user sees.
fn dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let be32 = |b: &[u8]| u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    if bytes.len() > 24 && bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        return Some((be32(&bytes[16..20]), be32(&bytes[20..24])));
    }
    if bytes.len() > 10 && bytes.starts_with(b"GIF") {
        let le16 = |b: &[u8]| u16::from_le_bytes([b[0], b[1]]) as u32;
        return Some((le16(&bytes[6..8]), le16(&bytes[8..10])));
    }
    None
}

/// Refuses to leave the working directory.
fn resolve(cwd: &Path, raw: &str) -> Result<PathBuf, String> {
    let joined = flashagent_core::resolve_path(cwd, raw);
    let canonical = joined
        .canonicalize()
        .map_err(|_| format!("no such file: {raw}"))?;
    let root = cwd.canonicalize().unwrap_or_else(|_| cwd.to_path_buf());
    if !canonical.starts_with(&root) {
        return Err(format!(
            "{raw} is outside the working directory; images are read from the project only"
        ));
    }
    Ok(canonical)
}

pub fn view_image(cwd: &Path, raw_path: &str, vision_supported: bool) -> ToolOutput {
    let fail = |msg: String| ToolOutput { content: msg, is_error: true, images: Vec::new() };

    // Said plainly instead of sending a picture to a model that cannot see it.
    if !vision_supported {
        return fail(
            "read (image): the current model cannot see images. Tell the user which file you \
             wanted to look at and ask them to switch to a vision-capable model."
                .to_string(),
        );
    }

    let path = match resolve(cwd, raw_path) {
        Ok(p) => p,
        Err(e) => return fail(format!("read (image): {e}")),
    };
    let Some(media) = media_type(&path) else {
        return fail(format!(
            "read (image): {raw_path} is not an image format a model can read (png, jpg, gif, webp)"
        ));
    };
    // The size is looked at before the file is read: a limit that is checked
    // afterwards has already let the whole file into memory, which is the
    // thing the limit was there to prevent.
    match std::fs::metadata(&path) {
        Ok(meta) if meta.len() > MAX_BYTES as u64 => {
            return fail(format!(
                "read (image): {raw_path} is {:.1} MB, over the {} MB limit: resize it or point at a smaller copy",
                meta.len() as f64 / (1024.0 * 1024.0),
                MAX_BYTES / (1024 * 1024)
            ));
        }
        Ok(_) => {}
        Err(e) => return fail(format!("read (image): could not read {raw_path}: {e}")),
    }
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => return fail(format!("read (image): could not read {raw_path}: {e}")),
    };
    if bytes.is_empty() {
        return fail(format!("read (image): {raw_path} is empty"));
    }
    if bytes.len() > MAX_BYTES {
        return fail(format!(
            "read (image): {raw_path} is {:.1} MB, over the {} MB limit: resize it or point at a smaller copy",
            bytes.len() as f64 / (1024.0 * 1024.0),
            MAX_BYTES / (1024 * 1024)
        ));
    }

    let size = dimensions(&bytes)
        .map(|(w, h)| format!(" ({w}×{h})"))
        .unwrap_or_default();
    ToolOutput {
        content: format!(
            "Opened {raw_path}{size}. The image follows this result. Describe what you actually see in it."
        ),
        is_error: false,
        images: vec![format!("data:{media};base64,{}", base64_encode(&bytes))],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut v = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        v.extend_from_slice(&13u32.to_be_bytes());
        v.extend_from_slice(b"IHDR");
        v.extend_from_slice(&w.to_be_bytes());
        v.extend_from_slice(&h.to_be_bytes());
        v.extend_from_slice(&[8, 6, 0, 0, 0]);
        v
    }

    #[test]
    fn an_image_comes_back_as_an_image() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("diagram.png"), png(1440, 900)).unwrap();
        let out = view_image(dir.path(), "diagram.png", true);
        assert!(!out.is_error, "{}", out.content);
        assert!(out.content.contains("1440×900"), "{}", out.content);
        assert_eq!(out.images.len(), 1);
        assert!(out.images[0].starts_with("data:image/png;base64,"));
    }

    #[test]
    fn a_model_that_cannot_see_is_told_so_instead_of_being_shown() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("d.png"), png(2, 2)).unwrap();
        let out = view_image(dir.path(), "d.png", false);
        assert!(out.is_error);
        assert!(out.images.is_empty(), "nothing is sent into a model that cannot read it");
        assert!(out.content.contains("cannot see images"), "{}", out.content);
    }

    #[test]
    fn a_file_that_is_not_an_image_is_refused_by_its_own_name() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("notes.md"), "# hello").unwrap();
        let out = view_image(dir.path(), "notes.md", true);
        assert!(out.is_error);
        assert!(out.content.contains("not an image format"), "{}", out.content);
    }

    #[test]
    fn nothing_outside_the_project_is_opened() {
        // The same boundary as every other file tool.
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.png"), png(1, 1)).unwrap();
        let path = outside.path().join("secret.png");
        let out = view_image(dir.path(), &path.to_string_lossy(), true);
        assert!(out.is_error);
        assert!(out.content.contains("outside the working directory"), "{}", out.content);
    }

    #[test]
    fn a_missing_file_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let out = view_image(dir.path(), "ghost.png", true);
        assert!(out.is_error);
        assert!(out.content.contains("no such file"), "{}", out.content);
    }

    #[test]
    fn something_too_big_to_send_is_refused_with_its_size() {
        let dir = tempfile::tempdir().unwrap();
        let mut big = png(10, 10);
        big.resize(MAX_BYTES + 1024, 0);
        std::fs::write(dir.path().join("huge.png"), &big).unwrap();
        let out = view_image(dir.path(), "huge.png", true);
        assert!(out.is_error);
        assert!(out.content.contains("over the"), "{}", out.content);
        assert!(out.images.is_empty());
    }

    /// The size is looked at before the file is read: a limit that is checked
    /// afterwards has already let the whole file into memory, which is what
    /// the limit was there to prevent.
    #[test]
    #[cfg(unix)]
    fn a_file_too_big_to_send_is_refused_without_being_read() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("huge.png");
        std::fs::write(&file, png(10, 10)).unwrap();
        // A sparse file: as big as it says, and no bytes on the disk.
        let handle = std::fs::OpenOptions::new().write(true).open(&file).unwrap();
        handle.set_len(MAX_BYTES as u64 * 4).unwrap();
        drop(handle);
        // And unreadable: the refusal must be about the size, not about the
        // read that must not happen.
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();

        let out = view_image(dir.path(), "huge.png", true);
        assert!(out.is_error);
        assert!(out.content.contains("over the"), "{}", out.content);
        assert!(out.images.is_empty());
    }
}
