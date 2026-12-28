//! Qwen4 byte BPE. The packed table stores byte IDs, special tokens and
//! (left ID, right ID, result ID) triples in merge priority order.
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
    sync::OnceLock,
};
use unicode_properties::general_category::{GeneralCategoryGroup, UnicodeGeneralCategory};

pub(super) fn matches(model: &str) -> bool {
    model.as_bytes().windows(5).any(|s| s.eq_ignore_ascii_case(b"qwen4"))
}

struct Table {
    bytes: [u32; 256],
    specials: Vec<(&'static str, u32)>,
    ranks: HashMap<(u32, u32), (u32, u32)>,
}

fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| {
        fn word(data: &mut &[u8]) -> u32 {
            u32::from_le_bytes({
                let (head, tail) = data.split_at(4);
                *data = tail;
                head.try_into().unwrap()
            })
        }
        let mut data = include_bytes!("qwen4.bpe").as_slice();
        let bytes = std::array::from_fn(|_| word(&mut data));
        let mut specials = Vec::new();
        for _ in 0..word(&mut data) {
            let id = word(&mut data);
            let n = data[0] as usize;
            let (name, rest) = data[1..].split_at(n);
            specials.push((std::str::from_utf8(name).unwrap(), id));
            data = rest;
        }
        let mut ranks = HashMap::with_capacity(data.len() / 9);
        for (rank, row) in data.as_chunks::<9>().0.iter().enumerate() {
            let id = |i: usize| u32::from_le_bytes([row[i], row[i + 1], row[i + 2], 0]);
            ranks.insert((id(0), id(3)), (rank as u32, id(6)));
        }
        Table { bytes, specials, ranks }
    })
}

type Merge = (u32, usize, u32, u32, u32);

struct Node {
    id: u32,
    prev: usize,
    next: usize,
}

#[derive(Default)]
struct Word {
    nodes: Vec<Node>,
    // Earliest position breaks ties. Stale pairs are skipped after adjacent merges.
    pairs: BinaryHeap<Reverse<Merge>>,
}

impl Word {
    fn offer(&mut self, t: &Table, i: usize) {
        let Some(left) = self.nodes.get(i) else { return };
        let Some(right) = self.nodes.get(left.next) else { return };
        if let Some(&(rank, result)) = t.ranks.get(&(left.id, right.id)) {
            self.pairs.push(Reverse((rank, i, left.id, right.id, result)));
        }
    }

    fn encode(&mut self, t: &Table, bytes: &[u8], emit: &mut dyn FnMut(u32)) {
        if bytes.len() == 1 {
            emit(t.bytes[bytes[0] as usize]);
            return;
        }
        self.nodes.clear();
        self.nodes.extend(bytes.iter().enumerate().map(|(i, &b)| Node {
            id: t.bytes[b as usize],
            prev: i.wrapping_sub(1),
            next: i + 1,
        }));
        for i in 1..bytes.len() {
            self.offer(t, i - 1);
        }
        while let Some(Reverse((_, i, a, b, result))) = self.pairs.pop() {
            let j = self.nodes[i].next;
            if self.nodes[i].id != a || j >= bytes.len() || self.nodes[j].id != b {
                continue;
            }
            let next = self.nodes[j].next;
            self.nodes[j].next = usize::MAX;
            self.nodes[i].id = result;
            self.nodes[i].next = next;
            if let Some(node) = self.nodes.get_mut(next) {
                node.prev = i
            }
            self.offer(t, self.nodes[i].prev);
            self.offer(t, i);
        }
        let mut i = 0;
        while let Some(node) = self.nodes.get(i) {
            emit(node.id);
            i = node.next;
        }
    }
}

fn letter(c: char) -> bool {
    matches!(
        c.general_category_group(),
        GeneralCategoryGroup::Letter | GeneralCategoryGroup::Mark
    )
}
fn number(c: char) -> bool {
    c.general_category_group() == GeneralCategoryGroup::Number
}
fn punctuation(c: char) -> bool {
    !(letter(c) || number(c) || c.is_whitespace())
}

// Same ordered alternatives as FlashInference's Qwen4 splitter. Digits are
// separate, and a space or other prefix may belong to the following word.
fn piece_len(text: &str) -> usize {
    let mut chars = text.chars();
    let first = chars.next().unwrap();
    if first == '\'' {
        for ending in ["s", "t", "re", "ve", "m", "ll", "d"] {
            if chars
                .as_str()
                .get(..ending.len())
                .is_some_and(|s| s.eq_ignore_ascii_case(ending))
            {
                return 1 + ending.len();
            }
        }
    }
    if number(first) {
        return first.len_utf8();
    }
    if !matches!(first, '\r' | '\n') && (letter(first) || chars.clone().next().is_some_and(letter)) {
        return first.len_utf8() + chars.take_while(|&c| letter(c)).map(char::len_utf8).sum::<usize>();
    }
    if punctuation(first) || (first == ' ' && chars.clone().next().is_some_and(punctuation)) {
        let rest = chars
            .as_str()
            .trim_start_matches(punctuation)
            .trim_start_matches(['\r', '\n']);
        return text.len() - rest.len();
    }
    let ws = text.len() - text.trim_start_matches(char::is_whitespace).len();
    if let Some(index) = text[..ws].rfind(['\r', '\n']) {
        return index + 1;
    }
    if ws > first.len_utf8() && ws < text.len() {
        return text[..ws].char_indices().next_back().unwrap().0;
    }
    ws.max(first.len_utf8())
}

fn encode(text: &str, mut emit: impl FnMut(u32)) {
    let t = table();
    let mut word = Word::default();
    let mut start = 0;
    let mut ordinary = |mut s: &str, output: &mut dyn FnMut(u32)| {
        while !s.is_empty() {
            let n = piece_len(s);
            word.encode(t, &s.as_bytes()[..n], &mut *output);
            s = &s[n..];
        }
    };
    for (i, _) in text.match_indices('<') {
        if i < start {
            continue;
        }
        if let Some(&(name, id)) = t.specials.iter().find(|(name, _)| text[i..].starts_with(name)) {
            ordinary(&text[start..i], &mut emit);
            emit(id);
            start = i + name.len();
        }
    }
    ordinary(&text[start..], &mut emit);
}

pub(super) fn count(text: &str) -> usize {
    let mut n = 0;
    encode(text, |_| n += 1);
    n
}

/// A Qwen4 piece can span network frames. Keep the unfinished part so
/// completions like "<think>" can replace several provisional tokens.
#[derive(Default)]
pub struct StreamCount {
    tail: String,
    provisional: usize,
}

impl StreamCount {
    pub fn reset(&mut self) {
        self.tail.clear();
        self.provisional = 0;
    }

    /// Signed because joining two pieces can reduce the count.
    pub fn push(&mut self, model: &str, delta: &str) -> isize {
        if !matches(model) {
            return super::count_tokens(model, delta) as isize;
        }
        self.tail.push_str(delta);
        // Split *before* a whitespace run. CR/LF can still be attached
        // to preceding punctuation. Special tokens never contain whitespace.
        let mut split = 0;
        let mut space = false;
        for (i, c) in self.tail.char_indices() {
            let ws = c.is_whitespace();
            if !space && ws && c != '\r' && c != '\n' {
                split = i;
            }
            space = ws;
        }
        let fixed = count(&self.tail[..split]);
        if split > 0 {
            self.tail.drain(..split);
        }
        let current = count(&self.tail);
        let change = (fixed + current) as isize - self.provisional as isize;
        self.provisional = current;
        change
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_flashinference_gguf_ids_and_every_stream_prefix() {
        let cases: Vec<(String, Vec<u32>)> = serde_json::from_str(include_str!("qwen4-fixtures.json")).unwrap();
        for (text, ids) in cases {
            let mut actual = Vec::new();
            encode(&text, |id| actual.push(id));
            assert_eq!(actual, ids, "{text:?}");
            let mut stream = StreamCount::default();
            let mut total = 0isize;
            for (i, c) in text.char_indices() {
                let end = i + c.len_utf8();
                total += stream.push("Qwen4 Thinking Adapted FFI", &text[i..end]);
                assert_eq!(total, count(&text[..end]) as isize, "{:?}", &text[..end]);
            }
        }
    }

    #[test]
    fn model_recognition_is_case_insensitive_and_scoped() {
        for model in [
            "Qwen4 35B A3B",
            "ukisai/Swift-QWEN4-35B-A3B",
            "qwen4",
            "Qwen4 Thinking Adapted FFI",
        ] {
            assert!(matches(model));
            assert_eq!(super::super::count_tokens(model, "1234567890"), 10);
        }
        for model in ["Qwen3.5", "Qwen2", "gpt-4o"] {
            assert!(!matches(model));
        }
    }
}
