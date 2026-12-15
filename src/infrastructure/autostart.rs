use gtk::glib::{KeyFile, KeyFileFlags};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

const GROUP: &str = "Desktop Entry";

fn path() -> PathBuf {
    gtk::glib::user_config_dir().join("autostart/io.github.nihilmagnum.Voxa.desktop")
}

pub fn enabled() -> bool {
    let entry = KeyFile::new();
    entry.load_from_file(path(), KeyFileFlags::NONE).is_ok()
        && !entry.boolean(GROUP, "Hidden").unwrap_or(false)
        && entry
            .boolean(GROUP, "X-GNOME-Autostart-enabled")
            .unwrap_or(true)
}

pub fn set_enabled(enabled: bool) -> io::Result<()> {
    let file = path();
    if !enabled {
        return match fs::remove_file(file) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        };
    }
    let entry = launcher(&env::current_exe()?)?;
    fs::create_dir_all(file.parent().unwrap())?;
    entry.save_to_file(file).map_err(io::Error::other)
}

fn launcher(executable: &Path) -> io::Result<KeyFile> {
    let path = executable.to_str().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "Executable path is not UTF-8")
    })?;
    let mut command = String::from("\"");
    for ch in path.chars() {
        match ch {
            '\\' | '"' | '$' | '`' => command.push('\\'),
            '%' => command.push('%'),
            _ => {}
        }
        command.push(ch);
    }
    command.push_str("\" --background");
    let entry = KeyFile::new();
    entry
        .load_from_data(
            include_str!("../../io.github.nihilmagnum.Voxa.desktop"),
            KeyFileFlags::KEEP_TRANSLATIONS,
        )
        .map_err(io::Error::other)?;
    entry.set_string(GROUP, "Exec", &command);
    Ok(entry)
}
