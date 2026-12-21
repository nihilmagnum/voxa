mod concise;

use super::Dictionary;
use regex::Regex;
use std::{num::NonZeroU16, sync::LazyLock};

pub(crate) const CORRECTIONS: &[&[&str]] = &[&["ой"], &["точнее"], &["sorry"], &["i", "mean"]];
pub(crate) const FILLERS: &[&str] = &["ну", "э", "эм", "ээ", "um", "uh"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditMode {
    #[default]
    Gentle,
    Concise,
    Custom,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditSettings {
    mode: EditMode,
    validate: bool,
    custom_prompt: String,
    timeout_secs: Option<NonZeroU16>,
}

impl EditSettings {
    pub(crate) fn new(
        mode: EditMode,
        validate: bool,
        custom_prompt: String,
        timeout_secs: Option<NonZeroU16>,
    ) -> Option<Self> {
        if mode == EditMode::Custom && custom_prompt.trim().is_empty() {
            return None;
        }
        Some(Self {
            mode,
            validate,
            custom_prompt,
            timeout_secs,
        })
    }

    pub fn mode(&self) -> EditMode {
        self.mode
    }

    pub fn builtin_validation_enabled(&self) -> bool {
        self.validate
    }

    pub fn custom_prompt(&self) -> &str {
        &self.custom_prompt
    }

    pub(crate) fn timeout_secs(&self) -> Option<NonZeroU16> {
        self.timeout_secs
    }

    pub fn with_mode(self, mode: EditMode) -> Option<Self> {
        Self::new(mode, self.validate, self.custom_prompt, self.timeout_secs)
    }

    pub fn with_custom_prompt(self, prompt: String) -> Option<Self> {
        Self::new(EditMode::Custom, self.validate, prompt, self.timeout_secs)
    }

    pub fn with_validation(self, validate: bool) -> Self {
        Self { validate, ..self }
    }

    pub fn with_timeout(self, seconds: NonZeroU16) -> Self {
        Self {
            timeout_secs: Some(seconds),
            ..self
        }
    }

    fn should_validate(&self) -> bool {
        self.mode != EditMode::Custom && self.validate
    }
}

impl Default for EditSettings {
    fn default() -> Self {
        Self {
            mode: EditMode::default(),
            validate: true,
            custom_prompt: String::new(),
            timeout_secs: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditFailure {
    Local,
    Timeout,
    EmptyResponse,
    Rejected,
    Cloud,
    CloudAccess,
    CloudLimit,
    CredentialsUnavailable,
    KeyChange,
    Settings,
}

pub struct ResultText {
    text: String,
    edit_failure: Option<EditFailure>,
    needs_ending_review: bool,
}

impl ResultText {
    fn new(text: String) -> Self {
        Self {
            text,
            edit_failure: None,
            needs_ending_review: false,
        }
    }

    pub(crate) fn without_revision(raw: &str, dictionary: &Dictionary) -> Self {
        Self::new(dictionary.apply(raw))
    }

    pub fn prepare(
        raw: String,
        edited: Result<String, EditFailure>,
        dictionary: &Dictionary,
        editing: &EditSettings,
    ) -> Self {
        let original = || Self::without_revision(&raw, dictionary);
        let candidate = match edited {
            Ok(text) if text.trim().is_empty() => {
                return original().with_edit_failure(EditFailure::EmptyResponse);
            }
            Ok(text) => dictionary.apply(&text),
            Err(failure) => return original().with_edit_failure(failure),
        };
        if editing.should_validate() {
            let original = original();
            if !editing.mode.accepts(original.text(), &candidate) {
                return original.with_edit_failure(EditFailure::Rejected);
            }
        }
        Self::new(candidate)
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn edit_failure(&self) -> Option<EditFailure> {
        self.edit_failure
    }

    pub fn needs_ending_review(&self) -> bool {
        self.needs_ending_review
    }

    pub fn may_insert(&self) -> bool {
        !self.needs_ending_review && self.edit_failure != Some(EditFailure::Settings)
    }

    pub(crate) fn with_edit_failure(mut self, failure: EditFailure) -> Self {
        self.edit_failure = Some(failure);
        self
    }

    pub(crate) fn require_ending_review(mut self) -> Self {
        self.needs_ending_review = true;
        self
    }
}

struct Token<'a> {
    literal: &'a str,
    key: String,
    pause_before: bool,
}

impl Token<'_> {
    fn number(&self) -> bool {
        self.literal.starts_with(char::is_numeric)
    }

    fn plain_word(&self) -> bool {
        self.literal.chars().all(char::is_alphabetic)
    }

    fn match_prefix(&self, source: &[Token]) -> Option<usize> {
        if source.first()?.matches_spelling(&self.key) {
            return Some(1);
        }
        if !self.key.contains('-') || !russian_word(&self.key) {
            return None;
        }
        let mut count = 0;
        for part in self.key.split('-') {
            if !source.get(count)?.matches_spelling(part) {
                return None;
            }
            count += 1;
        }
        Some(count)
    }

    fn matches_spelling(&self, spelling: &str) -> bool {
        self.key == spelling
            || (self.key.contains('ё') || spelling.contains('ё'))
                && russian_word(&self.key)
                && !self.protected()
                && self.key.replace('ё', "е") == spelling.replace('ё', "е")
    }

    fn can_replace(&self, old: &Token, previous: Option<&Token>) -> bool {
        if old.key == "may" {
            return previous.is_some_and(|word| {
                matches!(
                    word.key.as_str(),
                    "in" | "from" | "to" | "until" | "by" | "for"
                )
            }) && matches!(
                self.key.as_str(),
                "january"
                    | "february"
                    | "march"
                    | "april"
                    | "june"
                    | "july"
                    | "august"
                    | "september"
                    | "october"
                    | "november"
                    | "december"
            );
        }
        if old.number() {
            let separators = |c: &char| !c.is_numeric();
            return self.number()
                && self
                    .literal
                    .chars()
                    .filter(separators)
                    .eq(old.literal.chars().filter(separators));
        }
        old.plain_word()
            && self.plain_word()
            && !old.protected()
            && !matches!(self.key.as_str(), "что" | "чтобы" | "that")
            && (!old.literal.starts_with(char::is_uppercase)
                || self.literal.starts_with(char::is_uppercase))
    }

    fn protected(&self) -> bool {
        const NEGATION: &[&str] = &[
            "не",
            "нет",
            "ни",
            "без",
            "никогда",
            "нельзя",
            "no",
            "not",
            "never",
            "without",
        ];
        const UNCERTAINTY: &[&str] = &[
            "вряд",
            "ли",
            "вроде",
            "бы",
            "возможно",
            "наверное",
            "кажется",
            "может",
            "пожалуй",
            "maybe",
            "perhaps",
            "probably",
            "may",
            "might",
            "could",
            "would",
            "should",
        ];
        NEGATION.contains(&self.key.as_str()) || UNCERTAINTY.contains(&self.key.as_str())
    }
}

fn russian_word(word: &str) -> bool {
    word.starts_with(is_russian_letter) && word.chars().all(|c| c == '-' || is_russian_letter(c))
}

fn is_russian_letter(c: char) -> bool {
    matches!(c, 'а'..='я' | 'ё' | 'А'..='Я' | 'Ё')
}

fn tokens(text: &str) -> Vec<Token<'_>> {
    static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"[\w.+-]+@[\w-]+(?:\.[\w-]+)+|\d+(?:[.,:/]\d+)*|/?[\p{L}_][\w'’]*(?:[./-][\w-]+)*|[!<>=+*/&|%-]+|[^\s.,…?;:«»„“”"]"#).unwrap()
    });
    let mut tokens = Vec::new();
    let mut end = 0;
    for hit in TOKEN.find_iter(text) {
        let literal = hit.as_str();
        let before = &text[..hit.start()];
        let after = &text[hit.end()..];
        if matches!(literal, "—" | "–")
            && before.ends_with(char::is_whitespace)
            && after.starts_with(char::is_whitespace)
            && before.trim_end().ends_with(is_russian_letter)
            && after.trim_start().starts_with(is_russian_letter)
        {
            continue;
        }
        let pause_before = !text[end..hit.start()].trim().is_empty();
        end = hit.end();
        if literal == "!"
            && !before.ends_with(char::is_whitespace)
            && (after.is_empty() || after.starts_with(char::is_whitespace))
        {
            continue;
        }
        // Словарь уже применён к обоим текстам. Редактору нельзя менять
        // регистр возможной единицы измерения, даже если её нет в словаре.
        let possible_unit = tokens.last().is_some_and(Token::number) && !pause_before;
        let identifier =
            literal.contains(['_', '@', '.', '/']) || literal.chars().any(char::is_numeric);
        tokens.push(Token {
            literal,
            key: if possible_unit || identifier {
                literal.to_owned()
            } else {
                literal.to_lowercase()
            },
            pause_before,
        });
    }
    tokens
}

impl EditMode {
    fn accepts(self, original: &str, edited: &str) -> bool {
        let result = tokens(edited);
        if result.is_empty() {
            return false;
        }
        let source = tokens(original);
        preserves_words(&source, &result)
            || self == Self::Concise && concise::accepts(source, &result)
    }
}

fn preserves_words(source: &[Token], result: &[Token]) -> bool {
    let mut matched = 0;
    for word in result {
        let Some(span) = (matched..source.len())
            .find_map(|i| word.match_prefix(&source[i..]).map(|len| i..i + len))
        else {
            return false;
        };
        let skipped = &source[matched..span.start];
        if !is_disfluency(&source[..matched], skipped)
            && !is_correction(&source[..matched], skipped, &source[span.start..])
        {
            return false;
        }
        matched = span.end;
    }
    is_disfluency(&source[..matched], &source[matched..])
}

fn is_disfluency(before: &[Token], skipped: &[Token]) -> bool {
    let words = skipped
        .iter()
        .filter(|word| !FILLERS.contains(&word.key.as_str()));
    repeats_suffix(before, words)
}

fn repeats_suffix<'a>(
    before: &[Token],
    words: impl DoubleEndedIterator<Item = &'a Token<'a>>,
) -> bool {
    let mut previous = before.iter().rev();
    words
        .rev()
        .all(|word| word.plain_word() && previous.next().is_some_and(|prev| prev.key == word.key))
}

fn correction_marker(words: &[Token], marker: &[&str]) -> Option<usize> {
    words.windows(marker.len()).position(|words| {
        words
            .iter()
            .map(|word| word.key.as_str())
            .eq(marker.iter().copied())
    })
}

fn is_correction(before: &[Token], skipped: &[Token], replacement: &[Token]) -> bool {
    for marker in CORRECTIONS {
        let Some(position) = correction_marker(skipped, marker) else {
            continue;
        };
        let old = &skipped[..position];
        let tail = &skipped[position + marker.len()..];
        let repeated = !tail.is_empty();
        if !repeats_suffix(before, tail.iter()) {
            return false;
        }
        let pause = skipped[position].pause_before;
        // «Точнее» бывает сравнением, а «I mean» может объяснять предыдущие слова.
        if marker == &["точнее"] && !pause && !repeated {
            return false;
        }
        if marker == &["i", "mean"]
            && !repeated
            && !(pause
                && before.last().is_some_and(|word| {
                    matches!(
                        word.key.as_str(),
                        "at" | "by" | "for" | "from" | "in" | "on" | "to" | "until"
                    )
                }))
        {
            return false;
        }
        let (old, new) = match (old, replacement) {
            ([first, rest @ ..], [next, remaining @ ..])
                if matches!(
                    (first.key.as_str(), next.key.as_str()),
                    ("во", "в") | ("в", "во")
                ) =>
            {
                (rest, remaining)
            }
            _ => (old, replacement),
        };
        return (old.len() == 1 || repeated && old.len() == 2)
            && new.len() >= old.len()
            && old
                .iter()
                .zip(new)
                .all(|(old, new)| new.can_replace(old, before.last()));
    }
    false
}
