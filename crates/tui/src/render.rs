use super::*;
mod dock;
use flashagent_tui::i18n::tr_fill;
use flashagent_tui::anim::{self, Rgb};
use flashagent_tui::theme;

pub(crate) fn color(kind: LineKind) -> crossterm::style::Color {
    match kind {
        LineKind::User => crossterm::style::Color::Rgb { r: 245, g: 240, b: 232 },
        LineKind::Assistant => crossterm::style::Color::Rgb { r: 232, g: 227, b: 218 },
        LineKind::Reasoning => crossterm::style::Color::Rgb { r: 140, g: 135, b: 130 },
        LineKind::Tool => crossterm::style::Color::Rgb { r: 160, g: 155, b: 145 },
        LineKind::ToolError => crossterm::style::Color::Rgb { r: 230, g: 110, b: 95 },
        LineKind::Diff => crossterm::style::Color::Rgb { r: 145, g: 205, b: 140 },
        LineKind::System => crossterm::style::Color::Rgb { r: 160, g: 155, b: 145 },
        // The card paints its own rules and headings; the body reads as an
        // answer, not as a warning.
        LineKind::Compaction => crossterm::style::Color::Rgb { r: 232, g: 227, b: 218 },
        // The rule paints its own muted label and will use this when a row has
        // no ANSI of its own.
        LineKind::Model => crossterm::style::Color::Rgb { r: 160, g: 155, b: 148 },
        // Between the tool colour and the reasoning grey: a child is work in
        // progress, closer to a tool call than to something said.
        LineKind::Subagent => crossterm::style::Color::Rgb { r: 138, g: 180, b: 248 },
    }
}

/// The screen is one list of rows: the end of the transcript, then the live tail
/// (streaming line, open tool, cards, input, footer). `flashagent_tui::screen`
/// writes only the rows that changed, in place, so nothing flickers however
/// often a frame comes.
pub(crate) struct Renderer {
    /// Lines scrolled back from the bottom; 0 is anchored.
    pub(crate) scroll_offset: usize,
    /// All lines, settled and tail, less what fits on screen.
    pub(crate) max_scroll: usize,
    /// Lines last frame, so a view scrolled back stays on what the user reads
    /// while new lines arrive under it.
    total_lines: usize,
    /// The conversation rows on screen: the first one's index (settled, then live)
    /// and how many, from the top of the screen. For clicks.
    chat_view: (usize, usize),
    /// Screen row of each pinned subagent row, with the id to open. A click is
    /// matched here rather than against the transcript: these rows are not part
    /// of it, so F2 never reaches them.
    agent_screen: Vec<(usize, String)>,
    /// Where the first pinned subagent row sits in the tail, when the work box
    /// is up. A click is matched against this rather than counted back from the
    /// end of the composer: the composer block below the box has rows of its
    /// own that belong to no child.
    agent_first: Option<usize>,
    /// The pinned rows and the ones the mouse has opened, handed from `frame`
    /// to `paint_layout`, which is where they land on a screen row.
    agent_plan: Vec<(String, String)>,
    agent_open: Vec<String>,
    screen: flashagent_tui::screen::Screen,
    /// The card on screen last frame and when it opened.
    card: (CardKey, u64),
    /// Where the open card's rows sit on screen, for a press. Recorded every
    /// frame rather than counted back from the bottom: a card taller than the
    /// terminal has its top cut off, and the rows under it are the footer.
    pub(crate) card_rows: Option<CardRows>,
    /// The cells inside the card that answer a press, by card line.
    card_hits: Vec<CardHitRow>,
    /// The transcript rows on screen. They start at the top: everything else
    /// (work box, card, footer) is pinned under them. The scrollbar's track
    /// is exactly these rows, and a click above them never means the chat.
    pub(crate) chat_rows_on_screen: usize,
    /// The screen's width, as last painted: the scrollbar lives in the last
    /// column, and a press is told by its column.
    pub(crate) screen_width: usize,
    /// First screen row of the transcript. The launcher is centred in the available room.
    top_pad: usize,
    /// A thumb under the mouse: where it was grabbed and what the scroll
    /// looked like then. Moving the mouse maps the row difference back
    /// through the proportion the track stood at when the drag began.
    pub(crate) scrollbar_drag: Option<ScrollbarDrag>,
    /// The context gauge's columns at the end of the status row, when the
    /// row shows one. `frame` measures it, `paint_layout` says which screen
    /// row the status landed on.
    status_gauge_cols: Option<(u16, u16)>,
    /// (row, from column, to column) of the gauge on screen, for a click.
    status_gauge: Option<(u16, u16, u16)>,
    /// The permission-mode label's columns on the status row, when it is a
    /// control (not during a goal, whose mode is fixed).
    status_mode_cols: Option<(u16, u16)>,
    /// The provider's name on the status row: a press opens the provider menu.
    status_provider_cols: Option<(u16, u16)>,
    status_provider: Option<(u16, u16, u16)>,
    /// The model's name: a press opens the model menu.
    status_model_cols: Option<(u16, u16)>,
    status_model: Option<(u16, u16, u16)>,
    /// (row, from column, to column) of that label on screen.
    status_mode: Option<(u16, u16, u16)>,
    /// Where the pointer was last seen: the scrollbar shows itself only to a
    /// hand near the right edge of the transcript.
    pub(crate) mouse_at: Option<(u16, u16)>,
    /// Screen row of the "more lines below" marker, when one is painted: a
    /// click there returns to the bottom, the way End does.
    scroll_marker: Option<usize>,
    /// Half-open cell range in the overlay header, translated to screen
    /// coordinates only if the header itself is on screen.
    overlay_close_cols: Option<(u16, u16)>,
    overlay_close: Option<(usize, u16, u16)>,
    /// The command popup's place on the last frame, when one was open.
    pub(crate) popup_rows: Option<PopupRows>,
    /// The plan box on screen: (first row, one past the last row, from
    /// column, to column). Any press inside the box sends it away; the header
    /// row is the one that lights on a hover.
    pub(crate) plan_zone: Option<(usize, usize, usize, usize)>,
    /// Set whenever visible state changes so idle ticks can skip redraws
    /// without invalidating `Screen`'s row-diff cache.
    dirty: bool,
}

/// Where the command popup sat on the last frame. A press on one of its rows
/// picks the item, the way Tab completes the one in use.
pub(crate) struct PopupRows {
    top: usize,
    /// Popup rows the screen cut away above.
    skipped: usize,
    count: usize,
}

impl PopupRows {
    /// The popup row a screen row holds: 0 is the top border, the item rows
    /// follow, the last row is the bottom border. `None` off the popup.
    pub(crate) fn height(&self) -> usize { self.count }

    pub(crate) fn row_at(&self, row: u16) -> Option<usize> {
        let at = (row as usize).checked_sub(self.top)? + self.skipped;
        (at > 0 && at + 1 < self.count).then_some(at)
    }
}

/// Where the scrollbar thumb sits while it is being dragged.
pub(crate) struct ScrollbarDrag {
    grab_row: u16,
    grab_offset: usize,
    thumb_len: usize,
    track_len: usize,
    max_scroll: usize,
}

/// The scrollbar's geometry on screen. `top` and `len` are screen rows of the
/// thumb, `track_len` the transcript rows it moves across, `column` the cell
/// it is drawn in.
pub(crate) struct Scrollbar {
    pub(crate) column: usize,
    pub(crate) top: usize,
    pub(crate) len: usize,
    pub(crate) track_len: usize,
}

pub(crate) struct FrameState<'a> {
    pub(crate) input: &'a flashagent_tui::Composer,
    pub(crate) project: &'a str,
    pub(crate) effort: &'a str,
    pub(crate) task_caption: Option<&'a str>,
    pub(crate) task_activity: Option<&'a str>,
    pub(crate) home: bool,
    pub(crate) list_unavailable: bool,
    /// The provider in use and its model, at the end of the status line: the
    /// first to go when it is narrow.
    pub(crate) provider: (&'a str, &'a str),
    /// Ctrl+F: the query and the prompt it found.
    pub(crate) history_search: Option<(&'a str, Option<&'a str>)>,
    pub(crate) mode: PermissionMode,
    /// The safe mode is on: the shell, the web and the subagents are off.
    pub(crate) safe_mode: bool,
    pub(crate) is_goal_active: bool,
    pub(crate) goal_progress: Option<&'a str>,
    /// An automatic reconnect is waiting or running: attempt and ceiling.
    pub(crate) reconnecting: Option<(usize, usize)>,
    pub(crate) reasoning_expand: ReasoningExpansion,
    pub(crate) running: bool,
    /// Seconds the server asked us to wait before the next attempt, while that
    /// wait is still running: the turn is not stalled, it is rate limited.
    pub(crate) rate_limit_wait: Option<u64>,
    /// Generation speed over the last 3 seconds; `None` when counters are off.
    pub(crate) tokens_per_sec: Option<f64>,
    /// `draft 81%`: how much of a draft model's guessing the model kept.
    pub(crate) draft_acceptance: Option<&'a str>,
    /// Tokens this turn has generated, so what a turn cost is on the line that
    /// is already reporting its speed, rather than only in `/goal`.
    pub(crate) turn_tokens: Option<String>,
    /// What the session has cost, only where the backend prices its turns. Absent
    /// otherwise: a local model is not free, it is unpriced, and "$0.00" would
    /// say the wrong thing confidently.
    pub(crate) cost_display: Option<&'a str>,
    pub(crate) confirm_selection: ConfirmChoice,
    pub(crate) review: &'a ApprovalReview,
    pub(crate) question_state: Option<&'a QuestionUiState>,
    pub(crate) custom_placeholder: Option<&'a str>,
    pub(crate) suggested_prompt: Option<&'a str>,
    pub(crate) copy_toast: Option<&'a str>,
    pub(crate) prefill_status: Option<&'a str>,
    pub(crate) ttft_display: Option<&'a str>,
    /// The share of the prompt the server read from its cache.
    pub(crate) cache_display: Option<&'a str>,
    /// A model server on this machine or the local network, where a time to
    /// first token means something about the hardware. A hosted API's is a queue
    /// and a network, so the cache share is the honest thing to report there.
    pub(crate) nearby_server: bool,
    /// Compact active orchestrator role badge (`"P"` / `"E"`) when an orchestrator preset is active.
    pub(crate) role_badge: Option<&'a str>,
    pub(crate) background: Option<&'a str>,
    pub(crate) background_style: NoticeStyle,
    pub(crate) turn_phase: Option<&'a TurnPhase>,
    pub(crate) attachments: &'a [String],
    pub(crate) channel_prompt: Option<&'a str>,
    /// Title of the card `channel_prompt` fills.
    pub(crate) prompt_title: &'a str,
    pub(crate) context_warn_threshold: usize,
    /// What the server said the window is. `None` before it answers: the
    /// capacity in use is then a guess, and a percentage off it is a guess
    /// wearing the clothes of a number.
    pub(crate) context_reported: bool,
    pub(crate) pending_steers: &'a [(String, Vec<Attachment>)],
    /// Every subagent row, pinned above the composer: id and the line itself.
    pub(crate) agent_rows: &'a [(String, String)],
    /// The rows the mouse has opened, by id.
    pub(crate) agent_expanded: &'a [&'a str],
    /// The prose a phase replaced, by id.
    pub(crate) agent_details: &'a std::collections::HashMap<String, String>,
    /// Background commands still running, one line each: they belong in the same
    /// box as the subagents, because both are work under way that the transcript
    /// does not show.
    pub(crate) background_rows: &'a [String],
    pub(crate) queued_commands: &'a [String],
    /// Background commands still running.
    pub(crate) background_tasks: usize,
    /// A foreground shell command Ctrl+B can move to the background.
    pub(crate) shell_running: bool,
    /// The colour of how the last turn ended, and how far (0..=1) it has faded.
    pub(crate) composer_flash: Option<(Rgb, f32)>,
    /// Both ends of the selection being dragged, in screen coordinates.
    pub(crate) selection: Option<((u16, u16), (u16, u16))>,
    /// Where the pointer sits on the open overlay's card: the line counted
    /// from the card's first row, and the column from the screen's left edge.
    pub(crate) overlay_hover: Option<(usize, u16)>,
    /// The screen row and column the pointer is on, when it is over the
    /// transcript: the rows and buttons a click can reach mark themselves.
    pub(crate) hover_chat: Option<(u16, u16)>,
    /// The card line a click just landed on: the row keeps a pressed look.
    pub(crate) overlay_flash: Option<usize>,
    /// The pointer is on the status line's context gauge.
    pub(crate) hover_gauge: bool,
    /// The pointer is on the permission-mode label.
    pub(crate) hover_mode: bool,
    /// The pointer is on the "more lines below" marker.
    pub(crate) hover_marker: bool,
    /// The pointer is on the plan box's header, when one is drawn.
    pub(crate) hover_plan: bool,
    /// The pointer is on the status line's provider or model name.
    pub(crate) hover_provider: bool,
    pub(crate) hover_model: bool,
    /// The live plan, when the box may draw it. `None` while it is empty,
    /// finished, or the hand sent it away.
    pub(crate) plan: Option<&'a [flashagent_tools::plan_tool::PlanStep]>,
    /// A click on a welcome-card button, the gauge or the marker: those cells
    /// keep a pressed look for a moment.
    pub(crate) zone_flash: Option<(u16, usize, usize)>,
}

/// To know when a new card opens and should unfold.
#[derive(Clone, Copy, PartialEq)]
enum CardKey {
    Composer,
    Approval,
    Channel,
    Question,
    Overlay(std::mem::Discriminant<Overlay>),
}

/// Where the open card's rows sit on screen, for a press. Every drawn row
/// keeps the card line it shows: a card taller than the screen, or one still
/// unfolding, does not draw every line, and a press must not read the next
/// drawn row as the next line.
pub(crate) struct CardRows {
    /// The screen row the drawn rows start at; 0 when the screen cut their
    /// head off.
    top: usize,
    /// The drawn row that `top` holds.
    first: usize,
    /// The card line of every drawn row, `None` for a row the card put there
    /// itself (the note about the rows it did not show).
    lines: Vec<Option<usize>>,
}

impl CardRows {
    /// The card line a screen row reads as, when the row is on the card.
    pub(crate) fn line_at(&self, row: u16) -> Option<usize> {
        let drawn = (row as usize).checked_sub(self.top)? + self.first;
        self.lines.get(drawn).copied().flatten()
    }
}

/// What a press on a card row does, in the card's own terms; the key path
/// decides the rest, so a click and a key cannot disagree.
#[derive(Clone, Copy)]
pub(crate) enum CardHit {
    Effort,
    /// An approval button: Allow, Always allow or Deny.
    Confirm(ConfirmChoice),
    Review,
    /// A question option, by index.
    Option(usize),
    /// The "Something else" row that starts a written answer.
    Write,
    /// Yes or no on the channel card.
    Yes(bool),
}

/// A press target inside a card: the card line, its columns in screen cells,
/// and what the press does.
struct CardHitRow {
    at: usize,
    from: usize,
    to: usize,
    hit: CardHit,
}

const BORDER: Rgb = Rgb(95, 90, 85);
const BORDER_ESC: &str = "\x1b[38;2;95;90;85m";

/// The rows for the box that sits above the composer: the subagents under way,
/// the background commands under way, and the edges that say this is not the
/// conversation. Empty when nothing is running, so an idle screen has no box
/// standing there with nothing in it.
///
/// Pure, so the shape of the box can be checked without a terminal.
pub(crate) fn work_box(
    agent_rows: &[(String, String)],
    expanded: &[&str],
    details: &std::collections::HashMap<String, String>,
    background_rows: &[String],
    width: usize,
    t: u64,
) -> Vec<(LineKind, String)> {
    let mut body: Vec<(LineKind, String)> = Vec::new();
    for (id, line) in agent_rows {
        // `box_inner` is the room a body row may fill behind the box's own two
        // columns of indent, so a child's row is handed two columns more than
        // that: `AgentTree::line` counts its `width` as the whole row, mark
        // included, and the indent is added on the way in here.
        body.push((LineKind::Tool, live_row(&format!("  {line}"), t)));
        if expanded.contains(&id.as_str()) {
            if let Some(detail) = details.get(id) {
                body.push((LineKind::Tool, format!("\x1b[38;2;135;130;125m{detail}\x1b[0m")));
            }
        }
    }
    for row in background_rows {
        body.push((LineKind::Tool, live_row(&format!("  {row}"), t)));
    }
    if body.is_empty() {
        return Vec::new();
    }
    let edge = "\x1b[38;2;95;90;85m";
    // As wide as the composer block under it, not two columns narrower. Both
    // start at column 0 and both are closed on the right, so a narrower box
    // makes the right-hand wall step in exactly at the seam, and a seam that
    // steps looks like two frames rather than one.
    let box_w = width;
    // The title is cut to the room the top edge actually has. A title longer than
    // the box made the top edge wider than the window, which pushed the whole
    // layout one row over: the box has to close, so the words give way.
    //
    // Three fixed columns go to `╭`, the `─` that follows it, and `╮`; what is
    // left is the title and the run of dashes that closes the edge. Every branch
    // has to land on exactly that room, or the top edge and the bottom one stop
    // being the same width and the box no longer closes. A box too narrow for
    // even that one `─` drops it, rather than pushing the edge a column wider
    // than the bottom of its own frame.
    let lead = usize::from(box_w >= 3);
    let room = box_w.saturating_sub(2 + lead);
    let full = flashagent_tui::i18n::tr(" subagents & background ");
    let title: String = if visible_width(full) <= room {
        full.to_string()
    } else if visible_width(" work ") <= room {
        " work ".to_string()
    } else if room == 0 {
        String::new()
    } else {
        // Narrower than the word: what is left says there was more. Cut by
        // cells, since a translated title may hold wide characters.
        let mut cut_title = clip_ansi(full.trim(), room - 1);
        cut_title.push('\u{2026}');
        cut_title
    };
    let dashes = room.saturating_sub(visible_width(&title));
    let mut out = vec![(
        LineKind::Tool,
        format!(
            "{edge}\u{256d}{}{title}{edge}{}\u{256e}\x1b[0m",
            "\u{2500}".repeat(lead),
            "\u{2500}".repeat(dashes)
        ),
    )];
    // The sides run the height of the box, not only its edges: a body row
    // pushed raw left the frame open down both sides, so the rows read as
    // transcript rather than as work in progress.
    for (kind, row) in body {
        out.push((kind, pad_box_row(&row, box_w)));
    }
    // `├─┤`, not `╰─╯`: the composer draws its own bottom edge, and this is the
    // top of that half of the block, so the sides carry on unbroken.
    out.push((
        LineKind::Tool,
        format!("{edge}\u{251c}{}\u{2524}\x1b[0m", "\u{2500}".repeat(box_w.saturating_sub(2))),
    ));
    out
}

/// Every row the box holds is work that is under way: a child leaves the box when
/// it ends, and a command is listed only while it runs. So the whole box sweeps,
/// at the period and between the colours the call in flight uses: one movement
/// across the interface rather than a second one invented here. Animations off
/// leaves it still, which is the setting's promise and not a special case here.
fn live_row(plain: &str, _t: u64) -> String {
    format!("\x1b[38;2;160;155;145m{plain}\x1b[0m")
}

/// A background command as a row of the work box. `box_inner` is the room left
/// inside the box's own frame once its two columns of indent are spent, so the
/// mark and its trailing space and the ` · {elapsed}` that closes the row all
/// come out of the command instead of painting through the right edge.
///
/// The mark turns while the command runs. A `▸` says a command was started and
/// reads the same for a server that is still serving and for a build that died
/// four minutes ago, and this box only ever lists the running ones. So the mark
/// is the only place the difference between "just started" and "been at it a
/// while" can be told apart from.
pub(crate) fn background_row(command: &str, elapsed: &str, box_inner: usize, mark: &str) -> String {
    // The indent is already outside `box_inner`, so counting it again here
    // would throw two columns away rather than keep the row inside the box.
    let spent = visible_width(mark) + 1 + 3 + visible_width(elapsed);
    let cmd = flashagent_tui::truncate_middle(command, box_inner.saturating_sub(spent).max(4));
    format!("{mark} {cmd} \u{b7} {elapsed}")
}

/// The box's own top and bottom edges. A click has to skip them to land on the
/// row it belongs to, so the caller needs the count rather than guessing.
pub(crate) const WORK_BOX_EDGES: usize = 2;

#[cfg(test)]
mod work_box_tests {
    /// The colours a body row carries at one moment, for comparing two.
    fn row_colour(t: u64) -> String {
        work_box(&[("sub1".into(), "\u{25b8} researcher".into())], &[], &Default::default(), &[], 60, t)[1].1.clone()
    }

    /// The box sweeps because every row in it is work that is running: a child
    /// leaves when it ends, and a command is listed only while it runs. With
    /// animations off it must still be readable, which is that setting's promise
    /// rather than a special case made here.
    #[test]
    fn the_box_of_running_work_is_still() {
        // One movement on a running turn is the spinner; a sweep across every
        // row of the box made a large block of text crawl under the prompt.
        flashagent_tui::anim::set_enabled(true);
        assert_eq!(row_colour(0), row_colour(900), "the work box must not sweep");
        flashagent_tui::anim::set_enabled(false);
        assert_eq!(row_colour(0), row_colour(900), "still is still with animations off");
        flashagent_tui::anim::set_enabled(true);
    }
    use super::*;

    fn plain(rows: &[(LineKind, String)]) -> Vec<String> {
        rows.iter().map(|(_, t)| flashagent_tui::strip_ansi(t)).collect()
    }

    fn agent(id: &str, line: &str) -> (String, String) {
        (id.to_string(), line.to_string())
    }

    #[test]
    fn an_idle_screen_has_no_box_at_all() {
        assert!(work_box(&[], &[], &Default::default(), &[], 80, 0).is_empty(), "an empty box would stand there saying nothing");
    }

    #[test]
    fn subagents_and_background_commands_share_one_box() {
        let rows = work_box(
            &[agent("sub1", "  \u{25b8} researcher \u{b7} tooling grep")],
            &[],
            &Default::default(),
            &["  \u{25b8} cargo test \u{b7} 12s".to_string()],
            80,
            0,
        );
        let text = plain(&rows);
        assert_eq!(text.len(), 4, "two edges around two rows: {text:?}");
        assert!(text[0].contains('\u{256d}') && text[0].contains('\u{256e}'), "the top edge is closed: {text:?}");
        assert!(text[3].contains('\u{251c}') && text[3].contains('\u{2524}'), "the bottom edge is closed: {text:?}");
        assert!(text[1].contains("researcher"), "the child is in the box: {text:?}");
        assert!(text[2].contains("cargo test"), "and the background command beside it: {text:?}");
        assert_eq!(text[0].chars().count(), text[3].chars().count(), "the edges are the same width: {text:?}");
        assert_eq!(text[0].chars().count(), 80, "the whole window, the composer's own width: {text:?}");
    }

    #[test]
    fn an_opened_child_adds_its_detail_inside_the_same_box() {
        let details: std::collections::HashMap<String, String> =
            [("sub1".to_string(), "      grepping for the token tracker".to_string())].into_iter().collect();
        let rows = work_box(&[agent("sub1", "  \u{25b8} researcher")], &["sub1"], &details, &[], 80, 0);
        let text = plain(&rows);
        assert!(text[2].contains("grepping for the token tracker"), "{text:?}");
    }

    #[test]
    fn the_box_is_exactly_as_wide_as_the_composer_under_it() {
        for width in [20usize, 40, 80, 200] {
            let rows = work_box(&[agent("sub1", "  \u{25b8} coder")], &[], &Default::default(), &[], width, 0);
            let text = plain(&rows);
            let top = text[0].chars().count();
            let bottom = text[2].chars().count();
            assert_eq!(top, bottom, "the box must close at {width}: {text:?}");
            // The composer draws its block at the full width, and both start at
            // column 0, so a box two columns narrower makes the right-hand wall
            // step in exactly at the seam.
            assert_eq!(top, width, "the box must line up with the composer, not sit inside it: {width}: {text:?}");
        }
    }

    #[test]
    fn the_edges_are_equal_at_every_narrow_width_too() {
        // Below eleven columns the title is cut rather than shortened, and that
        // branch used to hand the top edge one more column than the bottom one.
        for width in 4usize..=32 {
            let rows = work_box(&[agent("sub1", "  \u{25b8} coder")], &[], &Default::default(), &[], width, 0);
            let text = plain(&rows);
            let top = text[0].chars().count();
            let bottom = text[2].chars().count();
            assert_eq!(top, bottom, "the edges must be the same width at {width}: {text:?}");
            assert_eq!(top, width, "the box must close at the window's width at {width}: {text:?}");
        }
    }

    #[test]
    fn the_box_is_framed_on_both_sides_for_its_whole_height() {
        let rows = work_box(
            &[agent("sub1", "  \u{25b8} researcher")],
            &[],
            &Default::default(),
            &["  \u{25b8} cargo test".to_string()],
            40,
            0,
        );
        for row in plain(&rows).iter().skip(1).take(2) {
            assert!(row.starts_with('\u{2502}') && row.ends_with('\u{2502}'), "a body row has no sides: {row:?}");
        }
    }

    /// The room a pinned row gets, spelled out: the box is the window wide,
    /// `pad_box_row` keeps `width - 2` inside its own frame, and the box spends
    /// two of those on its indent. A row built to that budget survives whole,
    /// while one cell more of it is cut -- which is what turned a phase label
    /// into "thinkin" with no ellipsis to say it had been.
    #[test]
    fn a_child_row_fills_the_room_inside_the_box_and_no_more() {
        let width = 60;
        let fits = "  \u{25b8} researcher \u{b7} thinking";
        let rows = work_box(&[agent("sub1", fits)], &[], &Default::default(), &[], width, 0);
        assert!(
            plain(&rows)[1].contains("thinking"),
            "a row that fits the room must not be cut: {:?}",
            plain(&rows)[1]
        );
        let over = format!("{fits} and a good deal more than the box has room for");
        let rows = work_box(&[agent("sub1", &over)], &[], &Default::default(), &[], width, 0);
        let body = plain(&rows)[1].clone();
        assert_eq!(body.chars().count(), width, "the row is still the width of the box: {body:?}");
        assert!(
            !body.trim_end().ends_with("room for"),
            "the row must stop at the wall: {body:?}"
        );
    }

    #[test]
    fn a_long_phase_stays_inside_its_own_box() {
        let long = format!("  \u{25b8} researcher \u{b7} {}", "grepping the token tracker ".repeat(6));
        for width in [30usize, 60, 120] {
            let rows = work_box(&[agent("sub1", &long)], &[], &Default::default(), &[], width, 0);
            for row in plain(&rows) {
                assert_eq!(row.chars().count(), width, "every row of the box is exactly the window wide: {width}: {row:?}");
            }
        }
    }

    #[test]
    fn a_background_row_fits_the_room_left_inside_the_box() {
        let cmd = "cargo test -p flashagent-core --lib --release -- --nocapture";
        for inner in [20usize, 40, 76] {
            let row = background_row(cmd, "1h02m", inner, "\u{25b8}");
            assert!(
                flashagent_tui::visible_width(&row) <= inner,
                "the row must fit {inner} columns with its indent: {row:?}"
            );
            assert!(row.contains("1h02m"), "the elapsed time is never the thing that is cut: {row:?}");
        }
        // Narrower than the marks themselves: the row is longer than the box,
        // and `pad_box_row` is what keeps it from painting through the side.
        let cramped = background_row(cmd, "1h02m", 10, "\u{25b8}");
        assert!(flashagent_tui::visible_width(&cramped) > 10, "the marks alone overrun a tiny box: {cramped:?}");
    }

    /// A child's row and a background command's row are two kinds of row in one
    /// box, so they have to be measured the same way: both fill the room behind
    /// the box's own two columns of indent, and both land inside `pad_box_row`
    /// without being cut. The phase is the part that shows the arithmetic -- it
    /// is at the far end of the row, where a two-column shortfall shows up as
    /// "thinkin" with no ellipsis.
    #[test]
    fn both_kinds_of_row_in_the_box_fill_the_same_room() {
        for width in [40usize, 80, 120] {
            let box_inner = width - 4;
            let mut tree = flashagent_tui::agents::AgentTree::default();
            tree.apply(&flashagent_core::SubagentEvent {
                id: "sub1".into(),
                role: "researcher".into(),
                event: flashagent_core::LoopEvent::ToolStarted { id: "c1".into(), name: "read_file".into(), args_json: "{}".into() },
                provider: None,
                model: None,
            });
            // The row is handed the indent back, because `line` counts its
            // `width` as the whole row while the indent is added by the box.
            let rows = tree.pinned_rows(box_inner + 2, "\u{25b8}");
            let bg = background_row("cargo test -p flashagent-core --lib", "12s", box_inner, "\u{25b8}");
            let boxed = work_box(
                &rows,
                &[],
                &Default::default(),
                &[bg],
                width,
                0,
            );
            for row in plain(&boxed) {
                assert_eq!(row.chars().count(), width, "every row is the width of the box at {width}: {row:?}");
            }
            let body = plain(&boxed)[1].clone();
            assert!(body.contains("read_file"), "the phase has to survive whole at {width}: {body:?}");
        }
    }

    #[test]
    fn the_box_closes_onto_the_composer_rather_than_starting_a_second_one() {
        let rows = work_box(&[agent("sub1", "  \u{25b8} coder")], &[], &Default::default(), &[], 80, 0);
        let text = plain(&rows);
        let edges = text.iter().filter(|r| r.starts_with('\u{256d}') || r.starts_with('\u{251c}')).count();
        assert_eq!(edges, WORK_BOX_EDGES, "the box has two edges of its own: {text:?}");
        assert!(text.last().unwrap().starts_with('\u{251c}'), "the box opens into the composer: {text:?}");
    }
}

impl Renderer {
    pub(crate) fn new() -> Self {
        Self {
            scroll_offset: 0,
            max_scroll: 0,
            total_lines: 0,
            chat_view: (0, 0),
    agent_screen: Vec::new(),
            agent_first: None,
    agent_plan: Vec::new(),
    agent_open: Vec::new(),
            screen: flashagent_tui::screen::Screen::new(),
            card: (CardKey::Composer, 0),
            card_rows: None,
            card_hits: Vec::new(),
            chat_rows_on_screen: 0,
            screen_width: 0,
            top_pad: 0,
            scrollbar_drag: None,
            status_gauge_cols: None,
            status_gauge: None,
            status_mode_cols: None,
            status_mode: None,
            status_provider_cols: None,
            status_provider: None,
            status_model_cols: None,
            status_model: None,
            mouse_at: None,
            scroll_marker: None,
            overlay_close_cols: None,
            overlay_close: None,
            popup_rows: None,
            plan_zone: None,
            dirty: true,
        }
    }

    /// The scrollbar's geometry, when there is anything to scroll. The thumb
    /// is the share of the conversation the screen shows, sitting where the
    /// view is: at the top of the track while the view is scrolled all the
    /// way back, at its end while anchored. It shows itself only to a hand
    /// near the right edge of the transcript, or one already holding the
    /// thumb. Bolted over the last column, always on, it was furniture
    /// nobody asked for.
    pub(crate) fn scrollbar(&self) -> Option<Scrollbar> {
        if !self.scrollbar_visible() {
            return None;
        }
        let track = self.chat_rows_on_screen;
        if self.max_scroll == 0 || track == 0 || self.total_lines == 0 {
            return None;
        }
        let visible = self.chat_view.1.max(1);
        let len = (((visible * track) / self.total_lines).max(2)).min(track);
        let room = track - len;
        let span = self.max_scroll.max(1);
        let top = self.top_pad + ((self.max_scroll - self.scroll_offset.min(self.max_scroll)) * room) / span;
        Some(Scrollbar { column: self.screen_width.saturating_sub(1), top, len, track_len: track })
    }

    /// A press in the scrollbar's column: page toward the press when it
    /// landed on the track past the thumb, then take a hold of the thumb
    /// either way, so a drag can start from anywhere on the track. A press
    /// in any other column is not the scrollbar's, whatever else it lands on.
    pub(crate) fn scrollbar_press(&mut self, row: u16, column: u16) -> bool {
        let Some(sb) = self.scrollbar() else { return false };
        if column as usize != sb.column {
            return false;
        }
        let hit = row as usize;
        if hit < self.top_pad || hit >= self.top_pad + sb.track_len {
            return false;
        }
        if hit < sb.top {
            self.scroll_up(self.chat_view.1.max(1));
        } else if hit >= sb.top + sb.len {
            self.scroll_down(self.chat_view.1.max(1));
        }
        let sb = self.scrollbar().unwrap_or(sb);
        self.scrollbar_drag = Some(ScrollbarDrag {
            grab_row: row,
            grab_offset: self.scroll_offset,
            thumb_len: sb.len,
            track_len: sb.track_len,
            max_scroll: self.max_scroll,
        });
        true
    }

    /// The thumb follows the mouse: a row of track moves the view by its
    /// share of the scroll. Dragging down moves toward the bottom of the
    /// conversation, which is what the offset counts away from.
    pub(crate) fn scrollbar_follow(&mut self, row: u16) -> bool {
        let Some(drag) = &self.scrollbar_drag else { return false };
        let rows = row as isize - drag.grab_row as isize;
        let slider = drag.track_len.saturating_sub(drag.thumb_len).max(1) as f64;
        let shift = rows as f64 / slider * drag.max_scroll as f64;
        let want = drag.grab_offset as f64 - shift;
        self.scroll_offset = (want.round().clamp(0.0, drag.max_scroll as f64)) as usize;
        true
    }

    /// Cards snap open immediately without a 60 Hz unfold animation.
    pub(crate) fn animating(&self) -> bool {
        false
    }

    /// Needs a diffed redraw on the next frame while preserving `Screen`'s row cache.
    pub(crate) fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub(crate) fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub(crate) fn clear_dirty(&mut self) {
        self.dirty = false;
    }

    /// Rows that did not change are skipped, so this is needed only when
    /// something else drew on the screen (an editor, a full-screen view) or
    /// cleared it: the next frame writes every row again.
    pub(crate) fn request_reprint(&mut self) {
        self.screen.invalidate();
        self.dirty = true;
    }

    pub(crate) fn scroll_up(&mut self, lines: usize) {
        self.scroll_offset = (self.scroll_offset + lines).min(self.max_scroll);
    }

    pub(crate) fn scroll_to_top(&mut self) {
        self.scroll_up(self.max_scroll);
    }

    pub(crate) fn scroll_down(&mut self, lines: usize) {
        self.scroll_offset = self.scroll_offset.saturating_sub(lines);
    }

    pub(crate) fn scroll_to_bottom(&mut self) {
        self.scroll_offset = 0;
    }

    /// A fold or an open of a block moved the transcript by the pointer's own
    /// hand; the view follows it, so the header the pointer is on stays where
    /// it was, pinned or not. The frame's own rule for new rows under a
    /// scrolled view is told the change is already counted, so the two do not
    /// add up.
    pub(crate) fn anchor_block(&mut self, delta: isize) {
        if delta == 0 {
            return;
        }
        self.scroll_offset = (self.scroll_offset as isize + delta).max(0) as usize;
        self.total_lines = (self.total_lines as isize + delta).max(0) as usize;
        self.mark_dirty();
    }

    /// The conversation row drawn on screen row `y`, if one is.
    pub(crate) fn chat_row_at(&self, y: u16) -> Option<usize> {
        let (first, count) = self.chat_view;
        let row = (y as usize).checked_sub(self.top_pad)?;
        (row < count).then_some(first + row)
    }

    /// The screen row a chat line is painted on, when it is on screen.
    pub(crate) fn chat_screen_row(&self, line: usize) -> Option<u16> {
        let (first, count) = self.chat_view;
        (line >= first && line - first < count).then_some((self.top_pad + line - first) as u16)
    }

    /// The subagent row on screen row `y`, if one is there.
    pub(crate) fn agent_row_at(&self, y: u16) -> Option<&str> {
        self.agent_screen.iter().find(|(row, _)| *row == y as usize).map(|(_, id)| id.as_str())
    }

    /// `dir` negative scrolls back. One line at a time; a throw is spent a few
    /// lines at a time by the caller.
    pub(crate) fn scroll_by(&mut self, dir: i32) {
        if dir > 0 {
            self.scroll_down(dir as usize);
        } else if dir < 0 {
            self.scroll_up(dir.unsigned_abs() as usize);
        }
    }

    /// What a mouse drag has covered, as plain text.
    pub(crate) fn text_in(&self, top: u16, bottom: u16, left: u16, right: u16) -> String {
        self.screen.text_in(top, bottom, left, right)
    }
}

/// On the status line while background commands run; a narrow window drops it whole.
fn tasks_status(running: usize) -> String {
    if running == 0 {
        return String::new();
    }
    format!(
        " \x1b[38;2;95;90;85m\u{b7}\x1b[0m \x1b[38;2;138;180;248m\u{25cf} {}\x1b[0m",
        flashagent_tui::plural(running, "task", "tasks")
    )
}

/// The mode, and what the turn waits on when that is not the model: the phase
/// itself is written in the composer, the speed on the line above. The
/// arguments are the states the one row can be in.
#[allow(clippy::too_many_arguments)]
pub(crate) fn format_status_left(
    running: bool,
    is_goal_active: bool,
    awaiting_user: bool,
    goal_progress: Option<&str>,
    mode_label: &str,
    yolo: bool,
    reconnecting: Option<(usize, usize)>,
    expand_status: &str,
) -> String {
    let mode_str = if is_goal_active {
        format!("\x1b[1;38;2;225;175;95m{}\x1b[0m", flashagent_tui::i18n::tr("[Goal: Autonomous]"))
    } else if yolo {
        // The one mode with no brakes says so in the color of a warning.
        format!("\x1b[1;38;2;245;160;80m[{mode_label}]\x1b[0m")
    } else {
        format!("\x1b[38;2;160;155;145m[{mode_label}]\x1b[0m")
    };
    let activity = if let Some((n, max)) = reconnecting {
        format!(
            "\x1b[38;2;245;160;80m{}\x1b[0m",
            flashagent_tui::i18n::tr_fill("reconnecting {n}/{max}", &[("n", &n.to_string()), ("max", &max.to_string())])
        )
    } else {
        match (running, awaiting_user, goal_progress) {
        // Stopped at an approval card: waiting for the user, not generating.
        (true, true, _) => format!("\x1b[38;2;225;175;95m{}\x1b[0m", flashagent_tui::i18n::tr("Waiting for your answer")),
        // During a goal the budget burn-down.
        (true, false, Some(p)) => format!("\x1b[38;2;138;180;248m{p}\x1b[0m"),
        (true, false, None) => return format!("  {mode_str}{expand_status}"),
        (false, ..) => format!("\x1b[38;2;135;130;125m{}\x1b[0m", flashagent_tui::i18n::tr("Ready")),
        }
    };
    format!("  {mode_str} \x1b[38;2;95;90;85m·\x1b[0m {activity}{expand_status}")
}

/// " · Anthropic · claude-opus-5-5", in parts the status line drops from
/// the end when it is narrow: the model first, then the provider.
pub(crate) fn format_provider(provider: &str, model: &str) -> String {
    let dot = " \x1b[38;2;95;90;85m\u{b7}\x1b[0m ";
    let mut out = String::new();
    if !provider.is_empty() {
        out.push_str(&format!("{dot}\x1b[38;2;135;130;125m{provider}\x1b[0m"));
    }
    if !model.is_empty() {
        out.push_str(&format!("{dot}\x1b[38;2;232;227;218m{model}\x1b[0m"));
    }
    out
}

struct FooterVisibility {
    approval: bool,
    question: bool,
    overlay: bool,
    autocomplete: bool,
}

fn footer_hint(shown: FooterVisibility, st: &FrameState<'_>, width: usize) -> String {
    let left_hint = if let Some(toast) = st.copy_toast {
        format!("  \x1b[1;38;2;145;205;140m{toast}\x1b[0m")
    } else if st.history_search.is_some() {
        format!("  {}", key_hints(&[("Ctrl+F", "older"), ("Enter", "use"), ("Esc", "cancel")], width.saturating_sub(2)))
    } else if shown.approval {
        let hints = [("Enter", "confirm"), ("←/→", "choose"), ("a", "always"), ("Esc", "deny")];
        format!("  {}", flashagent_tui::key_hints(&hints, width.saturating_sub(2)))
    } else if shown.question {
        // The card lists its own keys, which differ for a choice and a written answer.
        st.background.map(|text| format!("  {}", st.background_style.paint(text))).unwrap_or_default()
    } else if st.channel_prompt.is_some() && st.prompt_title == UNINSTALL_TITLE {
        format!("  {}", key_hints(&[("y", "close and uninstall"), ("any other key", "keep FlashAgent")], width.saturating_sub(2)))
    } else if st.channel_prompt.is_some() {
        format!("  {}", key_hints(&[("y/Enter", "switch"), ("n/Esc", "keep the current channel")], width.saturating_sub(2)))
    } else if shown.overlay {
        // Panels draw their own keys inside their box; only an unprompted notice
        // still gets the line.
        st.background.map(|text| format!("  {}", st.background_style.paint(text))).unwrap_or_default()
    } else if shown.autocomplete {
        let hints = [("Tab", "complete"), ("↑/↓", "select"), ("Enter", "run"), ("Esc", "close")];
        format!("  {}", key_hints(&hints, width.saturating_sub(2)))
    } else if st.running {
        dock::running_hint(st, width)
    } else if let Some(text) = st.background {
        format!("  {}", st.background_style.paint(text))
    } else if !st.input.is_empty() {
        let hints = [("Enter", "send"), ("Alt/Shift+Enter", "new line"), ("Ctrl+W", "delete word"), ("Ctrl+F", "history"), ("Esc", "clear")];
        format!("  {}", key_hints(&hints, width.saturating_sub(2)))
    } else {
        let hints: &[_] = if st.home {
            &[("Ctrl+K", "commands"), ("/help", ""), ("Ctrl+D", "quit")]
        } else {
            &[("Ctrl+K", "commands"), ("Tab", "settings"), ("F2", "details"), ("/help", ""), ("Ctrl+D", "quit")]
        };
        format!("  {}", key_hints(hints, width.saturating_sub(2)))
    };
    left_hint
}

/// What the status line says about the context window, widest first. Until the
/// server names a window the capacity in use is a guess, and a percentage off
/// it would be a guess dressed as a fact: only the count is true.
fn context_gauges(context_usage: &ContextUsage, reported: bool, warn_threshold: usize) -> [String; 3] {
    let percent = context_usage.percentage().clamp(0.0, 100.0);
    if !reported {
        let used = format!(
            "\x1b[38;2;145;205;140m{}\x1b[0m {}",
            ContextUsage::format_tokens(context_usage.total_used()),
            flashagent_tui::i18n::tr("used")
        );
        return [used.clone(), used.clone(), used];
    }
    // Nearly full, it says what to do about it instead of drawing the bar.
    if warn_threshold > 0 && percent >= warn_threshold as f32 {
        let amber = |s: String| format!("\x1b[1;38;2;245;160;80m{s}\x1b[0m");
        return [
            amber(format!("context {percent:.0}% full \u{b7} /compact frees it")),
            amber(format!("{percent:.0}% full \u{b7} /compact")),
            amber(format!("{percent:.0}%")),
        ];
    }
    [
        context_usage.format_compact_gauge(10),
        context_usage.format_compact_gauge(4),
        format!("\x1b[38;2;145;205;140m{percent:.0}%\x1b[0m"),
    ]
}

/// The status row, and how many cells its gauge takes at the end (0: the row
/// shows no gauge this frame).
fn footer_status(
    width: usize,
    context_usage: &ContextUsage,
    st: &FrameState<'_>,
    awaiting_user: bool,
) -> (String, usize, Zone, Zone, Zone) {
    // The safe mode is said where the permission mode is: both say what the
    // session may do, and one of them can change what the other allows.
    // The mode and the safe marker are the interface's own words.
    let mode_label = if st.safe_mode {
        format!(
            "{} \u{b7} {}",
            flashagent_tui::i18n::tr(st.mode.label()),
            flashagent_tui::i18n::tr("Safe")
        )
    } else {
        flashagent_tui::i18n::tr(st.mode.label()).to_string()
    };
    let gauges = context_gauges(context_usage, st.context_reported, st.context_warn_threshold);
    let expand_status = if st.reasoning_expand.all {
        // The words are the interface's; the brackets are a label's.
        " \x1b[38;2;95;90;85m·\x1b[0m \x1b[38;2;160;155;145m{v}\x1b[0m"
            .replace("{v}", flashagent_tui::i18n::tr("verbose: all"))
    } else if st.reasoning_expand.last {
        " \x1b[38;2;95;90;85m·\x1b[0m \x1b[38;2;160;155;145m{v}\x1b[0m"
            .replace("{v}", flashagent_tui::i18n::tr("verbose: last"))
    } else {
        String::new()
    };
    let role_status = match st.role_badge {
        Some("E") => " \x1b[38;2;95;90;85m·\x1b[0m \x1b[1;38;2;138;180;248m[E]\x1b[0m".to_string(),
        Some("P") => " \x1b[38;2;95;90;85m·\x1b[0m \x1b[1;38;2;225;175;95m[P]\x1b[0m".to_string(),
        _ => String::new(),
    };
    let left_telemetry = format_status_left(
        st.running || st.list_unavailable,
        st.is_goal_active,
        awaiting_user,
        st.goal_progress,
        &mode_label,
        st.mode.is_yolo(),
        st.reconnecting,
        &format!("{role_status}{}{expand_status}", tasks_status(st.background_tasks)),
    );
    // The label is a control when the mode can change at all: a goal fixes it
    // to Accept All, so a press there would promise something it cannot do.
    let mode_end = 2 + visible_width(&mode_label) + 2;
    let mode_cols = (!st.is_goal_active && width > mode_end).then_some((2, mode_end));
    let (provider, model) = if st.home { ("", "") } else { st.provider };
    let provider_str = format_provider(provider, model);
    // Shrink the decorative bar before hiding which model will answer.
    let left_width = visible_width(&left_telemetry);
    let both = left_width + visible_width(&provider_str);
    let gauge_str = [both, left_width, mode_end].into_iter()
        .find_map(|used| gauges.iter().find(|g| used + visible_width(g) + 3 <= width))
        .cloned().unwrap_or_default();
    let gauge_str = match st.cost_display {
        Some(cost) if both + visible_width(cost) + 6 + visible_width(&gauge_str) <= width => {
            format!("\x1b[38;2;160;155;145m{cost}\x1b[0m · {gauge_str}")
        }
        _ => gauge_str,
    };
    let (row, gauge) = fit_status_row(width, &left_telemetry, &provider_str, &gauge_str);
    // The provider and the model are buttons on the same row: a click on one
    // opens what /provider opens, on the other what F3 opens. Their cells are
    // named only when the row did not have to clip — a clipped name is half a
    // name, and a click on the half that stands would open a menu for a word
    // the screen cut off.
    let (provider_cols, model_cols) = status_name_zones(width, &left_telemetry, provider, model, gauge);
    (row, gauge, mode_cols, provider_cols, model_cols)
}

/// The cells the provider's and the model's names take on the status row,
/// when the row did not have to clip anything: a clipped name is half a
/// name, and a click on the half that stands would open a menu for a word
/// the screen cut off.
fn status_name_zones(width: usize, left: &str, provider: &str, model: &str, gauge_vis: usize) -> (Zone, Zone) {
    let budget = width.saturating_sub(gauge_vis + 3);
    let prov_vis = visible_width(provider);
    let model_vis = visible_width(model);
    let left_vis = visible_width(left);
    let dot = 3usize; // " · "
    let provider_end = left_vis + dot + prov_vis;
    let provider_cols = (!provider.is_empty() && provider_end <= budget).then_some((left_vis + dot, provider_end));
    let model_start = if provider.is_empty() { left_vis + dot } else { provider_end + dot };
    let model_cols = (!model.is_empty() && model_start + model_vis <= budget).then_some((model_start, model_start + model_vis));
    (provider_cols, model_cols)
}

/// A click target's cells on one row.
type Zone = Option<(usize, usize)>;

/// The row, right-aligned gauge last, and the gauge's width: the cells a click
/// on the status row's end lands in.
fn fit_status_row(width: usize, left: &str, provider: &str, gauge_str: &str) -> (String, usize) {
    let left = format!("{left}{provider}");
    let gauge_vis = visible_width(gauge_str);
    let left_vis = visible_width(&left);
    let status_row = if left_vis + gauge_vis + 3 <= width {
        let pad = " ".repeat(width.saturating_sub(left_vis + gauge_vis + 1));
        format!("{left}{pad}{gauge_str}")
    } else {
        // Whole parts go first, from the end; only a lone remaining part is clipped.
        let clip_budget = width.saturating_sub(gauge_vis + 3);
        let mut left = left.clone();
        while visible_width(&left) > clip_budget {
            match left.rfind(" \x1b[38;2;95;90;85m·") {
                Some(cut) => left = format!("{}\x1b[0m", &left[..cut]),
                None => break,
            }
        }
        let clipped_left = clip_ansi(&left, clip_budget);
        let pad = " ".repeat(width.saturating_sub(visible_width(&clipped_left) + gauge_vis + 1));
        format!("{clipped_left}{pad}{gauge_str}")
    };
    (status_row, gauge_vis)
}

/// Keep leading whitespace, control markers and whole grapheme clusters.
fn diff_rows(diff: &str, inner_w: usize) -> Vec<String> {
    let mut rows = Vec::new();
    for (_, row) in flashagent_tui::tool_views::diff_body(diff) {
        let row = if inner_w < 64 { row.trim_start() } else { &row };
        for (i, part) in flashagent_tui::split_cells_styled(row, inner_w.saturating_sub(3)).into_iter().enumerate() {
            let marker = if i == 0 { "  " } else { "\x1b[38;2;135;130;125m· \x1b[0m" };
            rows.push(format!("{marker}{part}\x1b[0m"));
        }
    }
    rows
}

/// `joined` is true when the work box above has already drawn the top edge of
/// this block: the card is then its bottom half, and a second `╭` under the
/// `├─┤` seam would open a box inside an unclosed one.
#[allow(clippy::too_many_arguments)]
fn append_approval_card(tail: &mut Vec<RenderLine>, gate: &TuiGate, st: &FrameState<'_>, width: usize, height: usize, inner_w: usize, border_color: &str, joined: bool) -> (usize, Vec<CardHitRow>) {
    // A card with nothing pending is nothing to draw. It used to be an `expect`,
    // and it fired: the row an approval card occupies moved once prompts started
    // taking a row of their own, and a stale match drew one over a screen that
    // had already answered the request. Rendering answers the screen; it does
    // not assert about it.
    let Some(req) = gate.pending() else { return (0, Vec::new()) };
    let card_top = tail.len();
    let reset = "\x1b[0m";
    // The composer becomes the approval card.
    // Shows exactly what is approved, and never lets model-supplied escape codes
    // restyle or hide part of it.
    let args = flashagent_llm::effective_args(&req.args_json, &req.tool).unwrap_or_default();
    let several_files = args.get("files").and_then(|f| f.as_array()).is_some_and(|f| f.len() > 1);
    // A diff with nothing removed and nothing kept is a file that does not exist yet.
    let new_file = req.diff.as_deref().is_some_and(|d| {
        d.lines()
            .filter(|l| !l.starts_with("--- ") && !l.starts_with("+++ ") && !l.starts_with("@@"))
            .all(|l| l.starts_with('+'))
    });
    // The card speaks the language of the person who reads it. These four
    // questions and the three buttons under them went past the translation
    // table, so a Russian interface showed an English card in the middle of
    // a Russian conversation.
    let edit_mode = args.get("mode").and_then(|m| m.as_str()).unwrap_or("replace");
    let question = match req.tool.as_str() {
        "run_shell" => tr("Run this command?").to_string(),
        "edit" if new_file && edit_mode == "write" => tr("Create this file?").to_string(),
        "write_file" if new_file => tr("Create this file?").to_string(),
        "edit" | "edit_file" | "patch_file" | "write_file" if several_files => tr("Change these files?").to_string(),
        "edit" | "edit_file" | "patch_file" | "write_file" => tr("Change this file?").to_string(),
        tool => tr_fill("Allow {tool}?", &[("tool", &card_safe(tool))]),
    };
    let title = format!(" \x1b[1;38;2;225;175;95m{question}\x1b[0m ");
    let dash_w = inner_w.saturating_sub(visible_width(&title) + 1);
    if !joined {
        tail.push((
            LineKind::System,
            format!("{border_color}╭─{title}{border_color}{}╮{reset}", "─".repeat(dash_w)),
        ));
    }

    let field = |k: &str| args.get(k).and_then(|v| v.as_str()).map(card_safe);
    let (label, value): (&str, String) = if let Some(cmd) = field("command") {
        (flashagent_tui::i18n::tr("command:"), cmd)
    } else if let Some(path) = field("path") {
        (flashagent_tui::i18n::tr("target:"), flashagent_tui::relative_to_cwd(&path))
    } else if let Some(files) = args.get("files").and_then(|f| f.as_array()) {
        if let Some(first_path) = files.first().and_then(|f| f.get("path").or_else(|| f.get("filePath"))).and_then(|p| p.as_str()) {
            let extra = if files.len() > 1 {
                flashagent_tui::i18n::tr_fill(" (+{n} more)", &[("n", &(files.len() - 1).to_string())])
            } else {
                String::new()
            };
            (flashagent_tui::i18n::tr("target:"), format!("{}{extra}", flashagent_tui::relative_to_cwd(&card_safe(first_path))))
        } else if args.as_object().is_some_and(|o| !o.is_empty()) {
            (flashagent_tui::i18n::tr("args:"), card_safe(&args.to_string()))
        } else {
            ("", String::new())
        }
    } else if args.as_object().is_some_and(|o| !o.is_empty()) {
        (flashagent_tui::i18n::tr("args:"), card_safe(&args.to_string()))
    } else {
        ("", String::new())
    };
    // Wrap instead of trimming the end of a command. Each row consumes
    // exactly its own cells, including the indent after a wrapped label.
    let value_w = inner_w.saturating_sub(visible_width(label) + 3).max(1);
    let mut rows = Vec::new();
    let indent = " ".repeat(visible_width(label));
    let values = if st.review.open {
        // Long runs of spaces are summarised in the preview only. In the
        // full view keep the exact command and mark real line breaks.
        let raw = if several_files {
            card_safe(&serde_json::to_string_pretty(&args["files"]).unwrap_or_default())
        } else {
            value.clone()
        };
        flashagent_tui::split_cells_styled(&raw.replace('\n', "¶"), value_w)
    } else {
        card_rows(&value, value_w, usize::MAX)
    };
    for (i, part) in values.iter().enumerate() {
        let tag = if i == 0 { label } else { &indent };
        rows.push(format!(" \x1b[38;2;160;155;145m{tag}\x1b[0m \x1b[1;38;2;232;227;218m{part}\x1b[0m"));
    }
    if let Some(diff) = &req.diff {
        rows.extend(diff_rows(diff, inner_w));
    }
    // Title, buttons, bottom border, hints and status stay in view. A
    // one-line compact header leaves more room on a phone or split pane.
    let available = height.saturating_sub(5).max(1);
    let preview = if req.diff.is_some() {
        height.saturating_sub(15).max(5).min(available)
    } else {
        available.min(6)
    };
    let expandable = rows.len() > preview || several_files || value.contains("    ");
    let mut review_hit = None;
    if st.review.open || expandable {
        let slots = if st.review.open { available } else { preview }.saturating_sub(1).max(1);
        let window = st.review.viewport(rows.len(), slots);
        for row in &rows[window.clone()] {
            tail.push((LineKind::System, pad_box_row(row, width)));
        }
        let ink = "\x1b[38;2;138;180;248m";
        let note = if st.review.open {
            let keys = if inner_w >= 50 { "↑/↓ PgUp/PgDn" } else { "↑/↓" };
            format!(" {ink}{}-{}/{} · {keys} · v {}{reset}", window.start + 1, window.end, rows.len(), tr("collapse"))
        } else {
            let hidden = rows.len().saturating_sub(window.end);
            let more = flashagent_tui::plural(hidden, "more line", "more lines");
            let long = format!(" +{more} · v {}", tr("shows the whole change"));
            if hidden > 0 && visible_width(&long) < inner_w && req.diff.is_some() {
                format!("{ink}{long}{reset}")
            } else {
                let count = if hidden > 0 { format!("  +{hidden}") } else { String::new() };
                format!(" {ink}v {}{count}{reset}", tr("review in full"))
            }
        };
        review_hit = Some(CardHitRow { at: tail.len(), from: 1, to: width.saturating_sub(1), hit: CardHit::Review });
        tail.push((LineKind::System, pad_box_row(&note, width)));
    } else {
        for row in &rows {
            tail.push((LineKind::System, pad_box_row(row, width)));
        }
    }

    // The keys are on the hint line under the card.
    let button = |label: &str, choice: ConfirmChoice| {
        if st.confirm_selection == choice {
            let bg = if choice == ConfirmChoice::Deny { "225;115;105" } else { "225;175;95" };
            format!("\x1b[1;38;2;30;26;22;48;2;{bg}m {label} \x1b[0m")
        } else {
            format!("\x1b[38;2;232;227;218m {label} \x1b[0m")
        }
    };
    if tail.len() - card_top + 5 <= height && !st.review.open {
        tail.push((LineKind::System, pad_box_row(" ", width)));
    }
    // The three buttons share a row; each one answers its own cells, counted
    // from the row's first content column and shifted past the box's edge.
    let compact = visible_width(tr("Allow")) + visible_width(tr("Always allow")) + visible_width(tr("Deny")) + 11 > inner_w;
    let mut row = if compact { String::new() } else { String::from(" ") };
    let mut buttons = Vec::new();
    for (i, (label, choice)) in [
        (tr("Allow"), ConfirmChoice::Allow),
        (tr(if compact { "Always" } else { "Always allow" }), ConfirmChoice::Always),
        (tr("Deny"), ConfirmChoice::Deny),
    ]
    .into_iter()
    .enumerate()
    {
        if i > 0 {
            row.push_str(if compact { " " } else { "  " });
        }
        let from = visible_width(&row) + 1;
        let piece = button(label, choice);
        row.push_str(&piece);
        buttons.push(CardHitRow { at: 0, from, to: from + visible_width(&piece), hit: CardHit::Confirm(choice) });
    }
    let button_at = tail.len();
    tail.push((LineKind::System, pad_box_row(&row, width)));
    let hits: Vec<CardHitRow> = buttons
        .into_iter()
        .map(|hit| CardHitRow { at: button_at, ..hit })
        .chain(review_hit)
        .collect();

    let input_line_idx = tail.len();
    tail.push((
        LineKind::System,
        format!("{border_color}╰{}╯{reset}", "─".repeat(inner_w)),
    ));
    (input_line_idx, hits)
}

/// `joined` is true when the work box above has already drawn the top edge of
/// this block: the card is then its bottom half, and a second `╭` under the
/// `├─┤` seam would open a box inside an unclosed one.
fn append_question_card(tail: &mut Vec<RenderLine>, req: &QuestionRequest, question_state: Option<&QuestionUiState>, width: usize, inner_w: usize, border_color: &str, joined: bool) -> (usize, Vec<CardHitRow>) {
    let reset = "\x1b[0m";
    // The composer becomes the question card.
    let title = format!(" {} ", flashagent_tui::i18n::tr("Question from FlashAgent"));
    let vis_title_len = visible_width(&title);
    let dash_w = inner_w.saturating_sub(vis_title_len + 1);

    if !joined {
        tail.push((
            LineKind::System,
            format!("{border_color}╭─\x1b[1;38;2;225;175;95m{title}{border_color}{}╮{reset}", "─".repeat(dash_w)),
        ));
    }

    // Wrapped: the question is what the user answers, so none of it is cut.
    // Line by line: a newline kept inside one row would misplace every row after it.
    for row in req.question.lines().flat_map(|line| wrap_plain(&card_safe(line), inner_w.saturating_sub(3))) {
        tail.push((LineKind::System, pad_box_row(&format!(" \x1b[1;38;2;232;227;218m{row}\x1b[0m"), width)));
    }
    if let Some(deadline) = req.deadline {
        // During /goal the question will not wait forever; say how long.
        let left = deadline.saturating_duration_since(std::time::Instant::now()).as_secs();
        tail.push((
            LineKind::System,
            pad_box_row(
                &format!(
                    " \x1b[38;2;225;175;95mNo answer in {}:{:02} and the run carries on without one\x1b[0m",
                    left / 60,
                    left % 60
                ),
                width,
            ),
        ));
    }

    let q_state = question_state;
    let sel_idx = q_state.map(|s| s.selected_index).unwrap_or(0);
    let is_writing = q_state.map(|s| s.is_writing).unwrap_or(false);
    let no_answer = flashagent_tui::Composer::new();
    let write_text = q_state.map_or(&no_answer, |s| &s.write_in_text);
    // Around the cursor, fitted to the row after its label: a long answer ran
    // past the border. Pasted control characters are shown, not sent.
    let answer_in = |label_cells: usize| write_text.field_view(inner_w.saturating_sub(label_cells + 4), card_safe);
    let mut typing_line_idx = None;
    let mut hits: Vec<CardHitRow> = Vec::new();

    if let Some(ref opts) = req.options {
        let total_choices = opts.len();
        for (i, opt) in opts.iter().enumerate() {
            let num = i + 1;
            let is_sel = !is_writing && sel_idx == i;
            let ptr = if is_sel { "\x1b[1;38;2;225;175;95m▸\x1b[0m" } else { " " };
            let colour = if is_sel { "\x1b[1;38;2;225;175;95m" } else { "\x1b[38;2;232;227;218m" };
            let check_box = if !req.multi_select {
                ""
            } else if q_state.is_some_and(|s| s.selected_indices.contains(&i)) {
                "\x1b[1;38;2;145;205;140m[x]\x1b[0m "
            } else {
                "\x1b[38;2;135;130;125m[ ]\x1b[0m "
            };
            // A long option wraps under its own text, not under its number.
            let lead = format!("{num}. ");
            let indent = 4 + if req.multi_select { 4 } else { 0 } + visible_width(&lead);
            let mut rows: Vec<String> = opt
                .lines()
                .flat_map(|line| wrap_plain(&card_safe(line), inner_w.saturating_sub(indent + 1).max(10)))
                .collect();
            // An empty option still gets its numbered row.
            if rows.is_empty() {
                rows.push(String::new());
            }
            for (j, row) in rows.iter().enumerate() {
                let line = if j == 0 {
                    format!("  {ptr} {check_box}{colour}{lead}{row}\x1b[0m")
                } else {
                    format!("{}{colour}{row}\x1b[0m", " ".repeat(indent))
                };
                let at = tail.len();
                tail.push((LineKind::System, pad_box_row(&line, width)));
                // An option owns its whole row, the wrapped lines under it
                // included: the number is the label, not a column to hit.
                hits.push(CardHitRow { at, from: 1, to: width.saturating_sub(1), hit: CardHit::Option(i) });
            }
        }

        let write_num = total_choices + 1;
        let is_write_sel = is_writing || sel_idx == total_choices;
        let write_ptr = if is_write_sel { "\x1b[1;38;2;225;175;95m▸\x1b[0m" } else { " " };
        if is_writing {
            typing_line_idx = Some(tail.len());
            let label = format!("{write_num}. {} ", flashagent_tui::i18n::tr("Your answer:"));
            let shown = answer_in(4 + visible_width(&label));
            tail.push((
                LineKind::User,
                pad_box_row(&format!("  {write_ptr} \x1b[1;38;2;225;175;95m{write_num}. {}\x1b[0m \x1b[1;38;2;232;227;218m{shown}\x1b[0m", flashagent_tui::i18n::tr("Your answer:")), width),
            ));
            let hints = flashagent_tui::key_hints(&[("Enter", "send"), ("Esc", "back to the choices")], inner_w.saturating_sub(4));
            tail.push((LineKind::System, pad_box_row(&format!("   {hints}"), width)));
        } else {
            let colour = if is_write_sel { "\x1b[1;38;2;225;175;95m" } else { "\x1b[38;2;160;155;145m" };
            let at = tail.len();
            tail.push((
                LineKind::System,
                pad_box_row(&format!("  {write_ptr} {colour}{write_num}. {}\x1b[0m", tr("Something else: just type it")), width),
            ));
            hits.push(CardHitRow { at, from: 1, to: width.saturating_sub(1), hit: CardHit::Write });
            let numbers = format!("1-{write_num}");
            let hints: Vec<(&str, &str)> = if req.multi_select {
                vec![("Space", "tick"), ("↑/↓", "move"), (numbers.as_str(), "pick"), ("Enter", "confirm"), ("Esc", "cancel")]
            } else {
                vec![("↑/↓", "move"), (numbers.as_str(), "pick"), ("Enter", "confirm"), ("Esc", "cancel")]
            };
            let hints = flashagent_tui::key_hints(&hints, inner_w.saturating_sub(4));
            tail.push((LineKind::System, pad_box_row(&format!("   {hints}"), width)));
        }
    } else {
        typing_line_idx = Some(tail.len());
        let shown = answer_in(4);
        tail.push((
            LineKind::User,
            pad_box_row(&format!("  \x1b[1;38;2;225;175;95m›\x1b[0m \x1b[1;38;2;232;227;218m{shown}\x1b[0m"), width),
        ));
        let hints = flashagent_tui::key_hints(&[("Enter", "send"), ("Esc", "cancel")], inner_w.saturating_sub(4));
        tail.push((LineKind::System, pad_box_row(&format!("   {hints}"), width)));
    }

    // The answer being written shows its own block cursor.
    let input_line_idx = typing_line_idx.unwrap_or(tail.len().saturating_sub(1));

    tail.push((
        LineKind::System,
        format!("{border_color}╰{}╯{reset}", "─".repeat(inner_w)),
    ));
    (input_line_idx, hits)
}

/// Where the cursor sits while a search of the history is typed: after the
/// query, and after the label and the marks in front of it. Derived from the
/// label rather than fixed, since a translated label is another width.
fn history_cursor(query: &str, label: &str, width: usize) -> u16 {
    // " " + prompt mark + " " + label + " " + query.
    let col = 1 + 1 + 1 + visible_width(label) + 1 + visible_width(query);
    col.min(width.saturating_sub(2)) as u16
}

/// `joined` is true when the work box is already the top of this block: its
/// `├─┤` is the seam, so drawing a `╭───╮` here would start a second box where
/// the first one has not ended.
fn append_composer(
    tail: &mut Vec<RenderLine>,
    st: &FrameState<'_>,
    width: usize,
    height: u16,
    t: u64,
    border_color: &str,
    joined: bool,
) -> (usize, Option<u16>, Zone) {
    let inner_w = width.saturating_sub(2);
    let reset = "\x1b[0m";
    let mut effort = None;
    if !joined {
        let (edge, hit) = dock::edge(st, width, border_color, t);
        tail.push((LineKind::System, edge));
        effort = hit;
    }

    // Attachments go above the line they go with.
    if !st.attachments.is_empty() {
        let listed = st.attachments.join("  ");
        let row = format!(
            " \x1b[38;2;145;205;140mattached\x1b[0m \x1b[38;2;160;165;180m{listed}\x1b[0m \x1b[38;2;95;90;85m· ctrl+z removes\x1b[0m"
        );
        tail.push((LineKind::System, pad_box_row(&row, width)));
    }

    let mut input_line_idx = tail.len();
    let mut text_cursor = Some(4);
    // The prompt mark is the accent, still. It used to breathe through a gold
    // cycle, which made the one thing the eye returns to the one thing moving.
    let prompt_styled = "\x1b[1;38;2;225;175;95m›\x1b[0m".to_string();
    let input_rows: Vec<String> = if let Some((query, found)) = st.history_search {
        // The found prompt stands in the input, the search above it.
        let found_line = found.map_or_else(
            || format!("\x1b[38;2;200;120;110m{}\x1b[0m", flashagent_tui::i18n::tr("no match")),
            |f| format!("\x1b[38;2;155;160;175m{}\x1b[0m", f.lines().next().unwrap_or_default()),
        );
        let label_text = flashagent_tui::i18n::tr("find in history:");
        let label = format!("\x1b[38;2;135;130;125m{label_text}\x1b[0m");
        text_cursor = Some(history_cursor(query, label_text, width));
        vec![format!(" {prompt_styled} {label} \x1b[1;38;2;232;227;218m{query}\x1b[0m"), format!("   {found_line}")]
    } else if let (true, Some(custom)) = (st.input.is_empty() && st.prefill_status.is_none() && !st.running && st.suggested_prompt.is_none(), st.custom_placeholder) {
        // Up to three rows: a notice cut at the edge loses its advice.
        wrap_plain(custom, width.saturating_sub(8).max(10))
            .into_iter()
            .take(3)
            .enumerate()
            .map(|(i, row)| {
                let lead = if i == 0 { format!(" {prompt_styled}  ") } else { "    ".to_string() };
                format!("{lead}\x1b[38;2;135;140;155m{row}\x1b[0m")
            })
            .collect()
    } else if st.input.is_empty() {
        vec![if st.running {
            let placeholder = if width >= 52 { tr("Send a clarification while I work…") } else { tr("Steer this turn…") };
            format!(" {prompt_styled}  \x1b[38;2;160;155;145m{placeholder}\x1b[0m")
        } else if let Some(sug) = st.suggested_prompt {
            format!(" {prompt_styled}  \x1b[38;2;155;160;175m{sug}\x1b[0m  {}", key_hints(&[("→", "use")], width))
        } else if !st.attachments.is_empty() {
            let prompt_text = if width >= 60 {
                flashagent_tui::i18n::tr("Press Enter to send the image, or type a message\u{2026}")
            } else if width >= 40 {
                flashagent_tui::i18n::tr("Enter sends the image\u{2026}")
            } else {
                flashagent_tui::i18n::tr("Enter to send\u{2026}")
            };
            format!(" {prompt_styled}  \x1b[38;2;135;130;125m{prompt_text}\x1b[0m")
        } else {
            // The long form when it fits.
            let prompt_text = if width >= 60 {
                flashagent_tui::i18n::tr("Ask FlashAgent to do anything\u{2026}")
            } else if width >= 40 {
                flashagent_tui::i18n::tr("Ask FlashAgent\u{2026}")
            } else {
                flashagent_tui::i18n::tr("Ask\u{2026}")
            };
            format!(" {prompt_styled}  \x1b[38;2;135;130;125m{prompt_text}\x1b[0m")
        }]
    } else {
        // A long prompt grows the box to a third of the screen, then scrolls inside
        // it keeping the cursor row in view.
        let max_rows = (height as usize / 3).clamp(1, 10);
        let layout = st.input.layout(width.saturating_sub(6).max(1), max_rows);
        input_line_idx += layout.cursor_row;
        text_cursor = Some((layout.cursor_col + 4).min(width.saturating_sub(2)) as u16);
        let dim = |s: &str| format!("\x1b[38;2;95;90;85m{s}\x1b[0m");
        let last = layout.rows.len() - 1;
        layout
            .rows
            .iter()
            .enumerate()
            .map(|(i, row)| {
                let lead = match i {
                    0 if layout.hidden_above > 0 => format!(" {} ", dim("↑")),
                    0 => format!(" {prompt_styled} "),
                    _ if i == last && layout.hidden_below > 0 => format!(" {} ", dim("↓")),
                    _ => "   ".to_string(),
                };
                format!("{lead}{row}")
            })
            .collect()
    };
    for row in &input_rows {
        tail.push((LineKind::User, pad_box_row(row, width)));
    }

    tail.push((
        LineKind::System,
        format!("{border_color}╰{}╯{reset}", "─".repeat(inner_w)),
    ));
    (input_line_idx, text_cursor, effort)
}

fn append_channel_card(tail: &mut Vec<RenderLine>, st: &FrameState<'_>, width: usize, inner_w: usize, t: u64, joined: bool) -> (usize, Vec<CardHitRow>) {
    let prompt = st.channel_prompt.expect("channel card needs a prompt");
    let title = format!(" {} ", st.prompt_title);
    let title = title.as_str();
    // Same weight as an approval card: this replaces the binary.
    let border_color = anim::pulse(t, 1800, Rgb(225, 175, 95), Rgb(250, 215, 150)).fg();
    let reset = "\x1b[0m";
    let dash_w = inner_w.saturating_sub(visible_width(title) + 1);
    if !joined {
        tail.push((
            LineKind::System,
            format!("{border_color}╭─\x1b[1;38;2;225;175;95m{title}{border_color}{}╮{reset}", "─".repeat(dash_w)),
        ));
    }
    // Word-wrapped: a sentence to read, not a command to inspect.
    for row in wrap_plain(prompt, inner_w.saturating_sub(3)) {
        tail.push((
            LineKind::System,
            pad_box_row(&format!(" \x1b[38;2;232;227;218m{row}\x1b[0m"), width),
        ));
    }
    let yes = format!("\x1b[1;38;2;30;26;22;48;2;225;175;95m {} \x1b[0m", flashagent_tui::i18n::tr("Yes"));
    let no = format!("\x1b[38;2;232;227;218m {} \x1b[0m", flashagent_tui::i18n::tr("No"));
    let row = format!(" {yes}  {no}");
    let at = tail.len();
    tail.push((LineKind::System, pad_box_row(&row, width)));
    // The uninstall prompt stays on keys: a stray click is a poor way to
    // remove the binary. The channel switch is a setting, so a click answers
    // the same question the keys answer.
    let mut hits = Vec::new();
    if st.prompt_title != UNINSTALL_TITLE {
        let yes_from = 2;
        let yes_to = yes_from + visible_width(&yes);
        let no_from = yes_to + 2;
        hits.push(CardHitRow { at, from: yes_from, to: yes_to, hit: CardHit::Yes(true) });
        hits.push(CardHitRow { at, from: no_from, to: no_from + visible_width(&no), hit: CardHit::Yes(false) });
    }
    let input_line_idx = tail.len();
    tail.push((
        LineKind::System,
        format!("{border_color}╰{}╯{reset}", "─".repeat(inner_w)),
    ));
    (input_line_idx, hits)
}

struct LayoutInputs<'a> {
    width: usize,
    height: u16,
    card_key: CardKey,
    card_start: usize,
    paint_start: usize,
    input_line_idx: usize,
    text_cursor: Option<u16>,
    border_color: &'a str,
    /// The card line of every row the card has already drawn, in order: a
    /// row that is not drawn yet or was dropped has no line to answer for.
    card_lines: Vec<Option<usize>>,
    /// Both ends of the selection being dragged, in screen coordinates.
    selection: Option<((u16, u16), (u16, u16))>,
    /// What a click on a chat row reaches, when anything. The hover asks it
    /// once per transcript row on the screen.
    owner_at: &'a dyn Fn(usize) -> Option<flashagent_tui::Click>,
    /// The cells a welcome-card button occupies, when the row and column land
    /// on one. The hover lights exactly them.
    zone_at: &'a dyn Fn(usize, usize) -> Option<(usize, usize)>,
    /// The screen row the pointer is on, when it is over the transcript.
    hover_chat: Option<(u16, u16)>,
    /// The pointer is on the status line's context gauge / permission mode.
    hover_gauge: bool,
    hover_mode: bool,
    hover_marker: bool,
    /// The cells a just-clicked welcome button, the gauge or the marker keeps
    /// a pressed look on, for a moment.
    zone_flash: Option<(u16, usize, usize)>,
    /// Rows the command popup takes above the composer, when it is open.
    popup_lines: usize,
    /// The live plan for the corner box, when it may draw.
    plan: Option<&'a [flashagent_tools::plan_tool::PlanStep]>,
    /// The welcome card's rows at the top of the conversation: the box
    /// stands under it rather than over it.
    welcome_lines: usize,
    /// The pointer is on the plan box's header.
    hover_plan: bool,
    /// The pointer is on the status line's provider or model name.
    hover_provider: bool,
    hover_model: bool,
}

impl Renderer {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn frame(
        &mut self,
        chat: &ChatView,
        gate: &TuiGate,
        question_gate: &TuiQuestionGate,
        overlay: Option<&Overlay>,
        autocomplete: Option<&AutocompletePopup>,
        context_usage: &ContextUsage,
        term_size: (u16, u16),
        st: FrameState<'_>,
    ) {
        let (width, height) = term_size;
        let width = width as usize;

        let (settled, live) = chat.render_split(width, st.reasoning_expand);
        let mut tail: Vec<RenderLine> = live;

        if !st.pending_steers.is_empty() {
            for (steer, _) in st.pending_steers {
                let suffix = format!(" \x1b[38;2;135;130;125m· {}\x1b[0m", tr("steer queued"));
                let avail = width.saturating_sub(visible_width(&suffix) + 4).max(10);
                let wrapped = wrap_plain(steer, avail);
                for (j, chunk) in wrapped.into_iter().enumerate() {
                    let text = if j == 0 {
                        format!(" \x1b[1;38;2;225;175;95m›\x1b[0m \x1b[1;38;2;232;227;218m{chunk}\x1b[0m{suffix}")
                    } else {
                        format!("   \x1b[1;38;2;232;227;218m{chunk}\x1b[0m")
                    };
                    tail.push((LineKind::User, text));
                }
            }
        }

        for command in st.queued_commands {
            let suffix = format!(" \x1b[38;2;135;130;125m· {}\x1b[0m", tr("runs when the turn ends"));
            let shown = flashagent_tui::truncate_middle(command, width.saturating_sub(visible_width(&suffix) + 4).max(10));
            tail.push((LineKind::User, format!(" \x1b[1;38;2;225;175;95m›\x1b[0m \x1b[1;38;2;232;227;218m{shown}\x1b[0m{suffix}")));
        }

        // Every child, pinned above the composer and below the steering above
        // it. These are a status, not transcript: F2 does not reach them, and
        // the mouse opens the line a phase replaced.
        //
        // Subagents and background commands share one box, because both are work
        // under way that the conversation does not show. A box rather than bare
        // lines: without its edges these read as part of the chat, and the eye
        // has to work out that they are not what was said.
        let box_t = anim::now_ms();
        let box_rows = if gate.pending_id().is_some() || question_gate.pending().is_some() || overlay.is_some() {
            Vec::new()
        } else {
            work_box(
            st.agent_rows,
            st.agent_expanded,
            st.agent_details,
            st.background_rows,
            width,
            box_t,
            )
        };
        // The rows a click may land on start under the box's own top edge. Kept
        // as a tail index: the box goes into the pinned block, whose rows the
        // composer under it shares, and `card_start` below is what turns this
        // into an offset inside that block.
        self.agent_first = if box_rows.is_empty() {
            None
        } else {
            Some(tail.len() + WORK_BOX_EDGES - 1)
        };

        // A blank row between the conversation and the composer or card under it.
        //
        // Not when the work box is pinned on top of the composer. Its `├─┤` is
        // already the separator, and a blank row in between is a blank row with
        // no sides drawn: it cuts a hole through the left and right walls, and
        // the composer below stops reading as the bottom half of the same block
        // and starts reading as a box of its own floating under another one.
        let joined = self.agent_first.is_some();
        let last_row = tail.last().or_else(|| settled.last()).map(|(_, text)| text.as_str());
        if !joined && last_row.is_some_and(|text| !flashagent_tui::strip_ansi(text).trim().is_empty()) {
            tail.push((LineKind::System, String::new()));
        }

        // The pinned block -- work box, separator, card -- is the floor of the
        // frame, not part of the conversation. `card_start` is taken before the
        // box is appended so that scrolling back can never take it off the
        // screen: the box is what the user is working next to.
        let card_start = tail.len();
        tail.extend(box_rows);
        // Completion grows upwards. Typing another character must not move
        // the cursor down a different number of rows with each match count.
        let popup_start = tail.len();
        if let Some(ac) = autocomplete {
            tail.extend(ac.render_in(width, (height as usize).saturating_sub(5)));
        }
        let popup_lines = tail.len() - popup_start;
        // Where the card itself starts, one row set below the box's own top edge.
        // Painting, unfolding and trimming act on the card and leave the box be.
        let paint_start = tail.len();

        let inner_w = width.saturating_sub(2);
        let t = anim::now_ms();
        let card_key = if gate.pending().is_some() {
            CardKey::Approval
        } else if st.channel_prompt.is_some() {
            CardKey::Channel
        } else if question_gate.pending().is_some() {
            CardKey::Question
        } else if let Some(overlay) = overlay {
            CardKey::Overlay(std::mem::discriminant(overlay))
        } else {
            CardKey::Composer
        };
        // A waiting card is a still amber hairline; the spinner on the call and
        // the footer already say it is waiting. After a turn the composer
        // border briefly takes the colour of how it ended.
        let border_rgb = match card_key {
            CardKey::Approval | CardKey::Question => Rgb(225, 175, 95),
            CardKey::Composer => st.composer_flash.map_or(BORDER, |(lit, faded)| lit.mix(BORDER, faded)),
            _ => BORDER,
        };
        let border_color = border_rgb.fg();
        let input_line_idx;
        // Where the user types, when they type into the composer.
        let mut text_cursor: Option<u16> = None;

        let mut card_hits: Vec<CardHitRow> = Vec::new();
        self.overlay_close_cols = None;
        if gate.pending().is_some() {
            let (idx, hits) = append_approval_card(&mut tail, gate, &st, width, height as usize, inner_w, &border_color, joined);
            input_line_idx = idx;
            card_hits = hits;
        } else if st.channel_prompt.is_some() {
            let (idx, hits) = append_channel_card(&mut tail, &st, width, inner_w, t, joined);
            input_line_idx = idx;
            card_hits = hits;
        } else if let Some(req) = question_gate.pending() {
            let (idx, hits) = append_question_card(&mut tail, &req, st.question_state, width, inner_w, &border_color, joined);
            input_line_idx = idx;
            card_hits = hits;
        } else if let Some(overlay) = overlay {
            // The composer turns into the open menu or screen.
            let first_overlay_line = tail.len();
            tail.extend(overlay.render(width, height as usize, st.overlay_hover, st.overlay_flash));
            // Only an overlay maps this button to Esc. In the conversation
            // or a permission prompt the same key has a different effect.
            if let Some(first) = tail.get_mut(first_overlay_line) {
                self.overlay_close_cols = with_close_button(&mut first.1, st.overlay_hover);
            }
            input_line_idx = tail.len().saturating_sub(1);
        } else {
            let composer = append_composer(&mut tail, &st, width, height, t, &border_color, joined);
            input_line_idx = composer.0;
            text_cursor = composer.1;
            if let Some((from, to)) = composer.2 {
                card_hits.push(CardHitRow { at: paint_start, from, to, hit: CardHit::Effort });
            }
        }

        // The sides of a boxed card match its top and bottom.
        if border_rgb != BORDER && !matches!(card_key, CardKey::Overlay(_)) {
            for (_, row) in tail[paint_start..].iter_mut() {
                *row = row.replace(BORDER_ESC, &border_color);
            }
        }
        // Cards snap open immediately at 0ms.
        if self.card.0 != card_key {
            self.card = (card_key, t);
        }
        let total = tail.len() - paint_start;
        let card_drawn = total;
        let card_lines: Vec<Option<usize>> = (0..card_drawn).map(Some).collect();
        self.card_hits = card_hits
            .into_iter()
            .map(|hit| CardHitRow { at: hit.at - paint_start, ..hit })
            .collect();

        // Two footer lines: hints and context status.
        let shown = FooterVisibility {
            approval: gate.pending().is_some(),
            question: question_gate.pending().is_some(),
            overlay: overlay.is_some(),
            autocomplete: autocomplete.is_some(),
        };
        // Centre a panel on an empty launcher. Its hit targets, close
        // button and wheel all use the same shifted card coordinates.
        let panel_open = matches!(card_key, CardKey::Overlay(_));
        let hint = footer_hint(shown, &st, width);
        if panel_open && chat.welcome_len() > 0 && !joined {
            let occupied = tail.len() - card_start + settled.len().saturating_sub(chat.welcome_len()) + card_start + 2;
            let pad = (height as usize).saturating_sub(occupied) / 2;
            tail.extend(std::iter::repeat_n((LineKind::System, String::new()), pad));
        }
        if !hint.is_empty() || !panel_open || height >= 17 {
            tail.push((LineKind::System, hint));
        }
        let awaiting_user = gate.pending().is_some() || question_gate.pending().is_some();
        let (status_row, gauge_vis, mode_cols, provider_cols, model_cols) = footer_status(width, context_usage, &st, awaiting_user);
        tail.push((LineKind::System, status_row));
        self.status_mode_cols = mode_cols.map(|(from, to)| (from as u16, to as u16));
        self.status_provider_cols = provider_cols.map(|(from, to)| (from as u16, to as u16));
        self.status_model_cols = model_cols.map(|(from, to)| (from as u16, to as u16));
        // The gauge is the status row's last cells; which screen row that is
        // paint_layout knows, after the frame has been cut to the terminal.
        self.status_gauge_cols = (gauge_vis > 0).then(|| (width.saturating_sub(gauge_vis + 1) as u16, width as u16));


        let open = |id: &str| st.agent_expanded.contains(&id) && st.agent_details.contains_key(id);
        self.agent_plan = st.agent_rows.to_vec();
        self.agent_open = st.agent_rows.iter().map(|(id, _)| id.clone()).filter(|id| open(id)).collect();
        self.paint_layout(&settled, &mut tail, LayoutInputs {
            width, height, card_key, card_start, paint_start, input_line_idx, text_cursor, border_color: &border_color, selection: st.selection,
            card_lines,
            owner_at: &|i| chat.owner_at(i),
            zone_at: &|row, col| chat.tool_action_zone_at(row, col).map(|zone| (zone.from, zone.to)).or_else(|| chat.welcome_zone_at(row, col)),
            hover_chat: st.hover_chat,
            hover_gauge: st.hover_gauge,
            hover_mode: st.hover_mode,
            hover_marker: st.hover_marker,
            hover_plan: st.hover_plan,
            hover_provider: st.hover_provider,
            hover_model: st.hover_model,
            zone_flash: st.zone_flash,
            popup_lines,
            plan: st.plan,
            welcome_lines: chat.welcome_len(),
        });
    }
    fn paint_layout(&mut self, settled: &[RenderLine], tail: &mut Vec<RenderLine>, layout: LayoutInputs<'_>) {
        let LayoutInputs {
            width, height, card_key, card_start, paint_start, mut input_line_idx, text_cursor, border_color, selection, owner_at, zone_at, hover_chat,
            hover_gauge, hover_mode, hover_marker, zone_flash, mut card_lines, popup_lines, plan, welcome_lines, hover_plan, hover_provider, hover_model,
        } = layout;
    // The conversation scrolls; the composer and the footer under it stay where
    // they are, so a reply can be written while reading back.
    let height = height as usize;
    // A card taller than the screen keeps its head (what is asked, what is to
    // be approved) and its end (the choices, the keys); rows between go, and a
    // row says so. Cut from the top like the composer, it lost its title and
    // target first.
    if matches!(card_key, CardKey::Approval | CardKey::Question | CardKey::Channel) {
        const HEAD: usize = 2;
        const CARD_END: usize = 3;
        let card_len = card_lines.len();
        let card_end = paint_start + card_len;
        let bottom_rows = tail.len() - paint_start;
        if bottom_rows > height && card_len > HEAD + CARD_END {
            let from = paint_start + HEAD;
            let to = (from + bottom_rows - height + 1).min(card_end - CARD_END);
            if to > from + 1 {
                let hidden = to - from;
                let note = format!(
                    " \x1b[38;2;135;130;125m\u{2026} {} not shown \u{b7} a taller window shows them\x1b[0m",
                    flashagent_tui::plural(hidden, "row", "rows")
                );
                let marker = pad_box_row(&note, width).replace(BORDER_ESC, border_color);
                tail.splice(from..to, [(LineKind::System, marker)]);
                let at = from - paint_start;
                let gone = to - from;
                card_lines.splice(at..at + gone, [None]);
                if input_line_idx >= to {
                    input_line_idx -= hidden - 1;
                } else if input_line_idx >= from {
                    input_line_idx = from;
                }
            }
        }
    }
    let chat_len = settled.len() + card_start;
    let bottom = &tail[card_start..];
    let chat_room = height.saturating_sub(bottom.len());
    // The chat is anchored to the bottom: the rows above the room are not
    // drawn at all, and the card's first row moves up by that many.
    // The launcher is one object. When an overlay would cut through it,
    // hide it as a whole and keep all notices beneath it accessible.
    let clipped = chat_len.saturating_sub(chat_room);
    let hidden_home = if clipped > 0 || matches!(card_key, CardKey::Overlay(_)) { welcome_lines.min(chat_len) } else { 0 };
    let chat_skipped = clipped.max(hidden_home);
    let growth = chat_len.saturating_sub(self.total_lines);
    let old_room = self.chat_view.1.saturating_add(usize::from(self.scroll_offset > 0));
    if self.scroll_offset > 0 {
        self.scroll_offset = self.scroll_offset.saturating_add(growth);
        self.scroll_offset = if old_room > chat_room {
            self.scroll_offset.saturating_add(old_room - chat_room)
        } else {
            self.scroll_offset.saturating_sub(chat_room - old_room)
        };
    }
    self.total_lines = chat_len;
    // A row of the room goes to the line that says the view is scrolled, so the
    // last line that can be read is one row up from the bottom. With no room for
    // that line there is nothing to read back into: the view is pinned, and an
    // accepted offset that changes nothing on screen is an offset the user cannot
    // undo by scrolling.
    self.max_scroll = scroll_max(chat_len - hidden_home, chat_room);
    self.scroll_offset = self.scroll_offset.min(self.max_scroll);

    // Every row gets its kind's colour, restored after each reset inside it,
    // and is cut to the width: a row wider than the screen would wrap onto
    // the next and push everything under it down.
    let styled = |(kind, text): &RenderLine| {
        let prefix = crossterm::style::SetForegroundColor(color(*kind)).to_string();
        format!("{prefix}{}\x1b[39m", restore_line_color(&clip_ansi(text, width), &prefix))
    };
    let chat = || settled.iter().chain(tail[..card_start].iter());
    let mut first_chat_row = chat_skipped;
    let mut rows: Vec<String> = if self.scroll_offset > 0 && chat_room > 1 {
        let end = chat_len - self.scroll_offset;
        let start = end.saturating_sub(chat_room - 1).max(hidden_home);
        first_chat_row = start;
        let mut rows: Vec<String> = chat().skip(start).take(end - start).map(styled).collect();
        // The last row of the conversation, and with the box pinned directly
        // under it that is also the row directly above the box -- the same
        // place, so it says there is more above the block the user works in,
        // not above some composer floating in the middle of the chat.
        let count = if flashagent_tui::i18n::current() == flashagent_tui::i18n::Lang::Russian {
            flashagent_tui::plural(self.scroll_offset, "line", "lines")
        } else {
            flashagent_tui::plural(self.scroll_offset, "more line", "more lines")
        };
        let below = tr_fill("{count} below", &[("count", &count)]);
        let back = if width >= visible_width(&below) + 36 { tr("click or End to return") } else { tr("End to return") };
        let marker = format!(
            " \x1b[38;2;95;90;85m── \x1b[38;2;225;175;95m↓ {below}\x1b[38;2;160;155;145m · {back} ──\x1b[0m"
        );
        rows.push(marker);
        rows
    } else {
        chat().skip(chat_skipped).map(styled).collect()
    };
    let chat_rows = rows.len();
    // The dock always ends at the last screen row. A short conversation
    // grows downwards without shifting earlier lines. The first screen
    // centres its launcher in the space above the dock.
    let spare = chat_room.saturating_sub(chat_rows);
    self.top_pad = if welcome_lines > 0 && hidden_home == 0 { spare / 2 } else { 0 };
    if self.top_pad != 0 {
        rows.splice(..0, std::iter::repeat_n(String::new(), self.top_pad));
    }
    rows.resize_with(chat_room, String::new);
    let cut = bottom.len().saturating_sub(height);
    rows.extend(bottom.iter().skip(cut).map(styled));
    self.scroll_marker = (self.scroll_offset > 0).then(|| self.top_pad + chat_rows.saturating_sub(1));
    let scrolled_marker = usize::from(self.scroll_offset > 0);
    self.chat_view = (first_chat_row, chat_rows.saturating_sub(scrolled_marker));
    self.chat_rows_on_screen = chat_rows;
    self.screen_width = width;
    // All interactive parts share the same conversion from a tail index to
    // a screen row. A very short window can cut the head of the dock off.
    let dock_row = |index: usize| {
        index.checked_sub(card_start + cut).map(|row| chat_room + row)
    };
    let placement = |index: usize| {
        (dock_row(index).unwrap_or(0), (card_start + cut).saturating_sub(index))
    };
    let (top, first) = placement(paint_start);
    self.card_rows = Some(CardRows {
        top,
        first,
        lines: card_lines,
    });
    self.popup_rows = (popup_lines > 0).then(|| {
        let (top, skipped) = placement(paint_start - popup_lines);
        PopupRows { top, skipped, count: popup_lines }
    });
    // The shortcut lives on the card's first row, which a card taller than the screen
    // takes off the top: a corner nobody can reach is not a button.
    self.overlay_close = self
        .card_rows
        .as_ref()
        .and_then(|rows| {
            let drawn = rows.lines.get(rows.first..)?.iter().position(|line| *line == Some(0))? + rows.first;
            self.overlay_close_cols.map(|(from, to)| (rows.top + drawn - rows.first, from, to))
        });
    // The transcript's own hover: the row under the pointer, when a click
    // there would reach a thought or a tool call, takes a quiet background:
    // the same hint the card rows give theirs.
    if let Some((row, col)) = hover_chat {
        // The pointer names a screen row; the transcript counts from the top
        // of its own block, which sits under the blank rows.
        if let Some(chat_row) = self.chat_row_at(row).filter(|_| (row as usize) < rows.len()) {
            // A welcome-card button lights exactly its own cells; a thought
            // or tool call lights its whole row.
            if let Some((from, to)) = (zone_at)(chat_row, col as usize) {
                rows[row as usize] = flashagent_tui::style_span(&rows[row as usize], from, to, "\x1b[48;2;38;36;33m", "\x1b[49m");
            } else if (owner_at)(chat_row).is_some() {
                rows[row as usize] = flashagent_tui::style_span(&rows[row as usize], 0, width, "\x1b[48;2;38;36;33m", "\x1b[49m");
            }
        }
    }
    // The provider and the model carry the same quiet light: both are buttons.
    for (hovered, zone) in [(hover_provider, self.status_provider_zone()), (hover_model, self.status_model_zone())] {
        if hovered {
            if let Some((row, from, to)) = zone {
                if (row as usize) < rows.len() {
                    rows[row as usize] = flashagent_tui::style_span(&rows[row as usize], from, to, "\x1b[48;2;38;36;33m", "\x1b[49m");
                }
            }
        }
    }
    // The gauge and the marker carry the same quiet light while the pointer
    // is on them.
    if hover_mode {
        if let Some((row, from, to)) = self.status_mode {
            if (row as usize) < rows.len() {
                rows[row as usize] = flashagent_tui::style_span(&rows[row as usize], from as usize, to as usize, "\x1b[48;2;38;36;33m", "\x1b[49m");
            }
        }
    }
    if hover_gauge {
        if let Some((row, from, to)) = self.status_gauge {
            if (row as usize) < rows.len() {
                rows[row as usize] = flashagent_tui::style_span(&rows[row as usize], from as usize, to as usize, "\x1b[48;2;38;36;33m", "\x1b[49m");
            }
        }
    }
    if hover_marker {
        if let Some(row) = self.scroll_marker {
            if row < rows.len() {
                rows[row] = flashagent_tui::style_span(&rows[row], 0, width, "\x1b[48;2;38;36;33m", "\x1b[49m");
            }
        }
    }
    // A click's pressed look on the same cells: a welcome button, the gauge,
    // the marker.
    if let Some((row, from, to)) = zone_flash {
        if (row as usize) < rows.len() {
            rows[row as usize] = flashagent_tui::style_span(&rows[row as usize], from, to, "\x1b[48;2;60;48;30m", "\x1b[49m");
        }
    }
    // The drag selection, while the button is held: reverse video over the
    // cells it covers, the way a terminal paints its own. It covers the
    // transcript's rows only. The card and the footer are not selectable.
    if let Some(((ar, ac), (hr, hc))) = selection {
        let (top, left, bottom, right) = if (ar, ac) <= (hr, hc) { (ar, ac, hr, hc) } else { (hr, hc, ar, ac) };
        let last = self.top_pad.saturating_add(self.chat_rows_on_screen).saturating_sub(1);
        for r in (top as usize)..=(bottom as usize).min(last) {
            if r >= rows.len() {
                break;
            }
            let (from, to) = if top == bottom {
                ((left.min(right)) as usize, ((right.max(left)) as usize + 1).min(width))
            } else if r == top as usize {
                (left as usize, width)
            } else if r == bottom as usize {
                (0, (right as usize + 1).min(width))
            } else {
                (0, width)
            };
            rows[r] = flashagent_tui::style_span(&rows[r], from, to, "\x1b[7m", "\x1b[27m");
        }
    }
    // The thumb rides the transcript's last column, wherever the view sits in
    // the conversation. Nothing is drawn while every line already fits.
    if let Some(sb) = self.scrollbar() {
        let thumb = "\x1b[1;38;2;225;175;95m█\x1b[0m";
        for r in sb.top..(sb.top + sb.len).min(rows.len()) {
            rows[r] = with_right_cell(&rows[r], width, thumb);
        }
    }
    self.agent_screen.clear();
    // Where the pinned rows landed, for a click to find: inside the work box,
    // under its top edge, one row per child plus a detail row for one the mouse
    // has opened. `first` is where the first child sits in the tail, and the box
    // now lives in the bottom block, so its row is counted from where the block
    // starts on screen -- the rows under the box belong to no child.
    if let Some(first) = self.agent_first {
        let base = first;
        let mut opened = 0usize;
        for (i, (id, _)) in self.agent_plan.iter().enumerate() {
            let at = base + i + opened;
            if let Some(screen) = dock_row(at) {
                self.agent_screen.push((screen, id.clone()));
            }
            if self.agent_open.contains(id) {
                opened += 1;
            }
        }
    }
    // The terminal's cursor is shown only where text is typed; cards and menus
    // mark their own choice.
    let cursor = text_cursor.and_then(|col| {
        let row = dock_row(input_line_idx)?;
        Some((row as u16, col))
    });
    // The plan's box rides the screen's top-right corner when the room
    // allows: the transcript underneath keeps only a short line, so the
    // checklist lives where the eye goes while a long job runs. Its rows are
    // drawn over whatever the transcript had there, one column clear of the
    // scrollbar; the header answers a hover and a press.
    self.plan_zone = None;
    if let Some(plan) = plan.filter(|p| !p.is_empty()) {
        if let Some((box_w, box_h)) = plan_box_size(width, height, plan) {
            use flashagent_tools::plan_tool::PlanStatus;
            let border = "\x1b[38;2;95;90;85m";
            let dim = "\x1b[38;2;130;128;135m";
            let reset = "\x1b[0m";
            let content_w = box_w - 2;
            let from = width.saturating_sub(box_w + 2);
            // The welcome card keeps the top of the screen while it shows: the
            // box stands under it instead of over it, and when the card is
            // scrolled away the box returns to the very top.
            let welcome_bottom = welcome_lines.saturating_sub(self.chat_view.0);
            let first = (self.top_pad + welcome_bottom).min(rows.len());
            // Never replace the end of a message with the plan. Walk down
            // to a free rectangle, or leave just the inline plan summary.
            let top = (first..chat_room).find(|&start| {
                start + box_h <= chat_room && rows[start..start + box_h].iter().all(|row| {
                    visible_width(flashagent_tui::strip_ansi(row).trim_end()) <= from
                })
            });
            if let Some(top) = top {
                let done = plan.iter().filter(|s| s.status == PlanStatus::Completed).count();
                let title = format!(" {} · {done}/{} ", tr("Plan"), plan.len());
                // The borders and the interior add up to one width: the header
                // gives its line its dashes, every step row pads its text, and
                // the bottom closes at the same cell. Three parts measured
                // apart was how the frame came out crooked. A long step wraps
                // onto the next rows at the same text column instead of
                // pushing its text past the border.
                let mut lines = Vec::with_capacity(box_h);
                lines.push(format!(
                    "{border}╭─\x1b[1;38;2;225;175;95m{title}{border}{}╮{reset}",
                    "─".repeat(content_w.saturating_sub(title.chars().count() + 1))
                ));
                let budget = content_w.saturating_sub(4).max(8);
                for step in plan {
                    let (glyph_color, glyph_text) = match step.status {
                        PlanStatus::Completed => ("\x1b[38;2;145;205;140m", step.status.glyph().to_string()),
                        PlanStatus::InProgress => ("\x1b[1;38;2;225;175;95m", step.status.glyph().to_string()),
                        PlanStatus::Pending => (dim, step.status.glyph().to_string()),
                    };
                    let text_color = if step.status == PlanStatus::Completed { "\x1b[2m" } else { "\x1b[38;2;225;230;240m" };
                    for (i, line) in flashagent_tui::wrap_styled(&step.text, budget).iter().enumerate() {
                        // │ + space + glyph + space + text + pad + space + │:
                        // the prefix is three cells on the first row and three
                        // spaces under it, so wrapped lines align with the text.
                        let (cell, color) = if i == 0 { (glyph_text.as_str(), glyph_color) } else { (" ", dim) };
                        let pad = " ".repeat(content_w.saturating_sub(4 + visible_width(line)));
                        lines.push(format!(
                            "{border}│{reset} {color}{cell}{reset} {text_color}{line}{pad}{reset} {border}│{reset}"
                        ));
                    }
                }
                lines.push(format!("{border}╰{}╯{reset}", "─".repeat(content_w)));
                for (i, seg) in lines.into_iter().enumerate().take(box_h) {
                    let row = top + i;
                    let left = clip_ansi(&rows[row], from);
                    let pad = " ".repeat(from.saturating_sub(visible_width(&left)));
                    rows[row] = format!("{left}{pad}{seg}");
                }
                self.plan_zone = Some((top, top + box_h, from + 1, width.saturating_sub(2)));
            }
        }
    }
    // The plan header carries the same quiet light as the other buttons while
    // the pointer is on it.
    if hover_plan {
        if let Some((row, _, from, to)) = self.plan_zone {
            if row < rows.len() {
                rows[row] = flashagent_tui::style_span(&rows[row], from, to, "\x1b[48;2;38;36;33m", "\x1b[49m");
            }
        }
    }
    // The status row is the last one painted, however much the screen cut from
    // the top; the gauge's columns were measured when the frame was built.
    self.status_gauge = self.status_gauge_cols.map(|(from, to)| (rows.len().saturating_sub(1) as u16, from, to));
    self.status_mode = self.status_mode_cols.map(|(from, to)| (rows.len().saturating_sub(1) as u16, from, to));
    self.status_provider = self.status_provider_cols.map(|(from, to)| (rows.len().saturating_sub(1) as u16, from, to));
    self.status_model = self.status_model_cols.map(|(from, to)| (rows.len().saturating_sub(1) as u16, from, to));
    self.screen.paint_sized(&rows, cursor, width as u16, height as u16);
    }

    /// A press on the permission-mode label: it cycles the mode, exactly as
    /// Shift+Tab does.
    pub(crate) fn mode_press(&self, row: u16, column: u16) -> bool {
        match self.status_mode {
            Some((mode_row, from, to)) => row == mode_row && (from..to).contains(&column),
            None => false,
        }
    }

    /// A press on the provider's name: it opens the provider menu.
    pub(crate) fn status_provider_press(&self, row: u16, column: u16) -> bool {
        match self.status_provider {
            Some((r, from, to)) => r == row && (from..to).contains(&column),
            None => false,
        }
    }

    /// A press on the model's name: it opens the model menu.
    pub(crate) fn status_model_press(&self, row: u16, column: u16) -> bool {
        match self.status_model {
            Some((r, from, to)) => r == row && (from..to).contains(&column),
            None => false,
        }
    }

    /// The provider's cells, for the pressed look.
    pub(crate) fn status_provider_zone(&self) -> Option<(u16, usize, usize)> {
        self.status_provider.map(|(row, from, to)| (row, from as usize, to as usize))
    }

    /// The model's cells, for the pressed look.
    pub(crate) fn status_model_zone(&self) -> Option<(u16, usize, usize)> {
        self.status_model.map(|(row, from, to)| (row, from as usize, to as usize))
    }

    /// The label's cells, for the pressed look.
    pub(crate) fn mode_zone(&self) -> Option<(u16, usize, usize)> {
        self.status_mode.map(|(row, from, to)| (row, from as usize, to as usize))
    }

    /// A press on the context gauge at the end of the status line: the bar
    /// and the numbers beside it. It opens what F1 opens.
    pub(crate) fn gauge_press(&self, row: u16, column: u16) -> bool {
        match self.status_gauge {
            Some((gauge_row, from, to)) => row == gauge_row && (from..to).contains(&column),
            None => false,
        }
    }

    /// Whether the scrollbar is on screen this frame: the hand is at the right
    /// edge, or already holding the thumb.
    pub(crate) fn scrollbar_visible(&self) -> bool {
        self.scrollbar_drag.is_some()
            || self
                .mouse_at
                .is_some_and(|(_, col)| self.screen_width > 0 && (col as usize) + 2 >= self.screen_width)
    }

    /// A press on the "more lines below" marker: it returns to the bottom,
    /// the way End does.
    pub(crate) fn scroll_marker_press(&self, row: u16) -> bool {
        self.scroll_marker == Some(row as usize)
    }

    /// The gauge's cells on screen, for the press look to land on them.
    pub(crate) fn gauge_zone(&self) -> Option<(u16, usize, usize)> {
        self.status_gauge.map(|(row, from, to)| (row, from as usize, to as usize))
    }

    /// The whole displayed shortcut, including both brackets, invokes Esc.
    pub(crate) fn overlay_close_hit(&self, row: u16, column: u16) -> bool {
        match self.overlay_close {
            Some((close_row, from, to)) => row as usize == close_row && (from..to).contains(&column),
            None => false,
        }
    }

    /// The card line a screen row holds, when the row is on the open card.
    pub(crate) fn card_line(&self, row: u16) -> Option<usize> {
        self.card_rows.as_ref().and_then(|rows| rows.line_at(row))
    }

    /// What a press on the card does there, when it lands on a target.
    pub(crate) fn card_hit(&self, line: usize, column: usize) -> Option<CardHit> {
        self.card_hits
            .iter()
            .find(|hit| hit.at == line && (hit.from..hit.to).contains(&column))
            .map(|hit| hit.hit)
    }

    /// Whether something other than the composer owns the floor of the frame.
    pub(crate) fn card_owns_floor(&self) -> bool {
        !matches!(self.card.0, CardKey::Composer)
    }
}

/// Spend only the free dashes at the end of the border. An unusually
/// long title can leave too little room for the full shortcut.
fn with_close_button(line: &mut String, hover: Option<(usize, u16)>) -> Option<(u16, u16)> {
    // /agents uses a straight rule instead of rounded corners. Its
    // final cell serves as the border, just like the right corner.
    let corner = line.rfind(['╮', '╯', '┤']).or_else(|| {
        line.trim_end_matches("\x1b[0m").strip_suffix('─').map(str::len)
    })?;
    let before = &line[..corner];
    let dashes = before.chars().rev().take_while(|c| *c == '─').count();
    let (label, left, right) = match dashes {
        0 => return None,
        1..=4 => ("×", "", ""),
        5 => ("[Esc]", "", ""),
        6 => ("[Esc]", "", " "),
        _ => ("[Esc]", " ", " "),
    };
    let size = visible_width(label);
    let start = corner - (left.len() + size + right.len()) * '─'.len_utf8();
    let from = (visible_width(&line[..start]) + left.len()) as u16;
    let to = from + size as u16;
    let border = line[..start].rfind("\x1b[").and_then(|at| {
        line[at..start].split_once('m').map(|(seq, _)| format!("{seq}m"))
    }).unwrap_or_default();
    let highlight = if hover.is_some_and(|(row, col)| row == 0 && (from..to).contains(&col)) {
        "\x1b[7;1;38;2;245;230;205m"
    } else {
        "\x1b[1;38;2;225;175;95m"
    };
    let styled = format!("{left}{highlight}{label}\x1b[0m{border}{right}");
    line.replace_range(start..corner, &styled);
    Some((from, to))
}

impl App {
    pub(crate) fn draw(&mut self, cx: &LoopCtx<'_>, autocomplete: Option<&AutocompletePopup>) {
        anim::set_enabled(self.config.animations);
        let effort = self.dock_effort(cx.source);
        let run = self.persistent_run.as_ref().filter(|_| self.running);
        let task_caption = run.map(persistent::Run::caption);
        let task_activity = run.and_then(persistent::Run::activity);
        let approval_id = cx.gate.pending_id();
        if self.approval_review.id != approval_id {
            self.confirm_select = ConfirmSelect::new();
            self.approval_review = ApprovalReview::default();
            self.approval_review.id = approval_id;
        }
        if approval_id.is_some() {
            cx.gate.mark_pending_call(&mut self.chat);
        } else {
            self.chat.set_awaiting_user(cx.question_gate.pending().is_some());
        }
        self.show_progress(cx);
        // Read every frame, so leaving settings without saving restores the theme;
        // while Settings is open, the theme picked there is the one shown.
        let shown_config = match &self.overlay {
            Some(Overlay::Settings(view)) => &view.config,
            Some(Overlay::Theme(picker)) => &picker.preview,
            _ => &self.config,
        };
        theme::set_config(shown_config);
        let composer_flash = self.composer_flash();
        let channel_prompt: Option<String> = if self.uninstall_confirm {
            Some(
                flashagent_tui::i18n::tr(
                    "Close FlashAgent and remove it? The uninstaller then shows what it will remove and asks, \
                     part by part, which of your data to delete. Your session is saved first.",
                )
                .to_string(),
            )
        } else {
            self.channel_switch.as_ref().map(|sw| {
                channel_switch_warning(sw.to, flashagent_svc::updater::current_version(), &sw.target)
            })
        };
        let cost_now = self.image_costs.get(&self.current_model);
        let attachment_labels: Vec<String> = self.attachments.iter().map(|a| a.labelled(cost_now)).collect();
        let goal_progress: Option<String> = self.goal_ledger.as_ref().filter(|_| self.running).map(|l| l.progress());
        // A model server on this machine or the local network: a time to first
        // token is about its hardware there, and about a queue and a network on a
        // hosted API.
        let nearby_server = crate::warm::nearby_server(&cx.source.0.endpoint(), cx.source.discovery_kind());
        // An estimate of reading the prompt means nothing while no server answers.
        let live_prefill = self
            .token_tracker
            .live_prefill_status(nearby_server)
            .filter(|_| self.announced_mood != MascotMood::Offline);
        let ttft_display = self.token_tracker.ttft_display();
        let tg_speed = self.token_tracker.tg_3s();
        let draft = self.token_tracker.draft_display();
        let config = &self.config;
        let cache_display = self.token_tracker.cache_display();
        // Only when the backend priced something: a local server bills nothing
        // and says nothing, and the bar keeps quiet rather than showing $0.00.
        let cost_display = self.cost.summary();

        // Pinned above the composer, below the steering: the rows are built here
        // rather than in `draw` so a click can be matched against them.
        let pin_width = self.last_term_size.0 as usize;
        // The room behind the box's own two columns of indent: `work_box` is
        // `pin_width` wide, `pad_box_row` keeps `pin_width - 2` inside the frame,
        // and the indent spends two of those, leaving `pin_width - 4`. Both
        // kinds of row in the box are measured against that same room -- a
        // child's row is handed the two columns of indent back because
        // `AgentTree::line` counts its `width` as the whole row, mark included,
        // while a background row is measured without them.
        let box_inner = pin_width.saturating_sub(4);
        // Work that is running says so from the clock, not from how often a frame
        // happened to be drawn: two agents listed at once must not tick in
        // lockstep just because they were reported in the same event.
        let mark = anim::spinner(anim::now_ms());
        let agent_rows = self.agents.pinned_rows(box_inner.saturating_add(2), mark);
        let agent_details = self.agents.details(box_inner.saturating_add(2));
        // Background commands join the subagents in one box, so each says what
        // it is and for how long, cut to fit like a child's row.
        let background_rows: Vec<String> = cx
            .tools_arc
            .shells()
            .tasks()
            .into_iter()
            .filter(|t| matches!(t.state, flashagent_tools::TaskState::Running))
            .map(|t| background_row(&t.command, &flashagent_tools::shell::format_elapsed(t.elapsed), box_inner, mark))
            .collect();
        let expanded: Vec<&str> = self.expanded_agents.iter().map(String::as_str).collect();
        let (status_prov, status_model) = if let Some(preset) = self.config.active_orchestrator_preset() {
            let prov_label = flashagent_tui::i18n::tr_fill("Orchestrator: {name}", &[("name", &preset.name)]);
            let p_m = if preset.planner.model.trim().is_empty() { preset.planner.provider.as_str() } else { preset.planner.model.as_str() };
            let e_m = if preset.executor.model.trim().is_empty() { preset.executor.provider.as_str() } else { preset.executor.model.as_str() };
            let mut m_label = if self.running && self.active_usage_role == flashagent_core::UsageRole::Executor {
                format!("E: {e_m}")
            } else if self.running && self.active_usage_role == flashagent_core::UsageRole::Planner {
                format!("P: {p_m}")
            } else {
                format!("{p_m} \u{2192} {e_m}")
            };
            if let Some(ec) = &self.executor_context {
                if ec.used > 0 || ec.capacity > 0 {
                    let used_s = ContextUsage::format_tokens(ec.used);
                    let cap_s = if ec.capacity > 0 { ContextUsage::format_tokens(ec.capacity) } else { "?".into() };
                    m_label.push_str(&format!(" \u{b7} E {used_s}/{cap_s}"));
                }
            }
            (prov_label, m_label)
        } else {
            (
                self.config.active_profile().name.clone(),
                self.model_display(cx.source, &self.current_model),
            )
        };
        self.renderer.frame(
            &self.chat,
            cx.gate,
            cx.question_gate,
            self.overlay.as_ref(),
            autocomplete,
            &self.context_usage,
            self.last_term_size,
            {
                // What the pointer would reach on the open card, and what a
                // press just reached: the hover line is counted from the row
                // the card's first line took last frame, close enough while
                // the mouse glides over a card that is not moving.
                let overlay_hover = match self.mouse_at {
                    Some((row, col)) if self.overlay.is_some() => self.renderer.card_line(row).map(|line| (line, col)),
                    _ => None,
                };
                let now_ms = anim::now_ms();
                if self.click_flash.is_some_and(|(_, at)| now_ms.saturating_sub(at) >= CLICK_FLASH_MS) {
                    self.click_flash = None;
                }
                if self.zone_flash.is_some_and(|(_, _, _, at)| now_ms.saturating_sub(at) >= CLICK_FLASH_MS) {
                    self.zone_flash = None;
                }
                let selection = match (self.selection_anchor, self.selection_head) {
                    (Some(a), Some(h)) => Some((a, h)),
                    _ => None,
                };
                let hover_chat = self
                    .mouse_at
                    .filter(|(row, _)| self.renderer.chat_row_at(*row).is_some());
                // The corner box holds the plan while it is alive: something
                // still to do, and not sent away by hand.
                let plan = (!self.plan.is_empty()
                    && !self.plan_hidden
                    && self.plan.iter().any(|s| s.status != flashagent_tools::plan_tool::PlanStatus::Completed))
                .then_some(self.plan.as_slice());
                let role_badge = self.config.active_orchestrator_preset().map(|_| {
                    if self.active_usage_role == flashagent_core::UsageRole::Executor {
                        "E"
                    } else {
                        "P"
                    }
                });
                FrameState {
                    selection,
                    hover_chat,
                    hover_gauge: self.hovered.as_ref().is_some_and(|h| matches!(h, HoverTarget::Gauge)),
                    hover_mode: self.hovered.as_ref().is_some_and(|h| matches!(h, HoverTarget::Mode)),
                    hover_marker: self.hovered.as_ref().is_some_and(|h| matches!(h, HoverTarget::Marker)),
                    zone_flash: self.zone_flash.map(|(row, from, to, _)| (row, from, to)),
                    overlay_hover,
                    overlay_flash: self.click_flash.map(|(line, _)| line),
                    hover_plan: self.hovered.as_ref().is_some_and(|h| matches!(h, crate::HoverTarget::Plan)),
                    hover_provider: self.hovered.as_ref().is_some_and(|h| matches!(h, crate::HoverTarget::Provider)),
                    hover_model: self.hovered.as_ref().is_some_and(|h| matches!(h, crate::HoverTarget::Model)),
                    plan,
                cost_display: cost_display.as_deref(),
                input: &self.input,
                project: &self.cwd_display,
                effort: &effort,
                task_caption: task_caption.as_deref(),
                task_activity: task_activity.as_deref(),
                home: self.chat.welcome_len() > 0 && self.overlay.is_none() && !self.running && autocomplete.is_none(),
                list_unavailable: self.announced_mood == MascotMood::Offline,
                provider: (status_prov.as_str(), status_model.as_str()),
                history_search: self
                    .history_search
                    .as_ref()
                    .map(|h| (h.query.as_str(), h.found(&self.input_history))),
                mode: cx.perm.state().mode(),
                safe_mode: self.config.safe_mode,
                is_goal_active: self.goal_state.is_some(),
                goal_progress: goal_progress.as_deref(),
                reconnecting: self.reconnecting,
                reasoning_expand: ReasoningExpansion { all: self.all_expanded, last: self.last_expanded },
                running: self.running,
                rate_limit_wait: cx.source.0.waiting_for_rate_limit().map(|wait| wait.as_secs_f64().ceil() as u64),
                tokens_per_sec: config.show_tokens.then_some(tg_speed),
                draft_acceptance: draft.as_deref().filter(|_| config.show_tokens),
                turn_tokens: config.show_tokens.then(|| self.turn_token_phrase()).flatten(),
                confirm_selection: self.confirm_select.choice(),
                review: &self.approval_review,
                question_state: Some(&self.question_ui_state),
                custom_placeholder: self.custom_placeholder.as_deref(),
                suggested_prompt: self.suggested_prompt.as_deref(),
                copy_toast: if config.show_toasts { self.copy_toast.as_ref().map(|(msg, _)| msg.as_str()) } else { None },
                prefill_status: if config.show_ttft { live_prefill.as_deref() } else { None },
                ttft_display: if config.show_ttft { ttft_display.as_deref() } else { None },
                cache_display: if config.show_ttft { cache_display.as_deref() } else { None },
                role_badge,
                nearby_server,
                background: self.background.as_ref().map(|b| b.text.as_str()),
                channel_prompt: channel_prompt.as_deref(),
                prompt_title: if self.uninstall_confirm { UNINSTALL_TITLE } else { "Switch release channel" },
                turn_phase: self.running.then_some(&self.turn_phase),
                attachments: &attachment_labels,
                background_style: self.background.as_ref().map_or(NoticeStyle::FULL, BackgroundNotice::style),
                context_warn_threshold: config.context_warn_threshold,
                context_reported: self.current_context.is_some(),
                pending_steers: &self.pending_steers,
                queued_commands: &self.queued_commands,
                agent_rows: &agent_rows,
                agent_expanded: &expanded,
                agent_details: &agent_details,
                background_rows: &background_rows,
                background_tasks: cx.tools_arc.shells().running_count(),
                shell_running: self.running && cx.tools_arc.shells().foreground_running(),
                composer_flash,
                }
            },
        );
    }

    /// What this turn has generated: the parent's own output and its children's,
    /// summed over every request the turn made. A turn with tools is many
    /// requests, and each one is added rather than replacing what came before.
    pub(crate) fn turn_token_phrase(&self) -> Option<String> {
        let out = self.token_tracker.retained_output();
        let agents = self.token_tracker.subagent_output();
        if out == 0 && agents == 0 {
            return None;
        }
        // Through the shared formatter rather than a second one: this line had its
        // own `k`-only rule, so a turn that spent four million tokens read as
        // "4621.2k out" while `/goal` said "4.6M" for the same work.
        //
        // The parent's output is what stays in this conversation's window; the
        // children work in their own requests, so their output is named apart
        // rather than added to a number the context bar can never reach.
        let mut phrase = String::new();
        if out > 0 {
            phrase.push_str(&format!("{} {}", flashagent_tui::goal::human_count(out as i64), tr("out")));
        }
        if agents > 0 {
            if !phrase.is_empty() {
                phrase.push_str(" · ");
            }
            phrase.push_str(&format!(
                "{} {}",
                flashagent_tui::goal::human_count(agents as i64),
                flashagent_tui::i18n::tr("agents")
            ));
        }
        Some(phrase)
    }

    pub(crate) fn animating(&self) -> bool {
        self.renderer.animating() || self.composer_flash().is_some()
    }

    /// The taskbar button says a turn is running, waiting on an answer, or how
    /// far an update has downloaded, so a long `/goal` can be left in the
    /// background.
    pub(crate) fn show_progress(&self, cx: &LoopCtx<'_>) {
        use flashagent_tui::screen::{set_progress, Progress};
        let downloading = self.update_progress.as_ref().and_then(|(_, stage)| match stage {
            flashagent_svc::updater::UpdateProgress::Downloading { received, total: Some(total) } if *total > 0 => {
                Some(((*received as f64 / *total as f64) * 100.0).round() as u8)
            }
            _ => None,
        });
        let progress = if self.running && (cx.gate.pending().is_some() || cx.question_gate.pending().is_some()) {
            Progress::Waiting
        } else if self.running {
            Progress::Busy
        } else if let Some(pct) = downloading {
            Progress::Percent(pct)
        } else {
            Progress::None
        };
        set_progress(progress);
    }

    /// While it lasts.
    fn composer_flash(&self) -> Option<(Rgb, f32)> {
        const FLASH_MS: u64 = 1400;
        let (colour, started) = self.turn_flash?;
        let faded = anim::progress(started, anim::now_ms(), FLASH_MS);
        (faded < 1.0).then_some((colour, faded))
    }

    pub(crate) fn flash_turn_end(&mut self, reason: Option<DoneReason>) {
        let colour = match reason {
            Some(DoneReason::Completed) => Rgb(120, 220, 140),
            None | Some(DoneReason::Failed) => Rgb(230, 110, 95),
            Some(_) => Rgb(225, 175, 95),
        };
        self.turn_flash = Some((colour, anim::now_ms()));
    }
}

/// Drops from the middle, keeping the last hint, which is the way out.
fn key_hints(pairs: &[(&str, &str)], width: usize) -> String {
    flashagent_tui::key_hints(pairs, width)
}

/// How far back the view may go: every row of the room but the one the scrolled
/// marker takes. With no room for that marker the view is pinned -- an offset
/// that changes nothing on screen, and that no marker explains, is an offset the
/// user can neither see nor scroll back from.
fn scroll_max(chat_len: usize, chat_room: usize) -> usize {
    if chat_room > 1 { chat_len.saturating_sub(chat_room - 1) } else { 0 }
}

/// Overwrites the last cell of a row with `cell`, whatever the row holds: the
/// row is clipped one column short and padded, and the cell goes where the
/// clipping made room. The scrollbar never widens a line; a wider line would
/// wrap and push everything under it down.
fn with_right_cell(line: &str, width: usize, cell: &str) -> String {
    let room = width.saturating_sub(1).max(1);
    let clipped = clip_ansi(line, room);
    let pad = " ".repeat(room.saturating_sub(visible_width(&clipped)));
    format!("{clipped}{pad}{cell}\x1b[0m")
}

/// The plan box's size on a terminal this wide and tall, when it fits at all:
/// `None` says the transcript keeps its short line and the plan is read
/// nowhere else until the window grows or the plan changes.
pub(crate) fn plan_box_size(width: usize, height: usize, plan: &[flashagent_tools::plan_tool::PlanStep]) -> Option<(usize, usize)> {
    if plan.is_empty() {
        return None;
    }
    let content_w = (width / 3).clamp(20, 38);
    let box_w = content_w + 2;
    // A step longer than its column wraps instead of pushing the border out:
    // the box grows downward, and the fit below is measured on the wrapped
    // height, not on the number of steps.
    let budget = content_w.saturating_sub(4).max(8);
    let rows = plan.iter().map(|s| flashagent_tui::wrap_styled(&s.text, budget).len().max(1)).sum::<usize>();
    // A transcript narrow enough to feel the box is not a transcript the box
    // may cover; six rows under it keep the box clear of the footer.
    if width.saturating_sub(box_w) < 46 || rows + 2 > height.saturating_sub(6) {
        return None;
    }
    Some((box_w, rows + 2))
}

/// How long a clicked card row keeps its pressed look.
const CLICK_FLASH_MS: u64 = 220;

#[cfg(test)]
mod scrollbar_tests {
    use super::*;

    /// A renderer with a conversation of 1000 lines behind a screen of 40
    /// transcript rows: enough to scroll, small enough to do the sums by.
    fn scrolled_renderer() -> Renderer {
        let mut r = Renderer::new();
        r.total_lines = 1000;
        r.chat_rows_on_screen = 40;
        r.chat_view = (960, 40);
        r.max_scroll = 960;
        r.screen_width = 80;
        // The scrollbar shows itself to a hand at the right edge; these tests
        // are about its geometry, so the hand is there.
        r.mouse_at = Some((0, 79));
        r
    }

    #[test]
    fn a_conversation_that_fits_draws_no_thumb() {
        let mut r = Renderer::new();
        r.total_lines = 10;
        r.chat_rows_on_screen = 40;
        r.chat_view = (0, 10);
        r.max_scroll = 0;
        assert!(r.scrollbar().is_none(), "nothing to scroll, nothing to draw");
    }

    #[test]
    fn the_thumb_reflects_where_the_view_sits() {
        let mut r = scrolled_renderer();
        // Anchored at the bottom: the thumb sits at the end of the track.
        r.scroll_offset = 0;
        let sb = r.scrollbar().expect("something to scroll");
        assert_eq!(sb.len, 2, "the screen's share of the conversation, never shorter than two");
        assert_eq!(sb.top + sb.len, 40, "anchored is the end of the track");
        assert_eq!(sb.column, 79, "the last cell of the screen");
        // Scrolled all the way back: the top of the track.
        r.scroll_offset = r.max_scroll;
        assert_eq!(r.scrollbar().unwrap().top, 0);
        // Halfway back: halfway along the room the thumb has to travel.
        r.scroll_offset = r.max_scroll / 2;
        let sb = r.scrollbar().unwrap();
        assert_eq!(sb.top, (40 - sb.len) / 2);
    }

    #[test]
    fn a_drag_moves_the_view_by_its_share_of_the_track() {
        let mut r = scrolled_renderer();
        // The view is anchored; the thumb is at the track's end. Grabbing it
        // and dragging to the top of the track reads the top of the
        // conversation.
        let bottom = r.scrollbar().unwrap();
        assert!(r.scrollbar_press(bottom.top as u16, 79), "the press took the thumb");
        r.scrollbar_follow(0);
        assert_eq!(r.scroll_offset, 960, "the top of the track is the top of the conversation");
        // And back down: the view returns to where it was.
        r.scrollbar_follow(bottom.top as u16);
        assert_eq!(r.scroll_offset, 0, "the end of the track is the live end");
    }

    #[test]
    fn a_press_on_the_track_past_the_thumb_pages_toward_it() {
        let mut r = scrolled_renderer();
        let sb = r.scrollbar().unwrap();
        // The thumb is at the end (anchored); a press above it pages back a
        // screenful and takes a hold for a drag from there.
        assert!(r.scrollbar_press(0, 79));
        assert_eq!(r.scroll_offset, 40, "one page up, the size of what the screen shows");
        assert!(r.scrollbar_drag.is_some(), "the press keeps the thumb, so the drag can go on");
        let _ = sb;
    }

    #[test]
    fn the_escape_shortcut_preserves_the_border_and_every_displayed_cell_is_clickable() {
        let border = "\x1b[38;2;95;90;85m";
        let mut renderer = Renderer::new();
        for dashes in [1, 4, 5, 6, 7, 20] {
            let original = format!("{border}╭─ \x1b[1;38;2;225;175;95m日本語 · Меню\x1b[0m {border}{}╮\x1b[0m", "─".repeat(dashes));
            let mut line = original.clone();
            let (from, to) = with_close_button(&mut line, None).unwrap();
            let key = if dashes >= 5 { "[Esc]" } else { "×" };
            assert!(line.contains(key) && line.contains("日本語 · Меню"));
            assert_eq!(visible_width(&line), visible_width(&original));
            assert_eq!(to - from, visible_width(key) as u16);
            assert_eq!(visible_width(line.split_once(key).unwrap().0), from as usize);
            assert!(line.contains("95;90;85m╮") || line.contains("95;90;85m ╮"));
            renderer.overlay_close = Some((3, from, to));
            for col in from..to {
                assert!(renderer.overlay_close_hit(3, col));
                let mut highlighted = original.clone();
                assert_eq!(with_close_button(&mut highlighted, Some((0, col))), Some((from, to)));
                assert!(highlighted.contains("\x1b[7;1;"));
                assert_eq!(visible_width(&highlighted), visible_width(&original));
            }
            assert!(!renderer.overlay_close_hit(3, from - 1));
            assert!(!renderer.overlay_close_hit(3, to));
            assert!(!renderer.overlay_close_hit(2, from));
        }
        let view = flashagent_tui::agents_view::AgentsView::new(&Default::default(), 70);
        let mut heading = view.render(70, 24).remove(0).1;
        let width = visible_width(&heading);
        let (start, end) = with_close_button(&mut heading, None).expect("straight header");
        assert_eq!(end - start, 5);
        assert!(heading.contains("[Esc]"));
        assert_eq!(width, visible_width(&heading));

        for text in ["no card here", "╭─ a title with no space╮"] {
            let mut line = text.to_string();
            assert_eq!(with_close_button(&mut line, None), None);
            assert_eq!(line, text);
        }
    }

    #[test]
    fn a_press_outside_the_transcript_is_not_the_scrollbars() {
        let mut r = scrolled_renderer();
        assert!(!r.scrollbar_press(45, 79), "the work box and the card under the transcript are no track");
        assert!(!r.scrollbar_press(0, 10), "a press in any other column selects text, not the thumb");
        assert!(r.scrollbar_drag.is_none());
    }

    #[test]
    fn the_thumb_takes_the_last_cell_without_widening_the_line() {
        let out = with_right_cell("hello", 10, "█");
        assert_eq!(visible_width(&out), 10, "five of text, four of pad, one of thumb");
        let wide = "x".repeat(30);
        let out = with_right_cell(&wide, 10, "█");
        assert_eq!(visible_width(&out), 10, "clipped one short, and the thumb goes in its place");
        // A styled row keeps its styles: the cell carries its own colour and
        // closes it, whatever the clipped row left open.
        let styled = "\x1b[38;2;232;227;218mжёлтая строка\x1b[0m";
        let out = with_right_cell(styled, 12, "█");
        assert_eq!(visible_width(&out), 12);
        assert!(out.ends_with("\x1b[0m"), "the row closes what it opened");
    }
}

#[cfg(test)]
mod footer_tests {
    use super::*;

    // These cover `context_gauges` and `scroll_max`, not the wiring: nothing here
    // builds a `FrameState`, so breaking `footer_status` into always reporting
    // the window would leave them green. The wiring was checked by running the
    // real binary; a test for it needs a `FrameState` that can be built cheaply.

    /// A room of one row cannot hold the marker, so nothing may be scrolled back.
    /// Taking an offset here would move no line on screen and say nothing about
    /// it, leaving the view scrolled with no way back.
    #[test]
    fn the_search_cursor_follows_the_label_it_is_typed_after() {
        let ru = flashagent_tui::i18n::Lang::Russian;
        let english_label = flashagent_tui::i18n::translate(flashagent_tui::i18n::Lang::English, "find in history:");
        let russian_label = flashagent_tui::i18n::translate(ru, "find in history:");
        let english = history_cursor("bug", english_label, 80);
        let russian = history_cursor("bug", russian_label, 80);
        // " " + prompt mark + " " + label + " " + query.
        assert_eq!(u32::from(english), (1 + 1 + 1 + visible_width(english_label) + 1 + 3) as u32, "space, mark, space, label, space, query");
        assert_eq!(russian, (1 + 1 + 1 + visible_width(russian_label) + 1 + 3) as u16, "the cursor stands after the label it is typed after");
        assert_ne!(english, russian, "a translated label of another width moves the cursor with it");
    }

    #[test]
    fn a_room_too_small_for_the_marker_cannot_be_scrolled_back() {
        assert_eq!(scroll_max(500, 0), 0);
        assert_eq!(scroll_max(500, 1), 0);
    }

    /// With room for the marker, every row above it is reachable.
    #[test]
    fn a_scrolled_view_stops_one_row_short_of_the_end() {
        assert_eq!(scroll_max(10, 2), 9);
        assert_eq!(scroll_max(2, 5), 0, "a short conversation has nothing to scroll");
    }

    /// 4.7K of a guessed 128K: a percentage here would be about nothing.
    #[test]
    fn an_unreported_window_shows_a_count_and_no_percentage() {
        let mut usage = ContextUsage::new(128_000);
        usage.system_tokens = 4_700;
        let gauges = context_gauges(&usage, false, 70);
        for g in &gauges {
            let plain = flashagent_tui::strip_ansi(g);
            assert!(plain.contains("used"), "{plain:?} names it as a count");
            assert!(!plain.contains('%'), "{plain:?} keeps a guess out of it");
            assert!(!plain.contains("128"), "{plain:?} does not print the guess");
        }
    }

    /// Once the server answers, the window is a fact and the bar is honest.
    #[test]
    fn a_reported_window_shows_the_bar_and_the_percentage() {
        let mut usage = ContextUsage::new(1_000_000);
        usage.system_tokens = 100_000;
        let gauges = context_gauges(&usage, true, 97);
        let plain = flashagent_tui::strip_ansi(&gauges[0]);
        assert!(plain.contains('%'), "{plain:?}");
        assert!(plain.contains("1M") || plain.contains("1.0M"), "{plain:?}");
        assert!(!plain.contains("used"), "{plain:?}");
    }

    /// The warning still wins over the plain gauge once there is a real number.
    #[test]
    fn a_reported_window_that_is_full_says_what_to_do() {
        let mut usage = ContextUsage::new(100_000);
        usage.system_tokens = 95_000;
        let gauges = context_gauges(&usage, true, 70);
        let plain = flashagent_tui::strip_ansi(&gauges[0]);
        assert!(plain.contains("/compact"), "{plain:?}");
        assert!(plain.contains("95%"), "{plain:?}");
    }

    #[test]
    fn the_yolo_mode_is_the_one_warning_colour_in_the_status_row() {
        let yolo = format_status_left(false, false, false, None, "YOLO", true, None, "");
        assert!(yolo.contains("[YOLO]"));
        assert!(yolo.contains("245;160;80"), "YOLO does not stand out: {yolo:?}");
        let manual = format_status_left(false, false, false, None, "Manual", false, None, "");
        assert!(manual.contains("160;155;145"), "the usual mode is neutral, not a success colour: {manual:?}");
        // A goal run's own banner still wins: it says who is driving.
        let goal = format_status_left(true, true, false, None, "YOLO", true, None, "");
        assert!(goal.contains("Goal: Autonomous"));
    }

    #[test]
    fn the_status_row_never_exceeds_the_window() {
        let left = format_status_left(false, false, false, None, "Manual", false, None, "");
        let provider = format_provider("Anthropic", "claude-opus-5-5");
        for width in 1..120 {
            let (row, _) = fit_status_row(width, &left, &provider, "");
            assert!(visible_width(&row) <= width, "width {width}: {row:?}");
        }
    }

    #[test]
    fn the_provider_and_the_model_name_exactly_their_own_cells() {
        let left = format_status_left(false, false, false, None, "Accept Edits", false, None, "");
        let width = 120;
        let gauge = "free · \u{2588}\u{2588}\u{2588}\u{2588} 7% · 73k/1M";
        let (provider_cols, model_cols) = status_name_zones(width, &left, "Default", "mock-model", visible_width(gauge));
        let (row, _) = fit_status_row(width, &left, &format_provider("Default", "mock-model"), gauge);
        // Zones count cells; the plain row is sliced the same way (the · in
        // the separators is two bytes).
        let plain: Vec<char> = flashagent_tui::strip_ansi(&row).chars().collect();
        let cells = |(from, to): (usize, usize)| plain[from..to].iter().collect::<String>();
        assert_eq!(cells(provider_cols.expect("the provider names its cells on a wide row")), "Default", "{plain:?}");
        assert_eq!(cells(model_cols.expect("the model names its cells")), "mock-model", "{plain:?}");
        // Each complete name still acts as its button, even when the other
        // one no longer fits. Check the actual glyphs at each width.
        for width in 32..=120 {
            let (row, gauge_width) = fit_status_row(width, &left, &format_provider("Default", "mock-model"), gauge);
            let (p, m) = status_name_zones(width, &left, "Default", "mock-model", gauge_width);
            let plain = flashagent_tui::strip_ansi(&row);
            for (name, zone) in [("Default", p), ("mock-model", m)] {
                assert_eq!(zone.is_some(), plain.contains(name), "{width}: {plain:?}");
                if let Some((from, to)) = zone {
                    assert_eq!(plain.chars().skip(from).take(to - from).collect::<String>(), name);
                }
            }
        }
    }

    #[test]
    fn the_status_row_drops_the_model_then_the_provider() {
        let left = format_status_left(false, false, false, None, "Manual", false, None, "");
        let provider_only = format_provider("Anthropic", "");
        let provider = format_provider("Anthropic", "claude-opus-5-5");
        let (with_provider, _) = fit_status_row(visible_width(&left) + visible_width(&provider_only) + 4, &left, &provider, "");
        let with_provider = flashagent_tui::strip_ansi(&with_provider);
        assert!(with_provider.contains("Anthropic"));
        assert!(!with_provider.contains("claude-opus-5-5"));

        let (without_provider, _) = fit_status_row(visible_width(&left) + 4, &left, &provider, "");
        let without_provider = flashagent_tui::strip_ansi(&without_provider);
        assert!(without_provider.contains("[Manual]"));
        assert!(!without_provider.contains("Anthropic"));
    }

    #[test]
    fn the_gauges_columns_are_the_ones_a_click_on_the_status_end_hits() {
        let left = format_status_left(false, false, false, None, "Manual", false, None, "");
        let provider = format_provider("OpenCode Go", "deepseek-v4.1-flash");
        let width = 100;
        let (row, gauge_vis) = fit_status_row(width, &left, &provider, "1% · 9.5K/1M");
        assert!(gauge_vis > 0, "a gauge that fits is reported");
        let plain = flashagent_tui::strip_ansi(&row);
        // The reported width is the row's tail: exactly the gauge's cells.
        let tail: String = plain.chars().skip(plain.chars().count() - gauge_vis).collect();
        assert_eq!(tail, "1% · 9.5K/1M", "{plain:?}");
        // Too narrow for both: the left side gives way first (the gauge is
        // what stops a turn from fitting), but the gauge itself stays.
        let (narrow, gauge_vis) = fit_status_row(20, &left, &provider, "1% · 9.5K/1M");
        assert_eq!(gauge_vis, 12);
        assert!(flashagent_tui::strip_ansi(&narrow).ends_with("1% · 9.5K/1M"));
    }

    #[test]
    fn the_question_card_is_drawn_from_the_request_the_frame_read() {
        // The gate is answered from the turn's task, so a second look at it
        // inside the drawing code could find nothing and panicked. The card is
        // drawn from the request the frame already has.
        let req = QuestionRequest {
            question: "Which branch?".into(),
            options: Some(vec!["main".into(), "release".into()]),
            multi_select: false,
            deadline: None,
        };
        let mut tail = Vec::new();
        let answer_row = append_question_card(&mut tail, &req, None, 40, 38, "", false).0;
        let screen: String = tail.iter().map(|(_, row)| row.as_str()).collect::<Vec<_>>().join("\n");
        assert!(screen.contains("Which branch?"), "{screen}");
        assert!(screen.contains("main"), "{screen}");
        assert!(answer_row < tail.len(), "the answer row was not placed in the card");
    }

    #[test]
    fn a_press_reads_the_card_line_under_it() {
        let rows = CardRows { top: 10, first: 0, lines: vec![Some(0), Some(1), None, Some(5)] };
        assert_eq!(rows.line_at(9), None, "above the card is not the card");
        assert_eq!(rows.line_at(10), Some(0));
        assert_eq!(rows.line_at(11), Some(1));
        assert_eq!(rows.line_at(12), None, "the note row stands for rows that are not there");
        assert_eq!(rows.line_at(13), Some(5));
        assert_eq!(rows.line_at(14), None, "the footer under the card is not the card");
    }

    #[test]
    fn a_card_cut_off_the_top_still_maps_its_rows() {
        let rows = CardRows { top: 0, first: 2, lines: vec![Some(0), Some(1), Some(2), Some(3)] };
        assert_eq!(rows.line_at(0), Some(2), "the first row on screen is the third line of the card");
        assert_eq!(rows.line_at(1), Some(3));
        assert_eq!(rows.line_at(2), None);
    }

    #[test]
    fn a_press_lands_on_the_button_under_it() {
        let mut r = Renderer::new();
        r.card_hits = vec![CardHitRow { at: 3, from: 2, to: 8, hit: CardHit::Confirm(ConfirmChoice::Allow) }];
        assert!(matches!(r.card_hit(3, 2), Some(CardHit::Confirm(ConfirmChoice::Allow))));
        assert!(r.card_hit(3, 1).is_none(), "the column before the label is the box edge");
        assert!(r.card_hit(3, 8).is_none(), "the cell after the label is not the label");
        assert!(r.card_hit(2, 4).is_none(), "another row is another row");
    }
}
