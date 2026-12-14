use gtk::{glib, prelude::*};

mod dictionary;
mod models;
mod shortcuts;
mod transcript;
mod waveform;
mod window;

pub use window::{Mode, Window};

fn button(icon: &str, label: &gtk::Label, style: &str) -> gtk::Button {
    let button = gtk::Button::new();
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    content.set_halign(gtk::Align::Center);
    content.append(&gtk::Image::from_icon_name(icon));
    content.append(label);
    button.set_child(Some(&content));
    button.add_css_class(style);
    button
}

struct SettingsPage {
    open: gtk::Button,
    body: gtk::Box,
    summary: gtk::Label,
}

impl SettingsPage {
    fn new(pages: &gtk::Stack, panel: &gtk::Box, title: &str, icon: &str) -> Self {
        let open = gtk::Button::new();
        open.add_css_class("settings-row");
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let glyph = gtk::Image::from_icon_name(icon);
        glyph.set_pixel_size(18);
        glyph.add_css_class("accent");
        row.append(&glyph);
        row.append(&gtk::Label::new(Some(title)));
        let summary = gtk::Label::builder()
            .hexpand(true)
            .xalign(1.)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        summary.add_css_class("caption");
        row.append(&summary);
        let arrow = gtk::Image::from_icon_name("go-next-symbolic");
        arrow.add_css_class("subtle");
        row.append(&arrow);
        open.set_child(Some(&row));
        panel.append(&open);

        let body = gtk::Box::new(gtk::Orientation::Vertical, 14);
        body.add_css_class("panel");
        pages.add_child(&body);
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let back = gtk::Button::from_icon_name("go-previous-symbolic");
        back.add_css_class("flat");
        back.set_tooltip_text(Some("Вернуться к диктовке"));
        header.append(&back);
        let title = gtk::Label::new(Some(title));
        title.add_css_class("page-title");
        header.append(&title);
        body.append(&header);
        open.connect_clicked(glib::clone!(
            #[weak]
            pages,
            #[weak]
            body,
            move |_| pages.set_visible_child(&body)
        ));
        back.connect_clicked(glib::clone!(
            #[weak]
            pages,
            move |_| pages.set_visible_child_name("dictation")
        ));
        Self {
            open,
            body,
            summary,
        }
    }
}
