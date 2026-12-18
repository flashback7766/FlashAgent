//! Startup trust screen: trust the working directory, change it, or quit.

use std::path::PathBuf;
use crossterm::event::{KeyCode, KeyModifiers};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupAction {
    Continue,
    Quit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrustScreenMode {
    /// 1. Yes, continue. 2. Change folder. 3. No, quit.
    Select,
    ChangeDir {
        input: String,
        error: Option<String>,
    },
}

pub struct TrustScreen {
    pub cwd: PathBuf,
    pub selected: usize,
    pub mode: TrustScreenMode,
}

impl TrustScreen {
    pub fn new(cwd: PathBuf) -> Self {
        Self {
            cwd,
            selected: 0,
            mode: TrustScreenMode::Select,
        }
    }

    /// Wraps around.
    pub fn up(&mut self) {
        self.selected = (self.selected + 2) % 3;
    }

    /// Wraps around.
    pub fn down(&mut self) {
        self.selected = (self.selected + 1) % 3;
    }

    /// `Some(action)` when the screen is done.
    pub fn handle_key(&mut self, code: KeyCode, mods: KeyModifiers) -> Option<StartupAction> {
        match &mut self.mode {
            TrustScreenMode::Select => match code {
                KeyCode::Esc => Some(StartupAction::Quit),
                KeyCode::Char('c') | KeyCode::Char('C') | KeyCode::Char('\u{0441}') | KeyCode::Char('\u{0421}')
                    if mods.contains(KeyModifiers::CONTROL) =>
                {
                    Some(StartupAction::Quit)
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    self.up();
                    None
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    self.down();
                    None
                }
                KeyCode::Char('1') => {
                    self.selected = 0;
                    None
                }
                KeyCode::Char('2') => {
                    self.selected = 1;
                    None
                }
                KeyCode::Char('3') => {
                    self.selected = 2;
                    None
                }
                KeyCode::Enter => match self.selected {
                    0 => Some(StartupAction::Continue),
                    1 => {
                        self.mode = TrustScreenMode::ChangeDir {
                            input: String::new(),
                            error: None,
                        };
                        None
                    }
                    2 => Some(StartupAction::Quit),
                    _ => None,
                },
                _ => None,
            },
            TrustScreenMode::ChangeDir { input, error } => match code {
                KeyCode::Esc => {
                    self.mode = TrustScreenMode::Select;
                    None
                }
                KeyCode::Char('c') | KeyCode::Char('C') | KeyCode::Char('\u{0441}') | KeyCode::Char('\u{0421}')
                    if mods.contains(KeyModifiers::CONTROL) =>
                {
                    Some(StartupAction::Quit)
                }
                KeyCode::Backspace => {
                    input.pop();
                    *error = None;
                    None
                }
                KeyCode::Enter => {
                    let trimmed = input.trim();
                    if trimmed.is_empty() {
                        *error = Some(crate::i18n::tr("Path cannot be empty").to_string());
                        return None;
                    }
                    let resolved = resolve_path(trimmed);
                    if resolved.is_dir() {
                        let canon = std::fs::canonicalize(&resolved).unwrap_or(resolved);
                        if let Err(e) = std::env::set_current_dir(&canon) {
                            *error = Some(crate::i18n::tr("Failed to enter directory: {e}").replace("{e}", &e.to_string()));
                        } else {
                            self.cwd = canon;
                            self.selected = 0;
                            self.mode = TrustScreenMode::Select;
                        }
                    } else if resolved.exists() {
                        *error = Some(format!("'{}' {}", trimmed, crate::i18n::tr("is not a directory")));
                    } else {
                        *error = Some(format!("{} '{}'", crate::i18n::tr("Directory"), trimmed));
                    }
                    None
                }
                KeyCode::Char(c)
                    if !mods.contains(KeyModifiers::CONTROL) && !mods.contains(KeyModifiers::ALT) =>
                {
                    input.push(c);
                    *error = None;
                    None
                }
                _ => None,
            },
        }
    }

    pub fn render(&self, width: usize) -> Vec<String> {
        let mut lines = Vec::new();
        let reset = "\x1b[0m";
        let prompt_style = "\x1b[1;38;2;225;175;95m"; // amber accent
        let text_dim = "\x1b[38;2;160;155;145m";
        let text_bright = "\x1b[1;38;2;232;227;218m";
        let text_error = "\x1b[1;38;2;235;105;105m";

        match &self.mode {
            TrustScreenMode::Select => {
                lines.push(format!("{prompt_style}FlashAgent{reset} {text_dim}\u{b7} {}{reset}", crate::i18n::tr("trust this folder?")));
                lines.push(String::new());
                // The folder's own name is at the end of the path: in a narrow window
                // the start goes, never the name of what is being trusted.
                let path = self.cwd.display().to_string();
                let (shown, _) = crate::tail_window(&path, width.saturating_sub(4).max(10));
                lines.push(format!("  {text_bright}{shown}{reset}"));
                lines.push(String::new());

                let desc = crate::i18n::tr(
                    "FlashAgent will read, edit and run commands here. Continue only if you trust \
                     its files: they can carry instructions aimed at the model.",
                );
                for l in wrap_words(desc, width.saturating_sub(4).max(20)) {
                    lines.push(format!("  {text_dim}{l}{reset}"));
                }
                lines.push(String::new());

                let options = [crate::i18n::tr("1. Yes, continue"), crate::i18n::tr("2. Change folder"), crate::i18n::tr("3. No, quit")];
                for (idx, opt) in options.iter().enumerate() {
                    if idx == self.selected {
                        lines.push(format!("{prompt_style}\u{25b8} {text_bright}{opt}{reset}"));
                    } else {
                        lines.push(format!("  {text_dim}{opt}{reset}"));
                    }
                }

                lines.push(String::new());
                let hints = [("\u{2191}/\u{2193}", "select"), ("Enter", "confirm"), ("Esc", "quit")];
                lines.push(format!("  {}", crate::key_hints(&hints, width.saturating_sub(2))));
            }
            TrustScreenMode::ChangeDir { input, error } => {
                lines.push(format!("{prompt_style}FlashAgent{reset} {text_dim}\u{b7} {}{reset}", crate::i18n::tr("change folder")));
                lines.push(String::new());
                lines.push(format!(
                    "  {text_dim}{}{reset}",
                    crate::i18n::tr("Folder to work in (relative, absolute, or starting with ~):")
                ));
                lines.push(format!(
                    "  {prompt_style}› {text_bright}{input}\x1b[7m {reset}"
                ));
                if let Some(err) = error {
                    lines.push(format!("  {text_error}{} {err}{reset}", crate::i18n::tr("Error:")));
                } else {
                    lines.push(String::new());
                }
                lines.push(String::new());
                let hints = [("Enter", "open"), ("Esc", "back")];
                lines.push(format!("  {}", crate::key_hints(&hints, width.saturating_sub(2))));
            }
        }

        lines
    }
}

/// `~` is expanded in one place for the whole app, so the folder picker and
/// the tools agree.
pub fn resolve_path(input: &str) -> PathBuf {
    PathBuf::from(flashagent_core::expand_home(input).as_ref())
}

fn wrap_words(text: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        if cur.is_empty() {
            cur.push_str(word);
        } else if cur.chars().count() + 1 + word.chars().count() <= width {
            cur.push(' ');
            cur.push_str(word);
        } else {
            out.push(cur);
            cur = word.to_string();
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The MCP servers a project's `.mcp.json` wants to run, and the answer.
///
/// A project's config can start a program, so a repository somebody else
/// wrote could run code before the owner asked anything. The screen says which
/// program, and the answer is remembered: the same server in the same folder
/// is not asked about again, unless the safe mode is on, where nothing runs
/// without a question every time.
pub struct McpTrustScreen {
    /// The servers to ask about, in order.
    pub servers: Vec<McpServerToAsk>,
    /// Which one is on screen.
    pub current: usize,
    /// The ones the owner said yes to, and that are remembered.
    pub allowed: Vec<String>,
    /// The ones the owner said yes to once: they run now, and the question is
    /// asked again next time.
    pub once: Vec<String>,
}

/// One server to ask about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServerToAsk {
    pub name: String,
    /// The command it runs, with its arguments.
    pub command: String,
}

impl McpTrustScreen {
    pub fn new(servers: Vec<McpServerToAsk>) -> Self {
        Self { servers, current: 0, allowed: Vec::new(), once: Vec::new() }
    }

    /// `Some(true)` when every server has been asked about, `Some(false)` when
    /// the owner stopped asking.
    pub fn handle_key(&mut self, code: KeyCode, mods: KeyModifiers) -> Option<bool> {
        match code {
            KeyCode::Esc => return Some(false),
            KeyCode::Char('c') | KeyCode::Char('C') | KeyCode::Char('\u{0441}') | KeyCode::Char('\u{0421}')
                if mods.contains(KeyModifiers::CONTROL) =>
            {
                return Some(false);
            }
            // Yes, and remember.
            KeyCode::Char('1') | KeyCode::Enter => {
                if let Some(server) = self.servers.get(self.current) {
                    self.allowed.push(server.name.clone());
                    self.advance();
                }
            }
            // Yes, but only this time: the server starts now, and the question
            // is asked again next time. It used to advance without running,
            // which made it indistinguishable from "No".
            KeyCode::Char('2') => {
                if let Some(server) = self.servers.get(self.current) {
                    self.once.push(server.name.clone());
                    self.advance();
                }
            }
            // No.
            KeyCode::Char('3') => {
                self.advance();
            }
            _ => {}
        }
        None
    }

    fn advance(&mut self) {
        self.current += 1;
    }

    pub fn done(&self) -> bool {
        self.current >= self.servers.len()
    }

    pub fn render(&self, width: usize) -> Vec<String> {
        let mut lines = Vec::new();
        let reset = "\x1b[0m";
        let prompt_style = "\x1b[1;38;2;225;175;95m"; // amber accent
        let text_dim = "\x1b[38;2;160;155;145m";
        let text_bright = "\x1b[1;38;2;232;227;218m";
        let text_error = "\x1b[1;38;2;235;105;105m";

        let Some(server) = self.servers.get(self.current) else {
            return lines;
        };

        lines.push(format!("{prompt_style}FlashAgent{reset} {text_dim}\u{b7} {}{reset}", crate::i18n::tr("run this MCP server?")));
        lines.push(String::new());
        lines.push(format!("  {text_bright}{}{reset}", crate::i18n::tr("This project wants to start an MCP server:")));
        lines.push(String::new());
        lines.push(format!("  {text_bright}{}{reset}", crate::text::shown_controls(&server.name)));
        // The command is the whole point of the question: it is what runs.
        for l in wrap_words(&crate::text::shown_controls(&server.command), width.saturating_sub(4).max(20)) {
            lines.push(format!("  {text_dim}{l}{reset}"));
        }
        lines.push(String::new());
        let desc = crate::i18n::tr("It runs a program from this project. Continue only if you trust what it does.");
        for l in wrap_words(desc, width.saturating_sub(4).max(20)) {
            lines.push(format!("  {text_dim}{l}{reset}"));
        }
        lines.push(String::new());
        let options = [
            crate::i18n::tr("1. Yes, and remember"),
            crate::i18n::tr("2. Yes, just this time"),
            crate::i18n::tr("3. No, do not start it"),
        ];
        for opt in options {
            lines.push(format!("  {text_dim}{opt}{reset}"));
        }
        let _ = text_error;
        lines.push(String::new());
        if self.servers.len() > 1 {
            lines.push(format!(
                "  {text_dim}{}{reset}",
                crate::i18n::tr_fill("{current} of {total} servers", &[("current", &(self.current + 1).to_string()), ("total", &self.servers.len().to_string())])
            ));
            lines.push(String::new());
        }
        let hints = [("Enter", crate::i18n::tr("confirm")), ("Esc", crate::i18n::tr("skip the rest"))];
        lines.push(format!("  {}", crate::key_hints(&hints, width.saturating_sub(2))));
        lines
    }
}

/// Asks about the servers a project wants to run, and returns the ones the
/// owner allowed.
///
/// The screen is only shown when there is something to ask about: a project
/// without an `.mcp.json`, or one whose servers were allowed before, opens
/// without a word.
/// What the trust screen decided: the servers to remember, and the ones to
/// start only for this run.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct McpTrustAnswer {
    pub remember: Vec<String>,
    pub once: Vec<String>,
}

pub async fn run_mcp_trust_screen(servers: Vec<McpServerToAsk>) -> anyhow::Result<McpTrustAnswer> {
    use crossterm::{
        cursor,
        event::{Event, KeyEventKind},
        execute,
        terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
    };

    if servers.is_empty() {
        return Ok(McpTrustAnswer::default());
    }

    enable_raw_mode()?;
    let mut stdout = std::io::stdout();
    let _ = execute!(stdout, EnterAlternateScreen, cursor::Hide);

    let mut screen = McpTrustScreen::new(servers);
    let mut painter = crate::screen::Screen::new();

    loop {
        // Every server has been asked about: the screen goes back to the app.
        if screen.done() {
            break;
        }
        let (term_w, _) = crossterm::terminal::size().unwrap_or((80, 24));
        crate::screen::paint_page(&mut painter, &screen.render(term_w as usize), false);

        // A terminal that stops answering the poll must still be left as we
        // found it: `?` here returned before the restore below.
        let ready = match crossterm::event::poll(std::time::Duration::from_millis(50)) {
            Ok(ready) => ready,
            Err(_) => break,
        };
        if ready {
            let event = match crossterm::event::read() {
                Ok(event) => event,
                Err(_) => break,
            };
            if let Event::Key(key) = event {
                if key.kind != KeyEventKind::Release {
                    if let Some(quit) = screen.handle_key(key.code, key.modifiers) {
                        // Esc means "do not start the rest": the ones already
                        // allowed stay allowed.
                        let _ = quit;
                        break;
                    }
                }
            }
        }
    }

    let _ = execute!(stdout, cursor::Show, LeaveAlternateScreen);
    disable_raw_mode()?;

    Ok(McpTrustAnswer { remember: std::mem::take(&mut screen.allowed), once: std::mem::take(&mut screen.once) })
}

pub async fn run_trust_screen(cwd: &mut PathBuf) -> anyhow::Result<StartupAction> {
    use crossterm::{
        cursor,
        event::{Event, KeyEventKind},
        execute,
        terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
    };

    enable_raw_mode()?;
    let mut stdout = std::io::stdout();
    let _ = execute!(stdout, EnterAlternateScreen, cursor::Hide);

    let mut screen = TrustScreen::new(cwd.clone());
    let mut painter = crate::screen::Screen::new();

    let res = loop {
        let (term_w, _) = crossterm::terminal::size().unwrap_or((80, 24));
        crate::screen::paint_page(&mut painter, &screen.render(term_w as usize), false);

        let ready = match crossterm::event::poll(std::time::Duration::from_millis(50)) {
            Ok(ready) => ready,
            Err(_) => break StartupAction::Quit,
        };
        if ready {
            let event = match crossterm::event::read() {
                Ok(event) => event,
                Err(_) => break StartupAction::Quit,
            };
            if let Event::Key(key) = event {
                if key.kind != KeyEventKind::Release {
                    if let Some(action) = screen.handle_key(key.code, key.modifiers) {
                        break action;
                    }
                }
            }
        }
    };

    if res == StartupAction::Continue {
        *cwd = screen.cwd;
    }

    let _ = execute!(stdout, cursor::Show, LeaveAlternateScreen);
    disable_raw_mode()?;

    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The screen says which program it wants to run: that is the whole
    /// point of the question.
    #[test]
    fn the_mcp_screen_names_the_command_it_wants_to_run() {
        let screen = McpTrustScreen::new(vec![McpServerToAsk {
            name: "sqlite".into(),
            command: "uvx mcp-server-sqlite --db-path data.db".into(),
        }]);
        let lines = screen.render(100).join("\n");
        assert!(lines.contains("sqlite"), "{lines}");
        assert!(lines.contains("uvx mcp-server-sqlite"), "{lines}");
    }

    /// "Yes, and remember" allows the server; "just this time" does not.
    #[test]
    fn the_mcp_screen_remembers_only_what_was_asked_to_remember() {
        let servers = vec![
            McpServerToAsk { name: "one".into(), command: "run one".into() },
            McpServerToAsk { name: "two".into(), command: "run two".into() },
        ];

        let mut screen = McpTrustScreen::new(servers.clone());
        screen.handle_key(KeyCode::Char('1'), KeyModifiers::NONE);
        assert_eq!(screen.allowed, vec!["one".to_string()]);
        screen.handle_key(KeyCode::Char('2'), KeyModifiers::NONE);
        assert_eq!(screen.allowed, vec!["one".to_string()], "just this time is not remembered");
        assert_eq!(screen.once, vec!["two".to_string()], "just this time does not run either");
        assert!(screen.done());

        // "No" is not a yes.
        let mut screen = McpTrustScreen::new(servers.clone());
        screen.handle_key(KeyCode::Char('3'), KeyModifiers::NONE);
        assert!(screen.allowed.is_empty());
        assert!(screen.once.is_empty(), "No is not a yes");

        // Esc stops asking; what was allowed stays allowed.
        let mut screen = McpTrustScreen::new(servers);
        screen.handle_key(KeyCode::Char('1'), KeyModifiers::NONE);
        let quit = screen.handle_key(KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(quit, Some(false));
        assert_eq!(screen.allowed, vec!["one".to_string()]);
    }

    #[test]
    fn test_startup_initial_selection() {
        let screen = TrustScreen::new(PathBuf::from("/tmp"));
        assert_eq!(screen.selected, 0);
        assert_eq!(screen.mode, TrustScreenMode::Select);
    }

    #[test]
    fn test_startup_navigation_and_numbers() {
        let mut screen = TrustScreen::new(PathBuf::from("/tmp"));
        screen.down();
        assert_eq!(screen.selected, 1);
        screen.down();
        assert_eq!(screen.selected, 2);
        screen.down();
        assert_eq!(screen.selected, 0);
        screen.up();
        assert_eq!(screen.selected, 2);

        screen.handle_key(KeyCode::Char('1'), KeyModifiers::empty());
        assert_eq!(screen.selected, 0);
        screen.handle_key(KeyCode::Char('3'), KeyModifiers::empty());
        assert_eq!(screen.selected, 2);
        screen.handle_key(KeyCode::Char('2'), KeyModifiers::empty());
        assert_eq!(screen.selected, 1);
    }

    #[test]
    fn test_startup_actions() {
        let mut screen = TrustScreen::new(PathBuf::from("/tmp"));
        let act = screen.handle_key(KeyCode::Enter, KeyModifiers::empty());
        assert_eq!(act, Some(StartupAction::Continue));

        screen.selected = 2;
        let act = screen.handle_key(KeyCode::Enter, KeyModifiers::empty());
        assert_eq!(act, Some(StartupAction::Quit));

        let act = screen.handle_key(KeyCode::Esc, KeyModifiers::empty());
        assert_eq!(act, Some(StartupAction::Quit));
    }

    #[test]
    fn test_startup_change_directory_flow() {
        let mut screen = TrustScreen::new(PathBuf::from("/tmp"));
        screen.selected = 1;
        let act = screen.handle_key(KeyCode::Enter, KeyModifiers::empty());
        assert_eq!(act, None);
        assert!(matches!(screen.mode, TrustScreenMode::ChangeDir { .. }));

        for c in "nonexistent_dir_12345".chars() {
            screen.handle_key(KeyCode::Char(c), KeyModifiers::empty());
        }
        screen.handle_key(KeyCode::Enter, KeyModifiers::empty());
        if let TrustScreenMode::ChangeDir { ref error, .. } = screen.mode {
            assert!(error.is_some());
        } else {
            panic!("Expected ChangeDir mode");
        }

        // Esc returns to Select mode.
        screen.handle_key(KeyCode::Esc, KeyModifiers::empty());
        assert_eq!(screen.mode, TrustScreenMode::Select);
    }

    #[test]
    fn test_startup_rendering_content() {
        let screen = TrustScreen::new(PathBuf::from("/test/path"));
        let rendered = screen.render(80);
        let joined = rendered.join("\n");
        assert!(joined.contains("trust this folder?"));
        assert!(joined.contains("/test/path"));
        assert!(joined.contains("read, edit and run commands"));
        assert!(joined.contains("1. Yes, continue"));
        assert!(joined.contains("2. Change folder"));
        assert!(joined.contains("3. No, quit"));
        assert!(joined.contains("Esc"));
    }
}
