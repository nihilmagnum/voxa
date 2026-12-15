use crate::application::{CatalogState, Model, ModelCatalog};
use gtk::glib;
use std::{fs, path::PathBuf, time::Duration};

const MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);
pub(super) const MAX_BYTES: u64 = 4 * 1024 * 1024;

pub(super) fn timestamp(date: &str) -> Option<i64> {
    glib::DateTime::from_iso8601(date, None)
        .ok()
        .map(|time| time.to_unix())
}

pub(super) fn client() -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(10)))
        .build()
        .new_agent()
}

pub(super) struct Source<T> {
    path: PathBuf,
    fetch: fn() -> Option<Vec<u8>>,
    parse: fn(&[u8]) -> Option<Vec<T>>,
}

impl<T> Source<T> {
    pub fn new(
        file: &str,
        fetch: fn() -> Option<Vec<u8>>,
        parse: fn(&[u8]) -> Option<Vec<T>>,
    ) -> Self {
        Self {
            path: glib::user_cache_dir().join("voxa").join(file),
            fetch,
            parse,
        }
    }

    pub fn cached(&self) -> Vec<T> {
        fs::read(&self.path)
            .ok()
            .as_deref()
            .and_then(self.parse)
            .unwrap_or_default()
    }

    pub fn list(
        &self,
        preview: &dyn Fn(Vec<Model>),
        merge: impl Fn(&[T]) -> Vec<Model>,
    ) -> ModelCatalog {
        self.load(preview, merge, self.fetch)
    }

    fn fresh(&self) -> bool {
        fs::metadata(&self.path)
            .and_then(|file| file.modified())
            .ok()
            .and_then(|time| time.elapsed().ok())
            .is_some_and(|age| age < MAX_AGE)
    }

    fn replace(&self, bytes: Vec<u8>) -> Option<Vec<T>> {
        let entries = (self.parse)(&bytes).filter(|entries| !entries.is_empty())?;
        fs::create_dir_all(self.path.parent()?).ok()?;
        glib::file_set_contents(&self.path, &bytes).ok()?;
        Some(entries)
    }

    fn load(
        &self,
        preview: &dyn Fn(Vec<Model>),
        merge: impl Fn(&[T]) -> Vec<Model>,
        fetch: impl FnOnce() -> Option<Vec<u8>>,
    ) -> ModelCatalog {
        let entries = self.cached();
        let models = merge(&entries);
        if !entries.is_empty() && self.fresh() {
            return ModelCatalog {
                models,
                state: CatalogState::Ready,
            };
        }
        preview(models.clone());
        if let Some(updated) = fetch().and_then(|data| self.replace(data)) {
            return ModelCatalog {
                models: merge(&updated),
                state: CatalogState::Ready,
            };
        }
        let state = if entries.is_empty() {
            CatalogState::InstalledOnly
        } else {
            CatalogState::Cached
        };
        ModelCatalog { models, state }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs::File, time::SystemTime};

    #[test]
    fn only_a_valid_daily_refresh_replaces_the_last_catalog() {
        let path = env::temp_dir().join(format!("voxa-{}", glib::uuid_string_random()));
        let source = Source {
            path: path.clone(),
            fetch: || panic!("Unexpected request"),
            parse: |data| serde_json::from_slice::<Vec<String>>(data).ok(),
        };
        let merge = |names: &[String]| {
            names
                .iter()
                .map(|name| Model {
                    id: crate::application::ModelId::Editor(name.clone()),
                    bytes: 42,
                    installed: false,
                    family_updated_at: None,
                })
                .collect()
        };
        let initial = source.load(&|_| {}, merge, || Some(br#"["one"]"#.to_vec()));
        assert!(matches!(initial.state, CatalogState::Ready));
        source.list(&|_| panic!("Unexpected refresh"), merge);
        File::open(&path)
            .unwrap()
            .set_modified(SystemTime::now() - MAX_AGE)
            .unwrap();
        for response in [None, Some(b"[]".to_vec()), Some(b"invalid".to_vec())] {
            let result = source.load(&|_| {}, merge, || response);
            assert!(matches!(result.state, CatalogState::Cached));
            assert_eq!(source.cached(), ["one"]);
        }
        let refreshed = source.load(&|_| {}, merge, || Some(br#"["two"]"#.to_vec()));
        assert!(matches!(refreshed.state, CatalogState::Ready));
        assert_eq!(source.cached(), ["two"]);
        fs::remove_file(path).unwrap();
    }
}
