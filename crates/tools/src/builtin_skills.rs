//! Skills that ship inside the binary: `/grill-me` works on a fresh install,
//! with no folder to create and nothing to download. A project file or
//! `~/.flashagent/skills/<name>.md` with the same name wins, so the built-in is
//! a default and not a lock.

pub struct BuiltinSkill {
    pub name: &'static str,
    pub text: &'static str,
}

/// Sorted by name; the loader lists them after the files on disk.
pub const BUILTIN_SKILLS: &[BuiltinSkill] = &[
    BuiltinSkill { name: "grill-me", text: include_str!("../assets/skills/grill-me.md") },
    BuiltinSkill { name: "grilling", text: include_str!("../assets/skills/grilling.md") },
];

pub fn builtin_skill(name: &str) -> Option<&'static str> {
    BUILTIN_SKILLS.iter().find(|skill| skill.name == name).map(|skill| skill.text)
}
