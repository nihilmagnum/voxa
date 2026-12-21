use super::{Locale, Localized, RemoveButton, Summary, cloud::model_choices, text};
use gtk::{gio, glib, prelude::*};
use std::{cell::RefCell, rc::Rc};
use voxa::{
    application::{ApiBase, CloudError, CompatibleEditor, ConnectionError, Editor, ServerModelId},
    infrastructure::cloud::compatible::Connection,
};

pub(super) fn add_page(locale: &Locale, stack: &gtk::Stack, editors: &gtk::Box, summary: &Summary) {
    let panel = gtk::Box::new(gtk::Orientation::Vertical, 10);
    let tab = stack.add_named(&panel, Some("compatible"));
    locale.bind(&tab, "title", text::CUSTOM_API);
    let notice = locale.label(text::CUSTOM_NOTICE);
    notice.set_wrap(true);
    notice.set_xalign(0.);
    notice.add_css_class("caption");
    panel.append(&notice);

    let form = gtk::Box::new(gtk::Orientation::Vertical, 8);
    form.add_css_class("api-key");
    panel.append(&form);
    let address_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let address = gtk::Entry::builder()
        .hexpand(true)
        .input_purpose(gtk::InputPurpose::Url)
        .build();
    locale.bind(&address, "placeholder-text", text::BASE_URL);
    address_row.append(&address);
    let RemoveButton {
        menu: forget,
        confirm,
    } = RemoveButton::new(locale, text::REMOVE_SERVER);
    address_row.append(&forget);
    form.append(&address_row);

    let auth = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let key = gtk::PasswordEntry::builder()
        .hexpand(true)
        .show_peek_icon(true)
        .build();
    auth.append(&key);
    let load = locale.button(text::LOAD_MODELS);
    load.add_css_class("new-recording");
    auth.append(&load);
    form.append(&auth);

    let manual = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let model = gtk::Entry::builder().hexpand(true).build();
    locale.bind(&model, "placeholder-text", text::MODEL_ID);
    manual.append(&model);
    let select = locale.button(text::SELECT);
    select.add_css_class("primary");
    manual.append(&select);
    form.append(&manual);

    let status = gtk::Label::builder().wrap(true).xalign(0.).build();
    status.add_css_class("caption");
    panel.append(&status);
    let rows = gtk::Box::new(gtk::Orientation::Vertical, 0);
    rows.set_valign(gtk::Align::Start);
    rows.add_css_class("surface");
    let scroll = super::super::settings_list(&rows);
    scroll.set_min_content_height(62);
    panel.append(&scroll);
    let retry = locale.button(text::RETRY_KEY_REMOVAL);
    editors.append(&retry);

    let page = Rc::new(ServerPage {
        summary: summary.clone(),
        locale: locale.clone(),
        form,
        notice: locale.dynamic(notice, "label"),
        status: locale.dynamic(status, "label"),
        address,
        forget,
        retry,
        key: locale.dynamic(key, "placeholder-text"),
        load,
        model,
        select,
        rows,
        models: RefCell::default(),
        loading: RefCell::default(),
    });
    if let Some(server) = summary.service.saved_server() {
        page.address.set_text(server.base_url.as_str());
    }
    page.reset();
    page.set_busy(false);
    page.retry.connect_clicked(glib::clone!(
        #[weak]
        page,
        move |_| page.retry_removal()
    ));
    page.address.connect_changed(glib::clone!(
        #[weak]
        page,
        move |_| {
            page.key.widget.set_text("");
            page.model.set_text("");
            page.reset();
        }
    ));
    page.key.widget.connect_changed(glib::clone!(
        #[weak]
        page,
        move |_| page.reset()
    ));
    page.model.connect_changed(glib::clone!(
        #[weak]
        page,
        move |_| page.render()
    ));
    page.load.connect_clicked(glib::clone!(
        #[weak]
        page,
        move |_| page.load_models()
    ));
    page.key.widget.connect_activate(glib::clone!(
        #[weak]
        page,
        move |_| page.load_models()
    ));
    page.address.connect_activate(glib::clone!(
        #[weak]
        page,
        move |_| page.load_models()
    ));
    page.select.connect_clicked(glib::clone!(
        #[weak]
        page,
        move |_| {
            page.select_model(&page.model.text());
        }
    ));
    page.model.connect_activate(glib::clone!(
        #[weak]
        page,
        move |_| {
            if page.select.is_sensitive() {
                page.select.emit_clicked();
            }
        }
    ));
    confirm.connect_clicked(glib::clone!(
        #[weak]
        page,
        move |_| page.remove()
    ));
    panel.connect_unmap(glib::clone!(
        #[weak]
        page,
        move |_| {
            page.key.widget.set_text("");
            page.cancel_loading();
        }
    ));
    panel.connect_map(move |_| {
        page.render();
        if page.saved_here().is_some() && page.form.is_sensitive() {
            page.load_models();
        }
    });
}

struct ServerPage {
    summary: Summary,
    locale: Locale,
    form: gtk::Box,
    notice: Localized<gtk::Label>,
    status: Localized<gtk::Label>,
    address: gtk::Entry,
    forget: gtk::MenuButton,
    retry: gtk::Button,
    key: Localized<gtk::PasswordEntry>,
    load: gtk::Button,
    model: gtk::Entry,
    select: gtk::Button,
    rows: gtk::Box,
    models: RefCell<Vec<ServerModelId>>,
    loading: RefCell<Option<glib::JoinHandle<()>>>,
}

impl ServerPage {
    fn base(&self) -> Option<ApiBase> {
        ApiBase::try_from(self.address.text().to_string()).ok()
    }

    fn saved_here(&self) -> Option<CompatibleEditor> {
        let base = self.base()?;
        self.summary
            .service
            .saved_server()
            .filter(|s| s.base_url == base)
    }

    fn connection(&self) -> Option<Connection> {
        Some(Connection::new(
            self.base()?,
            &self.key.widget.text(),
            self.summary.service.saved_server().as_ref(),
        ))
    }

    fn cancel_loading(&self) {
        if let Some(task) = self.loading.take() {
            task.abort();
        }
        self.load.set_sensitive(self.base().is_some());
    }

    fn reset(self: &Rc<Self>) {
        self.cancel_loading();
        self.models.borrow_mut().clear();
        let base = self.base();
        let saved = self.saved_here();
        self.forget.set_visible(saved.is_some());
        self.key.set(if saved.as_ref().is_some_and(|s| s.has_key) {
            text::SAVED_KEY
        } else {
            text::OPTIONAL_KEY
        });
        let http = base.as_ref().is_some_and(|b| !b.is_https());
        self.notice.set(if http {
            text::HTTP_NOTICE
        } else {
            text::CUSTOM_NOTICE
        });
        if http {
            self.notice.widget.add_css_class("warning");
        } else {
            self.notice.widget.remove_css_class("warning");
        }
        self.status.widget.remove_css_class("warning");
        self.status.set(
            if base.is_none() && !self.address.text().trim().is_empty() {
                text::BAD_URL
            } else {
                text::CUSTOM_HINT
            },
        );
        self.render();
    }

    fn error(&self, message: text::Text) {
        self.status.widget.add_css_class("warning");
        self.status.set(message);
    }

    fn load_models(self: &Rc<Self>) {
        if !self.load.is_sensitive() {
            return;
        }
        let Some(connection) = self.connection() else {
            return;
        };
        self.load.set_sensitive(false);
        self.status.widget.remove_css_class("warning");
        self.status.set(text::UPDATING);
        let page = self.clone();
        let task = glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(move || connection.models())
                .await
                .unwrap_or(Err(CloudError::Unavailable));
            page.loading.take();
            page.load.set_sensitive(true);
            match result {
                Ok(models) => {
                    page.models.replace(models);
                    page.status.set(text::CUSTOM_LIST);
                }
                Err(error) => {
                    page.models.take();
                    page.error(match error {
                        CloudError::Keyring => text::KEYRING_FAILED,
                        CloudError::Limit => text::API_LIMIT,
                        CloudError::Access => text::CUSTOM_ACCESS,
                        CloudError::NoModels => text::CUSTOM_NO_MODELS,
                        _ => text::MANUAL_MODEL,
                    });
                }
            }
            page.render();
        });
        self.loading.replace(Some(task));
    }

    fn select_model(self: &Rc<Self>, model: &str) {
        let (Some(base), Some(model)) = (self.base(), ServerModelId::parse(model)) else {
            return;
        };
        let key = self.key.widget.text().to_string();
        self.set_busy(true);
        let page = self.clone();
        glib::spawn_future_local(async move {
            if !page.form.is_mapped() {
                page.set_busy(false);
                return;
            }
            let result = page
                .summary
                .service
                .select_server(base, model, key, || {
                    page.summary.update();
                    let models = page.models.take();
                    page.model.set_text("");
                    page.key.widget.set_text("");
                    page.models.replace(models);
                    page.forget.set_visible(true);
                    page.status.widget.remove_css_class("warning");
                    page.status.set(text::CUSTOM_SAVED);
                    page.render();
                })
                .await;
            page.set_busy(false);
            if let Err(error) = result {
                page.connection_error(error);
            }
        });
    }

    fn remove(self: &Rc<Self>) {
        self.set_busy(true);
        let page = self.clone();
        glib::spawn_future_local(async move {
            let result = page
                .summary
                .service
                .forget_server(|| {
                    page.summary.update();
                    page.address.set_text("");
                })
                .await;
            page.set_busy(false);
            if let Err(error) = result {
                page.connection_error(error);
            }
        });
    }

    fn retry_removal(self: &Rc<Self>) {
        self.set_busy(true);
        let page = self.clone();
        glib::spawn_future_local(async move {
            let result = page.summary.service.remove_pending_key().await;
            page.set_busy(false);
            match result {
                Ok(()) => {
                    page.summary.update();
                    page.reset();
                }
                Err(error) => page.connection_error(error),
            }
        });
    }

    fn set_busy(&self, busy: bool) {
        if busy {
            self.cancel_loading();
        }
        let settings = self.summary.service.settings();
        let pending = settings.as_ref().and_then(|s| s.pending_key_removal());
        self.retry.set_visible(pending.is_some());
        self.retry.set_sensitive(!busy);
        self.retry.set_tooltip_text(pending.map(ApiBase::as_str));
        self.form.set_sensitive(!busy && pending.is_none());
        self.rows.set_sensitive(!busy && pending.is_none());
    }

    fn connection_error(&self, error: ConnectionError) {
        let warning = match error {
            ConnectionError::Credentials => text::KEYRING_FAILED,
            ConnectionError::Removal => text::REMOVE_KEY_FAILED,
            ConnectionError::Settings => text::MODEL_SAVE_FAILED,
            ConnectionError::Access => text::CUSTOM_ACCESS,
            ConnectionError::Superseded => text::SELECTION_CANCELLED,
        };
        if !self.summary.enabled.is_active() {
            self.summary.title.set(warning.clone());
        }
        self.error(warning);
    }

    fn render(self: &Rc<Self>) {
        let query = self.model.text();
        self.select
            .set_sensitive(ServerModelId::parse(&query).is_some() && self.base().is_some());
        let Some(settings) = self.summary.service.settings() else {
            return;
        };
        let saved = self.saved_here();
        let selected = saved
            .as_ref()
            .filter(|_| {
                matches!(settings.editor(), Editor::Compatible(_))
                    && self.key.widget.text().is_empty()
            })
            .map(|s| s.model.as_str());
        let models = self.models.borrow();
        let mut ids: Vec<_> = models.iter().map(ServerModelId::as_str).collect();
        if let Some(saved) = &saved
            && !ids.contains(&saved.model.as_str())
        {
            ids.insert(0, saved.model.as_str());
        }
        self.rows.set_visible(!ids.is_empty());
        model_choices(
            &self.locale,
            &self.rows,
            ids,
            &query,
            selected,
            glib::clone!(
                #[weak(rename_to=page)]
                self,
                move |id| page.select_model(&id)
            ),
        );
    }
}
