use super::{Locale, Summary, text};
use gtk::{glib, prelude::*};

pub(super) fn add(
    locale: &Locale,
    pages: &gtk::Stack,
    models: &gtk::Box,
    summary: &Summary,
    open: &gtk::Button,
    custom: &gtk::ToggleButton,
) {
    let page = gtk::Box::new(gtk::Orientation::Vertical, 14);
    page.add_css_class("panel");
    pages.add_child(&page);
    let title = locale.label(text::CUSTOM_PROMPT);
    title.add_css_class("page-title");
    title.set_xalign(0.);
    page.append(&title);
    let hint = locale.label(text::PROMPT_HINT);
    hint.add_css_class("caption");
    hint.set_wrap(true);
    hint.set_xalign(0.);
    page.append(&hint);

    let input = gtk::TextView::builder()
        .wrap_mode(gtk::WrapMode::WordChar)
        .accepts_tab(false)
        .top_margin(12)
        .bottom_margin(12)
        .left_margin(14)
        .right_margin(14)
        .build();
    title.set_mnemonic_widget(Some(&input));
    let scroll = gtk::ScrolledWindow::builder()
        .child(&input)
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    scroll.add_css_class("prompt");
    page.append(&scroll);
    let error = locale.label(text::MODEL_SAVE_FAILED);
    error.add_css_class("warning");
    error.set_visible(false);
    page.append(&error);

    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    actions.set_halign(gtk::Align::End);
    let cancel = locale.button(text::CANCEL);
    cancel.add_css_class("flat");
    actions.append(&cancel);
    let save = locale.button(text::SAVE);
    save.add_css_class("primary");
    actions.append(&save);
    page.append(&actions);
    let service = summary.service.clone();
    open.connect_clicked(glib::clone!(
        #[strong]
        locale,
        #[weak]
        pages,
        #[weak]
        page,
        #[weak]
        input,
        #[weak]
        error,
        move |_| {
            let Some(settings) = service.settings() else {
                return;
            };
            let saved = settings.editing.custom_prompt();
            input.buffer().set_text(if saved.trim().is_empty() {
                text::DEFAULT_CUSTOM_PROMPT.get(locale.current())
            } else {
                saved
            });
            error.set_visible(false);
            pages.set_visible_child(&page);
            input.grab_focus();
        }
    ));
    cancel.connect_clicked(glib::clone!(
        #[weak]
        pages,
        #[weak]
        models,
        move |_| pages.set_visible_child(&models)
    ));
    save.set_sensitive(false);
    input.buffer().connect_changed(glib::clone!(
        #[weak]
        save,
        move |buffer| save.set_sensitive(!prompt_text(buffer).trim().is_empty())
    ));
    let summary = summary.clone();
    save.connect_clicked(glib::clone!(
        #[weak]
        pages,
        #[weak]
        models,
        #[weak]
        custom,
        move |_| {
            if summary
                .service
                .set_custom_prompt(prompt_text(&input.buffer()).into())
                .is_err()
            {
                error.set_visible(true);
                return;
            }
            custom.set_active(true);
            summary.update();
            pages.set_visible_child(&models);
        }
    ));
}

fn prompt_text(buffer: &gtk::TextBuffer) -> glib::GString {
    buffer.text(&buffer.start_iter(), &buffer.end_iter(), false)
}
