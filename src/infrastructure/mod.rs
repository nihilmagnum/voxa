mod audio;
mod child;
mod dictionary_store;
mod editor;
mod focus;
#[cfg(feature = "vulkan")]
mod gpu;
pub mod hotkeys;
mod microphone;
mod model_store;
mod ollama;
mod processor;
mod recorder;
mod runtime;
mod speech;
mod whisper_models;

pub use audio::Audio;
pub use dictionary_store::DictionaryFile;
pub use editor::revise;
pub use focus::Focus;
pub use model_store::LocalModels;
pub use recorder::{LocalRecorder, Probe};
pub use runtime::{disable_crash_dumps, initialize_process};
pub use speech::Whisper;
