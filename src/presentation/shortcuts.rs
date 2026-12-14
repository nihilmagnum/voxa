use gtk::{gio, prelude::*};
use voxa::{application::ShortcutBinding, domain::Shortcut};

pub struct Shortcuts {
    rows: gtk::Box,
    retry: gtk::Button,
}

impl Shortcuts {
    pub fn new(panel: &gtk::Box, finish: &gtk::Button, reconnect: impl Fn() + 'static) -> Self {
        let rows = gtk::Box::new(gtk::Orientation::Vertical, 0);
        rows.add_css_class("surface");
        panel.append(&rows);
        finish
            .bind_property("visible", &rows, "sensitive")
            .invert_boolean()
            .sync_create()
            .build();
        let retry = super::button(
            "input-keyboard-symbolic",
            &gtk::Label::new(Some("Настроить горячие клавиши")),
            "shortcut-settings",
        );
        retry.connect_clicked(move |button| {
            button.set_sensitive(false);
            reconnect();
        });
        let shortcuts = Self { rows, retry };
        shortcuts.notice("Подключаем горячие клавиши…");
        shortcuts
    }

    pub fn show(&self, bindings: Option<&[ShortcutBinding]>) {
        while let Some(row) = self.rows.first_child() {
            self.rows.remove(&row);
        }
        let Some(bindings) = bindings else {
            self.notice("Горячие клавиши недоступны");
            self.retry.set_sensitive(true);
            self.rows.append(&self.retry);
            return;
        };
        if bindings.is_empty() {
            self.notice("Горячие клавиши не назначены");
        }
        for binding in bindings {
            if self.rows.first_child().is_some() {
                self.rows
                    .append(&gtk::Separator::new(gtk::Orientation::Horizontal));
            }
            let (icon, description) = match binding.shortcut {
                Shortcut::Hold => ("input-keyboard-symbolic", "Удерживать для записи"),
                Shortcut::Toggle => ("media-playlist-repeat-symbolic", "Начать и остановить"),
            };
            let row = self.row(icon, description);
            add_keys(&row, &binding.trigger);
        }
        self.rows.append(&settings_button());
    }

    fn notice(&self, text: &str) {
        self.row("input-keyboard-symbolic", text);
    }

    fn row(&self, icon: &str, description: &str) -> gtk::Box {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        row.add_css_class("shortcut-row");
        let glyph = gtk::Image::from_icon_name(icon);
        glyph.set_pixel_size(18);
        glyph.add_css_class("subtle");
        row.append(&glyph);
        let label = gtk::Label::builder()
            .label(description)
            .xalign(0.)
            .hexpand(true)
            .wrap(true)
            .build();
        row.append(&label);
        self.rows.append(&row);
        row
    }
}

fn settings_button() -> gtk::Button {
    let label = gtk::Label::new(Some("Изменить горячие клавиши"));
    let button = super::button("document-edit-symbolic", &label, "shortcut-settings");
    button.set_tooltip_text(Some(
        "В настройках Voxa выберите «Глобальные комбинации клавиш»",
    ));
    button.connect_clicked(move |button| {
        let settings = gio::AppInfo::create_from_commandline(
            format!(
                "gnome-control-center applications {}.desktop",
                crate::APP_ID
            ),
            None,
            gio::AppInfoCreateFlags::SUPPORTS_STARTUP_NOTIFICATION,
        );
        let context = button.display().app_launch_context();
        if let Err(error) = settings.and_then(|app| app.launch(&[], Some(&context))) {
            eprintln!("Failed to open shortcut settings: {error}");
            label.set_text("Не удалось открыть настройки GNOME");
        }
    });
    button
}

fn add_keys(row: &gtk::Box, trigger: &str) {
    // GNOME добавляет к акселератору локализованное описание действия.
    let accelerator = trigger.find('<').map_or(trigger, |start| &trigger[start..]);
    let Some((key, modifiers)) = gtk::accelerator_parse(accelerator) else {
        let label = gtk::Label::builder()
            .label(trigger)
            .wrap(true)
            .max_width_chars(20)
            .build();
        row.append(&label);
        return;
    };
    let keys = gtk::Box::new(gtk::Orientation::Horizontal, 5);
    keys.set_valign(gtk::Align::Center);
    let name = gtk::accelerator_get_label(key, modifiers);
    for part in name.split_inclusive('+') {
        let key = gtk::Label::new(Some(if part == "+" {
            part
        } else {
            part.trim_end_matches('+')
        }));
        key.add_css_class("keycap");
        keys.append(&key);
    }
    row.append(&keys);
}
