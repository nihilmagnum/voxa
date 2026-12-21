use super::{Locale, Localized, RemoveButton, Summary, model_row, render_models, text};
use gtk::{glib, prelude::*};
use std::{cell::RefCell, rc::Rc};
use voxa::application::{CloudError, CloudProvider, ConnectionError};

pub(super) fn add_provider(
    locale: &Locale,
    stack: &gtk::Stack,
    provider: CloudProvider,
    summary: &Summary,
) {
    let panel = gtk::Box::new(gtk::Orientation::Vertical, 10);
    stack.add_titled(&panel, Some(provider.name()), provider.name());
    let privacy = locale.label(text::cloud_notice(provider.name()));
    privacy.set_wrap(true);
    privacy.set_xalign(0.);
    privacy.add_css_class("caption");
    panel.append(&privacy);

    let form = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    form.add_css_class("api-key");
    let key = gtk::PasswordEntry::builder()
        .hexpand(true)
        .show_peek_icon(true)
        .build();
    form.append(&key);
    let save = gtk::Button::builder().sensitive(false).build();
    save.add_css_class("primary");
    form.append(&save);
    let refresh = gtk::Button::from_icon_name("view-refresh-symbolic");
    refresh.add_css_class("flat");
    locale.bind(&refresh, "tooltip-text", text::REFRESH_MODELS);
    form.append(&refresh);
    let RemoveButton {
        menu: delete,
        confirm,
    } = RemoveButton::new(locale, text::REMOVE_KEY);
    form.append(&delete);
    panel.append(&form);

    let status = gtk::Label::builder().wrap(true).xalign(0.).build();
    status.add_css_class("caption");
    panel.append(&status);
    let search = gtk::SearchEntry::builder().visible(false).build();
    locale.bind(&search, "placeholder-text", text::SEARCH);
    panel.append(&search);
    let rows = gtk::Box::new(gtk::Orientation::Vertical, 0);
    rows.set_valign(gtk::Align::Start);
    rows.add_css_class("surface");
    let scroll = super::super::settings_list(&rows);
    scroll.set_min_content_height(120);
    panel.append(&scroll);
    let page = Rc::new(CloudPage {
        provider,
        locale: locale.clone(),
        summary: summary.clone(),
        status: locale.dynamic(status, "label"),
        key: locale.dynamic(key.clone(), "placeholder-text"),
        save: locale.dynamic(save.clone(), "label"),
        form,
        refresh: refresh.clone(),
        delete,
        rows,
        search: search.clone(),
        models: RefCell::default(),
    });
    page.connected(false);
    key.connect_changed(glib::clone!(
        #[weak]
        save,
        move |entry| {
            save.set_sensitive(!entry.text().trim().is_empty());
        }
    ));
    key.connect_activate(glib::clone!(
        #[weak]
        save,
        move |_| {
            if save.is_sensitive() {
                save.emit_clicked();
            }
        }
    ));
    save.connect_clicked(glib::clone!(
        #[weak]
        page,
        move |_| {
            if let Some(root) = page.form.root() {
                root.set_focus(gtk::Widget::NONE);
            }
            let key = page.key.widget.text().to_string();
            page.key.widget.set_text("");
            page.run(Operation::Connect(key));
        }
    ));
    refresh.connect_clicked(glib::clone!(
        #[weak]
        page,
        move |_| page.run(Operation::Load)
    ));
    confirm.connect_clicked(glib::clone!(
        #[weak]
        page,
        move |_| page.run(Operation::Forget)
    ));
    search.connect_search_changed(glib::clone!(
        #[weak]
        page,
        move |_| page.render()
    ));
    panel.connect_unmap(move |_| key.set_text(""));
    panel.connect_map(move |_| page.run(Operation::Load));
}

enum Operation {
    Load,
    Connect(String),
    Forget,
}

struct CloudPage {
    provider: CloudProvider,
    locale: Locale,
    summary: Summary,
    status: Localized<gtk::Label>,
    key: Localized<gtk::PasswordEntry>,
    save: Localized<gtk::Button>,
    form: gtk::Box,
    refresh: gtk::Button,
    delete: gtk::MenuButton,
    rows: gtk::Box,
    search: gtk::SearchEntry,
    models: RefCell<Vec<String>>,
}

impl CloudPage {
    fn connected(&self, saved: bool) {
        self.key
            .set(if saved { text::NEW_KEY } else { text::API_KEY });
        self.save.set(if saved {
            text::REPLACE_KEY
        } else {
            text::CONNECT
        });
        self.delete.set_visible(saved);
        self.refresh.set_visible(saved);
    }

    fn run(self: &Rc<Self>, operation: Operation) {
        if !self.form.get_sensitive() {
            return;
        }
        let provider = self.provider;
        let deleting = matches!(operation, Operation::Forget);
        let loading = matches!(operation, Operation::Load);
        self.form.set_sensitive(false);
        self.rows.set_visible(false);
        self.search.set_visible(false);
        self.status.widget.remove_css_class("warning");
        self.status.set(text::UPDATING);
        let page = self.clone();
        glib::spawn_future_local(async move {
            let result = match operation {
                Operation::Forget => match page
                    .summary
                    .service
                    .disconnect(provider, || page.summary.update())
                    .await
                {
                    Ok(()) => Ok(None),
                    Err(ConnectionError::Settings) => {
                        page.form.set_sensitive(true);
                        page.status.widget.add_css_class("warning");
                        page.status.set(text::MODEL_SAVE_FAILED);
                        page.render();
                        return;
                    }
                    Err(_) => Err(CloudError::Keyring),
                },
                Operation::Connect(_) if !page.form.is_mapped() => Err(CloudError::Superseded),
                Operation::Connect(key) => page
                    .summary
                    .service
                    .connect_cloud(provider, key)
                    .await
                    .map(Some),
                Operation::Load => page.summary.service.cloud_models(provider).await,
            };
            page.form.set_sensitive(true);
            match result {
                Ok(models) => {
                    let saved = models.is_some();
                    page.connected(saved);
                    page.models.replace(models.unwrap_or_default());
                    page.search.set_text("");
                    page.status.set(if saved {
                        text::KEY_SAVED
                    } else {
                        text::KEY_HINT
                    });
                }
                Err(error) => {
                    if deleting && !page.summary.enabled.is_active() {
                        page.summary.title.set(text::REMOVE_KEY_FAILED);
                    }
                    if loading {
                        page.models.take();
                        if !matches!(error, CloudError::Keyring) {
                            page.connected(true);
                        }
                    }
                    page.status.widget.add_css_class("warning");
                    page.status.set(match error {
                        CloudError::Keyring if deleting => text::REMOVE_KEY_FAILED,
                        CloudError::Keyring => text::KEYRING_FAILED,
                        CloudError::Access => text::KEY_REJECTED,
                        CloudError::Limit => text::API_LIMIT,
                        CloudError::Unavailable | CloudError::Timeout => text::API_UNAVAILABLE,
                        CloudError::NoModels => text::NO_CLOUD_MODELS,
                        CloudError::Superseded => text::KEY_CHANGE_CANCELLED,
                    });
                }
            }
            page.render();
        });
    }

    fn render(self: &Rc<Self>) {
        if !self.form.get_sensitive() {
            return;
        }
        let Some(settings) = self.summary.service.settings() else {
            return;
        };
        let selected = settings
            .editor()
            .provider()
            .filter(|p| *p == self.provider)
            .map(|_| settings.editor().name());
        let models = self.models.borrow();
        self.search.set_visible(!models.is_empty());
        self.rows.set_visible(!models.is_empty());
        model_choices(
            &self.locale,
            &self.rows,
            models.iter().map(String::as_str),
            &self.search.text(),
            selected,
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |model| {
                    if page
                        .summary
                        .service
                        .select_cloud(page.provider, model)
                        .is_err()
                    {
                        page.status.widget.add_css_class("warning");
                        page.status.set(text::MODEL_SAVE_FAILED);
                        return;
                    }
                    page.summary.update();
                    page.render();
                }
            ),
        );
    }
}

pub(super) fn model_choices<'a>(
    locale: &Locale,
    rows: &gtk::Box,
    models: impl IntoIterator<Item = &'a str>,
    query: &str,
    selected: Option<&str>,
    choose: impl Fn(String) + Clone + 'static,
) {
    let query = query.trim().to_lowercase();
    let mut visible: Vec<_> = models
        .into_iter()
        .filter(|id| id.to_lowercase().contains(&query))
        .collect();
    visible.sort_by_key(|id| Some(*id) != selected);
    render_models(locale, rows, visible, |id| {
        if let Some(action) = model_row(
            locale,
            rows,
            id,
            id,
            None,
            Some(id) == selected,
            text::SELECT,
        ) {
            let model = id.to_owned();
            let choose = choose.clone();
            action.connect_clicked(move |_| choose(model.clone()));
        }
    });
}
