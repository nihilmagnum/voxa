mod compatible;
mod credentials;
mod dictation;
mod dictionary;
mod models;
mod processing;
mod speech_model;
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
pub use models::{
    CatalogState, CloudError, CloudProvider, DEFAULT_EDITOR, Download, DownloadTarget, Editor,
    Model, ModelCatalog, ModelError, ModelId, ModelKind, ModelService, ModelSettings, ModelStore,
    Postprocessing, ProcessingPlan, RecognitionSettings, SearchMode, SpeechWeights,
};
pub use processing::{Failure, Transcription, process_recording};
pub use speech_model::{
    ErrorRate, GgufId, LanguageCode, SpeechInfo, SpeechLanguage, SpeechModel, WhisperId,
};
