use super::{
    locale::{Locale, Localized},
    text::{self, Text},
};
use gtk::{glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use voxa::{
    application::{DictionaryEntry, DictionaryError, DictionaryService},
    domain::Dictionary,
};

pub struct DictionaryEditor {
    locale: Locale,
    service: RefCell<DictionaryService>,
    editing: Cell<Option<usize>>,
    scroll: gtk::ScrolledWindow,
    spelling: gtk::Entry,
    variants: gtk::Box,
    save: Localized<gtk::Button>,
    cancel: gtk::Button,
    message: Localized<gtk::Label>,
    rows: gtk::Box,
    count: gtk::Label,
    summary: gtk::Label,
}

impl DictionaryEditor {
    pub fn new(
        locale: &Locale,
        pages: &gtk::Stack,
        panel: &gtk::Box,
        dictionary: DictionaryService,
    ) -> Rc<Self> {
        let page = super::SettingsPage::new(
            pages,
            panel,
            locale,
            text::DICTIONARY,
            "accessories-dictionary-symbolic",
        );
        let content = gtk::Box::new(gtk::Orientation::Vertical, 14);
        content.add_css_class("dictionary");
        let scroll = super::settings_list(&content);
        page.body.append(&scroll);

        let form = gtk::Box::new(gtk::Orientation::Vertical, 10);
        form.add_css_class("surface");
        form.add_css_class("word-form");
        content.append(&form);
        let spelling = gtk::Entry::new();
        locale.bind(&spelling, "placeholder-text", text::SPELLING_EXAMPLE);
        let title = field_label(locale.label(text::SPELLING));
        title.set_mnemonic_widget(Some(&spelling));
        form.append(&title);
        form.append(&spelling);
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        line.set_margin_top(4);
        line.append(&field_label(locale.label(text::PRONUNCIATION)));
        let optional = locale.label(text::OPTIONAL);
        optional.add_css_class("caption");
        line.append(&optional);
        form.append(&line);
        let variants = gtk::Box::new(gtk::Orientation::Vertical, 8);
        form.append(&variants);

        let message = gtk::Label::builder()
            .wrap(true)
            .xalign(0.)
            .visible(false)
            .build();
        message.add_css_class("caption");
        message.add_css_class("warning");
        form.append(&message);
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        actions.set_margin_top(4);
        let more = super::button(
            "list-add-symbolic",
            &locale.label(text::ANOTHER_VARIANT),
            "more-variants",
        );
        actions.append(&more);
        let space = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        space.set_hexpand(true);
        actions.append(&space);
        let cancel = locale.button(text::CANCEL);
        cancel.add_css_class("flat");
        cancel.set_visible(false);
        actions.append(&cancel);
        let save = gtk::Button::new();
        save.add_css_class("primary");
        save.set_sensitive(false);
        actions.append(&save);
        form.append(&actions);

        let heading = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        heading.set_margin_top(4);
        heading.append(&field_label(locale.label(text::WORDS)));
        let count = gtk::Label::new(None);
        count.add_css_class("word-count");
        heading.append(&count);
        content.append(&heading);
        let rows = gtk::Box::new(gtk::Orientation::Vertical, 0);
        rows.add_css_class("surface");
        content.append(&rows);
        let save = locale.dynamic(save, "label");
        save.set(text::ADD);
        let message = locale.dynamic(message, "label");
        let editor = Rc::new(Self {
            locale: locale.clone(),
            service: RefCell::new(dictionary),
            editing: Cell::new(None),
            scroll,
            spelling,
            variants,
            save,
            cancel,
            message,
            rows,
            count,
            summary: page.summary,
        });
        editor.add_variant("");
        if editor.service.borrow().entries().is_none() {
            form.set_sensitive(false);
            heading.set_visible(false);
            editor.rows.set_visible(false);
            editor.error(DictionaryError::Unreadable);
            pages.set_visible_child(&page.body);
            return editor;
        }
        editor.render();
        page.open.connect_clicked(glib::clone!(
            #[weak]
            editor,
            move |_| {
                editor.spelling.grab_focus();
            }
        ));
        editor.spelling.connect_changed(glib::clone!(
            #[weak]
            editor,
            move |_| editor.changed()
        ));
        more.connect_clicked(glib::clone!(
            #[weak]
            editor,
            move |_| {
                editor.add_variant("").grab_focus();
                editor.changed();
            }
        ));
        editor.cancel.connect_clicked(glib::clone!(
            #[weak]
            editor,
            move |_| editor.reset()
        ));
        editor.save.widget.connect_clicked(glib::clone!(
            #[weak]
            editor,
            move |_| editor.save()
        ));
        editor.spelling.connect_activate(glib::clone!(
            #[weak]
            editor,
            move |_| editor.save()
        ));
        editor
    }

    pub fn dictionary(&self) -> Dictionary {
        self.service.borrow().dictionary()
    }

    fn add_variant(self: &Rc<Self>, text: &str) -> gtk::Entry {
        let entry = gtk::Entry::builder().text(text).build();
        self.locale
            .bind(&entry, "placeholder-text", text::VARIANT_EXAMPLE);
        self.locale
            .bind(&entry, "secondary-icon-tooltip-text", text::REMOVE_VARIANT);
        entry.connect_icon_release(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |entry, _| {
                if editor.variants.first_child() == editor.variants.last_child() {
                    entry.set_text("");
                    entry.grab_focus();
                } else {
                    editor.variants.remove(entry);
                }
                editor.changed();
            }
        ));
        entry.connect_changed(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| editor.changed()
        ));
        entry.connect_activate(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| editor.save()
        ));
        self.variants.append(&entry);
        entry
    }

    fn variant_fields(&self) -> impl Iterator<Item = gtk::Entry> {
        std::iter::successors(self.variants.first_child(), WidgetExt::next_sibling)
            .map(|child| child.downcast().unwrap())
    }

    fn changed(&self) {
        let valid = !self.spelling.text().trim().is_empty();
        let multiple = self.variants.first_child() != self.variants.last_child();
        let mut draft = valid || self.editing.get().is_some() || multiple;
        for field in self.variant_fields() {
            let filled = !field.text().is_empty();
            field.set_secondary_icon_name((multiple || filled).then_some("window-close-symbolic"));
            draft |= filled;
        }
        self.save.widget.set_sensitive(valid);
        self.cancel.set_visible(draft);
        self.rows.set_sensitive(!draft);
        self.message.widget.set_visible(false);
    }

    fn reset(self: &Rc<Self>) {
        self.editing.set(None);
        self.spelling.set_text("");
        self.save.set(text::ADD);
        remove_children(&self.variants);
        self.add_variant("");
        self.changed();
        self.spelling.grab_focus();
    }

    fn edit(self: &Rc<Self>, index: usize) {
        let service = self.service.borrow();
        let entry = &service.entries().unwrap()[index];
        self.editing.set(Some(index));
        self.spelling.set_text(entry.spelling());
        self.save.set(text::SAVE);
        remove_children(&self.variants);
        for variant in entry.variants() {
            self.add_variant(variant);
        }
        if entry.variants().is_empty() {
            self.add_variant("");
        }
        self.changed();
        self.scroll.vadjustment().set_value(0.);
        self.spelling.grab_focus();
    }

    fn save(self: &Rc<Self>) {
        let result = self.service.borrow_mut().save_entry(
            self.editing.get(),
            &self.spelling.text(),
            self.variant_fields().map(|field| field.text()),
        );
        if let Err(error) = result {
            self.error(error);
            return;
        }
        self.reset();
        self.render();
    }

    fn remove(self: &Rc<Self>, index: usize) {
        let result = self.service.borrow_mut().remove(index);
        if let Err(error) = result {
            self.error(error);
            return;
        }
        self.render();
    }

    fn error(&self, error: DictionaryError) {
        self.message.set(match error {
            DictionaryError::Unreadable => text::DICTIONARY_UNREADABLE,
            DictionaryError::EmptySpelling => text::EMPTY_SPELLING,
            DictionaryError::Duplicate => text::DUPLICATE,
            DictionaryError::SaveFailed => text::DICTIONARY_SAVE_FAILED,
        });
        self.message.widget.set_visible(true);
        self.scroll.vadjustment().set_value(0.);
    }

    fn render(self: &Rc<Self>) {
        remove_children(&self.rows);
        let service = self.service.borrow();
        let entries = service.entries().unwrap();
        let count = entries.len().to_string();
        self.count.set_text(&count);
        self.summary
            .set_text(if entries.is_empty() { "" } else { &count });
        if entries.is_empty() {
            let empty = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            empty.set_halign(gtk::Align::Center);
            empty.add_css_class("empty-words");
            empty.append(&gtk::Image::from_icon_name(
                "accessories-dictionary-symbolic",
            ));
            empty.append(&self.locale.label(text::NO_WORDS));
            self.rows.append(&empty);
        }
        for (index, entry) in entries.iter().enumerate().rev() {
            if self.rows.first_child().is_some() {
                self.rows
                    .append(&gtk::Separator::new(gtk::Orientation::Horizontal));
            }
            self.rows.append(&self.row(index, entry));
        }
    }

    fn row(self: &Rc<Self>, index: usize, entry: &DictionaryEntry) -> gtk::Box {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        row.add_css_class("word-row");
        let labels = gtk::Box::new(gtk::Orientation::Vertical, 3);
        labels.set_hexpand(true);
        labels.set_valign(gtk::Align::Center);
        let spelling = field_label(gtk::Label::new(Some(entry.spelling())));
        spelling.set_wrap(true);
        spelling.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        labels.append(&spelling);
        if !entry.variants().is_empty() {
            let variants = gtk::Label::builder()
                .xalign(0.)
                .wrap(true)
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .label(entry.variants().join(" · "))
                .build();
            variants.add_css_class("caption");
            labels.append(&variants);
        }
        row.append(&labels);
        let stack = gtk::Stack::builder()
            .hhomogeneous(false)
            .valign(gtk::Align::Center)
            .build();
        row.append(&stack);
        let tools = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let locale = &self.locale;
        let edit = icon_button(locale, "document-edit-symbolic", text::EDIT);
        let trash = icon_button(locale, "user-trash-symbolic", text::DELETE);
        trash.add_css_class("trash");
        tools.append(&edit);
        tools.append(&trash);
        stack.add_named(&tools, Some("tools"));
        let confirm = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let cancel = locale.button(text::CANCEL);
        cancel.add_css_class("flat");
        let remove = locale.button(text::DELETE);
        remove.add_css_class("destructive-action");
        confirm.append(&cancel);
        confirm.append(&remove);
        stack.add_named(&confirm, Some("confirm"));
        edit.connect_clicked(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| editor.edit(index)
        ));
        trash.connect_clicked(glib::clone!(
            #[weak]
            stack,
            move |_| stack.set_visible_child_name("confirm")
        ));
        cancel.connect_clicked(glib::clone!(
            #[weak]
            stack,
            move |_| stack.set_visible_child_name("tools")
        ));
        remove.connect_clicked(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| editor.remove(index)
        ));
        row
    }
}

fn field_label(label: gtk::Label) -> gtk::Label {
    label.set_xalign(0.);
    label.add_css_class("word-label");
    label
}

fn icon_button(locale: &Locale, icon: &str, title: Text) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.add_css_class("flat");
    locale.bind(&button, "tooltip-text", title);
    button
}

fn remove_children(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}
