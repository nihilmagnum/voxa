use crate::hotkeys::Event;
use gtk::{glib, prelude::*};
use std::{fs, path::PathBuf};
use voxa::{Dictionary, Failure, Shortcut};

pub struct Window {
    pub window: gtk::ApplicationWindow,
    pub keys: gtk::Label,
    pub status: gtk::Label,
    pub toggle: gtk::Button,
    start_label: &'static str,
    copy: gtk::Button,
    result: gtk::Label,
    words: gtk::TextBuffer,
}

fn dictionary_path() -> PathBuf {
    glib::user_config_dir().join("voxa/dictionary.txt")
}

impl Window {
    pub fn new(app: &gtk::Application, probe: bool, keys: async_channel::Sender<Event>) -> Self {
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("Voxa")
            .default_width(510)
            .default_height(440)
            .build();
        let panel = gtk::Box::new(gtk::Orientation::Vertical, 16);
        panel.set_margin_top(24);
        panel.set_margin_bottom(24);
        panel.set_margin_start(24);
        panel.set_margin_end(24);
        window.set_child(Some(&panel));

        let heading = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        let icon = gtk::Image::from_icon_name("audio-input-microphone-symbolic");
        icon.set_pixel_size(26);
        heading.append(&icon);
        let title = gtk::Label::new(Some(if probe {
            "Проверка вставки"
        } else {
            "Диктовка"
        }));
        title.add_css_class("title-1");
        heading.append(&title);
        let badge = gtk::Label::builder()
            .label("На устройстве")
            .hexpand(true)
            .halign(gtk::Align::End)
            .build();
        badge.add_css_class("dim-label");
        heading.append(&badge);
        panel.append(&heading);
        let status = gtk::Label::builder()
            .label("Готово к записи")
            .xalign(0.)
            .wrap(true)
            .build();
        panel.append(&status);
        let result = gtk::Label::builder()
            .xalign(0.)
            .yalign(0.)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .margin_top(16)
            .margin_bottom(16)
            .margin_start(16)
            .margin_end(16)
            .build();
        let scroll = gtk::ScrolledWindow::builder()
            .vexpand(true)
            .min_content_height(120)
            .has_frame(true)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&result)
            .build();
        panel.append(&scroll);
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let copy = gtk::Button::with_label("Копировать");
        let requests = keys.clone();
        copy.connect_clicked(move |_| {
            let _ = requests.try_send(Event::Copy);
        });
        let start_label = if probe {
            "Проверить"
        } else {
            "Начать запись"
        };
        let toggle = gtk::Button::with_label(start_label);
        toggle.set_hexpand(true);
        toggle.add_css_class("suggested-action");
        toggle.connect_clicked(move |_| {
            let _ = keys.try_send(Event::Press(Shortcut::Toggle));
        });
        buttons.append(&toggle);
        copy.set_sensitive(false);
        buttons.append(&copy);
        panel.append(&buttons);
        let keys = gtk::Label::builder()
            .label("Подключаем горячие клавиши…")
            .xalign(0.)
            .wrap(true)
            .build();
        keys.add_css_class("dim-label");
        panel.append(&keys);

        let expander = gtk::Expander::new(Some("Личный словарь"));
        let editor = gtk::TextView::builder()
            .top_margin(8)
            .left_margin(8)
            .right_margin(8)
            .bottom_margin(8)
            .build();
        let words = editor.buffer();
        let dictionary = dictionary_path();
        if let Ok(saved) = fs::read_to_string(&dictionary) {
            words.set_text(&saved);
        }
        let contents = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let help = gtk::Label::builder()
            .label("Одно имя или термин на строку")
            .xalign(0.)
            .build();
        let save = gtk::Button::with_label("Сохранить");
        let buffer = words.clone();
        let feedback = help.clone();
        save.connect_clicked(move |_| {
            let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
            let saved = fs::create_dir_all(dictionary.parent().unwrap())
                .and_then(|_| fs::write(&dictionary, text.as_bytes()));
            feedback.set_text(if saved.is_ok() {
                "Словарь сохранён"
            } else {
                "Не удалось сохранить словарь"
            });
        });
        contents.append(&help);
        contents.append(
            &gtk::ScrolledWindow::builder()
                .min_content_height(84)
                .has_frame(true)
                .child(&editor)
                .build(),
        );
        contents.append(&save);
        expander.set_child(Some(&contents));
        if !probe {
            panel.append(&expander);
        }
        Self {
            window,
            keys,
            status,
            toggle,
            start_label,
            copy,
            result,
            words,
        }
    }

    pub fn dictionary(&self) -> Dictionary {
        Dictionary::from_lines(&self.words.text(
            &self.words.start_iter(),
            &self.words.end_iter(),
            false,
        ))
    }

    pub fn idle(&self, status: &str) {
        self.status.set_text(status);
        self.toggle.set_label(self.start_label);
        self.toggle.set_sensitive(true);
    }

    pub fn clear(&self) {
        self.result.set_text("");
        self.copy.set_sensitive(false);
    }

    pub fn show_result(&self, text: &str, hint: &str) {
        self.idle(hint);
        self.result.set_text(text);
        self.copy.set_sensitive(true);
    }

    pub fn failure(&self, failure: Failure) {
        self.idle(match failure {
            Failure::Model => "Не удалось загрузить модель Whisper",
            Failure::Microphone => "Проверьте устройство записи и parecord",
            Failure::Recognition => "Не удалось распознать речь",
            Failure::Silence => "Речь не распознана",
        });
        self.window.present();
    }
}
