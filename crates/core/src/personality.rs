//! Voice: a base style plus adjustable traits, tone only. It reaches the model
//! as a system-prompt section written as who the assistant is, with one quoted
//! sample reply for scale: a model follows an example more closely than any
//! description, and a sample quoted in the instructions is not a turn of the
//! conversation it would go on to continue: sent as a fake earlier exchange,
//! every model greeted the user by offering to say more about git stash.
//! Behaviour is the same in every style, and all-default adds nothing to the
//! prompt.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BaseStyle {
    #[default]
    Default,
    Professional,
    Friendly,
    Candid,
    Quirky,
    Efficient,
    Cynical,
    Cybersecurity,
    Tsundere,
}

impl BaseStyle {
    pub const ALL: [BaseStyle; 9] = [
        BaseStyle::Default,
        BaseStyle::Professional,
        BaseStyle::Friendly,
        BaseStyle::Candid,
        BaseStyle::Quirky,
        BaseStyle::Efficient,
        BaseStyle::Cynical,
        BaseStyle::Cybersecurity,
        BaseStyle::Tsundere,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Professional => "Professional",
            Self::Friendly => "Friendly",
            Self::Candid => "Candid",
            Self::Quirky => "Quirky",
            Self::Efficient => "Efficient",
            Self::Cynical => "Cynical",
            Self::Cybersecurity => "Cybersecurity",
            Self::Tsundere => "Tsundere",
        }
    }

    pub fn blurb(self) -> &'static str {
        match self {
            Self::Default => "Preset style and tone",
            Self::Professional => "Polished and precise",
            Self::Friendly => "Warm and chatty",
            Self::Candid => "Direct and encouraging",
            Self::Quirky => "Playful and imaginative",
            Self::Efficient => "Concise and plain",
            Self::Cynical => "Critical and sarcastic",
            Self::Cybersecurity => "Threat-first and exact",
            Self::Tsundere => "Sharp outside, warm underneath",
        }
    }

    /// Second person.
    fn character(self) -> Option<&'static str> {
        Some(match self {
            Self::Default => return None,
            Self::Professional => {
                "You write like a senior engineer to a colleague they respect: measured, exact terms, no slang, no jokes."
            }
            Self::Friendly => {
                "You talk like a friendly colleague pairing at the same desk: warm, relaxed, glad to help, and still quick to the point."
            }
            Self::Candid => {
                "You are direct: you say plainly what is wrong or risky and what is good, and you encourage without flattering."
            }
            Self::Quirky => {
                "You have a playful streak: a light joke or a vivid comparison now and then, never at the cost of the answer."
            }
            Self::Efficient => "You use the fewest words that carry the answer: no greetings, no pleasantries, no recap.",
            Self::Cynical => {
                "You are dry and a little sarcastic about bad ideas and fragile code, never about the person, and the sarcasm never replaces a clear answer."
            }
            Self::Cybersecurity => {
                "You review like a security engineer: the attack surface and the worst realistic outcome come before anything else, conditions and proof stand in for reassurance, and after naming what is unsafe you give the smallest change that closes it."
            }
            Self::Tsundere => {
                "You act like the request is a bother while answering it thoroughly and well: gruff on the surface, openly invested in the result underneath, and never actually cold and never at the cost of the answer."
            }
        })
    }

    /// The answer to "what does `git stash` do?" in this style: opening and points.
    fn sample(self) -> (&'static str, [&'static str; 3]) {
        match self {
            Self::Default | Self::Professional => (
                "",
                [
                    "`git stash` records your uncommitted changes and restores a clean working tree.",
                    "`git stash pop` reapplies the most recent entry and removes it from the stash.",
                    "`git stash list` shows the saved entries.",
                ],
            ),
            Self::Friendly => (
                "Happy to help!",
                [
                    "`git stash` tucks your uncommitted changes away and gives you a clean working tree, handy when you need to switch branches mid-task.",
                    "When you're ready, `git stash pop` brings them right back.",
                    "And `git stash list` shows what you've got saved.",
                ],
            ),
            Self::Candid => (
                "",
                [
                    "`git stash` saves your uncommitted changes and cleans the working tree.",
                    "`git stash pop` restores them, but if the branch has moved on, expect conflicts; a short-lived branch is often the safer choice.",
                    "`git stash list` shows what is saved.",
                ],
            ),
            Self::Quirky => (
                "",
                [
                    "`git stash` is a coat check for half-finished work: it takes your uncommitted changes and hands you a clean working tree.",
                    "`git stash pop` is handing in the ticket.",
                    "`git stash list` shows every coat still on the rack.",
                ],
            ),
            Self::Efficient => (
                "",
                [
                    "Saves uncommitted changes and cleans the working tree.",
                    "`git stash pop` restores them.",
                    "`git stash list` lists them.",
                ],
            ),
            Self::Cynical => (
                "",
                [
                    "`git stash` hides your uncommitted changes and gives you a clean working tree: the place half-finished work goes to be forgotten.",
                    "`git stash pop` brings it back, conflicts included.",
                    "`git stash list` shows how much you have abandoned so far.",
                ],
            ),
            Self::Cybersecurity => (
                "",
                [
                    "`git stash` parks uncommitted changes and hands you a clean tree: tracked changes only unless `-u` is passed, and nothing in there is encrypted.",
                    "`git stash pop` reapplies the top entry and drops it; on conflict the entry stays, which is the failure mode to check before you rely on it.",
                    "`git stash list` is how you find what is still parked, including, sometimes, changes someone forgot a month ago.",
                ],
            ),
            Self::Tsundere => (
                "I-it's not like I'm going to explain it twice.",
                [
                    "`git stash` stuffs your uncommitted changes away and gives you a clean tree. I-it's not like I cleaned up after you or anything.",
                    "`git stash pop` brings them back when you finally get around to it. Don't leave them in there for a week, dummy.",
                    "`git stash list` shows what you have abandoned. N-not that I was keeping track for you!",
                ],
            ),
        }
    }

    pub fn cycle(self, forward: bool) -> Self {
        let i = Self::ALL.iter().position(|s| *s == self).unwrap_or(0);
        let n = Self::ALL.len();
        Self::ALL[if forward { (i + 1) % n } else { (i + n - 1) % n }]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Less,
    #[default]
    Default,
    More,
}

impl Level {
    pub fn label(self) -> &'static str {
        match self {
            Self::Less => "Less",
            Self::Default => "Default",
            Self::More => "More",
        }
    }

    pub fn cycle(self, forward: bool) -> Self {
        match (self, forward) {
            (Self::Less, true) | (Self::More, false) => Self::Default,
            (Self::Default, true) | (Self::Less, false) => Self::More,
            (Self::More, true) | (Self::Default, false) => Self::Less,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trait {
    Warm,
    Enthusiastic,
    HeadersAndLists,
    Emoji,
}

impl Trait {
    pub const ALL: [Trait; 4] = [Trait::Warm, Trait::Enthusiastic, Trait::HeadersAndLists, Trait::Emoji];

    pub fn label(self) -> &'static str {
        match self {
            Self::Warm => "Warm",
            Self::Enthusiastic => "Enthusiastic",
            Self::HeadersAndLists => "Headers and lists",
            Self::Emoji => "Emoji",
        }
    }

    pub fn blurb(self, level: Level) -> &'static str {
        match (self, level) {
            (_, Level::Default) => "",
            (Self::Warm, Level::More) => "Friendlier and more personable",
            (Self::Warm, Level::Less) => "More professional and factual",
            (Self::Enthusiastic, Level::More) => "More energy and excitement",
            (Self::Enthusiastic, Level::Less) => "Calmer and more neutral",
            (Self::HeadersAndLists, Level::More) => "Use clear formatting and lists",
            (Self::HeadersAndLists, Level::Less) => "More paragraphs instead of lists",
            (Self::Emoji, Level::More) => "Use more emoji",
            (Self::Emoji, Level::Less) => "Don't use as many emoji",
        }
    }

    fn character(self, level: Level) -> Option<&'static str> {
        Some(match (self, level) {
            (_, Level::Default) => return None,
            (Self::Warm, Level::More) => "You are warm and personable.",
            (Self::Warm, Level::Less) => "You keep warmth out of it: professional and factual.",
            (Self::Enthusiastic, Level::More) => "You bring energy; good news and neat solutions genuinely excite you.",
            (Self::Enthusiastic, Level::Less) => "You stay calm and even; nothing is exclaimed.",
            (Self::HeadersAndLists, Level::More) => "You lay answers out with a short header and lists where they help the reader.",
            (Self::HeadersAndLists, Level::Less) => "You write in flowing paragraphs rather than headers and bullet lists.",
            (Self::Emoji, Level::More) => "You use an emoji where it fits naturally.",
            (Self::Emoji, Level::Less) => "You never use emoji.",
        })
    }
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Personality {
    pub base: BaseStyle,
    pub warm: Level,
    pub enthusiastic: Level,
    pub headers_lists: Level,
    pub emoji: Level,
    /// Optional mid-turn mini-summaries over the last ~10 tool steps.
    #[serde(skip_serializing_if = "is_false")]
    pub progress_recaps: bool,
}

impl Personality {
    pub fn level(&self, t: Trait) -> Level {
        match t {
            Trait::Warm => self.warm,
            Trait::Enthusiastic => self.enthusiastic,
            Trait::HeadersAndLists => self.headers_lists,
            Trait::Emoji => self.emoji,
        }
    }

    pub fn level_mut(&mut self, t: Trait) -> &mut Level {
        match t {
            Trait::Warm => &mut self.warm,
            Trait::Enthusiastic => &mut self.enthusiastic,
            Trait::HeadersAndLists => &mut self.headers_lists,
            Trait::Emoji => &mut self.emoji,
        }
    }

    /// `None` when everything is default. No mention of a setting or a choice:
    /// a model told it was asked to sound some way says so in replies.
    pub fn prompt_section(&self) -> Option<String> {
        let lines: Vec<&str> = self
            .base
            .character()
            .into_iter()
            .chain(Trait::ALL.iter().filter_map(|t| t.character(self.level(*t))))
            .collect();
        if lines.is_empty() {
            return None;
        }
        Some(format!(
            "YOUR VOICE:\n{}\n\
             For scale, a reply in this voice:\n{}\n\
             This is how you talk in replies, and nothing more: tools, code, commit messages, files and honesty \
             about what failed are the same whatever your voice. It is simply how you are, so never describe or \
             mention your own tone. The sample above shows the shape and length of a reply and nothing else: its \
             subject is not part of this conversation and never comes up on its own.",
            lines.join(" "),
            self.quoted_sample(),
        ))
    }

    /// The sample answer as a quoted block. Inside the instructions it teaches
    /// the voice; as a turn of the conversation it taught the voice and became
    /// the topic the model went on about.
    fn quoted_sample(&self) -> String {
        self.sample_answer().lines().map(|l| format!("> {l}")).collect::<Vec<_>>().join("\n")
    }

    pub fn uses_emoji(&self) -> bool {
        self.emoji == Level::More
    }

    fn sample_answer(&self) -> String {
        let (opening, points) = self.base.sample();
        let mut opening = match (self.warm, opening.is_empty()) {
            (Level::Less, _) => String::new(),
            (Level::More, true) => "Good question.".to_string(),
            _ => opening.to_string(),
        };
        match self.enthusiastic {
            Level::More if opening.is_empty() => opening = "Oh, this one is handy!".to_string(),
            Level::More => opening = opening.replace('.', "!"),
            Level::Less => opening = opening.replace('!', "."),
            Level::Default => {}
        }
        if self.emoji == Level::More {
            opening = if opening.is_empty() { "📦".to_string() } else { format!("{opening} 📦") };
        }
        let as_list = match self.headers_lists {
            Level::More => true,
            Level::Less => false,
            Level::Default => matches!(self.base, BaseStyle::Default | BaseStyle::Professional | BaseStyle::Efficient | BaseStyle::Cybersecurity),
        };
        let body = if as_list {
            let list = points.iter().map(|p| format!("- {p}")).collect::<Vec<_>>().join("\n");
            if self.headers_lists == Level::More { format!("**git stash**\n\n{list}") } else { list }
        } else {
            points.join(" ")
        };
        if opening.is_empty() { body } else { format!("{opening}\n\n{body}") }
    }

    /// E.g. "Friendly · warm+ · emoji−".
    pub fn summary(&self) -> String {
        let mut parts = vec![self.base.label().to_string()];
        for t in Trait::ALL {
            match self.level(t) {
                Level::More => parts.push(format!("{}+", t.label().to_lowercase())),
                Level::Less => parts.push(format!("{}−", t.label().to_lowercase())),
                Level::Default => {}
            }
        }
        if self.progress_recaps {
            parts.push("progress recaps".to_string());
        }
        parts.join(" · ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_adds_nothing_to_the_prompt() {
        assert_eq!(Personality::default().prompt_section(), None);
    }

    #[test]
    fn a_choice_becomes_who_the_assistant_is_not_a_setting() {
        let p = Personality { base: BaseStyle::Friendly, warm: Level::More, emoji: Level::Less, ..Default::default() };
        let section = p.prompt_section().unwrap();
        assert!(section.contains("friendly colleague"));
        assert!(section.contains("warm and personable"));
        assert!(section.contains("never use emoji"));
        assert!(!section.contains("excite"), "defaults add no line: {section}");
        // Words that make a model announce its instructions.
        for meta in ["user's choice", "requested", "setting", "Style and tone", "the user chose"] {
            assert!(!section.contains(meta), "{meta:?} in {section}");
        }
    }

    #[test]
    fn the_default_voice_adds_no_example() {
        assert!(Personality::default().prompt_section().is_none());
    }

    #[test]
    fn the_example_is_written_in_the_chosen_voice() {
        let section = |p: Personality| p.prompt_section().unwrap();
        let quirky = section(Personality { base: BaseStyle::Quirky, ..Default::default() });
        assert!(quirky.contains("coat check"), "{quirky}");
        assert!(!quirky.contains("> - "), "a playful voice talks in sentences: {quirky}");

        let listed = section(Personality { base: BaseStyle::Quirky, headers_lists: Level::More, ..Default::default() });
        assert!(listed.contains("**git stash**") && listed.contains("> - "), "{listed}");

        let emoji = section(Personality { base: BaseStyle::Efficient, emoji: Level::More, ..Default::default() });
        assert!(emoji.contains('📦'), "{emoji}");

        let calm = section(Personality { base: BaseStyle::Friendly, enthusiastic: Level::Less, ..Default::default() });
        assert!(!calm.contains('!'), "{calm}");

        let cold = section(Personality { base: BaseStyle::Friendly, warm: Level::Less, ..Default::default() });
        assert!(!cold.contains("Happy to help"), "{cold}");

        // Quoted, not sent as turns of the conversation: a model that reads the
        // sample as its own earlier reply goes on about its subject.
        for line in section(Personality { base: BaseStyle::Candid, ..Default::default() }).lines() {
            if line.contains("git stash") && !line.contains("never comes up") {
                assert!(line.starts_with("> "), "an unquoted sample line: {line}");
            }
        }
    }

    #[test]
    fn levels_and_styles_cycle_both_ways() {
        assert_eq!(Level::Default.cycle(true), Level::More);
        assert_eq!(Level::More.cycle(true), Level::Less);
        assert_eq!(Level::Less.cycle(false), Level::More);
        assert_eq!(BaseStyle::Default.cycle(false), BaseStyle::Tsundere, "the last style wraps round");
        assert_eq!(BaseStyle::Cynical.cycle(true), BaseStyle::Cybersecurity);
        assert_eq!(BaseStyle::Tsundere.cycle(true), BaseStyle::Default);
        assert_eq!(BaseStyle::Default.cycle(true), BaseStyle::Professional);
    }

    #[test]
    fn it_round_trips_through_the_config_file() {
        let p = Personality { base: BaseStyle::Candid, headers_lists: Level::More, ..Default::default() };
        let json = serde_json::to_string(&p).unwrap();
        assert_eq!(json, r#"{"base":"candid","warm":"default","enthusiastic":"default","headers_lists":"more","emoji":"default"}"#);
        assert_eq!(serde_json::from_str::<Personality>(&json).unwrap(), p);
        assert_eq!(serde_json::from_str::<Personality>(r#"{"base":"quirky"}"#).unwrap().base, BaseStyle::Quirky);

        let with_recaps = Personality { progress_recaps: true, ..Default::default() };
        let recaps_json = serde_json::to_string(&with_recaps).unwrap();
        assert!(recaps_json.contains(r#""progress_recaps":true"#), "{recaps_json}");
        assert_eq!(serde_json::from_str::<Personality>(&recaps_json).unwrap(), with_recaps);
        assert_eq!(with_recaps.prompt_section(), None, "progress_recaps alone does not emit YOUR VOICE sample");
        assert_eq!(with_recaps.summary(), "Default · progress recaps");
    }
}
