use super::*;

/// A saved session is the evidence; the config exists as soon as setup finishes.
pub fn been_here_before() -> bool {
    let Some(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).ok() else {
        return false;
    };
    let sessions = std::path::PathBuf::from(home).join(".flashagent").join("sessions");
    std::fs::read_dir(sessions)
        .map(|mut d| d.any(|e| e.is_ok()))
        .unwrap_or(false)
}

/// One struct instead of eleven positional arguments.
#[derive(Debug, Clone)]
pub struct WelcomeCard<'a> {
    pub model: &'a str,
    /// The provider the model is on, by its saved name.
    pub provider: Option<&'a str>,
    /// Already shortened for display.
    pub cwd: &'a str,
    /// Loaded into the prompt.
    pub memory_docs: usize,
    pub thinking: Option<&'a str>,
    /// E.g. "64k ctx".
    pub context_window: Option<&'a str>,
    /// In cells.
    pub width: usize,
    pub height: usize,
    /// The mascot breathes and blinks by it.
    pub tick: usize,
    /// Settings -> UI.
    pub show_mascot: bool,
    /// Reflects the connection.
    pub mood: MascotMood,
    /// Optional active orchestrator label, e.g. `"Balanced · opus → deepseek"`.
    pub orchestrator: Option<&'a str>,
    /// Start-up assembly animation progress `0.0..=1.0`. `1.0` = fully settled.
    pub reveal: f32,
}

impl Default for WelcomeCard<'_> {
    fn default() -> Self {
        Self {
            model: "",
            provider: None,
            cwd: "",
            memory_docs: 0,
            thinking: None,
            context_window: None,
            width: 80,
            height: 24,
            tick: 0,
            show_mascot: true,
            mood: MascotMood::Checking,
            orchestrator: None,
            reveal: 1.0,
        }
    }
}

#[allow(dead_code)]
pub(crate) fn pad_cell(s: &str, width: usize) -> String {
    let vis = visible_width(s);
    if vis >= width {
        clip_ansi(s, width)
    } else {
        let pad = width - vis;
        format!("{s}{}", " ".repeat(pad))
    }
}

pub(crate) fn center_cell(s: &str, width: usize) -> String {
    let vis = visible_width(s);
    if vis >= width {
        clip_ansi(s, width)
    } else {
        let left = (width - vis) / 2;
        let right = width - vis - left;
        format!("{}{}{}", " ".repeat(left), s, " ".repeat(right))
    }
}

pub(crate) const M3_PRI_B: &str = "\x1b[1;38;2;232;227;218m";
#[allow(dead_code)]
pub(crate) const M3_PRI: &str = "\x1b[38;2;160;155;145m";
#[allow(dead_code)]
pub(crate) const M3_LGT: &str = "\x1b[38;2;160;155;145m";
#[allow(dead_code)]
pub(crate) const M3_LGT_B: &str = "\x1b[1;38;2;160;155;145m";
pub(crate) const M3_ICE: &str = "\x1b[38;2;160;155;145m";
pub(crate) const M3_BRD: &str = "\x1b[38;2;95;90;85m";
pub(crate) const M3_MUT: &str = "\x1b[38;2;135;130;125m";
#[allow(dead_code)]
pub(crate) const M3_TXT: &str = "\x1b[38;2;232;227;218m";
pub(crate) const M3_TXT_B: &str = "\x1b[1;38;2;232;227;218m";
pub(crate) const RESET: &str = "\x1b[0m";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MascotMood {
    /// Still waiting for the server's first answer.
    Checking,
    Happy,
    Offline,
}

/// 16×12 pixels, two per terminal row via `▀` (foreground upper, background
/// lower): a cell is twice as tall as wide, and one pixel per cell stretched
/// the old mascot into a spiky kite.
///
/// `.` transparent · `#` body · `o` highlight · `w` eye · `k` mouth
pub(crate) fn mascot_grid(blink: bool, mood: MascotMood) -> [&'static str; 12] {
    // Blinking closes the upper half of each eye. Offline keeps them shut.
    let (eyes_top, eyes_bottom) = if blink || mood == MascotMood::Offline {
        (".##############.", ".###kk####kk###.")
    } else {
        (".###ww####ww###.", ".###ww####ww###.")
    };
    // Smile when the server answered, a flat line when not, a dot while asking.
    let (mouth_top, mouth_bottom) = match mood {
        MascotMood::Happy => ("..###k####k###..", "..####kkkk####.."),
        MascotMood::Checking => ("..############..", "..#####kk#####.."),
        MascotMood::Offline => ("..############..", "..####kkkk####.."),
    };
    [
        "......oooo......",
        "....oooooooo....",
        "..############..",
        ".##############.",
        eyes_top,
        eyes_bottom,
        mouth_top,
        mouth_bottom,
        "..############..",
        "...##########...",
        "....##....##....",
        "....##....##....",
    ]
}

/// Triangle wave 0..=5 for a calm living highlight pulse across Swift's crown.
pub(crate) fn breath_level(tick_n: usize) -> u8 {
    if !crate::anim::enabled() {
        return 3;
    }
    const PHASE: usize = 48; // ~3.8 s cycle at 80 ms ticks
    let p = tick_n % PHASE;
    if p < PHASE / 2 {
        (p * 6 / (PHASE / 2)).min(5) as u8
    } else {
        (((PHASE - 1 - p) * 6) / (PHASE / 2)).min(5) as u8
    }
}

/// The card is rebuilt only when the eyes blink, the breath shifts, or the
/// sparkle phase turns — smooth motion without redrawing on every single tick.
pub fn mascot_needs_repaint(tick_n: usize) -> bool {
    if !crate::anim::enabled() {
        return false;
    }
    let blink = |t: usize| (t % 50 == 46) || (t % 50 == 47);
    let prev = tick_n.wrapping_sub(1);
    blink(tick_n) != blink(prev) || breath_level(tick_n) != breath_level(prev)
}

/// `None` when transparent. `breath` lifts the highlight; `offline` greys the body.
pub(crate) fn mascot_color(px: u8, breath: u8, offline: bool) -> Option<(u8, u8, u8)> {
    let lift = |lo: u8, hi: u8| -> u8 {
        let span = hi as i32 - lo as i32;
        (lo as i32 + span * breath as i32 / 5) as u8
    };
    let color = match px {
        b'#' => (138, 180, 248),
        b'o' => (lift(150, 194), lift(196, 231), lift(224, 255)),
        b'w' => (255, 255, 255),
        b'k' => (32, 42, 62),
        _ => return None,
    };
    if offline {
        // Halfway to grey: clearly unhealthy, still readable.
        let (r, g, b) = color;
        let grey = ((r as u16 + g as u16 + b as u16) / 3) as u8;
        let mix = |c: u8| ((c as u16 + grey as u16) / 2) as u8;
        return Some((mix(r), mix(g), mix(b)));
    }
    Some(color)
}


/// Blinks every ~4 s, breathes continuously. Every line is exactly 16 columns,
/// transparent pixels included, so centring keeps rows aligned.
pub fn mascot_swift_lines_mood(tick_n: usize, mood: MascotMood) -> [String; 6] {
    mascot_swift_lines_reveal(tick_n, mood, 1.0)
}

/// As above, with a radial pixel-dissolve assembly progress `reveal` in `0.0..=1.0`.
pub fn mascot_swift_lines_reveal(tick_n: usize, mood: MascotMood, reveal: f32) -> [String; 6] {
    // Still, eyes open, with motion off.
    let anim_on = crate::anim::enabled();
    let tick_n = if anim_on { tick_n } else { 0 };
    let reveal = if anim_on { reveal.clamp(0.0, 1.0) } else { 1.0 };
    let blink = (tick_n % 50 == 46) || (tick_n % 50 == 47);
    let grid = mascot_grid(blink, mood);
    let breath = breath_level(tick_n);
    let offline = mood == MascotMood::Offline;
    let mut out: Vec<String> = Vec::with_capacity(6);
    for (pair_idx, pair) in grid.chunks(2).enumerate() {
        let (top, bottom) = (pair[0].as_bytes(), pair[1].as_bytes());
        let mut line = String::new();
        for x in 0..16 {
            let show_px = |row: usize| -> bool {
                if reveal >= 0.999 {
                    return true;
                }
                // Deterministic pseudo-random radial threshold so pixels pop in crisply.
                let dx = (x as f32 - 7.5).abs() / 7.5;
                let dy = (row as f32 - 5.5).abs() / 5.5;
                let dist = (dx * 0.55 + dy * 0.45).clamp(0.0, 1.0);
                let jitter = ((x * 37 + row * 17) % 19) as f32 / 19.0 * 0.35;
                reveal >= dist * 0.65 + jitter
            };
            let top_c = show_px(pair_idx * 2).then(|| mascot_color(top[x], breath, offline)).flatten();
            let bot_c = show_px(pair_idx * 2 + 1).then(|| mascot_color(bottom[x], breath, offline)).flatten();
            match (top_c, bot_c) {
                (None, None) => line.push(' '),
                (Some((r, g, b)), None) => {
                    line.push_str(&format!("\x1b[38;2;{r};{g};{b}m▀\x1b[0m"));
                }
                (None, Some((r, g, b))) => {
                    line.push_str(&format!("\x1b[38;2;{r};{g};{b}m▄\x1b[0m"));
                }
                (Some((tr, tg, tb)), Some((br, bg, bb))) => {
                    line.push_str(&format!(
                        "\x1b[38;2;{tr};{tg};{tb}m\x1b[48;2;{br};{bg};{bb}m▀\x1b[0m"
                    ));
                }
            }
        }
        out.push(line);
    }
    out.try_into().expect("12 pixel rows make exactly 6 terminal rows")
}

/// Delicate flanking sparkle dust around Swift during idle/checking states.
fn decorate_mascot_row(core: &str, row: usize, tick_n: usize, mood: MascotMood, width: usize) -> String {
    if !crate::anim::enabled() || width < 32 || mood == MascotMood::Offline {
        return center_cell(core, width);
    }
    let b = crate::anim::breathe(tick_n as u64 * 80 + row as u64 * 420, 3200);
    let gold = crate::anim::Rgb(95, 90, 85).mix(crate::anim::Rgb(225, 175, 95), b);
    let sky = crate::anim::Rgb(75, 85, 105).mix(crate::anim::Rgb(138, 180, 248), b);
    let (left, right) = match row {
        1 => (
            if b > 0.58 { format!("{}✦{RESET}   ", gold.fg()) } else { format!("{}·{RESET}   ", sky.fg()) },
            if b < 0.42 { format!("   {}✦{RESET}", sky.fg()) } else { "    ".to_string() },
        ),
        2 => (
            if b < 0.35 { format!("{}·{RESET}     ", sky.fg()) } else { "      ".to_string() },
            if b > 0.62 { format!("     {}·{RESET}", gold.fg()) } else { "      ".to_string() },
        ),
        4 => (
            if b > 0.48 { format!("{}·{RESET}    ", gold.fg()) } else { "     ".to_string() },
            if b > 0.55 { format!("    {}✦{RESET}", sky.fg()) } else { format!("    {}·{RESET}", gold.fg()) },
        ),
        _ => (String::new(), String::new()),
    };
    center_cell(&format!("{left}{core}{right}"), width)
}

/// Drops whole parts instead of clipping mid-word. Parts are `(plain,
/// styled)`; the plain form is measured.
pub fn fit_parts(parts: &[(String, String)], separator: &str, width: usize) -> String {
    let sep_w = visible_width(separator);
    let mut out = String::new();
    let mut used = 0usize;
    for (plain, styled) in parts {
        let cost = plain.chars().count() + if out.is_empty() { 0 } else { sep_w };
        // Stops at the first that does not fit: parts are in priority order, and
        // "64k" without its model says nothing.
        if used + cost > width {
            break;
        }
        if !out.is_empty() {
            out.push_str(separator);
        }
        out.push_str(styled);
        used += cost;
    }
    out
}

/// Drops from the middle: the last hint is how to leave, and a narrow card
/// that does not say how to close it is a trap.
pub fn fit_hints(parts: &[(String, String)], separator: &str, width: usize) -> String {
    let Some((last_plain, last_styled)) = parts.last() else { return String::new() };
    let sep_w = visible_width(separator);
    let joined = fit_parts(parts, separator, width);
    if visible_width(&joined) >= plain_width(parts, sep_w) {
        return joined;
    }
    // Keep the way out, then as many of the others from the front as fit.
    let mut kept: Vec<&(String, String)> = Vec::new();
    let mut used = last_plain.chars().count();
    for part in &parts[..parts.len() - 1] {
        let cost = part.0.chars().count() + sep_w;
        if used + cost > width {
            break;
        }
        used += cost;
        kept.push(part);
    }
    let mut out = String::new();
    for part in kept {
        out.push_str(&part.1);
        out.push_str(separator);
    }
    out.push_str(last_styled);
    out
}

/// Key hints, in one style everywhere: the key brighter than what it does,
/// `·` between hints, e.g. `[("Enter", "send"), ("Esc", "cancel")]`. An empty
/// action shows the key alone. Fitted to `width` as `fit_hints` does.
pub fn key_hints(pairs: &[(&str, &str)], width: usize) -> String {
    const KEY: &str = "\x1b[38;2;232;227;218m";
    const WHAT: &str = "\x1b[38;2;135;130;125m";
    const OFF: &str = "\x1b[0m";
    // The key is a shape the hand remembers and stays as it is; the meaning
    // follows the language of the interface.
    let parts: Vec<(String, String)> = pairs
        .iter()
        .map(|(key, what)| {
            let what = crate::i18n::tr(what);
            if what.is_empty() {
                (key.to_string(), format!("{KEY}{key}{OFF}"))
            } else {
                (format!("{key} {what}"), format!("{KEY}{key}{OFF} {WHAT}{what}{OFF}"))
            }
        })
        .collect();
    fit_hints(&parts, &format!(" {WHAT}\u{b7}{OFF} "), width)
}

fn plain_width(parts: &[(String, String)], sep_w: usize) -> usize {
    let text: usize = parts.iter().map(|(plain, _)| plain.chars().count()).sum();
    text + sep_w * parts.len().saturating_sub(1)
}

#[cfg(test)]
mod zone_tests {
    use super::*;

    #[test]
    fn zones_cover_what_the_line_shows_and_nothing_else() {
        let pairs = [("m", "message"), ("x", "stop"), ("Esc", "close")];
        let zones = key_hint_zones(&pairs, 100);
        let text: Vec<char> = pairs
            .iter()
            .map(|(k, w)| format!("{k} {}", crate::i18n::tr(w)))
            .collect::<Vec<_>>()
            .join(" · ")
            .chars()
            .collect();
        for (at, zone) in zones.iter().enumerate() {
            let (from, to) = zone.expect("a wide line keeps every pair");
            let plain = format!("{} {}", pairs[at].0, crate::i18n::tr(pairs[at].1));
            assert_eq!(text[from..to].iter().collect::<String>(), plain, "zone {at} matches the drawn cells");
        }
        // The whole line fits, so every pair is a button.
        assert!(zones.iter().all(|z| z.is_some()));
        assert_eq!(zones.last().unwrap().unwrap().1, text.len());
    }

    #[test]
    fn a_dropped_pair_is_no_button() {
        // Far too narrow for everything: fit_hints keeps the way out and a
        // prefix of the rest, so the middle pairs vanish.
        let pairs = [("m", "message"), ("x", "stop"), ("c", "copy"), ("Esc", "close")];
        let zones = key_hint_zones(&pairs, 12);
        assert!(zones.last().unwrap().is_some(), "the way out is always kept");
        assert!(zones.iter().rev().skip(1).any(|z| z.is_none()), "some middle pair was dropped: {zones:?}");
        for (at, zone) in zones.iter().enumerate() {
            if let Some((from, to)) = zone {
                let plain = format!("{} {}", pairs[at].0, crate::i18n::tr(pairs[at].1));
                assert_eq!(*to - *from, plain.chars().count(), "a kept zone keeps its size");
            }
        }
    }
}

/// Where each pair's text lands on the line `key_hints(pairs, width)` draws:
/// one zone per pair, aligned with `pairs`, `None` where the fitting dropped
/// it. A click on a hint line finds its button here, measured the way
/// `fit_hints` laid the line out — keep the two in step.
pub fn key_hint_zones(pairs: &[(&str, &str)], width: usize) -> Vec<Option<(usize, usize)>> {
    const SEP_W: usize = 3; // " · "
    let plain: Vec<usize> = pairs
        .iter()
        .map(|(key, what_key)| {
            let what = crate::i18n::tr(what_key);
            let key_w = key.chars().count();
            if what.is_empty() {
                key_w
            } else {
                key_w + 1 + what.chars().count()
            }
        })
        .collect();
    let total = plain.iter().sum::<usize>() + SEP_W * plain.len().saturating_sub(1);
    let kept: Vec<usize> = if total <= width {
        (0..pairs.len()).collect()
    } else {
        // The way out stays, then a prefix of the rest, as fit_hints keeps.
        let mut kept = Vec::new();
        let mut used = plain[pairs.len() - 1];
        for (i, w) in plain.iter().enumerate().take(pairs.len() - 1) {
            if used + w + SEP_W > width {
                break;
            }
            used += w + SEP_W;
            kept.push(i);
        }
        kept.push(pairs.len() - 1);
        kept
    };
    let mut zones = vec![None; pairs.len()];
    let mut at = 0usize;
    for (n, i) in kept.iter().enumerate() {
        if n > 0 {
            at += SEP_W;
        }
        zones[*i] = Some((at, at + plain[*i]));
        at += plain[*i];
    }
    zones
}

/// Composer (3), hint line, tip and status line. The card gets the rest.
const CHROME_ROWS: usize = 7;

/// Shapes are tried richest first; a short window gets a smaller card rather
/// than one whose top scrolled away.
#[derive(Debug, Clone, Copy)]
struct Shape {
    /// Needs width as well as height.
    two_column: bool,
    /// All six, the head, or none.
    mascot_rows: usize,
    /// Or a single line of hints.
    quick_commands: bool,
}

impl Shape {
    const ALL: [Shape; 5] = [
        Shape { two_column: true, mascot_rows: 6, quick_commands: true },
        Shape { two_column: false, mascot_rows: 6, quick_commands: true },
        Shape { two_column: false, mascot_rows: 3, quick_commands: true },
        Shape { two_column: false, mascot_rows: 0, quick_commands: true },
        Shape { two_column: false, mascot_rows: 0, quick_commands: false },
    ];
}

/// A stable tag carries build metadata (v1.0.0+b610), and the release builds
/// compile the test suite with the same version in the environment: the
/// header must fit its column whatever the tag says. The metadata goes
/// first; whatever is still too long is cut the way a long path would be.
pub(crate) fn fit_version(ver: &str, budget: usize) -> String {
    let base = ver.split('+').next().unwrap_or(ver);
    if base.chars().count() <= budget {
        base.to_string()
    } else {
        truncate_middle(base, budget.max(3))
    }
}

/// What a click on the welcome card's own buttons does: the mascot, the model
/// and effort values, and the keys listed under Quick Commands. Ctrl+D quit is
/// deliberately absent: quitting is not a thing a stray click should do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WelcomeButton {
    Mascot,
    Model,
    Effort,
    Orchestrator,
    Goal,
    Palette,
    Context,
    Verbose,
    ModelKey,
    Settings,
    PasteImage,
    Regen,
    Help,
}

/// The card's lines and where its buttons sit: (card row, from column, to
/// column, what a click there does), columns counting visible cells of the row
/// as painted.
pub struct WelcomeRender {
    pub lines: Vec<RenderLine>,
    pub zones: Vec<(usize, usize, usize, WelcomeButton)>,
}

/// Where a styled token sits in a row, in visible columns.
fn span_of(line: &str, needle: &str) -> Option<(usize, usize)> {
    let at = line.find(needle)?;
    let from = visible_width(&line[..at]);
    Some((from, from + visible_width(needle)))
}

pub fn welcome_card(card: &WelcomeCard<'_>) -> WelcomeRender {
    let budget = card.height.saturating_sub(CHROME_ROWS);
    for shape in Shape::ALL {
        if shape.two_column && card.width < 56 {
            continue;
        }
        let rendered = build_card(card, shape);
        if rendered.lines.len() <= budget {
            let mut rendered = rendered;
            if rendered.lines.len() < budget {
                rendered.lines.push((LineKind::System, String::new()));
            }
            return rendered;
        }
    }
    // Nothing fits: one line saying what this is and where it runs.
    let single = format!(
        "{M3_PRI_B}>_ FlashAgent{RESET} {M3_MUT}{}{RESET}",
        truncate_middle(card.cwd, card.width.saturating_sub(16).max(8))
    );
    if budget == 0 {
        WelcomeRender { lines: Vec::new(), zones: Vec::new() }
    } else {
        WelcomeRender { lines: vec![(LineKind::System, single)], zones: Vec::new() }
    }
}

/// The keys each Quick Commands row offers, in the order they are laid out.
/// Each is styled the same way wherever it is drawn, so its position in the
/// finished row is found by looking for the styled token.
#[allow(dead_code)]
fn quick_buttons(row: usize) -> &'static [(&'static str, WelcomeButton)] {
    match row {
        0 => &[("/goal <task>", WelcomeButton::Goal)],
        1 => &[("Ctrl+K", WelcomeButton::Palette)],
        2 => &[("F1", WelcomeButton::Context), ("F2", WelcomeButton::Verbose), ("F3", WelcomeButton::ModelKey)],
        3 => &[("F4", WelcomeButton::Effort), ("Tab", WelcomeButton::Settings), ("Ctrl+V", WelcomeButton::PasteImage)],
        _ => &[("Ctrl+R", WelcomeButton::Regen), ("/help", WelcomeButton::Help)],
    }
}

/// A key's styled form as the card paints it.
fn styled_key(key: &str) -> String {
    if key.starts_with('/') {
        format!("{M3_PRI_B}{key}{RESET}")
    } else {
        format!("{M3_ICE}{key}{RESET}")
    }
}

fn build_card(card: &WelcomeCard<'_>, shape: Shape) -> WelcomeRender {
    let mut zones: Vec<(usize, usize, usize, WelcomeButton)> = Vec::new();
    let &WelcomeCard {
        model,
        provider,
        cwd,
        memory_docs,
        thinking,
        context_window,
        width,
        height,
        tick: tick_n,
        show_mascot,
        mood,
        orchestrator,
        reveal,
    } = card;
    let mut lines: Vec<RenderLine> = Vec::new();

    let card_w = width.max(width.min(20));
    let th_str = thinking.unwrap_or("auto");
    let th_short = th_str.split_once(' ').map(|(first, _)| first).unwrap_or(th_str);
    let model = if model.trim().is_empty() { crate::i18n::tr("none yet (F3)") } else { model };
    let ctx_short = context_window.unwrap_or("");
    let mascot = if show_mascot {
        mascot_swift_lines_reveal(tick_n, mood, reveal)
    } else {
        [
            "".to_string(),
            "".to_string(),
            format!("{M3_PRI_B}FlashAgent{RESET}"),
            "".to_string(),
            "".to_string(),
            "".to_string(),
        ]
    };

    let cwd_clean = if cwd.starts_with('~') && !cwd.starts_with("~/") && cwd.len() > 1 {
        format!("~/{}", &cwd[1..])
    } else {
        cwd.to_string()
    };

    let cur_ver = flashagent_svc::updater::current_version();
    let ver_disp = if cur_ver.starts_with('v') || cur_ver.starts_with('b') {
        cur_ver.to_string()
    } else {
        format!("v{cur_ver}")
    };
    let ver_shown = fit_version(&ver_disp, card_w.saturating_sub(18).max(4));

    // OpenCode-inspired airy start screen: no heavy outer box, generous breathing
    // room, animated mascot hero, crisp wordmark shimmer, 1-line clickable meta & hints.
    let generous_top = shape.two_column && height >= 26;
    if generous_top {
        lines.push((LineKind::System, String::new()));
    }

    // Compact cwd label gently above the mascot.
    let cwd_line = format!("{M3_MUT}{}{RESET}", truncate_middle(&cwd_clean, card_w.saturating_sub(4).max(8)));
    lines.push((LineKind::System, center_cell(&cwd_line, card_w)));

    // Animated pixel mascot hero (clickable → Settings).
    if show_mascot && shape.mascot_rows > 0 {
        let m_rows = shape.mascot_rows.min(6);
        for (idx, row_art) in mascot.iter().take(m_rows).enumerate() {
            let row = lines.len();
            let line = decorate_mascot_row(row_art, idx, tick_n, mood, card_w);
            lines.push((LineKind::System, line));
            // Click zone sits squarely over the centered mascot sprite (16..24 cols wide).
            let sprite_w = 18.min(card_w);
            let start_col = card_w.saturating_sub(sprite_w) / 2;
            zones.push((row, start_col, (start_col + sprite_w).min(card_w), WelcomeButton::Mascot));
        }
    }

    if shape.two_column {
        lines.push((LineKind::System, String::new()));
    }

    // Wordmark line with smooth golden shimmer on startup / checking.
    let brand = concat!(">_ ", "FlashAgent");
    let title_styled = if crate::anim::enabled() && (reveal < 0.999 || mood == MascotMood::Checking) {
        let base = crate::anim::Rgb(232, 227, 218);
        let glow = crate::anim::Rgb(225, 175, 95);
        let t_ms = if reveal < 0.999 { (reveal * 1400.0) as u64 } else { (tick_n as u64) * 80 };
        format!(
            "{} {M3_MUT}{ver_shown}{RESET}",
            crate::anim::shimmer(brand, t_ms, 1800, base, glow)
        )
    } else {
        format!("{M3_PRI_B}{brand}{RESET} {M3_MUT}{ver_shown}{RESET}")
    };
    lines.push((LineKind::System, center_cell(&title_styled, card_w)));

    // Subtle subtitle (kept for identity & continuity above the conversation).
    let tagline = format!("{M3_MUT}{}{RESET}", crate::i18n::tr("the coding agent for local models"));
    lines.push((LineKind::System, center_cell(&tagline, card_w)));

    // Clean 1-line clickable status strip (model · provider · ctx · effort · rules).
    let show_meta = reveal >= 0.45 || !crate::anim::enabled();
    if show_meta {
        let dot = format!(" {M3_BRD}·{RESET} ");
        let model_shown = truncate_middle(model, (card_w / 2).max(16).min(38));
        let model_token = format!("{M3_TXT_B}{model_shown}{RESET}");
        let mut meta_parts: Vec<(String, String)> = Vec::new();
        if let Some(orch) = orchestrator.filter(|s| !s.trim().is_empty()) {
            let orch_clean = truncate_middle(orch.trim(), (card_w / 2).max(18).min(40));
            meta_parts.push((orch_clean.clone(), format!("\x1b[1;38;2;225;175;95m{orch_clean}{RESET}")));
        } else {
            meta_parts.push((model_shown.clone(), model_token.clone()));
            if let Some(prov) = provider.filter(|p| !p.trim().is_empty()) {
                let p_clean = truncate_middle(prov.trim(), 20);
                meta_parts.push((p_clean.clone(), format!("{M3_MUT}{p_clean}{RESET}")));
            }
        }
        if !ctx_short.is_empty() {
            meta_parts.push((ctx_short.to_string(), format!("{M3_ICE}{ctx_short}{RESET}")));
        }
        let effort_plain = format!("{th_short} (F4)");
        let effort_token = format!("{M3_LGT}{th_short}{RESET} {M3_MUT}(F4){RESET}");
        meta_parts.push((effort_plain, effort_token.clone()));
        if memory_docs > 0 && shape.two_column {
            let mem_plain = if memory_docs == 1 {
                format!("1 {}", crate::i18n::tr("rule file"))
            } else {
                format!("{memory_docs} {}", crate::i18n::tr("rule files"))
            };
            meta_parts.push((mem_plain.clone(), format!("{M3_MUT}{mem_plain}{RESET}")));
        }
        let meta_joined = fit_parts(&meta_parts, &dot, card_w.saturating_sub(2).max(8));
        let meta_line = center_cell(&meta_joined, card_w);
        let meta_row = lines.len();
        lines.push((LineKind::System, meta_line.clone()));

        if let Some(orch) = orchestrator.filter(|s| !s.trim().is_empty()) {
            let orch_clean = truncate_middle(orch.trim(), (card_w / 2).max(18).min(40));
            let orch_token = format!("\x1b[1;38;2;225;175;95m{orch_clean}{RESET}");
            if let Some((from, to)) = span_of(&meta_line, &orch_token) {
                zones.push((meta_row, from, to, WelcomeButton::Orchestrator));
            }
        } else if let Some((from, to)) = span_of(&meta_line, &model_token) {
            zones.push((meta_row, from, to, WelcomeButton::Model));
        }
        if let Some((from, to)) = span_of(&meta_line, &effort_token) {
            zones.push((meta_row, from, to, WelcomeButton::Effort));
        }
    } else {
        lines.push((LineKind::System, " ".to_string()));
    }

    // Minimal airy 1-line Quick Actions strip (instead of a heavy 5-row F-key table).
    if shape.quick_commands {
        let sep = format!("  {M3_BRD}·{RESET}  ");
        let show_hints = reveal >= 0.72 || !crate::anim::enabled();
        if show_hints {
            let goal_tok = styled_key("/goal");
            let orch_tok = styled_key("/orchestrator");
            let cmd_tok = styled_key("Ctrl+K");
            let tab_tok = styled_key("Tab");
            let help_tok = styled_key("/help");
            let hint_parts = vec![
                ("/goal".to_string(), format!("{goal_tok} {M3_MUT}{}{RESET}", crate::i18n::tr("autonomy"))),
                ("/orchestrator".to_string(), format!("{orch_tok} {M3_MUT}{}{RESET}", crate::i18n::tr("roles"))),
                ("Ctrl+K".to_string(), format!("{cmd_tok} {M3_MUT}{}{RESET}", crate::i18n::tr("commands"))),
                ("Tab".to_string(), format!("{tab_tok} {M3_MUT}{}{RESET}", crate::i18n::tr("settings"))),
                ("/help".to_string(), help_tok.clone()),
            ];
            let hint_plain_pairs: Vec<(String, String)> = hint_parts
                .iter()
                .map(|(_, styled)| (strip_ansi(styled), styled.clone()))
                .collect();
            let hints_line = center_cell(&fit_parts(&hint_plain_pairs, &sep, card_w.saturating_sub(2).max(8)), card_w);
            let hints_row = lines.len();
            lines.push((LineKind::System, " ".to_string()));
            lines.push((LineKind::System, hints_line.clone()));
            for (token, btn) in [
                (&goal_tok, WelcomeButton::Goal),
                (&orch_tok, WelcomeButton::Orchestrator),
                (&cmd_tok, WelcomeButton::Palette),
                (&tab_tok, WelcomeButton::Settings),
                (&help_tok, WelcomeButton::Help),
            ] {
                if let Some((from, to)) = span_of(&hints_line, token) {
                    zones.push((hints_row + 1, from, to, btn));
                }
            }
        } else {
            lines.push((LineKind::System, " ".to_string()));
            lines.push((LineKind::System, " ".to_string()));
        }
    }

    WelcomeRender { lines, zones }
}

pub fn render_session_saved_card(session_id: &str, width: usize) -> Vec<String> {
    let box_w = width.saturating_sub(6).min(90);
    let inner_text_w = box_w.saturating_sub(2);
    let border_color = "\x1b[38;2;225;175;95m";
    let reset = "\x1b[0m";
    let resume_cmd = format!("flashagent --resume {session_id}");
    // A command cut to fit a box no longer works: too narrow, it goes unboxed.
    if inner_text_w < resume_cmd.chars().count() + 8 {
        return vec![
            format!("  \x1b[1;38;2;225;175;95mSession saved.\x1b[0m \x1b[38;2;160;155;145mTo resume:{reset}"),
            format!("  \x1b[1;38;2;232;227;218m{resume_cmd}{reset}"),
        ];
    }

    let title_styled = format!(" \x1b[1;38;2;225;175;95m{}\x1b[0m ", crate::i18n::tr("Session saved"));
    let title_vis = visible_width(&title_styled);
    let dashes = box_w.saturating_sub(title_vis + 1);
    let top = format!("  {border_color}╭─{title_styled}{border_color}{}╮{reset}", "─".repeat(dashes));

    let msg = if inner_text_w >= 86 {
        crate::i18n::tr_fill("To resume: \x1b[1;38;2;232;227;218mflashagent --continue\x1b[0m here, or \x1b[1;38;2;232;227;218m{resume_cmd}\x1b[0m", &[("resume_cmd", &resume_cmd)]).to_string()
    } else if inner_text_w >= resume_cmd.chars().count() + 21 {
        crate::i18n::tr_fill("To resume next time: \x1b[1;38;2;232;227;218m{resume_cmd}\x1b[0m", &[("resume_cmd", &resume_cmd)]).to_string()
    } else {
        crate::i18n::tr_fill("Resume: \x1b[1;38;2;232;227;218m{resume_cmd}\x1b[0m", &[("resume_cmd", &resume_cmd)]).to_string()
    };
    let msg_clipped = if visible_width(&msg) > inner_text_w {
        clip_ansi(&msg, inner_text_w)
    } else {
        msg
    };
    let msg_vis = visible_width(&msg_clipped);
    let pad = " ".repeat(inner_text_w.saturating_sub(msg_vis));
    let body = format!("  {border_color}│{reset} {msg_clipped}{reset}{pad} {border_color}│{reset}");

    let bottom = format!("  {border_color}╰{}╯{reset}", "─".repeat(box_w));

    vec![top, body, bottom]
}

#[cfg(test)]
mod hint_tests {
    use super::*;

    fn parts(names: &[&str]) -> Vec<(String, String)> {
        names.iter().map(|n| (n.to_string(), format!("\x1b[2m{n}\x1b[0m"))).collect()
    }

    #[test]
    fn the_way_out_is_the_last_hint_to_be_dropped() {
        let hints = parts(&["↑/↓ — select", "s — summary", "d — forget", "esc — close"]);
        let wide = strip_ansi(&fit_hints(&hints, " · ", 80));
        assert_eq!(wide, "↑/↓ — select · s — summary · d — forget · esc — close");

        // Too narrow: the middle goes, the way out stays.
        let narrow = strip_ansi(&fit_hints(&hints, " · ", 30));
        assert!(narrow.ends_with("esc — close"), "{narrow:?}");
        assert!(narrow.chars().count() <= 30, "{narrow:?}");
        assert!(narrow.starts_with("↑/↓ — select"), "the first hint should survive too: {narrow:?}");

        let tiny = strip_ansi(&fit_hints(&hints, " · ", 12));
        assert_eq!(tiny, "esc — close");
    }
}

#[cfg(test)]
mod version_tests {
    use super::*;

    #[test]
    fn a_long_stable_tag_does_not_push_the_header_past_its_column() {
        // The release workflow runs the test suite with
        // FLASHAGENT_VERSION=v1.0.0+b610 in the environment: 4 columns
        // longer than the b610 the beta showed, which burst the frame at
        // 56 cols. The metadata goes, the rest fits.
        assert_eq!(fit_version("v1.0.0+b610", 6), "v1.0.0");
        assert_eq!(fit_version("b610", 16), "b610");
        assert_eq!(fit_version("v1.0.0", 16), "v1.0.0");
        // The metadata goes whatever the budget: the header shows the bare
        // version, the full tag lives in --version.
        assert_eq!(fit_version("v1.0.0+b610", 16), "v1.0.0");
        let cut = fit_version("v123.456.789+build.999", 6);
        assert_eq!(cut.chars().count(), 6, "{cut}");
    }
}
