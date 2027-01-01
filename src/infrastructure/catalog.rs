use crate::application::{CatalogState, Model, ModelCatalog};
use gtk::glib;
use std::{fs, path::PathBuf, time::Duration};

const MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);
pub(super) const MAX_BYTES: u64 = 4 * 1024 * 1024;

pub(super) fn state(fresh: bool, empty: bool) -> CatalogState {
    if fresh {
        CatalogState::Ready
    } else if empty {
        CatalogState::Unavailable
    } else {
        CatalogState::Cached
    }
}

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

    pub fn snapshot(&self) -> Snapshot<'_, T> {
        let entries = self.cached();
        let fresh = !entries.is_empty()
            && fs::metadata(&self.path)
                .and_then(|file| file.modified())
                .ok()
                .and_then(|time| time.elapsed().ok())
                .is_some_and(|age| age < MAX_AGE);
        Snapshot {
            source: self,
            entries,
            fresh,
        }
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
        let mut data = self.snapshot();
        if !data.fresh {
            preview(merge(&data.entries));
            data.refresh_with(fetch);
        }
        ModelCatalog {
            models: merge(&data.entries),
            state: state(data.fresh, data.entries.is_empty()),
        }
    }
}

pub(super) struct Snapshot<'a, T> {
    source: &'a Source<T>,
    pub entries: Vec<T>,
    pub fresh: bool,
}

impl<T> Snapshot<'_, T> {
    pub fn refresh(&mut self) {
        if !self.fresh {
            self.refresh_with(self.source.fetch);
        }
    }

    fn refresh_with(&mut self, fetch: impl FnOnce() -> Option<Vec<u8>>) {
        if let Some(entries) = fetch().and_then(|bytes| self.source.replace(bytes)) {
            self.entries = entries;
            self.fresh = true;
        }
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
                    speech_info: None,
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
