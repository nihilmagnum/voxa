use gtk::prelude::*;
use voxa::application::DictionaryService;

pub struct DictionaryEditor(gtk::TextBuffer);

impl DictionaryEditor {
    pub fn new(pages: &gtk::Stack, panel: &gtk::Box, dictionary: DictionaryService) -> Self {
        let page = super::SettingsPage::new(
            pages,
            panel,
            "Личный словарь",
            "accessories-dictionary-symbolic",
        );
        let body = page.body;
        let hint = gtk::Label::builder().label("Каждое имя или термин пишите с новой строки. После знака равенства можно добавить варианты произношения.").xalign(0.).wrap(true).build();
        hint.add_css_class("caption");
        body.append(&hint);
        let example = gtk::Label::builder()
            .label("RabbitMQ = Rabbit MQ | рэббит эм кью")
            .xalign(0.)
            .wrap(true)
            .build();
        example.add_css_class("example");
        body.append(&example);
        let field = gtk::TextView::builder()
            .wrap_mode(gtk::WrapMode::WordChar)
            .top_margin(10)
            .bottom_margin(10)
            .left_margin(12)
            .right_margin(12)
            .build();
        let words = field.buffer();
        let scroll = gtk::ScrolledWindow::builder()
            .min_content_height(116)
            .vexpand(true)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&field)
            .build();
        scroll.add_css_class("terms");
        body.append(&scroll);
        let footer = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let message = gtk::Label::builder()
            .xalign(0.)
            .hexpand(true)
            .wrap(true)
            .build();
        message.add_css_class("caption");
        message.set_text("Изменения действуют сразу");
        footer.append(&message);
        let save = gtk::Button::with_label("Сохранить");
        save.add_css_class("primary");
        footer.append(&save);
        body.append(&footer);
        page.open.connect_clicked(move |_| {
            field.grab_focus();
        });
        if let Some(saved) = dictionary.initial_terms() {
            words.set_text(saved);
            let feedback = message.clone();
            words.connect_changed(move |_| feedback.set_text("Есть несохранённые изменения"));
            let buffer = words.clone();
            save.connect_clicked(move |_| {
                message.set_text(if dictionary.save(&contents(&buffer)).is_ok() {
                    "Словарь сохранён"
                } else {
                    "Не удалось сохранить словарь"
                });
            });
        } else {
            save.set_sensitive(false);
            message.set_text("Словарь не прочитан. Сохранение отключено");
            pages.set_visible_child(&body);
        }
        Self(words)
    }

    pub fn text(&self) -> String {
        contents(&self.0).to_string()
    }
}

fn contents(words: &gtk::TextBuffer) -> gtk::glib::GString {
    words.text(&words.start_iter(), &words.end_iter(), false)
}
