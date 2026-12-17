mod dictation;
mod dictionary;
mod revision;

pub use dictation::{Action, Capture, Delivery, Dictation, Shortcut};
pub use dictionary::{Dictionary, DictionaryEntry, PersonalDictionary};
pub(crate) use revision::{CORRECTIONS, FILLERS};
pub use revision::{EditFailure, EditMode, EditSettings, ResultText};
