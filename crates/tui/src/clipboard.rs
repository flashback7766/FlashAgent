//! Clipboard via arboard, OS tools (wl-clipboard, xclip, xsel, pbcopy/pbpaste)
//! and OSC 52.

use std::io::IsTerminal as _;
use std::io::Write as _;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
#[cfg(not(target_os = "android"))]
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub use flashagent_core::base64_encode;

/// How long a clipboard backend may take before the event loop stops waiting
/// for it. Copying is normally instant; a backend that is not answering (an X11
/// owner that never replies, a clipboard daemon that holds the selection) must
/// not freeze the whole UI.
const BACKEND_WAIT: Duration = Duration::from_millis(500);

/// Runs `op` on a helper thread and gives up after `timeout`. `None` means the
/// operation did not answer in time; the thread is left to finish on its own so
/// a half-done write is not torn down underneath a backend.
fn within<T: Send + 'static>(timeout: Duration, op: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("clipboard".into())
        .spawn(move || {
            let _ = tx.send(op());
        })
        .ok()?;
    rx.recv_timeout(timeout).ok()
}

/// Waits for a short-lived clipboard tool, without letting a process that never
/// exits hold the caller. A non-zero exit is a failure, not a copy.
fn wait_briefly(child: &mut Child) -> bool {
    let deadline = Instant::now() + BACKEND_WAIT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

/// Feeds the text to one clipboard tool and waits for it to exit.
fn pipe_to(command: &mut Command, text: &str) -> bool {
    // A helper that forks a server keeps the handles it was given: a wl-copy
    // daemon holding this process's stdout keeps whoever reads it - a terminal
    // recorder, a test runner - waiting for an end that never comes.
    let Ok(mut child) = command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(text.as_bytes());
    }
    // Closing stdin (the handle dropped above) is what lets the tool finish.
    wait_briefly(&mut child)
}

/// arboard's clipboard is kept for the life of the process. On X11 the
/// selection is served by a window this object owns, and dropping it hands the
/// data to a clipboard manager or destroys it. A copy that made its own object
/// and then dropped it reported success and left the buffer empty on a session
/// with no manager to take the data - Hyprland reached through XWayland - while
/// the screen said the text had been copied.
#[cfg(not(target_os = "android"))]
fn copy_with_arboard(text: &str) -> bool {
    static CLIPBOARD: Mutex<Option<arboard::Clipboard>> = Mutex::new(None);
    let mut held = CLIPBOARD.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if held.is_none() {
        *held = arboard::Clipboard::new().ok();
    }
    match held.as_mut() {
        Some(cb) => cb.set_text(text.to_string()).is_ok(),
        None => false,
    }
}

#[cfg(target_os = "android")]
fn copy_with_arboard(_text: &str) -> bool {
    false
}

/// A selection on Linux belongs to the connection that set it and dies with
/// it. These tools fork a server of their own that keeps serving after the
/// one-shot command exits, so they are what a copy across processes needs.
#[cfg(target_os = "linux")]
fn copy_with_linux_tools(text: &str) -> bool {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() && pipe_to(&mut Command::new("wl-copy"), text) {
        return true;
    }
    if pipe_to(Command::new("xclip").args(["-selection", "clipboard"]), text) {
        return true;
    }
    pipe_to(Command::new("xsel").args(["-b", "-i"]), text)
}

/// The pasteboard of macOS and Windows takes the data itself, so the tool may
/// exit and arboard's object may go with it.
#[cfg(not(target_os = "linux"))]
fn copy_with_system_tool(text: &str) -> bool {
    let mut command = if cfg!(target_os = "macos") {
        Command::new("pbcopy")
    } else if cfg!(target_os = "windows") {
        Command::new("clip")
    } else if cfg!(target_os = "android") {
        Command::new("termux-clipboard-set")
    } else {
        return false;
    };
    pipe_to(&mut command, text)
}

/// On Linux the clipboard lives in a connection, so the tools that fork a
/// server go first and arboard - kept for the whole process - after them: the
/// other order reported a copy that was gone by the next paste.
#[cfg(target_os = "linux")]
fn set_via_backends(text: &str) -> bool {
    copy_with_linux_tools(text) || copy_with_arboard(text)
}

/// The system pasteboard takes the data itself, so arboard's object may go
/// with the copy.
#[cfg(not(target_os = "linux"))]
fn set_via_backends(text: &str) -> bool {
    copy_with_arboard(text) || copy_with_system_tool(text)
}

/// The OSC 52 escape, the only clipboard path that works without a display
/// server or a helper tool. The escape is fire-and-forget: a terminal that
/// ignores it still took the write, and there is no answer to wait for. What
/// can be known is whether anything was written at all.
fn write_osc52(text: &str) -> bool {
    if !std::io::stdout().is_terminal() {
        return false;
    }
    let b64 = base64_encode(text.as_bytes());
    write!(std::io::stdout(), "\x1b]52;c;{b64}\x07").is_ok() && std::io::stdout().flush().is_ok()
}

pub fn set_clipboard_text(text: &str) -> bool {
    let owned = text.to_string();
    let copied = within(BACKEND_WAIT, move || set_via_backends(&owned)).unwrap_or(false);
    // A backend that answered nothing gets the escape as a last try; the
    // terminal is the one surface that cannot be left waiting.
    copied || write_osc52(text)
}

fn read_via_backends() -> Option<String> {
    #[cfg(not(target_os = "android"))]
    if let Ok(mut cb) = arboard::Clipboard::new() {
        if let Ok(s) = cb.get_text() {
            if !s.is_empty() {
                return Some(s);
            }
        }
    }

    #[cfg(target_os = "android")]
    {
        if let Ok(output) = Command::new("termux-clipboard-get").output() {
            if output.status.success() {
                if let Ok(s) = String::from_utf8(output.stdout) {
                    if !s.is_empty() {
                        return Some(s);
                    }
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            if let Ok(output) = Command::new("wl-paste").arg("--no-newline").output() {
                if output.status.success() {
                    if let Ok(s) = String::from_utf8(output.stdout) {
                        if !s.is_empty() {
                            return Some(s);
                        }
                    }
                }
            }
        }

        if let Ok(output) = Command::new("xclip")
            .arg("-selection")
            .arg("clipboard")
            .arg("-o")
            .output()
        {
            if output.status.success() {
                if let Ok(s) = String::from_utf8(output.stdout) {
                    if !s.is_empty() {
                        return Some(s);
                    }
                }
            }
        }

        if let Ok(output) = Command::new("xsel").arg("-b").arg("-o").output() {
            if output.status.success() {
                if let Ok(s) = String::from_utf8(output.stdout) {
                    if !s.is_empty() {
                        return Some(s);
                    }
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Ok(output) = Command::new("pbpaste").output() {
            if output.status.success() {
                if let Ok(s) = String::from_utf8(output.stdout) {
                    if !s.is_empty() {
                        return Some(s);
                    }
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Ok(output) = Command::new("powershell")
            .args(["-NoProfile", "-Command", "Get-Clipboard"])
            .output()
        {
            if output.status.success() {
                if let Ok(s) = String::from_utf8(output.stdout) {
                    let trimmed = s.trim().to_string();
                    if !trimmed.is_empty() {
                        return Some(trimmed);
                    }
                }
            }
        }
    }

    None
}

pub fn get_clipboard_text() -> Option<String> {
    within(BACKEND_WAIT, read_via_backends).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_base64_encode() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"Hello, world!"), "SGVsbG8sIHdvcmxkIQ==");
    }

    #[cfg(unix)]
    #[test]
    fn a_tool_that_exits_non_zero_is_not_a_successful_copy() {
        let mut failed = Command::new("sh").arg("-c").arg("exit 3").spawn().unwrap();
        assert!(!wait_briefly(&mut failed));
        let mut worked = Command::new("sh").arg("-c").arg("exit 0").spawn().unwrap();
        assert!(wait_briefly(&mut worked));
    }

    #[cfg(unix)]
    #[test]
    fn a_tool_that_never_exits_is_killed_instead_of_holding_the_event_loop() {
        let mut child = Command::new("sleep").arg("5").spawn().unwrap();
        let started = Instant::now();
        assert!(!wait_briefly(&mut child));
        assert!(started.elapsed() < Duration::from_secs(2), "waited {:?}", started.elapsed());
    }

    #[test]
    fn a_backend_that_does_not_answer_cannot_hold_the_caller() {
        let started = Instant::now();
        // The work is long enough that a loaded runner's scheduling delay cannot
        // be mistaken for waiting on it: the check is "it returned without the
        // work", not "it returned within 400 ms".
        let slow = within(Duration::from_millis(50), || {
            std::thread::sleep(Duration::from_millis(1500));
            true
        });
        assert_eq!(slow, None);
        assert!(started.elapsed() < Duration::from_millis(1200), "waited {:?}", started.elapsed());
        assert_eq!(within(Duration::from_secs(1), || Some("text".to_string())), Some(Some("text".to_string())));
    }

    /// A copy has to be there for the next process that pastes it, not only
    /// while the backend that made it is still in memory. On Linux a selection
    /// belongs to the connection that set it: the copy used to make an arboard
    /// clipboard, report success, and drop it, which took the data with it, so
    /// the screen said "copied" and the buffer was empty.
    /// Ignored by default: it writes the session's real clipboard.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "writes the real clipboard; needs wl-paste or xclip to check it"]
    fn the_copied_text_is_still_there_when_another_process_pastes() {
        let probe = "flashagent clipboard probe";
        assert!(set_clipboard_text(probe), "no backend took the copy");
        // A paste is another process: what a backend keeps in its own memory is
        // not on the clipboard.
        let read = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            Command::new("wl-paste").arg("--no-newline").output()
        } else {
            Command::new("xclip").args(["-selection", "clipboard", "-o"]).output()
        };
        let Ok(read) = read else { panic!("no clipboard reader on this machine") };
        assert!(read.status.success(), "the reader failed: {read:?}");
        assert_eq!(String::from_utf8_lossy(&read.stdout), probe, "the clipboard did not keep the copy");
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardImage {
    /// Encoded bytes, as the clipboard held them.
    pub bytes: Vec<u8>,
    /// E.g. `image/png`.
    pub media_type: String,
}

impl ClipboardImage {
    pub fn to_data_url(&self) -> String {
        format!("data:{};base64,{}", self.media_type, base64_encode(&self.bytes))
    }

    /// From the file header.
    pub fn dimensions(&self) -> Option<(u32, u32)> {
        image_dimensions(&self.bytes)
    }
}

/// PNG, JPEG, GIF or BMP. Only enough is parsed to find the size, for the
/// composer label.
pub fn image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let be32 = |b: &[u8]| u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    let be16 = |b: &[u8]| u16::from_be_bytes([b[0], b[1]]) as u32;

    // PNG: 8-byte signature, then IHDR data starting at 16.
    if bytes.len() > 24 && bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        return Some((be32(&bytes[16..20]), be32(&bytes[20..24])));
    }
    // GIF: little-endian size at byte 6.
    if bytes.len() > 10 && bytes.starts_with(b"GIF") {
        let le16 = |b: &[u8]| u16::from_le_bytes([b[0], b[1]]) as u32;
        return Some((le16(&bytes[6..8]), le16(&bytes[8..10])));
    }
    // BMP: little-endian 32-bit size at byte 18; height is signed (negative = top-down DIB).
    if bytes.len() > 26 && bytes.starts_with(b"BM") {
        let le32 = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let height = i32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]).unsigned_abs();
        return Some((le32(&bytes[18..22]), height));
    }
    // JPEG: walk the segments to a start-of-frame marker.
    if bytes.len() > 4 && bytes.starts_with(&[0xFF, 0xD8]) {
        let mut i = 2;
        while i + 1 < bytes.len() {
            if bytes[i] != 0xFF {
                i += 1;
                continue;
            }
            while i + 1 < bytes.len() && bytes[i + 1] == 0xFF {
                i += 1;
            }
            if i + 1 >= bytes.len() {
                break;
            }
            let marker = bytes[i + 1];
            // Standalone markers carry no length field.
            if matches!(marker, 0x00 | 0x01 | 0xD0..=0xD9) {
                i += 2;
                continue;
            }
            if i + 9 < bytes.len() && (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
                return Some((be16(&bytes[i + 7..i + 9]), be16(&bytes[i + 5..i + 7])));
            }
            if i + 4 > bytes.len() {
                break;
            }
            let len = be16(&bytes[i + 2..i + 4]) as usize;
            if len < 2 {
                break;
            }
            i += 2 + len;
        }
    }
    None
}

pub fn image_media_type(path: &std::path::Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "bmp" => Some("image/bmp"),
        _ => None,
    }
}

/// Through the platform tools rather than a decoder, so the file arrives
/// exactly as copied.
/// A picture can be several megabytes moving through an X11 selection, so it
/// gets more room than a one-line text copy, but not an unbounded wait.
const IMAGE_WAIT: Duration = Duration::from_millis(1_500);

pub fn get_clipboard_image() -> Option<ClipboardImage> {
    within(IMAGE_WAIT, read_image_backend).flatten()
}

fn read_image_backend() -> Option<ClipboardImage> {
    #[cfg(target_os = "windows")]
    {
        // Windows has no clipboard tool that writes the picture to stdout;
        // PowerShell saves it to a file, and the file is read here.
        if let Some(image) = windows_clipboard_image() {
            return Some(image);
        }
    }
    let attempts: &[(&str, &[&str], &str)] = if cfg!(target_os = "macos") {
        &[("pngpaste", &["-"], "image/png")]
    } else if cfg!(target_os = "windows") {
        &[]
    } else {
        &[
            ("wl-paste", &["--no-newline", "--type", "image/png"], "image/png"),
            ("xclip", &["-selection", "clipboard", "-t", "image/png", "-o"], "image/png"),
        ]
    };

    for (bin, args, media_type) in attempts {
        let Ok(out) = Command::new(bin).args(*args).stderr(Stdio::null()).output() else {
            continue;
        };
        if !out.status.success() || out.stdout.is_empty() {
            continue;
        }
        // A clipboard holding text answers with the text, so the bytes must look
        // like an image.
        if image_dimensions(&out.stdout).is_none() {
            continue;
        }
        return Some(ClipboardImage { bytes: out.stdout, media_type: (*media_type).to_string() });
    }
    None
}

/// PowerShell saves the clipboard picture to a temporary file and it is read
/// back: arboard would hand over raw RGBA, and encoding that to PNG needs a
/// decoder of its own.
#[cfg(target_os = "windows")]
fn windows_clipboard_image() -> Option<ClipboardImage> {
    let path = std::env::temp_dir().join(format!("flashagent-clip-{}.png", std::process::id()));
    let quoted = path.display().to_string().replace('\'', "''");
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms; \
         $i=[Windows.Forms.Clipboard]::GetImage(); \
         if ($i) {{ $i.Save('{quoted}', [System.Drawing.Imaging.ImageFormat]::Png) }}"
    );
    let status = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .stderr(Stdio::null())
        .status()
        .ok()?;
    let bytes = std::fs::read(&path).unwrap_or_default();
    let _ = std::fs::remove_file(&path);
    if !status.success() || bytes.is_empty() {
        return None;
    }
    Some(ClipboardImage { bytes, media_type: "image/png".to_string() })
}

#[cfg(test)]
mod image_tests {
    use super::*;

    /// 1×1, transparent.
    fn tiny_png() -> Vec<u8> {
        let mut v = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        v.extend_from_slice(&13u32.to_be_bytes());
        v.extend_from_slice(b"IHDR");
        v.extend_from_slice(&1u32.to_be_bytes());
        v.extend_from_slice(&1u32.to_be_bytes());
        v.extend_from_slice(&[8, 6, 0, 0, 0]);
        v.extend_from_slice(&[0, 0, 0, 0]);
        v
    }

    #[test]
    fn a_png_says_how_big_it_is() {
        let mut png = tiny_png();
        png[16..20].copy_from_slice(&1440u32.to_be_bytes());
        png[20..24].copy_from_slice(&900u32.to_be_bytes());
        assert_eq!(image_dimensions(&png), Some((1440, 900)));
    }

    #[test]
    fn text_on_the_clipboard_is_not_mistaken_for_a_picture() {
        assert_eq!(image_dimensions(b"just some copied text"), None);
        assert_eq!(image_dimensions(b""), None);
        assert_eq!(image_dimensions(&[0x89, b'P', b'N', b'G']), None, "a truncated header is not a picture");
    }

    #[test]
    fn a_jpeg_and_a_gif_are_measured_too() {
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
        jpeg.extend_from_slice(b"JFIF\0");
        jpeg.extend_from_slice(&[0; 9]);
        jpeg.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08]);
        jpeg.extend_from_slice(&600u16.to_be_bytes());
        jpeg.extend_from_slice(&800u16.to_be_bytes());
        jpeg.extend_from_slice(&[0; 8]);
        assert_eq!(image_dimensions(&jpeg), Some((800, 600)));

        let mut gif = b"GIF89a".to_vec();
        gif.extend_from_slice(&320u16.to_le_bytes());
        gif.extend_from_slice(&240u16.to_le_bytes());
        gif.extend_from_slice(&[0; 4]);
        assert_eq!(image_dimensions(&gif), Some((320, 240)));
    }

    #[test]
    fn a_clipboard_image_becomes_the_url_a_server_expects() {
        let img = ClipboardImage { bytes: vec![0, 1, 2], media_type: "image/png".into() };
        assert_eq!(img.to_data_url(), "data:image/png;base64,AAEC");
    }

    #[test]
    fn only_formats_a_model_can_read_are_offered() {
        use std::path::Path;
        assert_eq!(image_media_type(Path::new("shot.PNG")), Some("image/png"));
        assert_eq!(image_media_type(Path::new("a/b/photo.jpeg")), Some("image/jpeg"));
        assert_eq!(image_media_type(Path::new("notes.md")), None);
        assert_eq!(image_media_type(Path::new("noext")), None);
    }
}
