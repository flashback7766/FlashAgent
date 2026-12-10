#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ContextUsage {
    pub system_tokens: usize,
    pub memory_tokens: usize,
    pub tools_tokens: usize,
    pub user_tokens: usize,
    pub assistant_tokens: usize,
    pub reasoning_tokens: usize,
    pub tool_output_tokens: usize,
    pub image_tokens: usize,
    /// Local size of the request whose server count was reported.
    pub server_baseline: Option<usize>,
    pub total_capacity: usize,
    /// What the server last said it read for a whole request. It is bigger
    /// than the sum of the components whenever something stands in front of
    /// the conversation that the app cannot see: a proxy's own system prompt,
    /// tools and memory, the chat template around them. It describes the
    /// request it was reported for, so it is cleared when compaction succeeds
    /// or another session takes the screen, and the local count adds whatever
    /// arrived after it.
    pub server_seen: Option<usize>,
}

impl ContextUsage {
    pub fn new(total_capacity: usize) -> Self {
        Self {
            total_capacity,
            ..Default::default()
        }
    }

    pub fn local_used(&self) -> usize {
        [self.system_tokens, self.memory_tokens, self.tools_tokens, self.user_tokens,
            self.assistant_tokens, self.reasoning_tokens, self.tool_output_tokens, self.image_tokens]
            .into_iter().fold(0usize, usize::saturating_add)
    }

    /// What the window holds. A count the server reported for the request
    /// outranks the app's own sum: the server read that prompt, and a local
    /// tokenizer that overstates by a third put 508k on the bar for a request
    /// the server had priced at 298k. What arrived after the report is added
    /// on top, so the bar still grows between requests.
    pub fn total_used(&self) -> usize {
        let local = self.local_used();
        match self.server_seen {
            Some(seen) => seen.saturating_add(local.saturating_sub(self.server_baseline.unwrap_or(local))),
            None => local,
        }
    }

    pub fn invalidate_server(&mut self) {
        self.server_seen = None;
        self.server_baseline = None;
    }

    pub fn remaining(&self) -> usize {
        self.total_capacity.saturating_sub(self.total_used())
    }

    pub fn percentage(&self) -> f32 {
        if self.total_capacity == 0 {
            0.0
        } else {
            (self.total_used() as f32 / self.total_capacity as f32) * 100.0
        }
    }

    /// The same rule the window uses, so the bar never shows `131.1K` beside
    /// a capacity named `128K`. Powers of two are named exactly; anything else
    /// keeps the one decimal the numbers want.
    fn format_used_tokens(tokens: usize) -> String {
        flashagent_llm::thinking::token_count_label(tokens)
    }

    /// E.g. 128K or 200K.
    fn format_capacity_tokens(tokens: usize) -> String {
        flashagent_llm::thinking::token_count_label(tokens)
    }

    /// E.g. 128K or 1.2M.
    pub fn format_tokens(tokens: usize) -> String {
        Self::format_capacity_tokens(tokens)
    }

    /// `▌───────── 6% · 4.1k/64k`
    pub fn format_compact_gauge(&self, bar_width: usize) -> String {
        if self.total_capacity == 0 {
            return format!("{} tokens · context unknown", Self::format_used_tokens(self.total_used()));
        }
        let pct = self.percentage().clamp(0.0, 100.0);
        let bar_width = bar_width.max(4);

        let fill_color = if pct >= 90.0 {
            "\x1b[1;38;2;230;110;95m" // error
        } else if pct >= 75.0 {
            "\x1b[1;38;2;245;160;80m" // warning
        } else {
            "\x1b[1;38;2;225;175;95m" // the one accent
        };

        let rail_color = "\x1b[38;2;95;90;85m"; // hairline
        let reset = "\x1b[0m";

        let total_eighths = ((pct / 100.0) * (bar_width as f32) * 8.0).round() as usize;
        let full_blocks = (total_eighths / 8).min(bar_width);
        let rem_eighths = total_eighths % 8;
        // Only the half block: the eighths are missing from Consolas.
        let sub_block = if full_blocks < bar_width && rem_eighths >= 4 {
            "▌"
        } else {
            ""
        };

        let filled_slots = full_blocks + if !sub_block.is_empty() { 1 } else { 0 };
        let empty_slots = bar_width.saturating_sub(filled_slots);

        let full_str = "█".repeat(full_blocks);
        let empty_str = "─".repeat(empty_slots);

        let used_str = Self::format_used_tokens(self.total_used());
        let cap_str = Self::format_capacity_tokens(self.total_capacity);

        format!(
            "{fill_color}{full_str}{sub_block}{reset}{rail_color}{empty_str}{reset} \x1b[1;38;2;232;227;218m{pct:.0}%\x1b[0m \x1b[38;2;135;130;125m·\x1b[0m \x1b[38;2;160;155;145m{used_str}\x1b[38;2;135;130;125m/\x1b[38;2;160;155;145m{cap_str}\x1b[0m"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_context_usage_calculations() {
        let mut usage = ContextUsage::new(128_000);
        usage.system_tokens = 1_000;
        usage.memory_tokens = 2_000;
        usage.user_tokens = 5_000;
        usage.assistant_tokens = 12_000;
        usage.reasoning_tokens = 10_000;

        assert_eq!(usage.total_used(), 30_000);
        assert_eq!(usage.remaining(), 98_000);
        let pct = usage.percentage();
        assert!((pct - 23.4375).abs() < 0.1);

        let gauge = usage.format_compact_gauge(10);
        assert!(gauge.contains("23%"));
        assert!(gauge.contains("30k"));
        assert!(gauge.contains("128k"));
    }

    #[test]
    fn the_server_count_is_the_size_of_the_bar() {
        // A bare "yo" behind a proxy that prepends its own system, tools and
        // memory: the app counts 2.7k of what it can see, the server read 9755
        // tokens of the prompt it was given. The bar is about the window, so
        // the server's figure wins. It wins when it is smaller too: the local
        // sum is an estimate, and the server is the one that read the prompt.
        let mut usage = ContextUsage::new(65_536);
        usage.system_tokens = 1_500;
        usage.tools_tokens = 1_200;
        usage.user_tokens = 5;
        assert_eq!(usage.total_used(), 2_705, "no report: the local count rules");
        usage.server_seen = Some(9_755);
        assert_eq!(usage.total_used(), 9_755);
        usage.server_seen = Some(1_000);
        assert_eq!(usage.total_used(), 1_000, "the measured prompt, not the app's guess");
        usage.server_seen = None;
        assert_eq!(usage.total_used(), 2_705);
    }

    #[test]
    fn a_local_count_that_overstates_does_not_lift_the_bar() {
        // Seen on a real session: the bar said 508k while the server had read
        // 298k for that very request, and the inflated local sum held it up.
        let mut usage = ContextUsage::new(1_000_000);
        usage.system_tokens = 100_000;
        usage.user_tokens = 370_000;
        usage.assistant_tokens = 38_000;
        assert_eq!(usage.local_used(), 508_000);
        usage.server_seen = Some(298_000);
        usage.server_baseline = Some(508_000);
        assert_eq!(usage.total_used(), 298_000, "the measured prompt wins over the inflated sum");
        usage.user_tokens += 12_000;
        assert_eq!(usage.total_used(), 310_000, "and what arrived since is added to it");
    }

    #[test]
    fn retained_growth_is_added_to_the_measured_request() {
        let mut usage = ContextUsage::new(16_000);
        usage.system_tokens = 1_000;
        usage.server_seen = Some(10_000);
        usage.server_baseline = Some(1_000);
        usage.assistant_tokens = 2_000;
        assert_eq!(usage.total_used(), 12_000);
        usage.invalidate_server();
        assert_eq!(usage.total_used(), 3_000);
    }

    #[test]
    fn test_format_tokens_binary_and_decimal() {
        assert_eq!(ContextUsage::format_capacity_tokens(131_072), "131k");
        assert_eq!(ContextUsage::format_capacity_tokens(65_536), "66k");
        assert_eq!(ContextUsage::format_capacity_tokens(32_768), "33k");
        assert_eq!(ContextUsage::format_capacity_tokens(128_000), "128k");
        assert_eq!(ContextUsage::format_capacity_tokens(200_000), "200k");
        assert_eq!(ContextUsage::format_capacity_tokens(3_250), "3.2k");
        assert_eq!(ContextUsage::format_capacity_tokens(500), "500");

        assert_eq!(ContextUsage::format_used_tokens(5_230), "5.2k");
        assert_eq!(ContextUsage::format_used_tokens(5_000), "5k");
        assert_eq!(ContextUsage::format_used_tokens(8_400), "8.4k");
        assert_eq!(ContextUsage::format_used_tokens(500), "500");
        assert_eq!(ContextUsage::format_used_tokens(131_072), "131k");
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompactionInput {
    pub used: usize,
    pub capacity: usize,
    /// System prompt, memory index and tool schemas: summarising never shrinks them.
    pub fixed: usize,
    /// The next turn is assumed to need about as much.
    pub last_turn_growth: usize,
    /// Percentage of the window.
    pub threshold_pct: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompactionVerdict {
    No,
    NextTurnWouldNotFit,
    PastThreshold,
}

impl CompactionVerdict {
    pub fn should(self) -> bool {
        self != CompactionVerdict::No
    }
}

/// A flat percentage alone fires when the bulk is the system prompt and tool
/// schemas, which summarising cannot shrink, and waits even when the next turn
/// will clearly overflow.
pub fn should_compact(input: CompactionInput) -> CompactionVerdict {
    let CompactionInput { used, capacity, fixed, last_turn_growth, threshold_pct } = input;
    if capacity == 0 {
        return CompactionVerdict::No;
    }

    // What summarising could reclaim. Below this there is nothing to win.
    let compactable = used.saturating_sub(fixed);
    const MIN_WORTH_COMPACTING: usize = 2_000;
    if compactable < MIN_WORTH_COMPACTING {
        return CompactionVerdict::No;
    }

    // The next turn is assumed to be the size of the last, with a floor.
    let expected = last_turn_growth.max(1_500);
    let headroom = capacity.saturating_sub(used);
    if headroom < expected {
        return CompactionVerdict::NextTurnWouldNotFit;
    }

    let pct = (used as f32 / capacity as f32) * 100.0;
    if pct >= threshold_pct as f32 {
        return CompactionVerdict::PastThreshold;
    }
    CompactionVerdict::No
}

#[cfg(test)]
mod compaction_tests {
    use super::*;

    fn input() -> CompactionInput {
        CompactionInput {
            used: 10_000,
            capacity: 100_000,
            fixed: 6_000,
            last_turn_growth: 2_000,
            threshold_pct: 90,
        }
    }

    #[test]
    fn an_early_conversation_is_left_alone() {
        assert_eq!(should_compact(input()), CompactionVerdict::No);
    }

    #[test]
    fn the_threshold_still_applies() {
        let late = CompactionInput { used: 92_000, ..input() };
        assert_eq!(should_compact(late), CompactionVerdict::PastThreshold);
    }

    #[test]
    fn a_turn_that_would_not_fit_is_not_made_to_wait_for_the_threshold() {
        // The next turn would run off the end even though 80% is below the threshold.
        let tight = CompactionInput { used: 80_000, last_turn_growth: 25_000, ..input() };
        assert_eq!(should_compact(tight), CompactionVerdict::NextTurnWouldNotFit);
    }

    #[test]
    fn nothing_is_compacted_when_the_bulk_cannot_be_compacted() {
        // Summarising frees nothing when the window is mostly fixed content.
        let mostly_fixed = CompactionInput {
            used: 15_000,
            capacity: 16_000,
            fixed: 14_000,
            last_turn_growth: 3_000,
            threshold_pct: 90,
        };
        assert_eq!(should_compact(mostly_fixed), CompactionVerdict::No);
    }

    #[test]
    fn a_conversation_with_real_history_in_a_tight_window_is_compacted() {
        let worth_it = CompactionInput {
            used: 15_000,
            capacity: 16_000,
            fixed: 6_000,
            last_turn_growth: 3_000,
            threshold_pct: 90,
        };
        assert_eq!(should_compact(worth_it), CompactionVerdict::NextTurnWouldNotFit);
    }

    #[test]
    fn a_missing_capacity_never_triggers_anything() {
        let zero = CompactionInput { capacity: 0, ..input() };
        assert_eq!(should_compact(zero), CompactionVerdict::No);
        assert!(!CompactionVerdict::No.should());
        assert!(CompactionVerdict::PastThreshold.should());
    }
}

/// Bigger windows compact later: 5% of a million tokens is plenty of room,
/// 5% of 32k is not one answer.
pub fn default_compact_threshold(capacity: usize) -> usize {
    match capacity {
        c if c >= 1_000_000 => 97,
        c if c >= 512_000 => 95,
        c if c >= 256_000 => 90,
        c if c >= 128_000 => 85,
        c if c >= 64_000 => 80,
        _ => 75,
    }
}

/// The user's value, or this window's default when it is 0.
pub fn resolved_compact_threshold(configured: usize, capacity: usize) -> usize {
    if configured == 0 {
        default_compact_threshold(capacity)
    } else {
        configured.clamp(10, 99)
    }
}

#[cfg(test)]
mod threshold_tests {
    use super::*;

    #[test]
    fn a_bigger_window_is_filled_further_before_it_is_summarised() {
        assert_eq!(default_compact_threshold(1_048_576), 97);
        assert_eq!(default_compact_threshold(524_288), 95);
        assert_eq!(default_compact_threshold(262_144), 90);
        assert_eq!(default_compact_threshold(131_072), 85);
        assert_eq!(default_compact_threshold(65_536), 80);
        assert_eq!(default_compact_threshold(32_768), 75);
        assert_eq!(default_compact_threshold(8_192), 75, "smaller still gets the tightest rule");
    }

    #[test]
    fn the_bands_are_read_from_the_window_actually_loaded() {
        // LM Studio reports 200k for a 256k-class model; the band follows what is loaded.
        assert_eq!(default_compact_threshold(204_800), 85);
        assert_eq!(default_compact_threshold(200_000), 85);
    }

    #[test]
    fn a_threshold_the_user_set_is_kept() {
        assert_eq!(resolved_compact_threshold(60, 131_072), 60);
        assert_eq!(resolved_compact_threshold(0, 131_072), 85, "zero means decide for me");
        assert_eq!(resolved_compact_threshold(150, 131_072), 99, "and nothing silly is obeyed");
        assert_eq!(resolved_compact_threshold(1, 131_072), 10);
    }
}
