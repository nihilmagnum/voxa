use crate::application::{DictionaryError, DictionaryStore};
use gtk::glib;
use std::{fs, io, path::PathBuf};

pub struct DictionaryFile;

fn path() -> PathBuf {
    glib::user_config_dir().join("voxa/dictionary.txt")
}

impl DictionaryStore for DictionaryFile {
    fn load(&self) -> Result<String, DictionaryError> {
        match fs::read_to_string(path()) {
            Ok(terms) => Ok(terms),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            Err(err) => {
                eprintln!("Cannot read dictionary: {err}");
                Err(DictionaryError::Unreadable)
            }
        }
    }

    fn save(&self, terms: &str) -> Result<(), DictionaryError> {
        let path = path();
        fs::create_dir_all(path.parent().unwrap())
            .and_then(|_| fs::write(path, terms))
            .map_err(|err| {
                eprintln!("Cannot save dictionary: {err}");
                DictionaryError::SaveFailed
            })
    }
}
