use super::{cloud, ollama, whisper_models};
use crate::application::{
    CloudError, CloudProvider, Download, DownloadTarget, Model, ModelCatalog, ModelError, ModelId,
    ModelKind, ModelSettings, ModelStore,
};
use async_channel::Sender;
use futures_lite::future::BoxedLocal;
use gtk::{gio, glib};
use std::{fs, io, path::PathBuf};

pub struct LocalModels;

fn settings_path() -> PathBuf {
    glib::user_config_dir().join("voxa/models.json")
}

impl ModelStore for LocalModels {
    fn load(&self) -> Result<ModelSettings, ModelError> {
        match fs::read(settings_path()) {
            Ok(data) => {
                let settings: ModelSettings =
                    serde_json::from_slice(&data).map_err(|_| ModelError::Settings)?;
                if !whisper_models::valid_id(settings.selected(ModelKind::Whisper))
                    || settings.selected(ModelKind::Editor).trim().is_empty()
                {
                    return Err(ModelError::Settings);
                }
                Ok(settings)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(ModelSettings::default()),
            Err(_) => Err(ModelError::Settings),
        }
    }

    fn whisper_path(&self, id: &str) -> Option<String> {
        whisper_models::path(id)
    }

    fn vad_download_size(&self) -> Option<u64> {
        whisper_models::vad_path()
            .is_none()
            .then_some(whisper_models::SILERO_BYTES)
    }

    fn save(&self, settings: &ModelSettings) -> Result<(), ModelError> {
        let path = settings_path();
        fs::create_dir_all(path.parent().unwrap()).map_err(|_| ModelError::Settings)?;
        let data = serde_json::to_vec_pretty(settings).map_err(|_| ModelError::Settings)?;
        glib::file_set_contents(path, &data).map_err(|_| ModelError::Settings)
    }

    fn list(&self, kind: ModelKind, preview: &dyn Fn(Vec<Model>)) -> ModelCatalog {
        match kind {
            ModelKind::Whisper => whisper_models::list(preview),
            ModelKind::Editor => ollama::list(preview),
        }
    }

    fn cloud_models(
        &self,
        provider: CloudProvider,
        key: Option<String>,
    ) -> BoxedLocal<Result<Option<Vec<String>>, CloudError>> {
        Box::pin(async move {
            gio::spawn_blocking(move || cloud::models(provider, key))
                .await
                .unwrap_or(Err(CloudError::Unavailable))
        })
    }

    fn download(
        &self,
        target: DownloadTarget,
        updates: &Sender<Download>,
    ) -> Result<(), ModelError> {
        let mut last = None;
        let progress = |done: u64, total: u64| {
            if updates.is_closed() {
                return Err(ModelError::Download);
            }
            if let Some(percent) = done.min(total).saturating_mul(100).checked_div(total)
                && last != Some(percent)
            {
                let _ = updates.try_send(Download::Progress(percent as u8));
                last = Some(percent);
            }
            Ok(())
        };
        match target {
            DownloadTarget::Model(ModelId::Whisper(id)) => whisper_models::download(&id, progress),
            DownloadTarget::Model(ModelId::Editor(tag)) => ollama::pull(&tag, progress),
            DownloadTarget::Vad => whisper_models::download_vad(progress),
        }
    }
}
