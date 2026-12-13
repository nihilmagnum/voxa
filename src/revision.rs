use crate::Dictionary;

pub enum ResultText {
    Original(String),
    Edited(String),
}

impl ResultText {
    pub(crate) fn prepare(
        raw: String,
        dictionary: &Dictionary,
        revise: impl FnOnce(&str) -> Option<String>,
    ) -> Self {
        match revise(&raw) {
            Some(text) if preserves_words(&raw, &text) => Self::Edited(dictionary.apply(text)),
            _ => Self::Original(raw),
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
}

fn preserves_words(original: &str, edited: &str) -> bool {
    let source = original.to_lowercase();
    let result = edited.to_lowercase();
    let source = words(&source);
    let result = words(&result);
    if result.is_empty() {
        return false;
    }
    let mut matched = 0;
    for word in result {
        let Some(gap) = source[matched..].iter().position(|&input| input == word) else {
            return false;
        };
        let next = matched + gap;
        if !allowed_omission(&source[..matched], &source[matched..next], true) {
            return false;
        }
        matched = next + 1;
    }
    allowed_omission(&source[..matched], &source[matched..], false)
}

fn words(text: &str) -> Vec<&str> {
    text.split(|c: char| !c.is_alphanumeric() && !matches!(c, '\'' | '’' | '+' | '#'))
        .filter(|word| !word.is_empty())
        .collect()
}

fn allowed_omission(before: &[&str], skipped: &[&str], followed_by_word: bool) -> bool {
    let filler = |w: &&str| matches!(*w, "ну" | "э" | "эм" | "ээ" | "um" | "uh");
    let omission: Vec<_> = skipped.iter().copied().filter(|w| !filler(w)).collect();
    if omission.is_empty() || before.ends_with(&omission) {
        return true;
    }
    // При явном самоисправлении говорящий может повторить предлог.
    let [old, marker, repeated @ ..] = omission.as_slice() else {
        return false;
    };
    followed_by_word
        && matches!(*marker, "ой" | "точнее" | "sorry")
        && !matches!(
            *old,
            "не" | "нет" | "ни" | "вроде" | "кажется" | "not" | "no" | "never" | "maybe"
        )
        && before.ends_with(repeated)
}
