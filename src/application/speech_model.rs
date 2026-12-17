use serde::{Deserialize, Serialize};

const GIGAAM_V4: &str = "gigaam-v4-e2e-rnnt";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum SpeechModel {
    Whisper(WhisperId),
    GigaAmV4,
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
            Self::GigaAmV4 => GIGAAM_V4,
        }
    }
}

impl TryFrom<String> for SpeechModel {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value == GIGAAM_V4 {
            return Ok(Self::GigaAmV4);
        }
        WhisperId::parse(&value)
            .map(Self::Whisper)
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
        let valid = id != GIGAAM_V4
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
