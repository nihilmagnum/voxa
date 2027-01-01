mod cloud;
mod compatible;
mod languages;
mod prompt;
mod recognition;

use super::{
    locale::{Locale, Localized},
    text::{self, Text},
};
use gtk::{glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    num::NonZeroU16,
    rc::Rc,
};
use voxa::application::{
    CatalogState, CloudProvider, Download, DownloadTarget, Editor, LanguageCode, Model,
    ModelCatalog, ModelError, ModelId, ModelKind, ModelService, SpeechModel,
};
use voxa::domain::{EditMode, EditSettings};

pub fn add_page(
    locale: &Locale,
    pages: &gtk::Stack,
    panel: &gtk::Box,
    service: Rc<ModelService>,
    location: gtk::Stack,
) -> gtk::Button {
    let page = super::SettingsPage::new(pages, panel, locale, text::MODELS, "view-grid-symbolic");
    let Some(settings) = service.settings() else {
        locale.bind(&page.summary, "label", text::MODEL_SETTINGS_ERROR);
        page.summary.add_css_class("warning");
        let notice = locale.label(text::MODEL_SETTINGS_UNREADABLE);
        notice.set_wrap(true);
        notice.set_xalign(0.);
        page.body.append(&notice);
        return page.open;
    };
    let tabs = gtk::Stack::new();
    let switcher = gtk::StackSwitcher::builder().stack(&tabs).build();
    switcher.add_css_class("segments");
    page.body.append(&switcher);
    page.body.append(&tabs);

    let speech = gtk::Box::new(gtk::Orientation::Vertical, 12);
    let speech_tab = tabs.add_named(&speech, Some("speech"));
    locale.bind(&speech_tab, "title", text::RECOGNITION);
    let editors = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let editors_tab = tabs.add_named(&editors, Some("editors"));
    locale.bind(&editors_tab, "title", text::POSTPROCESSING);
    let toggle = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    let title = gtk::Label::new(None);
    title.set_hexpand(true);
    title.set_xalign(0.);
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    toggle.append(&title);
    let enabled = gtk::Switch::builder()
        .active(settings.enabled_editor().is_some())
        .build();
    title.set_mnemonic_widget(Some(&enabled));
    enabled.add_css_class("revision");
    toggle.append(&enabled);
    editors.append(&toggle);

    let search_mode = recognition::add(locale, &speech, &service);
    let summary = Summary {
        search_mode,
        service,
        label: locale.dynamic(page.summary, "label"),
        title: locale.dynamic(title, "label"),
        enabled: enabled.clone(),
        timeout: gtk::Adjustment::new(1., 1., f64::from(u16::MAX), 1., 10., 0.),
        location,
    };
    let disabled = locale.label(text::EDITING_DISABLED);
    disabled.set_wrap(true);
    disabled.set_xalign(0.);
    disabled.add_css_class("caption");
    editors.append(&disabled);
    let editing = editing_options(locale, pages, &page.body, &summary, &settings.editing);
    editors.append(&editing);
    let providers = gtk::Stack::new();
    let choices = gtk::StackSwitcher::builder().stack(&providers).build();
    choices.add_css_class("segments");
    editors.append(&choices);
    editors.append(&providers);
    let local = gtk::Box::new(gtk::Orientation::Vertical, 10);
    providers.add_titled(&local, Some("Ollama"), "Ollama");
    let recognizers = ModelList::new(locale, ModelKind::Speech, &speech, &summary);
    let ollama = ModelList::new(locale, ModelKind::Editor, &local, &summary);
    for provider in CloudProvider::ALL {
        cloud::add_provider(locale, &providers, provider, &summary);
    }
    compatible::add_page(locale, &providers, &editors, &summary);
    providers.set_visible_child_name(provider_tab(settings.editor()));
    summary.update();
    enabled.connect_active_notify(glib::clone!(
        #[weak]
        ollama,
        move |switch| {
            if switch.is_active() == ollama.enabled() {
                return;
            }
            if ollama
                .summary
                .service
                .set_postprocessing(switch.is_active())
                .is_err()
            {
                switch.set_active(ollama.enabled());
                ollama.summary.title.set(text::MODEL_SAVE_FAILED);
                return;
            }
            ollama.summary.update();
            if !switch.is_active() && ollama.cancel.get_visible() {
                ollama.cancel.emit_clicked();
            }
        }
    ));
    enabled
        .bind_property("active", &disabled, "visible")
        .sync_create()
        .invert_boolean()
        .build();
    for control in [
        editing.upcast_ref::<gtk::Widget>(),
        choices.upcast_ref(),
        providers.upcast_ref(),
    ] {
        enabled
            .bind_property("active", control, "visible")
            .sync_create()
            .build();
    }
    speech.connect_map(move |_| recognizers.refresh());
    local.connect_map(move |_| ollama.refresh());
    page.open
}

fn editing_options(
    locale: &Locale,
    pages: &gtk::Stack,
    models: &gtk::Box,
    summary: &Summary,
    settings: &EditSettings,
) -> gtk::Box {
    let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
    card.add_css_class("surface");
    card.add_css_class("editing");
    let edit = locale.button(text::EDIT);
    edit.add_css_class("new-recording");
    let open = edit.clone();
    let mode_summary = summary.clone();
    let buttons = mode_buttons(
        locale,
        [EditMode::Gentle, EditMode::Concise, EditMode::Custom],
        settings.mode(),
        move |mode| {
            let Some(settings) = mode_summary.service.settings() else {
                return false;
            };
            if mode == settings.editing.mode() {
                return true;
            }
            if mode == EditMode::Custom && settings.editing.custom_prompt().trim().is_empty() {
                open.emit_clicked();
                return false;
            }
            if mode_summary.service.set_edit_mode(mode).is_err() {
                mode_summary.title.set(text::MODEL_SAVE_FAILED);
                return false;
            }
            mode_summary.update();
            true
        },
    );
    let [_, _, custom] = &buttons;
    prompt::add(locale, pages, models, summary, &edit, custom);
    card.append(&mode_row(
        locale,
        text::EDIT_MODE,
        text::EDIT_MODE_HINT,
        &buttons,
    ));
    card.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    let timeout = timeout_row(locale, summary);
    let validate = gtk::Switch::builder()
        .active(settings.builtin_validation_enabled())
        .build();
    validate.add_css_class("revision");
    let summary = summary.clone();
    validate.connect_state_set(move |switch, enabled| {
        if switch.state() == enabled {
            return glib::Propagation::Proceed;
        }
        if summary.service.set_edit_validation(enabled).is_err() {
            switch.set_active(switch.state());
            summary.title.set(text::MODEL_SAVE_FAILED);
            return glib::Propagation::Stop;
        }
        summary.update();
        glib::Propagation::Proceed
    });
    let validation = row(
        locale,
        text::VALIDATE_EDITS,
        &locale.label(text::VALIDATE_EDITS_HINT),
        &validate,
    );
    let prompt = row(
        locale,
        text::CUSTOM_PROMPT,
        &locale.label(text::CUSTOM_PROMPT_HINT),
        &edit,
    );
    custom
        .bind_property("active", &validation, "visible")
        .sync_create()
        .invert_boolean()
        .build();
    custom
        .bind_property("active", &prompt, "visible")
        .sync_create()
        .build();
    card.append(&validation);
    card.append(&prompt);
    card.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    card.append(&timeout);
    card
}

fn timeout_row(locale: &Locale, summary: &Summary) -> gtk::Box {
    let timeout = gtk::SpinButton::builder()
        .adjustment(&summary.timeout)
        .numeric(true)
        .update_policy(gtk::SpinButtonUpdatePolicy::IfValid)
        .snap_to_ticks(true)
        .width_chars(5)
        .build();
    let service = summary.service.clone();
    let summary = summary.clone();
    let input = timeout.connect_changed(move |spin| {
        let Ok(seconds) = spin.text().parse::<NonZeroU16>() else {
            return;
        };
        if summary.service.set_edit_timeout(seconds).is_err() {
            if let Some(settings) = summary.service.settings() {
                spin.set_value(settings.edit_timeout().as_secs_f64());
            }
            summary.title.set(text::MODEL_SAVE_FAILED);
            return;
        }
        summary.update();
    });
    timeout.connect_output(move |spin| {
        // При подстановке лимита сервиса GTK тоже посылает changed.
        let value = spin.value_as_int().to_string();
        if spin.text() == value {
            return glib::Propagation::Stop;
        }
        let saved = service.settings().map(|s| s.edit_timeout().as_secs_f64());
        if saved != Some(spin.value()) {
            return glib::Propagation::Proceed;
        }
        spin.block_signal(&input);
        spin.set_text(&value);
        spin.unblock_signal(&input);
        glib::Propagation::Stop
    });
    row(
        locale,
        text::EDIT_TIMEOUT,
        &locale.label(text::EDIT_TIMEOUT_HINT),
        &timeout,
    )
}

fn mode_buttons<T: Copy + Eq + Into<Text> + 'static, const N: usize>(
    locale: &Locale,
    options: [T; N],
    selected: T,
    save: impl Fn(T) -> bool + 'static,
) -> [gtk::ToggleButton; N] {
    let buttons = options.map(|mode| {
        let button = gtk::ToggleButton::new();
        locale.bind(&button, "label", mode.into());
        button
    });
    for button in buttons.iter().skip(1) {
        button.set_group(buttons.first());
    }
    let current = Rc::new(glib::WeakRef::new());
    let save = Rc::new(save);
    for (mode, button) in options.into_iter().zip(&buttons) {
        if selected == mode {
            button.set_active(true);
            current.set(Some(button));
        }
        let save = save.clone();
        let current = current.clone();
        button.connect_toggled(move |button| {
            if !button.is_active() || current.upgrade().as_ref() == Some(button) {
                return;
            }
            if save(mode) {
                current.set(Some(button));
            } else if let Some(previous) = current.upgrade() {
                previous.set_active(true);
            }
        });
    }
    buttons
}

fn mode_row(locale: &Locale, title: Text, hint: Text, buttons: &[gtk::ToggleButton]) -> gtk::Box {
    let choices = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    choices.add_css_class("linked");
    choices.add_css_class("segments");
    for button in buttons {
        choices.append(button);
    }
    row(locale, title, &locale.label(hint), &choices)
}

fn row(
    locale: &Locale,
    title: Text,
    hint: &gtk::Label,
    control: &impl IsA<gtk::Widget>,
) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.add_css_class("option-row");
    let labels = gtk::Box::new(gtk::Orientation::Vertical, 3);
    labels.set_hexpand(true);
    let title = locale.label(title);
    title.set_xalign(0.);
    title.set_mnemonic_widget(Some(control));
    labels.append(&title);
    hint.set_xalign(0.);
    hint.set_wrap(true);
    hint.add_css_class("caption");
    labels.append(hint);
    row.append(&labels);
    control.set_valign(gtk::Align::Center);
    row.append(control);
    row
}

#[derive(Clone)]
struct Summary {
    search_mode: gtk::Box,
    service: Rc<ModelService>,
    label: Localized<gtk::Label>,
    title: Localized<gtk::Label>,
    enabled: gtk::Switch,
    timeout: gtk::Adjustment,
    location: gtk::Stack,
}

impl Summary {
    fn update(&self) {
        let Some(settings) = self.service.settings() else {
            return;
        };
        let selected = settings.speech();
        self.search_mode.set_visible(
            self.service.whisper_override.is_some() || matches!(selected, SpeechModel::Whisper(_)),
        );
        let speech = if self.service.whisper_override.is_some() {
            Text::plain("VOXA_MODEL".to_owned())
        } else if self.service.speech_weights().is_some() {
            Text::plain(speech_name(selected))
        } else {
            text::CHOOSE_SPEECH
        };
        let provider = provider_tab(settings.editor());
        let (source, name) = match settings.editor() {
            Editor::Cloud { model, .. } => (provider, model.clone()),
            Editor::Ollama(tag) => (provider, display_name(tag)),
            Editor::Compatible(server) => {
                (server.base_url.as_str(), server.model.as_str().to_owned())
            }
        };
        self.title
            .set(text::EDIT_TEXT.map(|label| format!("{label} · {source} · {name}")));
        let enabled = settings.enabled_editor().is_some();
        self.enabled.set_active(enabled);
        self.timeout
            .set_value(settings.edit_timeout().as_secs_f64());
        self.location
            .set_visible_child_name(if enabled { provider } else { "Ollama" });
        if let Some(badge) = self.location.child_by_name("compatible") {
            badge.set_tooltip_text(settings.server().map(|s| s.base_url.as_str()));
        }
        let editor = if enabled {
            Text::plain(name)
        } else {
            text::NO_EDITING
        };
        self.label.set(text::model_summary(speech, editor));
    }
}

struct RemoveButton {
    menu: gtk::MenuButton,
    confirm: gtk::Button,
}

impl RemoveButton {
    fn new(locale: &Locale, label: Text) -> Self {
        let button = gtk::MenuButton::builder()
            .icon_name("user-trash-symbolic")
            .build();
        button.add_css_class("flat");
        locale.bind(&button, "tooltip-text", label.clone());
        let confirm = locale.button(label);
        confirm.add_css_class("destructive-action");
        let popover = gtk::Popover::builder().child(&confirm).build();
        confirm.connect_clicked(glib::clone!(
            #[weak]
            popover,
            move |_| popover.popdown()
        ));
        button.set_popover(Some(&popover));
        Self {
            menu: button,
            confirm,
        }
    }
}

fn provider_tab(editor: &Editor) -> &'static str {
    match editor {
        Editor::Ollama(_) => "Ollama",
        Editor::Cloud { provider, .. } => provider.name(),
        Editor::Compatible(_) => "compatible",
    }
}

struct ModelList {
    locale: Locale,
    kind: ModelKind,
    summary: Summary,
    catalog: RefCell<Option<ModelCatalog>>,
    search: gtk::SearchEntry,
    rows: gtk::Box,
    notice: Localized<gtk::Label>,
    busy: Cell<bool>,
    cancel: gtk::Button,
}

impl ModelList {
    fn new(locale: &Locale, kind: ModelKind, panel: &gtk::Box, summary: &Summary) -> Rc<Self> {
        let notice = gtk::Label::builder()
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .xalign(0.)
            .build();
        notice.add_css_class("caption");
        let status = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        notice.set_hexpand(true);
        status.append(&notice);
        let cancel = locale.button(text::CANCEL_DOWNLOAD);
        cancel.set_visible(false);
        status.append(&cancel);
        panel.append(&status);
        let search = gtk::SearchEntry::builder().visible(false).build();
        let placeholder = match kind {
            ModelKind::Speech => text::SEARCH_SPEECH,
            ModelKind::Editor => text::SEARCH,
        };
        locale.bind(&search, "placeholder-text", placeholder);
        panel.append(&search);
        let rows = gtk::Box::new(gtk::Orientation::Vertical, 0);
        rows.set_valign(gtk::Align::Start);
        rows.add_css_class("surface");
        panel.append(&super::settings_list(&rows));
        let notice = locale.dynamic(notice, "label");
        let list = Rc::new(Self {
            locale: locale.clone(),
            kind,
            summary: summary.clone(),
            catalog: RefCell::default(),
            search: search.clone(),
            rows,
            notice,
            busy: Cell::new(false),
            cancel,
        });
        search.connect_search_changed(glib::clone!(
            #[weak]
            list,
            move |_| list.render()
        ));
        list
    }

    fn error(&self, error: ModelError) {
        self.notice.widget.add_css_class("warning");
        self.notice.set(model_error(error));
    }

    fn enabled(&self) -> bool {
        self.kind == ModelKind::Speech
            || self
                .summary
                .service
                .settings()
                .is_some_and(|s| s.enabled_editor().is_some())
    }

    fn refresh(self: &Rc<Self>) {
        if !self.enabled() {
            return;
        }
        if self.busy.get() {
            return;
        }
        self.rows.set_sensitive(false);
        self.notice.widget.remove_css_class("warning");
        if self.kind == ModelKind::Speech
            && let Some(path) = &self.summary.service.whisper_override
        {
            self.notice.set(text::whisper_override(path));
            return;
        }
        self.busy.set(true);
        self.notice.set(text::CHECK_MODELS);
        let updates = self.summary.service.list(self.kind);
        let list = self.clone();
        glib::spawn_future_local(async move {
            while let Ok(mut catalog) = updates.recv().await {
                if list.enabled() {
                    let updating = matches!(catalog.state, CatalogState::Updating);
                    if catalog.models.is_empty() && updating {
                        continue;
                    }
                    if matches!(catalog.state, CatalogState::OllamaUnavailable)
                        && catalog.models.is_empty()
                        && let Some(previous) = list.catalog.take()
                    {
                        catalog.models = previous.models;
                    }
                    list.busy.set(updating);
                    list.catalog.replace(Some(catalog));
                    list.show();
                }
            }
            list.busy.set(false);
        });
    }

    fn show(self: &Rc<Self>) {
        let mut current = self.catalog.borrow_mut();
        let Some(catalog) = current.as_mut() else {
            return;
        };
        let Some(settings) = self.summary.service.settings() else {
            return;
        };
        let selected = settings.local_selection(self.kind);
        catalog.sort_for_selection(selected);
        let available = catalog
            .models
            .first()
            .is_some_and(|m| m.is_selected(selected));
        let message = match catalog.state {
            CatalogState::OllamaUnavailable => text::OLLAMA_ERROR,
            CatalogState::Updating => text::UPDATING,
            CatalogState::Cached => text::CACHED,
            CatalogState::Unavailable if catalog.models.is_empty() => text::CATALOG_EMPTY,
            CatalogState::Unavailable => text::INSTALLED_ONLY,
            CatalogState::Ready => match (self.kind, available) {
                (ModelKind::Speech, true) => text::SPEECH_READY,
                (ModelKind::Speech, false) => text::SPEECH_MISSING,
                (ModelKind::Editor, true) => text::EDITOR_READY,
                (ModelKind::Editor, false) if selected.is_none() => text::CHOOSE_LOCAL,
                (ModelKind::Editor, false) => text::EDITOR_MISSING,
            },
        };
        self.notice.set(message);
        let unavailable = matches!(catalog.state, CatalogState::OllamaUnavailable);
        self.rows.set_sensitive(!unavailable);
        if unavailable {
            self.notice.widget.add_css_class("warning");
        } else {
            self.notice.widget.remove_css_class("warning");
        }
        self.render_rows(&catalog.models, selected);
    }

    fn render(self: &Rc<Self>) {
        if let Some(catalog) = self.catalog.borrow().as_ref()
            && let Some(settings) = self.summary.service.settings()
        {
            self.render_rows(&catalog.models, settings.local_selection(self.kind));
        }
    }

    fn render_rows(self: &Rc<Self>, models: &[Model], selected: Option<&str>) {
        let visible = !models.is_empty() && self.enabled();
        self.search.set_visible(visible);
        self.rows.set_visible(visible);
        let query = self.search.text().trim().to_lowercase();
        let matches = matching_models(models, &query, self.locale.current().code());
        render_models(&self.locale, &self.rows, matches, |row| {
            self.add_row(row, selected);
        });
    }

    fn add_row(self: &Rc<Self>, row: LocalRow<'_>, selected: Option<&str>) {
        let model = row.model;
        let command = if model.installed() {
            text::SELECT
        } else {
            text::DOWNLOAD
        };
        let action = model_row(
            &self.locale,
            &self.rows,
            model.name(),
            &model_name(model),
            Some(row),
            model.is_selected(selected),
            command,
        );
        if let Some(action) = action {
            let model = model.clone();
            action.set_sensitive(
                self.rows.get_sensitive() && (model.installed() || !self.busy.get()),
            );
            action.connect_clicked(glib::clone!(
                #[weak(rename_to = list)]
                self,
                move |_| {
                    if model.installed() {
                        if let Err(error) = list.summary.service.select(&model) {
                            list.error(error);
                        } else {
                            list.summary.update();
                            list.show();
                        }
                    } else {
                        list.download(&model);
                    }
                }
            ));
        }
    }

    fn download(self: &Rc<Self>, model: &Model) {
        self.busy.set(true);
        self.rows.set_sensitive(false);
        self.search.set_sensitive(false);
        self.cancel.set_visible(true);
        self.notice.widget.remove_css_class("warning");
        let name = model_name(model);
        let updates = self.summary.service.download(model.download_target());
        let cancel = updates.clone();
        let handler = self.cancel.connect_clicked(move |_| {
            cancel.close();
        });
        let list = self.clone();
        glib::spawn_future_local(async move {
            let result = track_download(updates, &name, &list.notice).await;
            list.cancel.disconnect(handler);
            list.cancel.set_visible(false);
            list.rows.set_sensitive(true);
            list.search.set_sensitive(true);
            list.busy.set(false);
            match result {
                Some(Ok(())) | None => {
                    list.summary.update();
                    list.refresh();
                }
                Some(Err(error)) => list.error(error),
            }
        });
    }
}

async fn track_download(
    updates: async_channel::Receiver<Download>,
    name: &str,
    status: &Localized<gtk::Label>,
) -> Option<Result<(), ModelError>> {
    status.set(text::downloading(name));
    while let Ok(update) = updates.recv().await {
        match update {
            Download::Progress(percent) => status.set(text::progress(name, percent)),
            Download::Finished(result) => return Some(result),
        }
    }
    None
}

fn model_error(error: ModelError) -> Text {
    match error {
        ModelError::Settings => text::MODEL_SAVE_FAILED,
        ModelError::NotInstalled => text::NOT_INSTALLED,
        ModelError::Incompatible => text::INCOMPATIBLE,
        ModelError::Storage => text::STORAGE_ERROR,
        ModelError::Download => text::DOWNLOAD_ERROR,
        ModelError::Checksum => text::CHECKSUM_ERROR,
    }
}

fn render_models<T>(
    locale: &Locale,
    rows: &gtk::Box,
    models: impl IntoIterator<Item = T>,
    add_row: impl Fn(T),
) {
    while let Some(row) = rows.first_child() {
        rows.remove(&row);
    }
    for model in models {
        if rows.first_child().is_some() {
            rows.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        }
        add_row(model);
    }
    if rows.first_child().is_none() {
        let empty = locale.label(text::NO_MODELS);
        empty.add_css_class("model-row");
        rows.append(&empty);
    }
}

struct LocalRow<'a> {
    model: &'a Model,
    preferred_language: &'a str,
}

fn matching_models<'a>(
    models: &'a [Model],
    query: &'a str,
    preferred_language: &'a str,
) -> impl Iterator<Item = LocalRow<'a>> {
    let exact = LanguageCode::parse(query).filter(|code| {
        models
            .iter()
            .filter_map(|m| m.speech_info.as_ref())
            .any(|info| info.languages.iter().any(|lang| &lang.code == code))
    });
    models.iter().filter_map(move |model| {
        if query.is_empty() {
            return model.shown_by_default().then_some(LocalRow {
                model,
                preferred_language,
            });
        }
        let info = model.speech_info.as_ref();
        let language = info.and_then(|info| languages::find(info, query, exact.as_ref()));
        let matches = language.is_some()
            || exact.is_none()
                && (model.name().to_lowercase().contains(query)
                    || model_name(model).to_lowercase().contains(query)
                    || info
                        .is_some_and(|info| info.repository.to_ascii_lowercase().contains(query)));
        matches.then_some(LocalRow {
            model,
            preferred_language: language.unwrap_or(preferred_language),
        })
    })
}

fn model_row(
    locale: &Locale,
    rows: &gtk::Box,
    id: &str,
    name: &str,
    local: Option<LocalRow<'_>>,
    selected: bool,
    command: Text,
) -> Option<gtk::Button> {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    row.add_css_class("model-row");
    let label = gtk::Label::builder()
        .label(name)
        .hexpand(true)
        .xalign(0.)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    label.set_tooltip_text(Some(id));
    let title = gtk::Box::new(gtk::Orientation::Vertical, 0);
    title.set_valign(gtk::Align::Center);
    title.append(&label);
    row.append(&title);
    if let Some(LocalRow {
        model,
        preferred_language,
    }) = local
    {
        let whisper = matches!(model.id(), ModelId::Speech(SpeechModel::Whisper(_)));
        if let Some(info) = &model.speech_info {
            let details = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            if !info.languages.is_empty() {
                details.append(&languages::button(
                    locale,
                    info,
                    whisper,
                    preferred_language,
                ));
            }
            let publisher = info.repository.split('/').next().unwrap();
            let source = gtk::Label::builder()
                .label(if whisper { "whisper.cpp" } else { publisher })
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .xalign(0.)
                .build();
            source.set_tooltip_text(Some(&info.repository));
            source.add_css_class("caption");
            details.append(&source);
            title.append(&details);
            row.add_css_class("with-languages");
        }
        let approximate = !model.installed() && !whisper;
        let size = locale.label(text::file_size(model.bytes, approximate));
        size.add_css_class("caption");
        row.append(&size);
    }
    let action = gtk::Button::new();
    action.set_valign(gtk::Align::Center);
    if selected {
        locale.bind(&action, "label", text::SELECTED);
        action.add_css_class("selected-model");
        action.set_sensitive(false);
    } else {
        locale.bind(&action, "label", command.clone());
        action.add_css_class("new-recording");
        label.set_mnemonic_widget(Some(&action));
        locale.bind(
            &action,
            "tooltip-text",
            command.map(|verb| format!("{verb} {name}")),
        );
    }
    row.append(&action);
    rows.append(&row);
    (!selected).then_some(action)
}

fn model_name(model: &Model) -> String {
    match model.id() {
        ModelId::Speech(speech) => speech_name(speech),
        ModelId::Editor(tag) => display_name(tag),
    }
}

fn speech_name(model: &SpeechModel) -> String {
    match model {
        SpeechModel::Gguf(id) => {
            let filename = id.filename();
            let stem = filename.trim_end_matches(".gguf").trim_end_matches("-F16");
            let name = display_name(stem)
                .replace("Gigaam", "GigaAM")
                .replace(" multilingual ", " Multilingual ")
                .replace(" e2e rnnt", " RNN-T")
                .replace(" e2e ctc", " CTC")
                .replace(" tdt ", " TDT ");
            if name.starts_with("Whisper ") {
                format!("{name} · GGUF")
            } else {
                name
            }
        }
        SpeechModel::Whisper(id) => format!("Whisper {}", display_name(id.as_str())),
    }
}

fn display_name(id: &str) -> String {
    if let Some(size) = id.strip_prefix("qwen3.5:") {
        return match size.split_once('-') {
            Some((scale, variant)) => format!("Qwen 3.5 {} · {variant}", scale.to_uppercase()),
            None => format!("Qwen 3.5 {}", size.to_uppercase()),
        };
    }
    if id.contains(':') {
        return id.to_owned();
    }
    let (base, quantization) = id.split_once("-q").unwrap_or((id, ""));
    let mut name = base.replace("-turbo", " Turbo").replace('-', " ");
    if let Some(first) = name.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    if !quantization.is_empty() {
        name.push_str(" · Q");
        name.push_str(quantization);
    }
    name
}
