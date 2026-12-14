use super::Postprocessing;
use crate::domain::{Dictionary, ResultText, ReviewReason};
use serde::{Deserialize, Serialize};

#[derive(Debug)]
pub enum Failure {
    Microphone,
    Model,
    Recognition,
    Silence,
}

#[derive(Serialize, Deserialize)]
pub struct Transcription {
    pub text: String,
    pub ending_checked_separately: bool,
}

impl From<&str> for Transcription {
    fn from(text: &str) -> Self {
        Self {
            text: text.into(),
            ending_checked_separately: false,
        }
    }
}

pub fn process_recording(
    dictionary: &Dictionary,
    recognize: impl FnOnce(&Dictionary) -> Result<Transcription, Failure>,
    postprocessing: &Postprocessing,
    revise: impl FnOnce(&str, &str) -> Option<String>,
) -> Result<ResultText, Failure> {
    let transcript = recognize(dictionary)?;
    let raw = transcript.text;
    if raw.is_empty() {
        return Err(Failure::Silence);
    }
    let result = match postprocessing {
        Postprocessing::Disabled => ResultText::without_revision(&raw, dictionary),
        Postprocessing::Unavailable => ResultText::for_review(raw, ReviewReason::Settings),
        Postprocessing::Enabled(model) => {
            let edited = revise(model, &raw);
            ResultText::prepare(raw, edited, dictionary)
        }
    };
    if transcript.ending_checked_separately {
        return Ok(result.require_ending_review());
    }
    Ok(result)
}
