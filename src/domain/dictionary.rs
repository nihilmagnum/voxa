use regex::{Regex, RegexBuilder};
use std::{collections::HashMap, ops::Range, sync::LazyLock};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DictionaryEntry {
    spelling: String,
    variants: Vec<String>,
}

impl DictionaryEntry {
    pub fn new(
        spelling: &str,
        variants: impl IntoIterator<Item = impl AsRef<str>>,
    ) -> Option<Self> {
        let spelling = spelling.trim();
        if spelling.is_empty() {
            return None;
        }
        let mut entry = Self {
            spelling: spelling.to_owned(),
            variants: Vec::new(),
        };
        entry.add_variants(variants);
        Some(entry)
    }

    pub fn spelling(&self) -> &str {
        &self.spelling
    }

    pub fn variants(&self) -> &[String] {
        &self.variants
    }

    fn key(&self) -> String {
        self.spelling.to_lowercase()
    }

    fn add_variants(&mut self, variants: impl IntoIterator<Item = impl AsRef<str>>) {
        for variant in variants {
            let form = variant.as_ref().trim();
            if !form.is_empty() && form != self.spelling && !self.variants.iter().any(|v| v == form)
            {
                self.variants.push(form.to_owned());
            }
        }
    }
}

#[derive(Clone, Default)]
pub struct PersonalDictionary {
    entries: Vec<DictionaryEntry>,
}

impl PersonalDictionary {
    pub fn restore(saved: impl IntoIterator<Item = DictionaryEntry>) -> Self {
        let mut entries: Vec<DictionaryEntry> = Vec::new();
        let mut positions = HashMap::<String, usize>::new();
        for entry in saved {
            let index = *positions.entry(entry.key()).or_insert(entries.len());
            if let Some(first) = entries.get_mut(index) {
                first.add_variants(entry.variants);
            } else {
                entries.push(entry);
            }
        }
        Self { entries }
    }

    pub fn entries(&self) -> &[DictionaryEntry] {
        &self.entries
    }

    pub fn save_entry(
        &mut self,
        index: Option<usize>,
        entry: DictionaryEntry,
    ) -> Result<(), DuplicateSpelling> {
        let key = entry.key();
        if self
            .entries
            .iter()
            .enumerate()
            .any(|(i, other)| Some(i) != index && other.key() == key)
        {
            return Err(DuplicateSpelling);
        }
        match index {
            Some(i) => self.entries[i] = entry,
            None => self.entries.push(entry),
        }
        Ok(())
    }

    pub fn remove(&mut self, index: usize) {
        self.entries.remove(index);
    }

    pub fn compile(&self) -> Dictionary {
        let entries = self.entries.iter().filter_map(Term::new).collect();
        Dictionary { entries }
    }
}

#[derive(Debug)]
pub struct DuplicateSpelling;

#[derive(Default)]
pub struct Dictionary {
    entries: Vec<Term>,
}

struct Term {
    spelling: String,
    pattern: Regex,
}

struct Substitution<'a> {
    range: Range<usize>,
    spelling: &'a str,
}

impl Term {
    fn new(entry: &DictionaryEntry) -> Option<Self> {
        let mut forms: Vec<_> = entry.variants.iter().map(String::as_str).collect();
        forms.push(entry.spelling());
        forms.sort_by_key(|form| std::cmp::Reverse(form.len()));
        let pattern = forms
            .into_iter()
            .map(regex::escape)
            .collect::<Vec<_>>()
            .join("|");
        Some(Self {
            spelling: entry.spelling.clone(),
            pattern: RegexBuilder::new(&pattern)
                .case_insensitive(true)
                .build()
                .ok()?,
        })
    }

    fn substitutions<'a>(&'a self, text: &'a str) -> impl Iterator<Item = Substitution<'a>> {
        self.pattern.find_iter(text).filter_map(|hit| {
            let before = &text[..hit.start()];
            let after = &text[hit.end()..];
            if before.ends_with(is_identifier)
                || after.starts_with(is_identifier)
                || before.trim_end().ends_with(char::is_numeric)
                    && is_unit(hit.as_str())
                    && hit.as_str().to_lowercase() == self.spelling.to_lowercase()
            {
                return None;
            }
            Some(Substitution {
                range: hit.range(),
                spelling: &self.spelling,
            })
        })
    }
}

impl Dictionary {
    pub fn terms(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|term| term.spelling.as_str())
    }

    pub fn apply(&self, text: &str) -> String {
        let mut matches: Vec<_> = self
            .entries
            .iter()
            .flat_map(|term| term.substitutions(text))
            .collect();
        matches.sort_by_key(|hit| (hit.range.start, std::cmp::Reverse(hit.range.end)));
        let mut result = String::with_capacity(text.len());
        let mut start = 0;
        for hit in matches {
            if hit.range.start < start {
                continue;
            }
            result.push_str(&text[start..hit.range.start]);
            result.push_str(hit.spelling);
            start = hit.range.end;
        }
        result.push_str(&text[start..]);
        result
    }
}

fn is_identifier(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '#' | '+' | '@' | '/')
}

// Регистр меняет величину (мВт и МВт) или единицу (Mb и MB).
fn is_unit(word: &str) -> bool {
    static SYMBOL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)^(?:[kmgtpezyкмгтпэзи]i?|[µμunfpdcнпфдамс]|мк|da)?",
            r"(?:b|bit|byte|s|m|g|l|wh?|v|a|j|hz|pa|б|бит|байт|с|м|г|л|втч?|в|а|дж|гц|па)$"
        ))
        .unwrap()
    });
    SYMBOL.is_match(word)
}
