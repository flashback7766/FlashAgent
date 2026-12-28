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

/// Drops whole parts instead of clipping mid-word. Parts are `(plain,
/// styled)`; the plain form is measured.
pub fn fit_parts(parts: &[(String, String)], separator: &str, width: usize) -> String {
    let sep_w = visible_width(separator);
    let mut out = String::new();
    let mut used = 0usize;
    for (plain, styled) in parts {
        let cost = visible_width(plain) + if out.is_empty() { 0 } else { sep_w };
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
    let mut used = visible_width(last_plain);
    for part in &parts[..parts.len() - 1] {
        let cost = visible_width(&part.0) + sep_w;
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
    Provider,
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
    Resume,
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

/// Keep the first screen useful even before discovery has finished. Only
/// complete rows of the mascot are shown. In split panes the controls take
/// precedence over decoration.
pub fn welcome_card(card: &WelcomeCard<'_>) -> WelcomeRender {
    use crate::i18n::tr;
    use WelcomeButton as Action;

    const ACCENT: &str = "\x1b[1;38;2;225;175;95m";
    const KEY: &str = "\x1b[38;2;138;180;248m";
    const SPRITE: usize = 16;
    const GAP: usize = 4;
    let mut out = WelcomeRender { lines: vec![], zones: vec![] };
    let room = card.height.saturating_sub(CHROME_ROWS);
    let width = card.width;
    if room == 0 || width < 2 {
        return out;
    }

    let side = card.show_mascot && width >= 60 && room >= 6;
    let stack = card.show_mascot && !side && room >= 12 && width >= SPRITE;
    let usable = width.saturating_sub(2 + if side { SPRITE + GAP } else { 0 });
    let text_width = usable.min(54);
    let raw_ver = flashagent_svc::updater::current_version();
    let ver = if raw_ver.starts_with(['v', 'b']) { raw_ver.to_string() } else { format!("v{raw_ver}") };
    let ver = fit_version(&ver, text_width.saturating_sub(15));
    let brand = format!("{ACCENT}>_ FlashAgent{RESET} {M3_MUT}{ver}{RESET}");
    let cwd = if card.cwd.starts_with('~') && !card.cwd.starts_with("~/") && card.cwd.len() > 1 {
        format!("~/{}", &card.cwd[1..])
    } else {
        card.cwd.to_string()
    };
    let cwd = truncate_middle(&terminal_safe(&cwd), text_width);
    let project = format!("{M3_PRI_B}{cwd}{RESET}");
    if room <= 2 {
        let line = if room == 1 { format!("{brand}  {project}") } else { brand };
        out.push(center_cell(&line, width), &[]);
        if room == 2 {
            out.push(center_cell(&project, width), &[]);
        }
        return out;
    }

    let thinking = card.thinking.unwrap_or("auto").split_whitespace().next().unwrap_or("auto");
    let effort = format!("{KEY}F4{RESET} {M3_TXT_B}{}{RESET}", truncate_middle(&terminal_safe(thinking), 10));
    let choose = format!("{KEY}F3{RESET}");
    let orchestrator = card.orchestrator.filter(|name| !name.trim().is_empty());
    let model = orchestrator.unwrap_or_else(|| if card.model.trim().is_empty() { tr("none yet") } else { card.model });
    let lead = if orchestrator.is_some() { format!("{KEY}/orchestrator{RESET}") } else { choose.clone() };
    let model_room = text_width.saturating_sub(visible_width(&lead) + 1);
    let mut hits = vec![];
    let mut meta = format!("{lead} ");
    let mut remaining = model_room;
    if let Some(provider) = card.provider.filter(|s| !s.is_empty() && orchestrator.is_none() && model_room >= 20) {
        let provider = truncate_middle(&terminal_safe(provider), (model_room / 3).min(18));
        remaining = remaining.saturating_sub(visible_width(&provider) + 3);
        let token = format!("{M3_LGT}{provider}{RESET}");
        meta.push_str(&format!("{token} {M3_BRD}·{RESET} "));
        hits.push((token, Action::Provider));
    }
    let name = format!("{M3_TXT_B}{}{RESET}", truncate_middle(&terminal_safe(model), remaining));
    meta.push_str(&name);
    if orchestrator.is_some() {
        hits.push((meta.clone(), Action::Orchestrator));
    } else {
        hits.push((choose, Action::ModelKey));
        hits.push((name, Action::Model));
    }
    let mut details = vec![(strip_ansi(&effort), effort.clone())];
    let mut detail_hits = vec![(effort, Action::Effort)];
    if let Some(ctx) = card.context_window.filter(|s| !s.is_empty()) {
        detail_hits.push((format!("{KEY}F1{RESET}"), Action::Context));
        let label = format!("F1 {ctx}");
        details.push((label, format!("{KEY}F1{RESET} {M3_LGT}{ctx}{RESET}")));
    }
    if card.memory_docs > 0 {
        let rules = plural(card.memory_docs, "rule file", "rule files");
        details.push((rules.clone(), format!("{M3_MUT}{rules}{RESET}")));
    }
    let detail = fit_parts(&details, &format!(" {M3_BRD}·{RESET} "), text_width);
    let mut body = vec![(brand, vec![]), (project, vec![])];
    if side || room >= 8 {
        body.push((String::new(), vec![]));
    }
    body.push((meta, hits));
    if !detail.is_empty() && body.len() < room {
        body.push((detail, detail_hits));
    }
    let sprite = (side || stack).then(|| mascot_swift_lines_reveal(card.tick, card.mood, card.reveal));
    if let Some(sprite) = sprite.as_ref().filter(|_| stack) {
        for art in sprite {
            out.push(center_cell(art, width), &[(art.clone(), Action::Mascot)]);
        }
        if out.lines.len() + body.len() < room {
            out.push(" ".into(), &[]);
        }
    }
    let column = body.iter().map(|(s, _)| visible_width(s)).max().unwrap_or(0).min(text_width);
    for i in 0..if side { 6 } else { body.len() } {
        let (line, mut hits) = body.get(i).cloned().unwrap_or_default();
        let row = if let Some(sprite) = sprite.as_ref().filter(|_| side) {
            hits.push((sprite[i].clone(), Action::Mascot));
            format!("{}{}{text}", sprite[i], " ".repeat(GAP), text = pad_cell(&line, column))
        } else {
            line
        };
        out.push(center_cell(&row, width), &hits);
    }
    if room > out.lines.len() {
        let mut actions = String::new();
        let mut hits = vec![];
        for (key, what, button) in [
            ("/resume", "sessions", Action::Resume),
            ("Tab", "settings", Action::Settings),
            ("/goal", if crate::autocomplete::flash_inference() { "Persistent" } else { "autonomy" }, Action::Goal),
            ("/orchestrator", "roles", Action::Orchestrator),
        ] {
            let token = format!("{KEY}{key}{RESET} {M3_LGT}{}{RESET}", tr(what));
            let gap = if actions.is_empty() { "" } else { "    " };
            if visible_width(&actions) + gap.len() + visible_width(&token) <= width.saturating_sub(2) {
                actions.push_str(gap);
                actions.push_str(&token);
                hits.push((token, button));
            }
        }
        if !actions.is_empty() {
            if out.lines.len() + 1 < room {
                out.push(" ".into(), &[]);
            }
            out.push(center_cell(&actions, width), &hits);
        }
    }
    out
}

impl WelcomeRender {
    /// Derive hit boxes from the final text, including centring, clipping
    /// and double-width characters. A hidden action has no hit box.
    fn push(&mut self, line: String, buttons: &[(String, WelcomeButton)]) {
        for (token, action) in buttons {
            if let Some((from, to)) = span_of(&line, token).filter(|(a, b)| a < b) {
                self.zones.push((self.lines.len(), from, to, *action));
            }
        }
        self.lines.push((LineKind::System, line));
    }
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
