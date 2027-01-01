use serde::{Deserialize, Serialize};

const LEGACY_GIGAAM: &str = "gigaam-v4-e2e-rnnt";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum SpeechModel {
    Whisper(WhisperId),
    Gguf(GgufId),
}

impl Default for SpeechModel {
    fn default() -> Self {
        Self::Whisper(WhisperId("large-v3".into()))
    }
}

impl SpeechModel {
    pub fn name(&self) -> &str {
        match self {
            Self::Whisper(id) => id.as_str(),
            Self::Gguf(id) => id.as_str(),
        }
    }
}

impl TryFrom<String> for SpeechModel {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let value = if value == LEGACY_GIGAAM {
            format!("{value}-F16.gguf")
        } else {
            value
        };
        GgufId::parse(&value)
            .map(Self::Gguf)
            .or_else(|| WhisperId::parse(&value).map(Self::Whisper))
            .ok_or("Invalid speech model ID")
    }
}

impl From<SpeechModel> for String {
    fn from(model: SpeechModel) -> Self {
        model.name().to_owned()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WhisperId(String);

impl WhisperId {
    pub(crate) fn parse(id: &str) -> Option<Self> {
        let valid = id != LEGACY_GIGAAM
            && id.starts_with(|c: char| c.is_ascii_alphanumeric())
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
        valid.then(|| Self(id.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GgufId(String);

impl GgufId {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        if let Some((repo, filename)) = value.rsplit_once('/') {
            return Self::from_hub(repo, filename);
        }
        Self::valid_filename(value).then(|| Self(value.into()))
    }

    pub(crate) fn from_hub(repository: &str, filename: &str) -> Option<Self> {
        let (owner, name) = repository.split_once('/')?;
        (Self::valid_component(owner)
            && Self::valid_component(name)
            && Self::valid_filename(filename))
        .then(|| Self(format!("{repository}/{filename}")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn filename(&self) -> &str {
        self.0.rsplit('/').next().unwrap()
    }

    pub fn repository(&self) -> Option<&str> {
        self.0.rsplit_once('/').map(|(repo, _)| repo)
    }

    fn valid_filename(filename: &str) -> bool {
        filename
            .strip_suffix(".gguf")
            .is_some_and(Self::valid_component)
            && filename.len() <= 255
    }

    fn valid_component(value: &str) -> bool {
        value.len() <= 255
            && value.starts_with(|c: char| c.is_ascii_alphanumeric())
            && value
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
    }
}

#[derive(Clone)]
pub struct SpeechInfo {
    pub repository: String,
    pub benchmark_repository: Option<String>,
    pub(crate) rank: Option<usize>,
    pub languages: Vec<SpeechLanguage>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct LanguageCode(String);

impl LanguageCode {
    pub fn parse(code: &str) -> Option<Self> {
        if !(2..=3).contains(&code.len()) || !code.bytes().all(|c| c.is_ascii_lowercase()) {
            return None;
        }
        Some(Self(if code == "jw" { "jv" } else { code }.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn aliases(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.as_str()).chain((self.as_str() == "jv").then_some("jw"))
    }
}

impl TryFrom<String> for LanguageCode {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value).ok_or("Invalid language code")
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SpeechLanguage {
    pub code: LanguageCode,
    pub error_rate: Option<ErrorRate>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum ErrorRate {
    Words(f64),
    Characters(f64),
}
