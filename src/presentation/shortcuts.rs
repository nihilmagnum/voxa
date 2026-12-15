use super::{
    locale::Locale,
    text::{self, Text},
};
use gtk::{gio, prelude::*};
use voxa::{application::ShortcutBinding, domain::Shortcut};

pub struct Shortcuts {
    locale: Locale,
    rows: gtk::Box,
    retry: gtk::Button,
}

impl Shortcuts {
    pub fn new(
        locale: &Locale,
        panel: &gtk::Box,
        finish: &gtk::Button,
        reconnect: impl Fn() + 'static,
    ) -> Self {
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
            &locale.label(text::SET_UP_SHORTCUTS),
            "shortcut-settings",
        );
        retry.connect_clicked(move |button| {
            button.set_sensitive(false);
            reconnect();
        });
        let shortcuts = Self {
            locale: locale.clone(),
            rows,
            retry,
        };
        shortcuts.notice(text::CONNECTING_SHORTCUTS);
        shortcuts
    }

    pub fn show(&self, bindings: Option<&[ShortcutBinding]>) {
        while let Some(row) = self.rows.first_child() {
            self.rows.remove(&row);
        }
        let Some(bindings) = bindings else {
            self.notice(text::SHORTCUTS_UNAVAILABLE);
            self.retry.set_sensitive(true);
            self.rows.append(&self.retry);
            return;
        };
        if bindings.is_empty() {
            self.notice(text::NO_SHORTCUTS);
        }
        for binding in bindings {
            if self.rows.first_child().is_some() {
                self.rows
                    .append(&gtk::Separator::new(gtk::Orientation::Horizontal));
            }
            let (icon, description) = match binding.shortcut {
                Shortcut::Hold => ("input-keyboard-symbolic", text::HOLD),
                Shortcut::Toggle => ("media-playlist-repeat-symbolic", text::TOGGLE),
            };
            let row = self.row(icon, description);
            add_keys(&row, &binding.trigger);
        }
        self.rows.append(&settings_button(&self.locale));
    }

    fn notice(&self, text: Text) {
        self.row("input-keyboard-symbolic", text);
    }

    fn row(&self, icon: &str, description: Text) -> gtk::Box {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        row.add_css_class("shortcut-row");
        let glyph = gtk::Image::from_icon_name(icon);
        glyph.set_pixel_size(18);
        glyph.add_css_class("subtle");
        row.append(&glyph);
        let label = self.locale.label(description);
        label.set_xalign(0.);
        label.set_hexpand(true);
        label.set_wrap(true);
        row.append(&label);
        self.rows.append(&row);
        row
    }
}

fn settings_button(locale: &Locale) -> gtk::Button {
    let label = locale.dynamic(gtk::Label::new(None), "label");
    label.set(text::EDIT_SHORTCUTS);
    let button = super::button("document-edit-symbolic", &label.widget, "shortcut-settings");
    locale.bind(&button, "tooltip-text", text::SHORTCUT_HINT);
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
            label.set(text::SHORTCUT_ERROR);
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
