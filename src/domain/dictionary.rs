use regex::{Regex, RegexBuilder};
use std::{ops::Range, sync::LazyLock};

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
    fn new<'a>(spelling: &'a str, variants: impl Iterator<Item = &'a str>) -> Option<Self> {
        if spelling.is_empty() {
            return None;
        }
        let mut forms = variants.filter(|s| !s.is_empty()).collect::<Vec<_>>();
        forms.push(spelling);
        forms.sort_by_key(|form| std::cmp::Reverse(form.len()));
        let pattern = forms
            .into_iter()
            .map(regex::escape)
            .collect::<Vec<_>>()
            .join("|");
        Some(Self {
            spelling: spelling.to_owned(),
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
    pub fn add<'a>(&mut self, spelling: &'a str, variants: impl Iterator<Item = &'a str>) {
        if let Some(term) = Term::new(spelling, variants) {
            self.entries.push(term);
        }
    }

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
