use async_channel::{Receiver, Sender};
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, sync::Arc, thread};

pub const DEFAULT_EDITOR: &str = "qwen3.5:9b";
const DEFAULT_WHISPER: &str = "large-v3";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModelSettings {
    whisper: String,
    editor: String,
    postprocessing: bool,
}

impl Default for ModelSettings {
    fn default() -> Self {
        Self {
            whisper: DEFAULT_WHISPER.into(),
            editor: DEFAULT_EDITOR.into(),
            postprocessing: true,
        }
    }
}

impl ModelSettings {
    pub fn selected(&self, kind: ModelKind) -> &str {
        match kind {
            ModelKind::Whisper => &self.whisper,
            ModelKind::Editor => &self.editor,
        }
    }

    pub fn enabled_editor(&self) -> Option<&str> {
        self.postprocessing.then_some(&self.editor)
    }

    fn select(&mut self, model: &Model) -> Result<(), ModelError> {
        if !model.installed {
            return Err(ModelError::NotInstalled);
        }
        match &model.id {
            ModelId::Whisper(name) => self.whisper = (*name).into(),
            ModelId::Editor(tag) => self.editor.clone_from(tag),
        }
        Ok(())
    }
}

pub enum Postprocessing {
    Disabled,
    Unavailable,
    Enabled(String),
}

pub struct ProcessingPlan {
    pub path: String,
    pub postprocessing: Postprocessing,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ModelKind {
    Whisper,
    Editor,
}

pub(crate) enum ModelId {
    Whisper(&'static str),
    Editor(String),
}

pub struct Model {
    pub(crate) id: ModelId,
    pub bytes: u64,
    pub(crate) installed: bool,
}

impl Model {
    pub fn name(&self) -> &str {
        match &self.id {
            ModelId::Whisper(name) => name,
            ModelId::Editor(tag) => tag,
        }
    }

    pub fn installed(&self) -> bool {
        self.installed
    }
}

#[derive(Debug)]
pub enum ModelError {
    Settings,
    NotInstalled,
    Ollama,
    Download,
    Storage,
    Checksum,
}

pub enum Download {
    Progress(u8),
    Finished(Result<(), ModelError>),
}

pub trait ModelStore: Send + Sync {
    fn load(&self) -> Result<ModelSettings, ModelError>;
    fn whisper_path(&self, id: &str) -> Option<String>;
    fn save(&self, settings: &ModelSettings) -> Result<(), ModelError>;
    fn list(&self, kind: ModelKind) -> Result<Vec<Model>, ModelError>;
    fn download(
        &self,
        kind: ModelKind,
        id: &str,
        updates: &Sender<Download>,
    ) -> Result<(), ModelError>;
}

pub struct ModelService {
    store: Arc<dyn ModelStore>,
    settings: RefCell<Option<ModelSettings>>,
    pub whisper_override: Option<String>,
}

impl ModelService {
    pub fn open(store: impl ModelStore + 'static, whisper_override: Option<String>) -> Self {
        Self {
            settings: RefCell::new(store.load().ok()),
            store: Arc::new(store),
            whisper_override,
        }
    }

    pub fn settings(&self) -> Option<ModelSettings> {
        self.settings.borrow().clone()
    }

    pub fn whisper_path(&self) -> Option<String> {
        self.whisper_override.clone().or_else(|| {
            let settings = self.settings.borrow();
            self.store
                .whisper_path(settings.as_ref().map_or(DEFAULT_WHISPER, |s| &s.whisper))
        })
    }

    pub fn plan(&self) -> Option<ProcessingPlan> {
        let postprocessing = match self.settings() {
            None => Postprocessing::Unavailable,
            Some(settings) if settings.postprocessing => Postprocessing::Enabled(settings.editor),
            Some(_) => Postprocessing::Disabled,
        };
        Some(ProcessingPlan {
            path: self.whisper_path()?,
            postprocessing,
        })
    }

    pub fn select(&self, model: &Model) -> Result<(), ModelError> {
        let mut settings = self.settings().ok_or(ModelError::Settings)?;
        settings.select(model)?;
        self.save(settings)
    }

    pub fn set_postprocessing(&self, enabled: bool) -> Result<(), ModelError> {
        let mut settings = self.settings().ok_or(ModelError::Settings)?;
        settings.postprocessing = enabled;
        self.save(settings)
    }

    fn save(&self, settings: ModelSettings) -> Result<(), ModelError> {
        self.store.save(&settings)?;
        self.settings.replace(Some(settings));
        Ok(())
    }

    pub async fn list(&self, kind: ModelKind) -> Result<Vec<Model>, ModelError> {
        let store = self.store.clone();
        let (sender, receiver) = async_channel::bounded(1);
        thread::spawn(move || {
            let _ = sender.send_blocking(store.list(kind));
        });
        receiver.recv().await.map_err(|_| ModelError::Download)?
    }

    pub fn download(&self, kind: ModelKind, id: String) -> Receiver<Download> {
        let store = self.store.clone();
        let (sender, receiver) = async_channel::unbounded();
        thread::spawn(move || {
            let result = store.download(kind, &id, &sender);
            let _ = sender.send_blocking(Download::Finished(result));
        });
        receiver
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{application::process_recording, domain::Dictionary};

    struct UnreadableSettings;

    impl ModelStore for UnreadableSettings {
        fn load(&self) -> Result<ModelSettings, ModelError> {
            Err(ModelError::Settings)
        }

        fn save(&self, _: &ModelSettings) -> Result<(), ModelError> {
            panic!("Cannot overwrite unreadable settings")
        }

        fn whisper_path(&self, _: &str) -> Option<String> {
            Some("/models/whisper.bin".into())
        }

        fn list(&self, _: ModelKind) -> Result<Vec<Model>, ModelError> {
            unreachable!()
        }

        fn download(&self, _: ModelKind, _: &str, _: &Sender<Download>) -> Result<(), ModelError> {
            unreachable!()
        }
    }

    #[test]
    fn unreadable_settings_allow_manual_copy_only() {
        let models = ModelService::open(UnreadableSettings, None);
        let plan = models.plan().unwrap();
        let result = process_recording(
            &Dictionary::default(),
            |_| Ok("Привет".into()),
            &plan.postprocessing,
            |_, _| panic!("Unexpected Ollama request"),
        )
        .unwrap();
        assert_eq!(result.text(), "Привет");
        assert!(!result.may_insert());
        assert!(models.set_postprocessing(false).is_err());
    }

    #[test]
    fn only_installed_models_change_their_own_selection() {
        let mut settings = ModelSettings::default();
        let mut model = Model {
            id: ModelId::Whisper("tiny"),
            bytes: 42,
            installed: false,
        };
        assert!(matches!(
            settings.select(&model),
            Err(ModelError::NotInstalled)
        ));
        assert_eq!(settings.whisper, DEFAULT_WHISPER);
        model.installed = true;
        settings.select(&model).unwrap();
        assert_eq!(settings.whisper, "tiny");
        assert_eq!(settings.editor, DEFAULT_EDITOR);
    }
}
