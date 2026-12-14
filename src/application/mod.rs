mod dictation;
mod dictionary;
mod models;
mod processing;
pub use dictation::{DictationService, Event, Insertion, Recorder, ShortcutBinding, View};
pub use dictionary::{DictionaryError, DictionaryService, DictionaryStore, parse_dictionary};
pub(crate) use models::ModelId;
pub use models::{
    DEFAULT_EDITOR, Download, Model, ModelError, ModelKind, ModelService, ModelSettings,
    ModelStore, Postprocessing, ProcessingPlan,
};
pub use processing::{Failure, Transcription, process_recording};
