use super::{ollama, whisper_models};
use crate::application::{Download, Model, ModelError, ModelKind, ModelSettings, ModelStore};
use async_channel::Sender;
use gtk::glib;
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
                if !whisper_models::known(settings.selected(ModelKind::Whisper))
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

    fn save(&self, settings: &ModelSettings) -> Result<(), ModelError> {
        let path = settings_path();
        fs::create_dir_all(path.parent().unwrap()).map_err(|_| ModelError::Settings)?;
        let data = serde_json::to_vec_pretty(settings).map_err(|_| ModelError::Settings)?;
        glib::file_set_contents(path, &data).map_err(|_| ModelError::Settings)
    }

    fn list(&self, kind: ModelKind) -> Result<Vec<Model>, ModelError> {
        match kind {
            ModelKind::Whisper => Ok(whisper_models::list()),
            ModelKind::Editor => ollama::list(),
        }
    }

    fn download(
        &self,
        kind: ModelKind,
        id: &str,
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
        match kind {
            ModelKind::Whisper => whisper_models::download(id, progress),
            ModelKind::Editor => ollama::pull(id, progress),
        }
    }
}
