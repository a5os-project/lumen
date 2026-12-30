//! A display-independent index. Hits refer to positions in the original input,
//! so the launcher can keep its own platform-specific app objects.
use std::{cmp::Reverse, collections::HashMap, fmt};

use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

mod windows;
pub use windows::{Match, Window, WindowIndex};

#[derive(Debug, Clone)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub aliases: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hit {
    pub index: usize,
    pub reason: Reason,
}

/// Ordered from strongest to weakest. The weakest required term determines
/// the reason for a multi-term match.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reason {
    Exact,
    Prefix,
    WordStart,
    Initials,
    Alias,
    AliasPrefix,
    Substring,
    AliasSubstring,
    Fuzzy,
    Browse,
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Exact => "exact name",
            Self::Prefix => "name prefix",
            Self::WordStart => "word start",
            Self::Initials => "initials",
            Self::Alias => "exact alias",
            Self::AliasPrefix => "alias prefix",
            Self::Substring => "substring",
            Self::AliasSubstring => "alias substring",
            Self::Fuzzy => "fuzzy",
            Self::Browse => "alphabetical",
        })
    }
}

// Every match, even initials or a fuzzy subsequence, must contain all
// the bytes in the term. Collisions only trigger a full text comparison.
fn byte_mask(text: &str) -> u64 {
    text.bytes().fold(0, |mask, b| {
        // Mix in bit 6 to keep lowercase ASCII letters separate from digits.
        let bit = (b ^ (b >> 1)) & 63;
        mask | (1 << bit)
    })
}

struct Field {
    text: Box<str>,
    mask: u64,
}

impl Field {
    fn new(text: String) -> Self {
        Self {
            mask: byte_mask(&text),
            text: text.into(),
        }
    }
}

struct Term<'a> {
    text: &'a str,
    mask: u64,
    fuzzy: bool,
}

impl<'a> Term<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            mask: byte_mask(text),
            fuzzy: text.chars().nth(2).is_some(),
        }
    }

    fn possible_in(&self, mask: u64) -> bool {
        self.mask & mask == self.mask
    }

    fn find(&self, text: &str, word: Reason, inside: Reason) -> Option<Reason> {
        let mut found = None;
        let check = |(offset, _)| {
            found = Some(inside);
            !text[..offset].ends_with(char::is_alphanumeric)
        };
        // Most first keystrokes need only a single byte search.
        let starts_word = match self.text.as_bytes() {
            &[b] => text.match_indices(char::from(b)).any(check),
            _ => text.match_indices(self.text).any(check),
        };
        if starts_word { Some(word) } else { found }
    }
}

struct Query<'a> {
    text: &'a str,
    terms: Vec<Term<'a>>,
    mask: u64,
}

impl<'a> Query<'a> {
    fn new(text: &'a str) -> Self {
        let text = text
            .strip_suffix(".desktop")
            .filter(|q| !q.is_empty())
            .unwrap_or(text);
        let terms: Vec<_> = text.split_whitespace().map(Term::new).collect();
        let mask = terms.iter().fold(0, |mask, term| mask | term.mask);
        Self { text, terms, mask }
    }
}

struct Record {
    name: Field,
    initials: String,
    aliases: Vec<Field>,
    mask: u64,
    launches: u8,
}

pub struct Index {
    records: Vec<Record>,
    alphabetical: Vec<usize>,
    by_id: HashMap<String, usize>,
}

/// Normalize a search field. Browse order uses this key for display names,
/// breaking ties with the original desktop ID.
pub fn normalize(input: &str) -> String {
    let input = input.trim();
    if input.is_ascii() {
        return input.to_ascii_lowercase();
    }
    // Keep an ASCII prefix and suffix (common around a title separator)
    // out of Unicode decomposition. ASCII cannot reorder across the boundary.
    let bytes = input.as_bytes();
    let start = bytes.iter().position(|b| !b.is_ascii()).unwrap();
    let end = bytes.iter().rposition(|b| !b.is_ascii()).unwrap() + 1;
    let mut normalized = String::with_capacity(input.len());
    normalized.push_str(&input[..start]);
    normalized.extend(
        input[start..end]
            .nfkd()
            .flat_map(char::to_lowercase)
            .filter(|&ch| !is_combining_mark(ch)),
    );
    normalized.push_str(&input[end..]);
    normalized.make_ascii_lowercase();
    normalized
}

impl Index {
    pub fn new(entries: Vec<Entry>) -> Self {
        let records: Vec<_> = entries
            .iter()
            .map(|entry| {
                let id = entry.id.strip_suffix(".desktop").unwrap_or(&entry.id);
                let aliases = entry.aliases.iter().map(String::as_str).chain([id]);
                Record::new(&entry.name, aliases)
            })
            .collect();

        let mut alphabetical: Vec<_> = (0..records.len()).collect();
        alphabetical.sort_by_key(|&i| (&records[i].name.text, &entries[i].id));
        let mut by_id = HashMap::with_capacity(entries.len());
        for (i, entry) in entries.into_iter().enumerate() {
            if !entry.id.is_empty() {
                by_id.insert(entry.id, i);
            }
        }
        Self {
            records,
            alphabetical,
            by_id,
        }
    }

    /// Resolve a saved favorite against the current catalog snapshot.
    pub fn desktop_index(&self, id: &str) -> Option<usize> {
        self.by_id.get(id).copied()
    }

    /// Call after a successful launch, using the same snapshot as the hit.
    /// The small session-only bonus cannot lift an app above a stronger tier.
    pub fn record_launch(&mut self, index: usize) {
        if let Some(record) = self.records.get_mut(index) {
            record.launches = (record.launches + 1).min(8);
        }
    }

    pub fn search(&self, query: &str) -> Vec<Hit> {
        let query = normalize(query);
        if query.is_empty() {
            return self
                .alphabetical
                .iter()
                .map(|&index| Hit {
                    index,
                    reason: Reason::Browse,
                })
                .collect();
        }

        let query = Query::new(&query);
        let mut hits = Vec::new();
        for &index in &self.alphabetical {
            let record = &self.records[index];
            if let Some(reason) = record.matches(&query) {
                hits.push(Hit { index, reason });
            }
        }
        // Stable sort preserves alphabetical order and desktop ID tie-breaking.
        hits.sort_by_key(|hit| {
            let record = &self.records[hit.index];
            (hit.reason, Reverse(record.launches))
        });
        hits
    }
}

impl Record {
    fn new<'a>(name: &str, aliases: impl IntoIterator<Item = &'a str>) -> Self {
        let name = normalize(name);
        let initials = name
            .split(|ch: char| !ch.is_alphanumeric())
            .filter_map(|word| word.chars().next())
            .collect();
        let mut aliases: Vec<_> = aliases.into_iter().map(normalize).collect();
        aliases.retain(|alias| !alias.is_empty() && *alias != name);
        aliases.sort_unstable();
        aliases.dedup();
        let name = Field::new(name);
        let aliases: Vec<_> = aliases.into_iter().map(Field::new).collect();
        let mask = aliases
            .iter()
            .fold(name.mask, |mask, alias| mask | alias.mask);
        Self {
            name,
            initials,
            aliases,
            mask,
            launches: 0,
        }
    }

    fn matches(&self, query: &Query) -> Option<Reason> {
        if self.mask & query.mask != query.mask {
            return None;
        }
        if self.name.text.as_ref() == query.text {
            return Some(Reason::Exact);
        }
        if self.name.text.starts_with(query.text) {
            return Some(Reason::Prefix);
        }
        let mut weakest = Reason::Exact;
        for term in &query.terms {
            weakest = weakest.max(self.match_term(term)?);
        }
        Some(weakest)
    }

    fn match_term(&self, term: &Term) -> Option<Reason> {
        let mut best = None;
        let possible_name = term.possible_in(self.name.mask);
        if possible_name {
            best = term.find(&self.name.text, Reason::WordStart, Reason::Substring);
            if best == Some(Reason::WordStart) {
                return best;
            }
            if self.initials.starts_with(term.text) {
                return Some(Reason::Initials);
            }
        }
        for alias in &self.aliases {
            if !term.possible_in(alias.mask) {
                continue;
            }
            // Aliases are sorted, so an exact alias would come first.
            if alias.text.starts_with(term.text) {
                return Some(if alias.text.len() == term.text.len() {
                    Reason::Alias
                } else {
                    Reason::AliasPrefix
                });
            }
            if best == Some(Reason::AliasPrefix) {
                continue;
            }
            if let Some(reason) =
                term.find(&alias.text, Reason::AliasPrefix, Reason::AliasSubstring)
            {
                best = Some(best.map_or(reason, |old| old.min(reason)));
            }
        }
        // Avoid noisy matches against long lists of metadata or short queries.
        best.or_else(|| {
            let mut remaining = self.name.text.chars();
            (possible_name
                && term.fuzzy
                && term
                    .text
                    .chars()
                    .all(|c| remaining.any(|candidate| candidate == c)))
            .then_some(Reason::Fuzzy)
        })
    }
}
