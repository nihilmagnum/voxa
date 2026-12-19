use super::{
    locale::{Locale, Localized},
    text,
};
use gtk::{glib, prelude::*};
use voxa::application::Event;

pub struct Transcript {
    panel: gtk::Box,
    result: gtk::Label,
    copy: Localized<gtk::Label>,
}

impl Transcript {
    pub fn new(
        locale: &Locale,
        panel: &gtk::Box,
        events: async_channel::Sender<Event>,
        finish: Option<&gtk::Button>,
    ) -> Self {
        let transcript = gtk::Box::new(gtk::Orientation::Vertical, 0);
        transcript.add_css_class("surface");
        let result = gtk::Label::builder()
            .xalign(0.)
            .yalign(0.)
            .selectable(true)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .build();
        result.add_css_class("result");
        let scroll = gtk::ScrolledWindow::builder()
            .vexpand(true)
            .min_content_height(105)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&result)
            .build();
        transcript.append(&scroll);
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        actions.add_css_class("transcript-actions");
        let result_actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        result_actions.set_halign(gtk::Align::End);
        result_actions.set_hexpand(true);
        if let Some(finish) = finish {
            let start = super::button(
                "audio-input-microphone-symbolic",
                &locale.label(text::NEW_RECORDING),
                "new-recording",
            );
            let start_events = events.clone();
            start.connect_clicked(move |_| {
                let _ = start_events.try_send(Event::StartManually);
            });
            let delete = locale.icon_button("user-trash-symbolic", text::DELETE_RESULT);
            delete.add_css_class("trash");
            let delete_events = events.clone();
            delete.connect_clicked(move |_| {
                let _ = delete_events.try_send(Event::DeleteResult);
            });
            for button in [&start, &delete] {
                finish
                    .bind_property("visible", button, "visible")
                    .invert_boolean()
                    .sync_create()
                    .build();
            }
            actions.append(&start);
            result_actions.append(&delete);
        }
        let copy = locale.dynamic(gtk::Label::new(None), "label");
        copy.set(text::COPY);
        let copy_button = super::button("edit-copy-symbolic", &copy.widget, "primary");
        copy_button.connect_clicked(move |_| {
            let _ = events.try_send(Event::Copy);
        });
        result_actions.append(&copy_button);
        actions.append(&result_actions);
        transcript.append(&actions);
        transcript.set_visible(false);
        panel.append(&transcript);

        Self {
            panel: transcript,
            result,
            copy,
        }
    }

    pub fn show(&self, text: &str) {
        self.copy.set(text::COPY);
        self.result.set_text(text);
        self.panel.set_visible(true);
    }

    pub fn clear(&self) {
        self.panel.set_visible(false);
        self.result.set_text("");
    }

    pub fn visible(&self) -> bool {
        self.panel.get_visible()
    }

    pub fn copied(&self) {
        self.copy.set(text::COPIED);
        let label = self.copy.clone();
        glib::timeout_add_local_once(std::time::Duration::from_secs(2), move || {
            label.set(text::COPY)
        });
    }
}
