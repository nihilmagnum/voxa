use crate::domain::{Dictionary, DictionaryEntry, PersonalDictionary};

pub(crate) fn parse_entries(text: &str) -> Vec<DictionaryEntry> {
    text.lines()
        .filter_map(|line| {
            let (spelling, variants) = line.split_once(" = ").unwrap_or((line, ""));
            DictionaryEntry::new(spelling, variants.split('|'))
        })
        .collect()
}

pub fn parse_dictionary(text: &str) -> Dictionary {
    PersonalDictionary::restore(parse_entries(text)).compile()
}

#[derive(Clone, Copy, Debug)]
pub enum DictionaryError {
    Unreadable,
    SaveFailed,
    EmptySpelling,
    Duplicate,
}

pub trait DictionaryStore {
    fn load(&self) -> Result<Vec<DictionaryEntry>, DictionaryError>;
    fn save(&self, entries: &[DictionaryEntry]) -> Result<(), DictionaryError>;
}

pub struct DictionaryService {
    store: Box<dyn DictionaryStore>,
    dictionary: Result<PersonalDictionary, DictionaryError>,
}

impl DictionaryService {
    pub fn open(store: impl DictionaryStore + 'static) -> Self {
        Self {
            dictionary: store.load().map(PersonalDictionary::restore),
            store: Box::new(store),
        }
    }

    pub fn entries(&self) -> Option<&[DictionaryEntry]> {
        self.dictionary
            .as_ref()
            .ok()
            .map(PersonalDictionary::entries)
    }

    pub fn dictionary(&self) -> Dictionary {
        self.dictionary
            .as_ref()
            .map(PersonalDictionary::compile)
            .unwrap_or_default()
    }

    pub fn save_entry(
        &mut self,
        index: Option<usize>,
        spelling: &str,
        variants: impl IntoIterator<Item = impl AsRef<str>>,
    ) -> Result<(), DictionaryError> {
        let mut dictionary = self.dictionary.clone()?;
        let entry =
            DictionaryEntry::new(spelling, variants).ok_or(DictionaryError::EmptySpelling)?;
        dictionary
            .save_entry(index, entry)
            .map_err(|_| DictionaryError::Duplicate)?;
        self.commit(dictionary)
    }

    pub fn remove(&mut self, index: usize) -> Result<(), DictionaryError> {
        let mut dictionary = self.dictionary.clone()?;
        dictionary.remove(index);
        self.commit(dictionary)
    }

    fn commit(&mut self, dictionary: PersonalDictionary) -> Result<(), DictionaryError> {
        self.store.save(dictionary.entries())?;
        self.dictionary = Ok(dictionary);
        Ok(())
    }
}
