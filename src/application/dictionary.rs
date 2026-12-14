use crate::domain::Dictionary;

pub fn parse_dictionary(text: &str) -> Dictionary {
    let mut dictionary = Dictionary::default();
    for line in text.lines() {
        let (spelling, variants) = line.split_once(" = ").unwrap_or((line, ""));
        dictionary.add(spelling.trim(), variants.split('|').map(str::trim));
    }
    dictionary
}

#[derive(Debug)]
pub enum DictionaryError {
    Unreadable,
    SaveFailed,
}

pub trait DictionaryStore {
    fn load(&self) -> Result<String, DictionaryError>;
    fn save(&self, terms: &str) -> Result<(), DictionaryError>;
}

pub struct DictionaryService {
    store: Box<dyn DictionaryStore>,
    initial: Result<String, DictionaryError>,
}

impl DictionaryService {
    pub fn open(store: impl DictionaryStore + 'static) -> Self {
        Self {
            initial: store.load(),
            store: Box::new(store),
        }
    }

    pub fn initial_terms(&self) -> Option<&str> {
        self.initial.as_deref().ok()
    }

    pub fn save(&self, terms: &str) -> Result<(), DictionaryError> {
        if self.initial.is_err() {
            return Err(DictionaryError::Unreadable);
        }
        self.store.save(terms)
    }
}
