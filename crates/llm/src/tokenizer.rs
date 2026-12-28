//! Token estimates for the model a request is sent to.
//!
//! The UI, schema budgets and compaction use [`count_tokens`]. Known older
//! OpenAI families use `cl100k_base`; newer OpenAI and unknown models use `o200k_base`.
//! Qwen4 models use the embedded GGUF byte BPE.
mod qwen4;
pub use qwen4::StreamCount;

use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

use parking_lot::RwLock;
use tiktoken_rs::CoreBPE;

// A tokenizer that fails to load must not take the app down: this count is a
// status-line estimate, and the server corrects it with its own usage anyway.
static CL100K: OnceLock<Option<CoreBPE>> = OnceLock::new();
static O200K: OnceLock<Option<CoreBPE>> = OnceLock::new();

fn get_cl100k() -> Option<&'static CoreBPE> {
    CL100K.get_or_init(|| tiktoken_rs::cl100k_base().ok()).as_ref()
}

fn get_o200k() -> Option<&'static CoreBPE> {
    O200K.get_or_init(|| tiktoken_rs::o200k_base().ok()).as_ref()
}

/// Older GPT-3.5/GPT-4 models use cl100k; newer and unknown models use o200k.
fn table_for(model: &str) -> Option<&'static CoreBPE> {
    let lower = model.to_ascii_lowercase();
    let older = lower.contains("gpt-3.5")
        || lower.contains("gpt-4") && !lower.contains("gpt-4o") && !lower.contains("gpt-4.1");
    if older { get_cl100k() } else { get_o200k() }
}

fn table_count(model: &str, text: &str) -> usize {
    if qwen4::matches(model) { return qwen4::count(text); }
    if text.is_empty() {
        return 0;
    }
    match table_for(model) {
        Some(bpe) => bpe.encode_ordinary(text).len(),
        None => (text.len() / 4).max(1),
    }
}

#[derive(Clone, Copy)]
struct CacheEntry {
    tokens: usize,
    epoch: u64,
}

#[derive(Default)]
struct Counts {
    next_epoch: u64,
    entries: HashMap<u64, CacheEntry>,
}

impl Counts {
    const LIMIT: usize = 8192;

    fn insert_entry(&mut self, key: u64, tokens: usize) {
        if self.entries.len() >= Self::LIMIT && !self.entries.contains_key(&key) {
            self.evict_older_half();
        }
        let epoch = self.next_epoch;
        self.next_epoch = self.next_epoch.wrapping_add(1);
        self.entries.insert(key, CacheEntry { tokens, epoch });
    }

    fn evict_older_half(&mut self) {
        if self.entries.len() < 2 {
            return;
        }
        let mut epochs: Vec<u64> = self.entries.values().map(|e| e.epoch).collect();
        let mid = epochs.len() / 2;
        let (_, &mut cutoff, _) = epochs.select_nth_unstable(mid);
        self.entries.retain(|_, e| e.epoch >= cutoff);
    }
}

fn counts() -> &'static RwLock<Counts> {
    static COUNTS: OnceLock<RwLock<Counts>> = OnceLock::new();
    COUNTS.get_or_init(|| RwLock::new(Counts::default()))
}

fn key_of(model: &str, text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in model.as_bytes().iter().chain(std::iter::once(&0xffu8)).chain(text.as_bytes()) {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100_0000_01b3);
    }
    hash
}

/// How many tokens a text is, for the model it is sent to.
pub fn count_tokens(model: &str, text: &str) -> usize {
    if text.is_empty() {
        return 0;
    }
    let key = key_of(model, text);
    if let Some(entry) = counts().read().entries.get(&key) {
        return entry.tokens;
    }
    let tokens = table_count(model, text);
    counts().write().insert_entry(key, tokens);
    tokens
}

/// Compatibility shim retained while downstream crates drop calibration hooks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Measurement {
    pub samples: u32,
}

pub fn measurement_of(_model: &str) -> Option<Measurement> {
    None
}

pub fn note_measured(_model: &str, _text: &str, _tokens: usize) {}

pub fn measurements_path() -> Option<std::path::PathBuf> {
    None
}

pub fn load_measurements(_path: &Path) {}

pub fn save_measurements(_path: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_text_is_zero_on_either_path() {
        assert_eq!(count_tokens("qwen2.5-coder", ""), 0);
        assert_eq!(count_tokens("gpt-4o", ""), 0);
    }

    #[test]
    fn a_text_is_never_zero() {
        assert!(count_tokens("qwen2.5-coder", "Hello, world!") > 0);
        assert!(count_tokens("gpt-4o", "Hello, world!") > 0);
    }

    #[test]
    fn the_same_text_is_one_number_wherever_it_is_counted() {
        let text = "Привет, мир! Это русский текст, и он стоит больше, чем английский.";
        let counted = count_tokens("some-local-model", text);
        assert!(counted > 0);
        assert_eq!(counted, count_tokens("some-local-model", text));
    }

    #[test]
    fn models_use_matching_bpe_tables() {
        let text = "Hello, world!";
        assert_eq!(count_tokens("gpt-4o", text), table_count("gpt-4o", text));
        assert_eq!(count_tokens("gpt-4-turbo", text), table_count("gpt-4-turbo", text));
        assert_eq!(table_count("qwen3-something", text), table_count("gpt-4o", text));
    }

    #[test]
    fn alternating_models_keep_each_others_cached_counts() {
        let text = "a count shared by two models";
        let a = count_tokens("cached-model-a", text);
        count_tokens("cached-model-b", text);
        let state = counts().read();
        assert_eq!(state.entries.get(&key_of("cached-model-a", text)).map(|e| e.tokens), Some(a));
    }

    #[test]
    fn cache_evicts_older_half_instead_of_wiping_all_entries() {
        let mut c = Counts::default();
        for i in 0..Counts::LIMIT {
            c.insert_entry(i as u64, i);
        }
        assert_eq!(c.entries.len(), Counts::LIMIT);
        c.insert_entry(Counts::LIMIT as u64, Counts::LIMIT);
        assert_eq!(c.entries.len(), Counts::LIMIT / 2 + 1);
        assert!(!c.entries.contains_key(&0), "oldest entry should be evicted");
        assert!(c.entries.contains_key(&((Counts::LIMIT - 1) as u64)), "recent entries should remain cached");
        assert!(c.entries.contains_key(&(Counts::LIMIT as u64)));
    }
}
