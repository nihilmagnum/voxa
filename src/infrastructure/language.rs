use gtk::glib;
use std::{fs, io, path::PathBuf};

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Language {
    #[default]
    Russian,
    English,
}

fn path() -> PathBuf {
    glib::user_config_dir().join("voxa/language")
}

impl Language {
    pub fn code(self) -> &'static str {
        match self {
            Self::Russian => "ru",
            Self::English => "en",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        [Self::Russian, Self::English]
            .into_iter()
            .find(|language| language.code() == code)
    }

    pub fn load() -> Self {
        fs::read_to_string(path())
            .ok()
            .and_then(|code| Self::from_code(code.trim()))
            .unwrap_or_default()
    }

    pub fn save(self) -> io::Result<()> {
        let path = path();
        fs::create_dir_all(path.parent().unwrap())?;
        glib::file_set_contents(path, self.code().as_bytes()).map_err(io::Error::other)
    }
}
