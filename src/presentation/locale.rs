use super::text::{self, Text};
use gtk::{gio, glib, prelude::*};
use std::{cell::RefCell, rc::Rc};
use voxa::infrastructure::Language;

#[derive(Clone)]
pub struct Locale(gio::SimpleAction);

impl Locale {
    pub fn new(window: &gtk::ApplicationWindow) -> Self {
        let action = gio::SimpleAction::new_stateful(
            "language",
            Some(glib::VariantTy::STRING),
            &Language::load().code().to_variant(),
        );
        window.add_action(&action);
        Self(action)
    }

    pub fn add_setting(&self, panel: &gtk::Box) {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        row.add_css_class("language-row");
        let icon = gtk::Image::from_gicon(&gio::ThemedIcon::from_names(&[
            "globe-symbolic",
            "preferences-desktop-locale-symbolic",
        ]));
        icon.set_pixel_size(18);
        icon.add_css_class("accent");
        row.append(&icon);
        let title = self.label(text::LANGUAGE);
        title.set_hexpand(true);
        title.set_xalign(0.);
        title.set_wrap(true);
        row.append(&title);
        let choices = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        choices.add_css_class("linked");
        choices.add_css_class("segments");
        choices.set_homogeneous(true);
        choices.set_valign(gtk::Align::Center);
        for (language, name) in [
            (Language::Russian, "Русский"),
            (Language::English, "English"),
        ] {
            let button = gtk::ToggleButton::with_label(name);
            button.set_action_target_value(Some(&language.code().to_variant()));
            button.set_action_name(Some("win.language"));
            choices.append(&button);
        }
        row.append(&choices);
        panel.append(&row);

        let error = self.label(text::SAVE_LANGUAGE_FAILED);
        error.add_css_class("warning");
        error.add_css_class("caption");
        error.set_margin_bottom(12);
        error.set_visible(false);
        panel.append(&error);
        self.0.connect_change_state(move |action, value| {
            let Some(value) = value else { return };
            let Some(language) = value.str().and_then(Language::from_code) else {
                return;
            };
            if action.state().as_ref() == Some(value) {
                return;
            }
            if let Err(e) = language.save() {
                eprintln!("Failed to save interface language: {e}");
                error.set_visible(true);
                return;
            }
            error.set_visible(false);
            action.set_state(value);
        });
    }

    pub fn current(&self) -> Language {
        Self::language(&self.0)
    }

    pub fn subscribe(&self, changed: impl Fn(Language) + 'static) -> Language {
        self.0
            .connect_state_notify(move |action| changed(Self::language(action)));
        self.current()
    }

    pub fn bind(
        &self,
        target: &impl IsA<glib::Object>,
        property: &str,
        text: Text,
    ) -> glib::Binding {
        self.0
            .bind_property("state", target, property)
            .transform_to(move |_, state: glib::Variant| {
                let language = Language::from_code(state.str()?)?;
                Some(text.get(language).to_owned())
            })
            .sync_create()
            .build()
    }

    pub fn label(&self, text: Text) -> gtk::Label {
        let label = gtk::Label::new(None);
        self.bind(&label, "label", text);
        label
    }

    pub fn button(&self, text: Text) -> gtk::Button {
        let button = gtk::Button::new();
        self.bind(&button, "label", text);
        button
    }

    pub fn icon_button(&self, icon: &str, title: Text) -> gtk::Button {
        let button = gtk::Button::from_icon_name(icon);
        button.add_css_class("flat");
        self.bind(&button, "tooltip-text", title);
        button
    }

    pub fn dynamic<T: IsA<glib::Object>>(&self, widget: T, property: &'static str) -> Localized<T> {
        Localized {
            widget,
            property,
            locale: self.clone(),
            binding: Rc::default(),
        }
    }

    fn language(action: &gio::SimpleAction) -> Language {
        action
            .state()
            .and_then(|state| Language::from_code(state.str()?))
            .unwrap_or_default()
    }
}

#[derive(Clone)]
pub struct Localized<T> {
    pub widget: T,
    property: &'static str,
    locale: Locale,
    binding: Rc<RefCell<Option<glib::Binding>>>,
}

impl<T: IsA<glib::Object>> Localized<T> {
    pub fn set(&self, text: Text) {
        if let Some(binding) = self.binding.take() {
            binding.unbind();
        }
        self.binding
            .replace(Some(self.locale.bind(&self.widget, self.property, text)));
    }
}
