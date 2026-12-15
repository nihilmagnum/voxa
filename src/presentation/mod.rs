use gtk::{glib, prelude::*};

mod app_menu;
mod capsule;
mod dictionary;
mod locale;
mod models;
mod shortcuts;
mod text;
mod transcript;
mod tray;
mod waveform;
mod window;

pub use text::shortcut_labels;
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

fn settings_list(content: &gtk::Box) -> gtk::ScrolledWindow {
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .min_content_height(180)
        .vexpand(true)
        .child(content)
        .build();
    scroll.add_css_class("settings-list");
    scroll
}

struct SettingsPage {
    open: gtk::Button,
    body: gtk::Box,
    summary: gtk::Label,
}

impl SettingsPage {
    fn new(
        pages: &gtk::Stack,
        panel: &gtk::Box,
        locale: &locale::Locale,
        title: text::Text,
        icon: &str,
    ) -> Self {
        let open = gtk::Button::new();
        open.add_css_class("settings-row");
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let glyph = gtk::Image::from_icon_name(icon);
        glyph.set_pixel_size(18);
        glyph.add_css_class("accent");
        row.append(&glyph);
        row.append(&locale.label(title.clone()));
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
        locale.bind(&back, "tooltip-text", text::BACK);
        header.append(&back);
        let title = locale.label(title);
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
