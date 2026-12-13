mod editor;
pub use editor::revise;
mod speech;
pub use speech::Whisper;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    Hold,
    Toggle,
}

#[derive(Default)]
pub enum DictationService {
    #[default]
    Idle,
    Recording(Shortcut),
    Processing,
    Ready(String),
}

pub struct Recording;

pub enum ResultText {
    Original(String),
    Edited(String),
}

impl Recording {
    pub fn transcribed(self, text: String) -> ResultText {
        ResultText::Original(text)
    }
}

impl ResultText {
    pub fn edit(self, revise: impl FnOnce(&str) -> Option<String>) -> Self {
        match revise(self.text()) {
            Some(text) if preserves_words(self.text(), &text) => Self::Edited(text),
            _ => self,
        }
    }

    pub fn text(&self) -> &str {
        match self {
            Self::Original(text) | Self::Edited(text) => text,
        }
    }

    pub fn may_insert(&self) -> bool {
        matches!(self, Self::Edited(_))
    }

    pub fn spell(self, dictionary: &[String]) -> Self {
        let Self::Edited(mut text) = self else {
            return self;
        };
        for word in dictionary {
            if let Ok(pattern) = regex::Regex::new(&format!(r"(?i)\b{}\b", regex::escape(word))) {
                text = pattern
                    .replace_all(&text, regex::NoExpand(word))
                    .into_owned();
            }
        }
        Self::Edited(text)
    }
}

fn preserves_words(original: &str, edited: &str) -> bool {
    let words = |s: &str| {
        s.split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_lowercase)
            .collect::<Vec<_>>()
    };
    let source = words(original);
    let result = words(edited);
    let protected = |word: &&String| {
        matches!(
            word.as_str(),
            "не" | "нет"
                | "ни"
                | "вроде"
                | "кажется"
                | "пожалуй"
                | "not"
                | "no"
                | "never"
                | "maybe"
                | "perhaps"
                | "t"
        )
    };
    let mut remaining = source.iter();
    !result.is_empty()
        && source
            .iter()
            .filter(protected)
            .eq(result.iter().filter(protected))
        && result
            .iter()
            .all(|word| remaining.any(|input| input == word))
}

impl DictationService {
    pub fn press(&mut self, shortcut: Shortcut) -> Option<Recording> {
        if matches!(self, Self::Recording(Shortcut::Toggle)) && shortcut == Shortcut::Toggle {
            return self.stop();
        }
        if matches!(self, Self::Idle | Self::Ready(_)) {
            *self = Self::Recording(shortcut);
        }
        None
    }

    pub fn release(&mut self, shortcut: Shortcut) -> Option<Recording> {
        if matches!(self, Self::Recording(Shortcut::Hold)) && shortcut == Shortcut::Hold {
            return self.stop();
        }
        None
    }

    fn stop(&mut self) -> Option<Recording> {
        *self = Self::Processing;
        Some(Recording)
    }

    pub fn display(&mut self, result: ResultText) {
        let (ResultText::Original(text) | ResultText::Edited(text)) = result;
        *self = Self::Ready(text);
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Ready(text) => Some(text),
            _ => None,
        }
    }

    pub fn copy(&self, copy: impl FnOnce(&str)) {
        if let Some(text) = self.text() {
            copy(text);
        }
    }
}
