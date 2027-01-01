use super::{
    ApiBase, ApiKeys, CompatibleEditor, ConnectionError, KeyAccount, ServerKey, ServerModelId,
    SpeechModel,
};
use crate::domain::{EditFailure, EditMode, EditSettings};
use async_channel::{Receiver, Sender};
use futures_lite::future::BoxedLocal;
use serde::{Deserialize, Serialize};
use std::{
    cell::{Cell, RefCell},
    cmp::Reverse,
    collections::HashSet,
    num::NonZeroU16,
    sync::Arc,
    thread,
    time::Duration,
};

pub const DEFAULT_EDITOR: &str = "qwen3.5:9b";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CloudProvider {
    OpenAI,
    Anthropic,
}

impl CloudProvider {
    pub const ALL: [Self; 2] = [Self::OpenAI, Self::Anthropic];

    pub fn name(self) -> &'static str {
        match self {
            Self::OpenAI => "OpenAI",
            Self::Anthropic => "Claude",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Editor {
    Ollama(String),
    Cloud {
        provider: CloudProvider,
        model: String,
    },
    Compatible(CompatibleEditor),
}

impl From<&str> for Editor {
    fn from(tag: &str) -> Self {
        Self::Ollama(tag.to_owned())
    }
}

impl Editor {
    pub(crate) fn edit_timeout(&self, editing: &EditSettings) -> Duration {
        let seconds = match editing.timeout_secs() {
            Some(seconds) => seconds.get(),
            None => match self {
                Self::Ollama(_) => 180,
                Self::Cloud { .. } | Self::Compatible(_) => 90,
            },
        };
        Duration::from_secs(seconds.into())
    }

    pub fn provider(&self) -> Option<CloudProvider> {
        match self {
            Self::Ollama(_) | Self::Compatible(_) => None,
            Self::Cloud { provider, .. } => Some(*provider),
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Ollama(tag) => tag,
            Self::Cloud { model, .. } => model,
            Self::Compatible(server) => server.model.as_str(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchMode {
    #[default]
    Greedy,
    Beam,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecognitionSettings {
    pub search: SearchMode,
    pub vad: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "EditMode", rename_all = "snake_case")]
enum SavedEditMode {
    Gentle,
    Concise,
    Custom,
}

#[derive(Serialize, Deserialize)]
struct SavedEditSettings {
    #[serde(default, with = "SavedEditMode")]
    edit_mode: EditMode,
    #[serde(default = "default_edit_validation")]
    validate_edits: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    custom_prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    edit_timeout_secs: Option<NonZeroU16>,
}

fn default_edit_validation() -> bool {
    EditSettings::default().builtin_validation_enabled()
}

impl SavedEditSettings {
    fn serialize<S: serde::Serializer>(
        editing: &EditSettings,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        Self {
            edit_mode: editing.mode(),
            validate_edits: editing.builtin_validation_enabled(),
            custom_prompt: editing.custom_prompt().to_owned(),
            edit_timeout_secs: editing.timeout_secs(),
        }
        .serialize(serializer)
    }

    fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<EditSettings, D::Error> {
        let saved: Self = Deserialize::deserialize(deserializer)?;
        EditSettings::new(
            saved.edit_mode,
            saved.validate_edits,
            saved.custom_prompt,
            saved.edit_timeout_secs,
        )
        .ok_or_else(|| serde::de::Error::custom("Missing custom editing prompt"))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModelSettings {
    #[serde(alias = "whisper")]
    speech: SpeechModel,
    #[serde(default)]
    recognition: RecognitionSettings,
    editor: Editor,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    inactive_server: Option<CompatibleEditor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending_key_removal: Option<ServerKey>,
    postprocessing: bool,
    #[serde(flatten, with = "SavedEditSettings")]
    pub editing: EditSettings,
}

impl Default for ModelSettings {
    fn default() -> Self {
        Self {
            speech: SpeechModel::default(),
            recognition: RecognitionSettings::default(),
            editor: DEFAULT_EDITOR.into(),
            inactive_server: None,
            pending_key_removal: None,
            postprocessing: true,
            editing: EditSettings::default(),
        }
    }
}

impl ModelSettings {
    pub fn speech(&self) -> &SpeechModel {
        &self.speech
    }

    pub fn editor(&self) -> &Editor {
        &self.editor
    }

    pub fn edit_timeout(&self) -> Duration {
        self.editor.edit_timeout(&self.editing)
    }

    pub fn enabled_editor(&self) -> Option<&Editor> {
        self.postprocessing.then_some(&self.editor)
    }

    pub fn server(&self) -> Option<&CompatibleEditor> {
        match &self.editor {
            Editor::Compatible(server) => Some(server),
            _ => self.inactive_server.as_ref(),
        }
    }

    pub fn pending_key_removal(&self) -> Option<&ApiBase> {
        self.pending_key_removal.as_ref().map(|key| &key.base_url)
    }

    pub fn local_selection(&self, kind: ModelKind) -> Option<&str> {
        match kind {
            ModelKind::Speech => Some(self.speech.name()),
            ModelKind::Editor if matches!(self.editor, Editor::Ollama(_)) => {
                Some(self.editor.name())
            }
            ModelKind::Editor => None,
        }
    }

    fn change_editor(&mut self, editor: Editor) {
        let previous = std::mem::replace(&mut self.editor, editor);
        if matches!(self.editor, Editor::Compatible(_)) {
            self.inactive_server = None;
        } else if let Editor::Compatible(server) = previous {
            self.inactive_server = Some(server);
        }
    }

    fn disable_editor(&mut self) {
        self.change_editor(DEFAULT_EDITOR.into());
        self.postprocessing = false;
    }

    fn set_postprocessing(&mut self, enabled: bool) {
        self.postprocessing = enabled;
    }

    fn stage_key(&mut self, key: ServerKey) {
        self.pending_key_removal = Some(key);
    }

    fn select_server(&mut self, server: CompatibleEditor) {
        self.pending_key_removal = self
            .server()
            .and_then(CompatibleEditor::key)
            .filter(|old| Some(old) != server.key().as_ref());
        self.change_editor(Editor::Compatible(server));
    }

    fn forget_server(&mut self) {
        self.pending_key_removal = self.server().and_then(CompatibleEditor::key);
        if matches!(self.editor, Editor::Compatible(_)) {
            self.disable_editor();
        }
        self.inactive_server = None;
    }

    fn confirm_key_removal(&mut self) {
        self.pending_key_removal = None;
    }

    fn select(&mut self, model: &Model) -> Result<(), ModelError> {
        if !model.installed {
            return Err(ModelError::NotInstalled);
        }
        match &model.id {
            ModelId::Speech(model) => self.speech.clone_from(model),
            ModelId::Editor(tag) => self.change_editor(Editor::Ollama(tag.clone())),
        }
        Ok(())
    }
}

pub enum Postprocessing {
    Disabled,
    Unavailable(EditFailure),
    Enabled {
        editor: Editor,
        editing: EditSettings,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum SpeechWeights {
    Whisper(String),
    Gguf(String),
}

impl SpeechWeights {
    pub fn path(&self) -> &str {
        match self {
            Self::Whisper(path) | Self::Gguf(path) => path,
        }
    }
}

pub struct ProcessingPlan {
    pub weights: SpeechWeights,
    pub recognition: RecognitionSettings,
    pub postprocessing: Postprocessing,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ModelKind {
    Speech,
    Editor,
}

#[derive(Clone)]
pub enum ModelId {
    Speech(SpeechModel),
    Editor(String),
}

#[derive(Clone)]
pub struct Model {
    pub(crate) id: ModelId,
    pub bytes: u64,
    pub(crate) installed: bool,
    pub speech_info: Option<super::SpeechInfo>,
    pub(crate) family_updated_at: Option<i64>,
}

pub enum CatalogState {
    Updating,
    Ready,
    Cached,
    Unavailable,
    OllamaUnavailable,
}

pub struct ModelCatalog {
    pub models: Vec<Model>,
    pub state: CatalogState,
}

impl ModelCatalog {
    pub fn sort_for_selection(&mut self, selected: Option<&str>) {
        self.models.sort_by_key(|model| {
            (
                !model.is_selected(selected),
                !model.installed,
                model.speech_rank().unwrap_or(usize::MAX),
                Reverse(model.family_updated_at),
            )
        });
    }
}

impl Model {
    pub fn id(&self) -> &ModelId {
        &self.id
    }

    pub fn name(&self) -> &str {
        match &self.id {
            ModelId::Speech(model) => model.name(),
            ModelId::Editor(tag) => tag,
        }
    }

    pub fn installed(&self) -> bool {
        self.installed
    }

    pub fn shown_by_default(&self) -> bool {
        self.installed || self.speech_rank().is_none_or(|rank| rank <= 30)
    }

    pub fn download_target(&self) -> DownloadTarget {
        DownloadTarget::Model(self.id.clone())
    }

    pub fn is_selected(&self, selected: Option<&str>) -> bool {
        self.installed && Some(self.name()) == selected
    }

    fn speech_rank(&self) -> Option<usize> {
        self.speech_info.as_ref()?.rank
    }
}

#[derive(Debug)]
pub enum ModelError {
    Settings,
    NotInstalled,
    Incompatible,
    Download,
    Storage,
    Checksum,
}

#[derive(Debug, PartialEq, Eq)]
pub enum CloudError {
    Keyring,
    Timeout,
    Access,
    Limit,
    Unavailable,
    NoModels,
    Superseded,
}

pub enum Download {
    Progress(u8),
    Finished(Result<(), ModelError>),
}

pub enum DownloadTarget {
    Model(ModelId),
    Vad,
}

pub trait ModelStore: Send + Sync {
    fn load(&self) -> Result<ModelSettings, ModelError>;
    fn speech_weights(&self, model: &SpeechModel) -> Option<SpeechWeights>;
    fn vad_download_size(&self) -> Option<u64>;
    fn save(&self, settings: &ModelSettings) -> Result<(), ModelError>;
    fn list(&self, kind: ModelKind, preview: &dyn Fn(Vec<Model>)) -> ModelCatalog;
    fn cloud_models(
        &self,
        provider: CloudProvider,
        key: Option<String>,
    ) -> BoxedLocal<Result<Option<Vec<String>>, CloudError>>;
    fn download(
        &self,
        target: DownloadTarget,
        updates: &Sender<Download>,
    ) -> Result<(), ModelError>;
}

pub struct ModelService {
    store: Arc<dyn ModelStore>,
    keys: Box<dyn ApiKeys>,
    saving_keys: RefCell<HashSet<CloudProvider>>,
    revision: Cell<u64>,
    settings: RefCell<Option<ModelSettings>>,
    pub whisper_override: Option<String>,
}

impl ModelService {
    pub fn open(
        store: impl ModelStore + 'static,
        keys: impl ApiKeys + 'static,
        whisper_override: Option<String>,
    ) -> Self {
        Self {
            settings: RefCell::new(store.load().ok()),
            store: Arc::new(store),
            keys: Box::new(keys),
            saving_keys: RefCell::default(),
            revision: Cell::default(),
            whisper_override,
        }
    }

    pub fn settings(&self) -> Option<ModelSettings> {
        self.settings.borrow().clone()
    }

    pub fn saved_server(&self) -> Option<CompatibleEditor> {
        self.settings.borrow().as_ref()?.server().cloned()
    }

    pub fn speech_weights(&self) -> Option<SpeechWeights> {
        self.whisper_override
            .clone()
            .map(SpeechWeights::Whisper)
            .or_else(|| {
                let settings = self.settings.borrow();
                match settings.as_ref() {
                    Some(settings) => self.store.speech_weights(settings.speech()),
                    None => self.store.speech_weights(&SpeechModel::default()),
                }
            })
    }

    pub fn begin_dictation(&self) -> Option<ProcessingPlan> {
        self.revision.update(|n| n + 1);
        let weights = self.speech_weights()?;
        let mut recognition = self.recognition();
        recognition.vad = recognition.vad && self.vad_download_size().is_none();
        let postprocessing = match self.settings() {
            None => Postprocessing::Unavailable(EditFailure::Settings),
            Some(settings) if !settings.postprocessing => Postprocessing::Disabled,
            Some(settings)
                if settings
                    .editor
                    .provider()
                    .is_some_and(|p| self.saving_keys.borrow().contains(&p)) =>
            {
                Postprocessing::Unavailable(EditFailure::KeyChange)
            }
            Some(settings) => Postprocessing::Enabled {
                editor: settings.editor,
                editing: settings.editing,
            },
        };
        Some(ProcessingPlan {
            weights,
            recognition,
            postprocessing,
        })
    }

    pub fn vad_download_size(&self) -> Option<u64> {
        self.store.vad_download_size()
    }

    pub fn recognition(&self) -> RecognitionSettings {
        self.settings
            .borrow()
            .as_ref()
            .map(|settings| settings.recognition)
            .unwrap_or_default()
    }

    pub fn set_recognition(&self, recognition: RecognitionSettings) -> Result<(), ModelError> {
        let mut settings = self.settings().ok_or(ModelError::Settings)?;
        settings.recognition = recognition;
        self.save(settings)
    }

    pub fn select(&self, model: &Model) -> Result<(), ModelError> {
        let mut settings = self.settings().ok_or(ModelError::Settings)?;
        settings.select(model)?;
        self.save(settings)
    }

    pub fn set_postprocessing(&self, enabled: bool) -> Result<(), ModelError> {
        let mut settings = self.settings().ok_or(ModelError::Settings)?;
        settings.set_postprocessing(enabled);
        self.save(settings)
    }

    pub fn set_edit_mode(&self, mode: EditMode) -> Result<(), ModelError> {
        let mut settings = self.settings().ok_or(ModelError::Settings)?;
        settings.editing = settings
            .editing
            .with_mode(mode)
            .ok_or(ModelError::Settings)?;
        self.save(settings)
    }

    pub fn set_custom_prompt(&self, prompt: String) -> Result<(), ModelError> {
        let mut settings = self.settings().ok_or(ModelError::Settings)?;
        settings.editing = settings
            .editing
            .with_custom_prompt(prompt)
            .ok_or(ModelError::Settings)?;
        self.save(settings)
    }

    pub fn set_edit_validation(&self, enabled: bool) -> Result<(), ModelError> {
        let mut settings = self.settings().ok_or(ModelError::Settings)?;
        settings.editing = settings.editing.with_validation(enabled);
        self.save(settings)
    }

    pub fn set_edit_timeout(&self, seconds: NonZeroU16) -> Result<(), ModelError> {
        let mut settings = self.settings().ok_or(ModelError::Settings)?;
        settings.editing = settings.editing.with_timeout(seconds);
        self.save(settings)
    }

    pub fn select_cloud(&self, provider: CloudProvider, model: String) -> Result<(), ModelError> {
        let mut settings = self.settings().ok_or(ModelError::Settings)?;
        settings.change_editor(Editor::Cloud { provider, model });
        self.save(settings)
    }

    pub fn cloud_models(
        &self,
        provider: CloudProvider,
    ) -> BoxedLocal<Result<Option<Vec<String>>, CloudError>> {
        self.store.cloud_models(provider, None)
    }

    pub async fn connect_cloud(
        &self,
        provider: CloudProvider,
        key: String,
    ) -> Result<Vec<String>, CloudError> {
        let revision = self.revision.get();
        let key = key.trim().to_owned();
        let models = self
            .store
            .cloud_models(provider, Some(key.clone()))
            .await?
            .ok_or(CloudError::NoModels)?;
        if self.revision.get() != revision || !self.saving_keys.borrow_mut().insert(provider) {
            return Err(CloudError::Superseded);
        }
        let saved = self.keys.save(KeyAccount::Provider(provider), key).await;
        self.saving_keys.borrow_mut().remove(&provider);
        saved.map_err(|_| CloudError::Keyring)?;
        Ok(models)
    }

    pub async fn select_server(
        &self,
        base_url: ApiBase,
        model: ServerModelId,
        key: String,
        saved: impl FnOnce(),
    ) -> Result<(), ConnectionError> {
        let mut settings = self.server_settings()?;
        let key = key.trim();
        let server = CompatibleEditor::select(base_url, model, !key.is_empty(), settings.server());
        if let Some(account) = server.key().filter(|_| !key.is_empty()) {
            // После сбоя между записью ключа и выбором модели нужно знать, какой ключ удалить.
            settings.stage_key(account.clone());
            self.save(settings.clone())
                .map_err(|_| ConnectionError::Settings)?;
            let revision = self.revision.get();
            if let Err(error) = self
                .keys
                .save(KeyAccount::Server(account), key.to_owned())
                .await
            {
                self.confirm_key_removal()?;
                return Err(error);
            }
            if revision != self.revision.get() {
                self.remove_pending_key().await?;
                return Err(ConnectionError::Superseded);
            }
        }
        settings.select_server(server);
        if self.save(settings).is_err() {
            self.remove_pending_key().await?;
            return Err(ConnectionError::Settings);
        }
        saved();
        self.remove_pending_key().await
    }

    pub async fn forget_server(&self, saved: impl FnOnce()) -> Result<(), ConnectionError> {
        let mut settings = self.server_settings()?;
        settings.forget_server();
        self.save(settings).map_err(|_| ConnectionError::Settings)?;
        saved();
        self.remove_pending_key().await
    }

    pub async fn remove_pending_key(&self) -> Result<(), ConnectionError> {
        let settings = self.settings().ok_or(ConnectionError::Settings)?;
        let Some(key) = settings.pending_key_removal else {
            return Ok(());
        };
        self.keys.remove(KeyAccount::Server(key)).await?;
        self.confirm_key_removal()
    }

    pub async fn disconnect(
        &self,
        provider: CloudProvider,
        disabled: impl FnOnce(),
    ) -> Result<(), ConnectionError> {
        let mut settings = self.settings().ok_or(ConnectionError::Settings)?;
        if settings.editor().provider() == Some(provider) {
            settings.disable_editor();
            self.save(settings).map_err(|_| ConnectionError::Settings)?;
            disabled();
        }
        self.keys.remove(KeyAccount::Provider(provider)).await
    }

    pub fn list(&self, kind: ModelKind) -> Receiver<ModelCatalog> {
        let store = self.store.clone();
        let (sender, receiver) = async_channel::bounded(2);
        thread::spawn(move || {
            let result = store.list(kind, &|models| {
                let _ = sender.send_blocking(ModelCatalog {
                    models,
                    state: CatalogState::Updating,
                });
            });
            let _ = sender.send_blocking(result);
        });
        receiver
    }

    pub fn download(&self, target: DownloadTarget) -> Receiver<Download> {
        let store = self.store.clone();
        let (sender, receiver) = async_channel::unbounded();
        thread::spawn(move || {
            let result = store.download(target, &sender);
            let _ = sender.send_blocking(Download::Finished(result));
        });
        receiver
    }

    fn confirm_key_removal(&self) -> Result<(), ConnectionError> {
        let mut settings = self.settings().ok_or(ConnectionError::Settings)?;
        settings.confirm_key_removal();
        self.save(settings).map_err(|_| ConnectionError::Settings)
    }

    fn server_settings(&self) -> Result<ModelSettings, ConnectionError> {
        let settings = self.settings().ok_or(ConnectionError::Settings)?;
        if settings.pending_key_removal.is_some() {
            return Err(ConnectionError::Removal);
        }
        Ok(settings)
    }

    fn save(&self, settings: ModelSettings) -> Result<(), ModelError> {
        self.store.save(&settings)?;
        self.revision.update(|n| n + 1);
        self.settings.replace(Some(settings));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::{KeySlot, parse_dictionary, process_recording};
    use futures_lite::future::{self, BoxedLocal, block_on};
    use std::{pin::pin, rc::Rc};

    #[derive(Default)]
    struct TestStore {
        initial: Option<ModelSettings>,
        vad_download_size: Option<u64>,
        reject_editor_change: bool,
    }

    impl ModelStore for TestStore {
        fn load(&self) -> Result<ModelSettings, ModelError> {
            self.initial.clone().ok_or(ModelError::Settings)
        }

        fn speech_weights(&self, model: &SpeechModel) -> Option<SpeechWeights> {
            Some(match model {
                SpeechModel::Gguf(id) => SpeechWeights::Gguf(id.filename().to_owned()),
                SpeechModel::Whisper(id) => SpeechWeights::Whisper(format!("{}.bin", id.as_str())),
            })
        }

        fn vad_download_size(&self) -> Option<u64> {
            self.vad_download_size
        }

        fn save(&self, settings: &ModelSettings) -> Result<(), ModelError> {
            let initial = self
                .initial
                .as_ref()
                .expect("Cannot overwrite unreadable settings");
            if self.reject_editor_change && initial.editor() != settings.editor() {
                Err(ModelError::Settings)
            } else {
                Ok(())
            }
        }

        fn list(&self, _: ModelKind, _: &dyn Fn(Vec<Model>)) -> ModelCatalog {
            unreachable!()
        }

        fn cloud_models(
            &self,
            _: CloudProvider,
            _: Option<String>,
        ) -> BoxedLocal<Result<Option<Vec<String>>, CloudError>> {
            Box::pin(async {
                future::yield_now().await;
                Ok(Some(vec!["cloud-model".into()]))
            })
        }

        fn download(&self, _: DownloadTarget, _: &Sender<Download>) -> Result<(), ModelError> {
            unreachable!()
        }
    }

    #[derive(Clone, Default)]
    struct TestKeys {
        slots: Rc<RefCell<Vec<KeySlot>>>,
        locked: Rc<Cell<bool>>,
        saved_provider: Rc<Cell<Option<CloudProvider>>>,
    }

    impl ApiKeys for TestKeys {
        fn save(&self, account: KeyAccount, _: String) -> BoxedLocal<Result<(), ConnectionError>> {
            let keys = self.clone();
            Box::pin(async move {
                future::yield_now().await;
                match account {
                    KeyAccount::Provider(provider) => keys.saved_provider.set(Some(provider)),
                    KeyAccount::Server(server) => {
                        assert!(!keys.slots.borrow().contains(&server.key_slot));
                        keys.slots.borrow_mut().push(server.key_slot);
                    }
                }
                Ok(())
            })
        }

        fn remove(&self, account: KeyAccount) -> BoxedLocal<Result<(), ConnectionError>> {
            let keys = self.clone();
            Box::pin(async move {
                if keys.locked.get() {
                    return Err(ConnectionError::Removal);
                }
                let KeyAccount::Server(server) = account else {
                    unreachable!()
                };
                keys.slots
                    .borrow_mut()
                    .retain(|slot| *slot != server.key_slot);
                Ok(())
            })
        }
    }

    #[test]
    fn switching_recognizers_keeps_the_current_recording_and_whisper_preferences() {
        let store = TestStore {
            initial: Some(ModelSettings::default()),
            ..Default::default()
        };
        let models = ModelService::open(store, TestKeys::default(), None);
        let preferences = RecognitionSettings {
            search: SearchMode::Beam,
            vad: true,
        };
        models.set_recognition(preferences).unwrap();
        let first = models.begin_dictation().unwrap();
        let installed = |model| Model {
            id: ModelId::Speech(model),
            installed: true,
            bytes: 42,
            speech_info: None,
            family_updated_at: None,
        };
        let gguf = SpeechModel::try_from("gigaam-v4-e2e-rnnt".to_owned()).unwrap();
        models.select(&installed(gguf.clone())).unwrap();
        let saved = serde_json::to_string(&models.settings().unwrap()).unwrap();
        let restored: ModelSettings = serde_json::from_str(&saved).unwrap();
        assert_eq!(restored.speech(), &gguf);
        assert_eq!(first.weights, SpeechWeights::Whisper("large-v3.bin".into()));
        assert_eq!(
            models.begin_dictation().unwrap().weights,
            SpeechWeights::Gguf("gigaam-v4-e2e-rnnt-F16.gguf".into())
        );
        models.select(&installed(SpeechModel::default())).unwrap();
        let next = models.begin_dictation().unwrap();
        assert_eq!(next.weights, first.weights);
        assert_eq!(next.recognition, preferences);
    }

    #[test]
    fn recognition_changes_apply_to_the_next_dictation_in_legacy_profiles() {
        let initial =
            serde_json::from_str(r#"{"whisper":"medium","editor":"local","postprocessing":false}"#)
                .unwrap();
        let store = TestStore {
            initial: Some(initial),
            ..Default::default()
        };
        let models = ModelService::open(store, TestKeys::default(), None);
        let first = models.begin_dictation().unwrap();
        let chosen = RecognitionSettings {
            search: SearchMode::Beam,
            vad: true,
        };
        models.set_recognition(chosen).unwrap();
        let json = serde_json::to_string(&models.settings().unwrap()).unwrap();
        let restored: ModelSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(first.recognition.search, SearchMode::Greedy);
        assert!(!first.recognition.vad);
        assert_eq!(restored.recognition, chosen);
        assert_eq!(models.begin_dictation().unwrap().recognition, chosen);
        assert!(restored.enabled_editor().is_none());
    }

    #[test]
    fn editing_settings_are_saved_and_fixed_at_the_start_of_dictation() {
        let initial =
            serde_json::from_str(r#"{"whisper":"medium","editor":"local","postprocessing":true}"#)
                .unwrap();
        let store = TestStore {
            initial: Some(initial),
            ..Default::default()
        };
        let models = ModelService::open(store, TestKeys::default(), None);
        let first = models.begin_dictation().unwrap();
        models
            .set_edit_timeout(NonZeroU16::new(8).unwrap())
            .unwrap();
        models.set_edit_mode(EditMode::Concise).unwrap();
        models.set_edit_validation(false).unwrap();
        let saved = serde_json::to_string(&models.settings().unwrap()).unwrap();
        let restored: ModelSettings = serde_json::from_str(&saved).unwrap();
        assert_eq!(restored.editing.mode(), EditMode::Concise);
        assert!(!restored.editing.builtin_validation_enabled());
        assert_eq!(restored.edit_timeout(), Duration::from_secs(8));
        assert!(matches!(
            first.postprocessing,
            Postprocessing::Enabled { editor, editing } if editing == EditSettings::default()
                && editor.edit_timeout(&editing) == Duration::from_secs(180)
        ));
        assert!(matches!(
            models.begin_dictation().unwrap().postprocessing,
            Postprocessing::Enabled { editing, .. } if editing == restored.editing
        ));
    }

    #[test]
    fn custom_prompt_survives_mode_changes_and_applies_to_the_next_recording() {
        let store = TestStore {
            initial: Some(ModelSettings::default()),
            ..Default::default()
        };
        let models = ModelService::open(store, TestKeys::default(), None);
        assert!(models.set_custom_prompt(" \n ".into()).is_err());
        let prompt = "Translate into English.\nReturn only the translation.";
        models.set_custom_prompt(prompt.into()).unwrap();
        models.set_edit_mode(EditMode::Gentle).unwrap();
        let saved = serde_json::to_string(&models.settings().unwrap()).unwrap();
        let restored: ModelSettings = serde_json::from_str(&saved).unwrap();
        assert!(restored.editing.builtin_validation_enabled());
        assert_eq!(restored.editing.custom_prompt(), prompt);
        models.set_edit_mode(EditMode::Custom).unwrap();
        let plan = models.begin_dictation().unwrap();
        models
            .set_custom_prompt("Translate into German.".into())
            .unwrap();
        let result = process_recording(
            &Default::default(),
            |_| Ok("Доброе утро".into()),
            &plan.postprocessing,
            |_, editing, text| {
                assert_eq!(editing.mode(), EditMode::Custom);
                assert_eq!(editing.custom_prompt(), prompt);
                assert_eq!(text, "Доброе утро");
                Ok("Good morning".into())
            },
        )
        .unwrap();
        assert_eq!(result.text(), "Good morning");
        assert!(result.may_insert());
    }

    #[test]
    fn dictation_requires_vad_to_be_installed_at_the_start() {
        let recognition = RecognitionSettings {
            search: SearchMode::Beam,
            vad: true,
        };
        let store = TestStore {
            initial: Some(ModelSettings {
                recognition,
                ..Default::default()
            }),
            vad_download_size: Some(100),
            ..Default::default()
        };
        let models = ModelService::open(store, TestKeys::default(), None);
        let plan = models.begin_dictation().unwrap();
        assert!(!plan.recognition.vad);
        assert_eq!(plan.recognition.search, SearchMode::Beam);
        assert_eq!(models.recognition(), recognition);
    }

    fn server() -> CompatibleEditor {
        CompatibleEditor::select(
            "https://example.com/api/v1/".to_owned().try_into().unwrap(),
            ServerModelId::parse(DEFAULT_EDITOR).unwrap(),
            true,
            None,
        )
    }

    #[test]
    fn replacing_a_provider_key_never_switches_accounts_mid_dictation() {
        let provider = CloudProvider::OpenAI;
        let keys = TestKeys::default();
        let store = TestStore {
            initial: Some(ModelSettings::default()),
            ..Default::default()
        };
        let models = ModelService::open(store, keys.clone(), None);
        models.select_cloud(provider, "cloud-model".into()).unwrap();

        let mut checking = pin!(models.connect_cloud(provider, "first".into()));
        assert!(block_on(future::poll_once(&mut checking)).is_none());
        let plan = models.begin_dictation().unwrap();
        assert_eq!(block_on(checking), Err(CloudError::Superseded));
        assert_eq!(keys.saved_provider.get(), None);
        assert!(matches!(
            plan.postprocessing,
            Postprocessing::Enabled {
                editor: Editor::Cloud { .. },
                ..
            }
        ));

        let mut saving = pin!(models.connect_cloud(provider, "second".into()));
        assert!(block_on(future::poll_once(&mut saving)).is_none());
        assert!(block_on(future::poll_once(&mut saving)).is_none());
        let plan = models.begin_dictation().unwrap();
        block_on(saving).unwrap();
        let result = process_recording(
            &parse_dictionary("Voxa = вокса"),
            |_| Ok("Привет, вокса".into()),
            &plan.postprocessing,
            |_, _, _| panic!("Unexpected request during key change"),
        )
        .unwrap();
        assert_eq!(result.edit_failure(), Some(EditFailure::KeyChange));
        assert_eq!(result.text(), "Привет, Voxa");
        assert!(result.may_insert());
        assert_eq!(keys.saved_provider.get(), Some(provider));
        assert!(matches!(
            models.begin_dictation().unwrap().postprocessing,
            Postprocessing::Enabled {
                editor: Editor::Cloud { .. },
                ..
            }
        ));
    }

    #[test]
    fn a_pending_server_selection_cannot_redirect_a_started_dictation() {
        let keys = TestKeys::default();
        let store = TestStore {
            initial: Some(ModelSettings::default()),
            ..Default::default()
        };
        let models = ModelService::open(store, keys.clone(), None);
        let mut selection = pin!(models.select_server(
            server().base_url,
            ServerModelId::parse("remote").unwrap(),
            "test".into(),
            || panic!("Stale selection saved")
        ));
        assert!(block_on(future::poll_once(&mut selection)).is_none());
        let plan = models.begin_dictation().unwrap();
        assert_eq!(block_on(selection), Err(ConnectionError::Superseded));
        assert!(matches!(
            plan.postprocessing,
            Postprocessing::Enabled {
                editor: Editor::Ollama(_),
                ..
            }
        ));
        assert!(models.settings().unwrap().server().is_none());
        assert!(keys.slots.borrow().is_empty());
    }

    #[test]
    fn cancelling_a_selection_keeps_the_staged_key_retriable() {
        let keys = TestKeys::default();
        let store = TestStore {
            initial: Some(ModelSettings::default()),
            ..Default::default()
        };
        let models = ModelService::open(store, keys.clone(), None);
        let mut selection = pin!(models.select_server(
            server().base_url,
            ServerModelId::parse("remote").unwrap(),
            "test".into(),
            || panic!("Stale selection saved")
        ));
        assert!(block_on(future::poll_once(&mut selection)).is_none());
        models.set_postprocessing(false).unwrap();
        keys.locked.set(true);
        assert_eq!(block_on(selection), Err(ConnectionError::Removal));
        let settings = models.settings().unwrap();
        assert_eq!(settings.pending_key_removal(), Some(&server().base_url));
        assert!(settings.server().is_none());
        keys.locked.set(false);
        block_on(models.remove_pending_key()).unwrap();
        assert!(keys.slots.borrow().is_empty());
        assert!(models.settings().unwrap().enabled_editor().is_none());
    }

    #[test]
    fn a_failed_settings_write_preserves_the_active_key() {
        let keys = TestKeys::default();
        keys.slots.borrow_mut().push(KeySlot::Primary);
        let mut initial = ModelSettings::default();
        initial.change_editor(Editor::Compatible(server()));
        let store = TestStore {
            initial: Some(initial),
            reject_editor_change: true,
            ..Default::default()
        };
        let models = ModelService::open(store, keys.clone(), None);
        let result = block_on(models.select_server(
            server().base_url,
            ServerModelId::parse("other").unwrap(),
            "test".into(),
            || panic!("Failed selection saved"),
        ));
        assert_eq!(result, Err(ConnectionError::Settings));
        assert_eq!(*keys.slots.borrow(), [KeySlot::Primary]);
        assert_eq!(models.settings().unwrap().editor().name(), DEFAULT_EDITOR);
    }

    #[test]
    fn failed_removal_can_be_retried_after_restart_without_enabling_editing() {
        let keys = TestKeys::default();
        keys.slots.borrow_mut().push(KeySlot::Primary);
        let mut initial = ModelSettings::default();
        initial.change_editor(Editor::Compatible(server()));
        let store = TestStore {
            initial: Some(initial),
            ..Default::default()
        };
        let models = ModelService::open(store, keys.clone(), None);
        keys.locked.set(true);
        assert_eq!(
            block_on(models.forget_server(|| {})),
            Err(ConnectionError::Removal)
        );
        assert!(models.settings().unwrap().enabled_editor().is_none());
        let saved = serde_json::to_string(&models.settings().unwrap()).unwrap();
        let store = TestStore {
            initial: Some(serde_json::from_str(&saved).unwrap()),
            ..Default::default()
        };
        let models = ModelService::open(store, keys.clone(), None);
        assert!(models.settings().unwrap().pending_key_removal().is_some());
        keys.locked.set(false);
        block_on(models.remove_pending_key()).unwrap();
        assert!(models.settings().unwrap().pending_key_removal().is_none());
        assert!(keys.slots.borrow().is_empty());
        assert!(models.settings().unwrap().server().is_none());
    }

    #[test]
    fn unreadable_settings_allow_manual_copy_only() {
        let models = ModelService::open(TestStore::default(), TestKeys::default(), None);
        let plan = models.begin_dictation().unwrap();
        let result = process_recording(
            &parse_dictionary("Voxa = вокса"),
            |_| Ok("Привет, вокса".into()),
            &plan.postprocessing,
            |_, _, _| panic!("Unexpected Ollama request"),
        )
        .unwrap();
        assert_eq!(result.text(), "Привет, Voxa");
        assert!(!result.may_insert());
        assert!(models.set_postprocessing(false).is_err());
    }

    #[test]
    fn existing_local_and_new_cloud_selections_keep_their_provider() {
        let mut settings: ModelSettings = serde_json::from_str(
            r#"{"whisper":"large-v3","editor":"qwen3.5:9b","postprocessing":true}"#,
        )
        .unwrap();
        assert!(matches!(settings.enabled_editor(), Some(Editor::Ollama(_))));
        settings.editor = Editor::Cloud {
            provider: CloudProvider::Anthropic,
            model: "claude-test".into(),
        };
        let saved = serde_json::to_string(&settings).unwrap();
        let mut restored: ModelSettings = serde_json::from_str(&saved).unwrap();
        assert_eq!(
            restored.enabled_editor().unwrap().provider(),
            Some(CloudProvider::Anthropic)
        );
        restored.postprocessing = false;
        assert!(restored.enabled_editor().is_none());
        restored
            .select(&Model {
                id: ModelId::Editor(DEFAULT_EDITOR.into()),
                bytes: 42,
                installed: true,
                speech_info: None,
                family_updated_at: None,
            })
            .unwrap();
        assert_eq!(restored.editor().provider(), None);
    }

    #[test]
    fn switching_editors_keeps_the_server_without_selecting_a_local_namesake() {
        let mut settings = ModelSettings::default();
        settings.change_editor(Editor::Compatible(server()));
        assert_eq!(settings.local_selection(ModelKind::Editor), None);
        settings.change_editor(Editor::Ollama(DEFAULT_EDITOR.into()));
        let saved = serde_json::to_string(&settings).unwrap();
        let restored: ModelSettings = serde_json::from_str(&saved).unwrap();
        assert_eq!(
            restored.local_selection(ModelKind::Editor),
            Some(DEFAULT_EDITOR)
        );
        let server = restored.server().unwrap();
        assert_eq!(server.base_url.as_str(), "https://example.com/api/v1");
        assert!(server.has_key);
    }

    #[test]
    fn only_installed_models_change_their_own_selection() {
        let mut settings = ModelSettings::default();
        let mut model = Model {
            id: ModelId::Speech(SpeechModel::try_from("tiny".to_owned()).unwrap()),
            bytes: 42,
            installed: false,
            speech_info: None,
            family_updated_at: None,
        };
        assert!(matches!(
            settings.select(&model),
            Err(ModelError::NotInstalled)
        ));
        assert_eq!(settings.speech, SpeechModel::default());
        model.installed = true;
        settings.select(&model).unwrap();
        assert_eq!(settings.speech.name(), "tiny");
        assert_eq!(settings.editor.name(), DEFAULT_EDITOR);
    }
}
