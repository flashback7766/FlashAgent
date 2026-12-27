//! The real `flashagent` binary in a pseudo-terminal. Scenarios check what a
//! person would see on the screen, not state inside the app.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};

pub const ENTER: &str = "\r";
pub const ESC: &str = "\x1b";

/// Its own home, so a scenario never touches the real `~/.flashagent`.
pub struct Home {
    pub dir: tempfile::TempDir,
}

impl Home {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().expect("temp home");
        std::fs::create_dir_all(dir.path().join(".flashagent")).unwrap();
        std::fs::create_dir_all(dir.path().join("work")).unwrap();
        Home { dir }
    }

    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    pub fn config_path(&self) -> PathBuf {
        self.path().join(".flashagent").join("config.json")
    }

    pub fn work(&self) -> PathBuf {
        self.path().join("work")
    }

    pub fn write_config(&self, config: serde_json::Value) {
        std::fs::write(self.config_path(), serde_json::to_string_pretty(&config).unwrap()).unwrap();
    }

    /// Already set up, pointed at `url`, release notes seen, update checks off.
    pub fn set_up(&self, url: &str) {
        self.set_up_with(url, serde_json::json!({}));
    }

    /// As `set_up`, with `extra`'s fields merged on top.
    pub fn set_up_with(&self, url: &str, extra: serde_json::Value) {
        let mut config = serde_json::json!({
            "setup_completed": true,
            "backend_url": url,
            "model": super::mock_server::MODEL,
            // The scenarios assert the full prompt unless they say otherwise;
            // auto would give this local test server the compact tier.
            "prompt_detail": "full",
            "last_seen_version": version(),
            "auto_check_updates": false,
        });
        if let (Some(base), Some(extra)) = (config.as_object_mut(), extra.as_object()) {
            for (k, v) in extra {
                base.insert(k.clone(), v.clone());
            }
        }
        self.write_config(config);
    }

    pub fn sessions(&self) -> Vec<PathBuf> {
        std::fs::read_dir(self.path().join(".flashagent").join("sessions"))
            .map(|d| {
                d.flatten()
                    .map(|e| e.path())
                    .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// As `last_seen_version` wants it.
pub fn version() -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_flashagent")).arg("--version").output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().trim_start_matches("FlashAgent ").to_string()
}

pub struct Term {
    parser: Arc<Mutex<vt100::Parser>>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    child: Box<dyn Child + Send + Sync>,
    _master: Box<dyn MasterPty + Send>,
}

impl Term {
    pub fn start(home: &Home, args: &[&str], cols: u16, rows: u16) -> Self {
        // The recap would otherwise wait three quiet minutes.
        Self::start_with_env(home, args, cols, rows, &[("FLASHAGENT_RECAP_IDLE_SECS", "0")])
    }

    pub fn start_with_env(home: &Home, args: &[&str], cols: u16, rows: u16, env: &[(&str, &str)]) -> Self {
        let pty = native_pty_system()
            .openpty(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })
            .expect("open a pseudo-terminal");
        let mut cmd = CommandBuilder::new(env!("CARGO_BIN_EXE_flashagent"));
        cmd.args(args);
        cmd.cwd(home.work());
        cmd.env("HOME", home.path());
        cmd.env("USERPROFILE", home.path());
        cmd.env("FLASHAGENT_CONFIG_PATH", home.config_path());
        cmd.env("TERM", "xterm-256color");
        cmd.env_remove("FLASHAGENT_API_KEY");
        cmd.env_remove("FLASHAGENT_TRUST_DIR");
        for (key, value) in env {
            cmd.env(key, value);
        }
        let child = pty.slave.spawn_command(cmd).expect("start flashagent");
        drop(pty.slave);

        let parser = Arc::new(Mutex::new(vt100::Parser::new(rows, cols, 0)));
        let writer = Arc::new(Mutex::new(pty.master.take_writer().expect("pty writer")));
        let mut reader = pty.master.try_clone_reader().expect("pty reader");
        let (p2, w2) = (parser.clone(), writer.clone());
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                let n = match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                let bytes = &buf[..n];
                let mut parser = p2.lock().unwrap();
                parser.process(bytes);
                // A real terminal answers the cursor-position query; without an answer the
                // app waits forever.
                if contains(bytes, b"\x1b[6n") {
                    let (row, col) = parser.screen().cursor_position();
                    let _ = w2.lock().unwrap().write_all(format!("\x1b[{};{}R", row + 1, col + 1).as_bytes());
                }
            }
        });
        Term { parser, writer, child, _master: pty.master }
    }

    /// To measure the process from outside.
    #[allow(dead_code)]
    pub fn pid(&self) -> Option<u32> {
        self.child.process_id()
    }

    /// As escape sequences, to check what colour something came out.
    #[allow(dead_code)]
    pub fn screen_colours(&self) -> String {
        String::from_utf8_lossy(&self.parser.lock().unwrap().screen().contents_formatted()).into_owned()
    }

    pub fn screen(&self) -> String {
        self.parser.lock().unwrap().screen().contents()
    }

    /// The first cell of a marker, not a colour that happened to appear elsewhere.
    pub fn foreground_of(&self, needle: &str) -> Option<vt100::Color> {
        if needle.is_empty() {
            return None;
        }
        let parser = self.parser.lock().unwrap();
        let screen = parser.screen();
        let (rows, cols) = screen.size();
        for row in 0..rows {
            let mut line = String::new();
            let mut columns = Vec::new();
            for col in 0..cols {
                let text = screen.cell(row, col).map(|c| c.contents()).unwrap_or(" ");
                // A wide character's continuation has no text, but still owns a cell.
                if !text.is_empty() {
                    columns.push((line.len(), col));
                    line.push_str(text);
                }
            }
            if let Some(byte) = line.find(needle) {
                let col = columns.iter().find(|(offset, _)| *offset == byte)?.1;
                return screen.cell(row, col).map(|c| c.fgcolor());
            }
        }
        None
    }

    /// The 1-based (row, column) of `needle` on screen, for a synthetic mouse
    /// click on it.
    pub fn find_on_screen(&self, needle: &str) -> Option<(u16, u16)> {
        let parser = self.parser.lock().unwrap();
        let screen = parser.screen();
        let (rows, cols) = screen.size();
        for row in 0..rows {
            let mut line = String::new();
            for col in 0..cols {
                line.push_str(screen.cell(row, col).map(|c| c.contents()).unwrap_or(" "));
            }
            // Cells are one character each; the match is a byte offset into
            // the collected string, and the click wants the cell number.
            if let Some(byte) = line.find(needle) {
                let col = line[..byte].chars().count();
                return Some((row + 1, col as u16 + 1));
            }
        }
        None
    }

    /// A left-button press and release at a cell, as SGR mouse reporting
    /// carries it.
    pub fn click(&self, row: u16, col: u16) {
        self.write(&format!("\x1b[<0;{col};{row}M\x1b[<0;{col};{row}m"));
        std::thread::sleep(Duration::from_millis(60));
    }

    /// A press that lands: a loaded runner may take its time to process one
    /// synthetic press, so the press is repeated until the expected text
    /// appears. The test is about what the button does, not about one press
    /// arriving. A press that already took effect is harmless to repeat: the
    /// open card owns the floor and a press above it does nothing.
    pub fn click_until(&self, row: u16, col: u16, needle: &str, timeout: Duration) -> String {
        let start = Instant::now();
        let mut presses = 0;
        loop {
            self.click(row, col);
            presses += 1;
            // Give each press a few seconds to take effect before pressing again.
            let attempt_deadline = Instant::now() + Duration::from_secs(3);
            loop {
                let screen = self.screen();
                if screen.contains(needle) {
                    return screen;
                }
                if start.elapsed() > timeout {
                    panic!("waited {timeout:?} for {needle:?} after {presses} presses; the screen was:\n{}", framed(&screen));
                }
                if Instant::now() >= attempt_deadline {
                    break;
                }
                std::thread::sleep(Duration::from_millis(40));
            }
        }
    }

    /// A short pause follows each call: keys arriving together with a newline are
    /// read as a paste, as a Windows console delivers one.
    pub fn send(&self, keys: &str) {
        self.write(keys);
        std::thread::sleep(Duration::from_millis(60));
    }

    /// All at once, as they are.
    pub fn write(&self, bytes: &str) {
        let mut w = self.writer.lock().unwrap();
        w.write_all(bytes.as_bytes()).unwrap();
        w.flush().unwrap();
    }

    /// A character at a time, as from a keyboard rather than a paste.
    pub fn type_text(&self, text: &str) {
        for c in text.chars() {
            self.send(&c.to_string());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Returns the screen it matched; fails with that screen on timeout. Check
    /// the returned screen: a second look can land mid-repaint.
    pub fn wait_for(&self, needle: &str, timeout: Duration) -> String {
        let start = Instant::now();
        loop {
            let screen = self.screen();
            if screen.contains(needle) {
                return screen;
            }
            if start.elapsed() > timeout {
                panic!("waited {timeout:?} for {needle:?}; the screen was:\n{}", framed(&screen));
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    }

    pub fn wait_gone(&self, needle: &str, timeout: Duration) {
        let start = Instant::now();
        while self.screen().contains(needle) {
            if start.elapsed() > timeout {
                panic!("waited {timeout:?} for {needle:?} to go; the screen was:\n{}", framed(&self.screen()));
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    }

    /// `None` if still running at the timeout.
    pub fn wait_exit(&mut self, timeout: Duration) -> Option<portable_pty::ExitStatus> {
        let start = Instant::now();
        loop {
            if let Ok(Some(status)) = self.child.try_wait() {
                return Some(status);
            }
            if start.elapsed() > timeout {
                return None;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    }
}

impl Drop for Term {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
        }
    }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

fn framed(screen: &str) -> String {
    screen.lines().map(|l| format!("  |{l}")).collect::<Vec<_>>().join("\n")
}
