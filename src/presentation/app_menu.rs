use super::{locale::Locale, text};
use gtk::{gio, glib, prelude::*};
use voxa::infrastructure::autostart;

pub fn add(app: &gtk::Application, bar: &gtk::HeaderBar, locale: &Locale) {
    let quit = gio::SimpleAction::new("quit", None);
    quit.connect_activate(glib::clone!(
        #[weak]
        app,
        move |_, _| app.quit()
    ));
    app.add_action(&quit);
    app.set_accels_for_action("app.quit", &["<Control>q"]);

    let menu = gtk::MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .has_frame(false)
        .build();
    locale.bind(&menu, "tooltip-text", text::APP_MENU);
    let popover = gtk::Popover::new();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.add_css_class("app-menu");
    popover.set_child(Some(&content));
    menu.set_popover(Some(&popover));
    bar.pack_end(&menu);

    let row = gtk::Box::new(gtk::Orientation::Horizontal, 20);
    let label = locale.label(text::AUTOSTART);
    label.set_hexpand(true);
    label.set_xalign(0.);
    row.append(&label);
    let toggle = gtk::Switch::builder().active(autostart::enabled()).build();
    label.set_mnemonic_widget(Some(&toggle));
    row.append(&toggle);
    content.append(&row);
    let hint = locale.label(text::BACKGROUND_HINT);
    hint.set_wrap(true);
    hint.set_max_width_chars(32);
    hint.set_xalign(0.);
    hint.add_css_class("caption");
    content.append(&hint);

    let error = locale.label(text::AUTOSTART_FAILED);
    error.add_css_class("warning");
    error.add_css_class("caption");
    error.set_visible(false);
    content.append(&error);
    toggle.connect_active_notify(move |switch| {
        let enabled = switch.is_active();
        if enabled == autostart::enabled() {
            return;
        }
        match autostart::set_enabled(enabled) {
            Ok(()) => error.set_visible(false),
            Err(reason) => {
                eprintln!("Failed to change login setting: {reason}");
                error.set_visible(true);
                switch.set_active(!enabled);
            }
        }
    });

    content.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    let exit = gtk::Button::new();
    exit.set_action_name(Some("app.quit"));
    exit.add_css_class("flat");
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.append(&gtk::Image::from_icon_name("application-exit-symbolic"));
    let label = locale.label(text::QUIT);
    label.set_hexpand(true);
    label.set_xalign(0.);
    row.append(&label);
    let shortcut = gtk::ShortcutLabel::new("<Control>q");
    shortcut.add_css_class("caption");
    row.append(&shortcut);
    exit.set_child(Some(&row));
    content.append(&exit);
}
