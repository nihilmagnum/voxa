use super::{Editor, Postprocessing};
use crate::domain::{Dictionary, EditFailure, EditSettings, ResultText};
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
    revise: impl FnOnce(&Editor, &EditSettings, &str) -> Result<String, EditFailure>,
) -> Result<ResultText, Failure> {
    let transcript = recognize(dictionary)?;
    let raw = transcript.text;
    if raw.is_empty() {
        return Err(Failure::Silence);
    }
    let result = match postprocessing {
        Postprocessing::Disabled => ResultText::without_revision(&raw, dictionary),
        Postprocessing::Unavailable(failure) => {
            ResultText::without_revision(&raw, dictionary).with_edit_failure(*failure)
        }
        Postprocessing::Enabled { editor, editing } => {
            let edited = revise(editor, editing, &raw);
            ResultText::prepare(raw, edited, dictionary, editing)
        }
    };
    if transcript.ending_checked_separately {
        return Ok(result.require_ending_review());
    }
    Ok(result)
}
