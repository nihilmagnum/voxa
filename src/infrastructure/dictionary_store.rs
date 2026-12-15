use crate::application::{DictionaryEntry, DictionaryError, DictionaryStore, parse_entries};
use gtk::glib;
use serde::{Deserialize, Serialize};
use std::{fs, io, path::PathBuf};

pub struct DictionaryFile(PathBuf);

#[derive(Deserialize, Serialize)]
struct StoredEntry {
    spelling: String,
    variants: Vec<String>,
}

impl Default for DictionaryFile {
    fn default() -> Self {
        Self(glib::user_config_dir().join("voxa"))
    }
}

impl DictionaryStore for DictionaryFile {
    fn load(&self) -> Result<Vec<DictionaryEntry>, DictionaryError> {
        match fs::read(self.0.join("dictionary.json")) {
            Ok(data) => serde_json::from_slice::<Vec<StoredEntry>>(&data)
                .map_err(|_| DictionaryError::Unreadable)?
                .into_iter()
                .map(|entry| {
                    DictionaryEntry::new(&entry.spelling, entry.variants)
                        .ok_or(DictionaryError::Unreadable)
                })
                .collect(),
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                match fs::read_to_string(self.0.join("dictionary.txt")) {
                    Ok(terms) => Ok(parse_entries(&terms)),
                    Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
                    Err(_) => Err(DictionaryError::Unreadable),
                }
            }
            Err(_) => Err(DictionaryError::Unreadable),
        }
    }

    fn save(&self, entries: &[DictionaryEntry]) -> Result<(), DictionaryError> {
        fs::create_dir_all(&self.0).map_err(|_| DictionaryError::SaveFailed)?;
        let saved: Vec<_> = entries
            .iter()
            .map(|entry| StoredEntry {
                spelling: entry.spelling().to_owned(),
                variants: entry.variants().to_vec(),
            })
            .collect();
        let data = serde_json::to_vec_pretty(&saved).map_err(|_| DictionaryError::SaveFailed)?;
        glib::file_set_contents(self.0.join("dictionary.json"), &data)
            .map_err(|_| DictionaryError::SaveFailed)
    }
}

#[test]
fn editing_legacy_entries_preserves_literal_separators_and_deletions() {
    use crate::application::DictionaryService;

    let dir = std::env::temp_dir().join(format!("voxa-{}", glib::uuid_string_random()));
    fs::create_dir(&dir).unwrap();
    let legacy = dir.join("dictionary.txt");
    let text = "RabbitMQ = Rabbit MQ | рэббит эм кью";
    fs::write(&legacy, text).unwrap();
    let open = || DictionaryService::open(DictionaryFile(dir.clone()));
    let mut service = open();
    assert_eq!(service.dictionary().apply("рэббит эм кью"), "RabbitMQ");
    service
        .save_entry(None, "A = B", ["а равно б", "a | b"])
        .unwrap();
    service.save_entry(Some(0), "Rabbit", ["кролик"]).unwrap();
    let mut saved = open();
    assert_eq!(saved.dictionary().apply("кролик, a | b"), "Rabbit, A = B");
    saved.remove(1).unwrap();
    saved.remove(0).unwrap();
    assert!(open().entries().unwrap().is_empty());
    assert_eq!(fs::read_to_string(legacy).unwrap(), text);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn loading_duplicates_keeps_the_first_spelling_and_all_pronunciations() {
    use crate::application::DictionaryService;

    let dir = std::env::temp_dir().join(format!("voxa-{}", glib::uuid_string_random()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("dictionary.json");
    let saved = r#"[
        {"spelling":" RabbitMQ ", "variants":["Rabbit MQ"]},
        {"spelling":"rabbitmq", "variants":["Rabbit MQ ", " рэббит эм кью", ""]}
    ]"#;
    fs::write(&path, saved).unwrap();
    let mut service = DictionaryService::open(DictionaryFile(dir.clone()));
    let entries = service.entries().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].spelling(), "RabbitMQ");
    assert_eq!(entries[0].variants(), ["Rabbit MQ", "рэббит эм кью"]);
    assert!(matches!(
        service.save_entry(None, "RABBITMQ", [""]),
        Err(DictionaryError::Duplicate)
    ));
    assert_eq!(fs::read_to_string(path).unwrap(), saved);
    fs::remove_dir_all(dir).unwrap();
}
