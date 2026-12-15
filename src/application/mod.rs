mod compatible;
mod credentials;
mod dictation;
mod dictionary;
mod models;
mod processing;
pub use crate::domain::DictionaryEntry;
pub(crate) use compatible::KeySlot;
pub use compatible::{ApiBase, CompatibleEditor, ServerKey, ServerModelId};
pub use credentials::{ApiKeys, ConnectionError, KeyAccount};
pub use dictation::{
    DictationService, Event, Insertion, InsertionAttempt, InsertionOutcome, ProcessingStage,
    Recorder, RestoreFailure, ShortcutBinding, View,
};
pub(crate) use dictionary::parse_entries;
pub use dictionary::{DictionaryError, DictionaryService, DictionaryStore, parse_dictionary};
pub(crate) use models::ModelId;
pub use models::{
    CatalogState, CloudError, CloudProvider, DEFAULT_EDITOR, Download, Editor, Model, ModelCatalog,
    ModelError, ModelKind, ModelService, ModelSettings, ModelStore, Postprocessing, ProcessingPlan,
};
pub use processing::{Failure, Transcription, process_recording};
