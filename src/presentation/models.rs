use gtk::{glib, prelude::*};
use std::{cell::Cell, rc::Rc};
use voxa::application::{Download, Model, ModelError, ModelKind, ModelService};

pub fn add_page(pages: &gtk::Stack, panel: &gtk::Box, service: Rc<ModelService>) {
    let page = super::SettingsPage::new(pages, panel, "Модели", "view-grid-symbolic");
    let Some(settings) = service.settings() else {
        page.summary.set_text("Ошибка настроек");
        page.summary.add_css_class("warning");
        let notice = gtk::Label::builder().wrap(true).xalign(0.)
            .label("Не удалось прочитать models.json. Исправьте файл и перезапустите Voxa. До этого доступно только ручное копирование, настройки не перезаписываются.").build();
        page.body.append(&notice);
        return;
    };
    let tabs = gtk::Stack::new();
    let switcher = gtk::StackSwitcher::builder().stack(&tabs).build();
    switcher.add_css_class("model-tabs");
    page.body.append(&switcher);
    page.body.append(&tabs);

    let speech = gtk::Box::new(gtk::Orientation::Vertical, 12);
    tabs.add_titled(&speech, Some("speech"), "Распознавание");
    let editors = gtk::Box::new(gtk::Orientation::Vertical, 12);
    tabs.add_titled(&editors, Some("editors"), "Постобработка");
    let toggle = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    let title = gtk::Label::builder()
        .label("Бережная правка в Ollama")
        .hexpand(true)
        .xalign(0.)
        .build();
    toggle.append(&title);
    let enabled = gtk::Switch::builder()
        .active(settings.enabled_editor().is_some())
        .build();
    title.set_mnemonic_widget(Some(&enabled));
    enabled.add_css_class("revision");
    toggle.append(&enabled);
    editors.append(&toggle);

    let whisper = ModelList::new(ModelKind::Whisper, &speech, &page.summary, &service);
    let ollama = ModelList::new(ModelKind::Editor, &editors, &page.summary, &service);
    whisper.update_summary();
    enabled.connect_active_notify(glib::clone!(
        #[strong]
        ollama,
        move |switch| {
            if switch.is_active() == ollama.enabled() {
                return;
            }
            if let Err(error) = service.set_postprocessing(switch.is_active()) {
                switch.set_active(ollama.enabled());
                ollama.error(error);
                return;
            }
            ollama.update_summary();
            if !switch.is_active() && ollama.cancel.get_visible() {
                ollama.cancel.emit_clicked();
            }
            ollama.refresh();
        }
    ));
    tabs.connect_visible_child_notify(glib::clone!(
        #[strong]
        ollama,
        move |tabs| {
            if tabs.visible_child_name().as_deref() == Some("editors") {
                ollama.refresh();
            }
        }
    ));
    page.open.connect_clicked(move |_| {
        whisper.refresh();
        if tabs.visible_child_name().as_deref() == Some("editors") {
            ollama.refresh();
        }
    });
}

struct ModelList {
    kind: ModelKind,
    service: Rc<ModelService>,
    summary: gtk::Label,
    rows: gtk::Box,
    notice: gtk::Label,
    busy: Cell<bool>,
    cancel: gtk::Button,
}

impl ModelList {
    fn new(
        kind: ModelKind,
        panel: &gtk::Box,
        summary: &gtk::Label,
        service: &Rc<ModelService>,
    ) -> Rc<Self> {
        let notice = gtk::Label::builder()
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .xalign(0.)
            .build();
        notice.add_css_class("caption");
        let status = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        notice.set_hexpand(true);
        status.append(&notice);
        let cancel = gtk::Button::with_label("Отменить");
        cancel.set_visible(false);
        status.append(&cancel);
        panel.append(&status);
        let rows = gtk::Box::new(gtk::Orientation::Vertical, 0);
        rows.set_valign(gtk::Align::Start);
        rows.add_css_class("surface");
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .min_content_height(180)
            .vexpand(true)
            .child(&rows)
            .build();
        panel.append(&scroll);
        Rc::new(Self {
            kind,
            service: service.clone(),
            summary: summary.clone(),
            rows,
            notice,
            busy: Cell::new(false),
            cancel,
        })
    }

    fn update_summary(&self) {
        let Some(settings) = self.service.settings() else {
            return;
        };
        let whisper = if self.service.whisper_override.is_some() {
            "VOXA_MODEL".to_owned()
        } else if self.service.whisper_path().is_some() {
            display_name(settings.selected(ModelKind::Whisper))
        } else {
            "Выберите Whisper".into()
        };
        let editor = settings
            .enabled_editor()
            .map(display_name)
            .unwrap_or_else(|| "Без правки".into());
        self.summary.set_text(&format!("{whisper}  ·  {editor}"));
    }

    fn error(&self, error: ModelError) {
        self.notice.add_css_class("warning");
        self.notice.set_text(match error {
            ModelError::Settings => "Не удалось сохранить настройки моделей.",
            ModelError::NotInstalled => "Модель не установлена. Сначала скачайте её.",
            ModelError::Ollama => "Ollama недоступна. Запустите её и откройте вкладку снова. Для диктовки без Ollama выключите правку.",
            ModelError::Storage => "Не удалось записать модель. Проверьте место на диске и файлы в папке Voxa.",
            ModelError::Download => "Не удалось скачать модель. Проверьте соединение и повторите загрузку.",
            ModelError::Checksum => "Файл не прошёл проверку. Скачайте модель ещё раз.",
        });
    }

    fn enabled(&self) -> bool {
        self.kind == ModelKind::Whisper
            || self
                .service
                .settings()
                .is_some_and(|s| s.enabled_editor().is_some())
    }

    fn refresh(self: &Rc<Self>) {
        if !self.enabled() {
            self.rows.set_visible(false);
            self.notice.remove_css_class("warning");
            self.notice.set_text("Voxa применит личный словарь и вставит текст, если исходное поле подтверждено. Ollama не потребуется.");
            return;
        }
        if self.busy.get() {
            return;
        }
        while let Some(row) = self.rows.first_child() {
            self.rows.remove(&row);
        }
        self.rows.set_visible(false);
        self.notice.remove_css_class("warning");
        if self.kind == ModelKind::Whisper
            && let Some(path) = &self.service.whisper_override
        {
            self.notice.set_text(&format!("Whisper использует файл {path}. Для выбора модели здесь запустите Voxa без VOXA_MODEL."));
            return;
        }
        self.busy.set(true);
        self.notice.set_text("Проверяем установленные модели…");
        let list = self.clone();
        glib::spawn_future_local(async move {
            let result = list.service.list(list.kind).await;
            list.busy.set(false);
            if !list.enabled() {
                return;
            }
            match result {
                Ok(models) => list.show(models),
                Err(error) => list.error(error),
            }
        });
    }

    fn show(self: &Rc<Self>, models: Vec<Model>) {
        let Some(settings) = self.service.settings() else {
            return;
        };
        let selected = settings.selected(self.kind);
        let available = models.iter().any(|m| m.installed() && m.name() == selected);
        self.notice.set_text(match (self.kind, available) {
            (ModelKind::Whisper, true) => "Многоязычные модели Whisper. Выбор действует со следующей диктовки.",
            (ModelKind::Whisper, false) => "Скачайте модель Whisper или выберите установленную.",
            (ModelKind::Editor, true) => "Правка пунктуации, запинок и оговорок на этом устройстве.",
            (ModelKind::Editor, false) => "Выберите или скачайте модель. Пока правка недоступна, текст можно скопировать вручную.",
        });
        self.rows.set_visible(!models.is_empty());
        for model in models {
            if self.rows.first_child().is_some() {
                self.rows
                    .append(&gtk::Separator::new(gtk::Orientation::Horizontal));
            }
            self.add_row(model, selected);
        }
    }

    fn add_row(self: &Rc<Self>, model: Model, selected: &str) {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        row.add_css_class("model-row");
        let name = display_name(model.name());
        let label = gtk::Label::builder()
            .label(&name)
            .hexpand(true)
            .xalign(0.)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        label.set_tooltip_text(Some(model.name()));
        row.append(&label);
        let size = gtk::Label::new(Some(&glib::format_size(model.bytes)));
        size.add_css_class("caption");
        row.append(&size);
        let action = gtk::Button::new();
        action.set_valign(gtk::Align::Center);
        if model.installed() && model.name() == selected {
            action.set_label("✓ Выбрана");
            action.add_css_class("selected-model");
            action.set_sensitive(false);
        } else {
            let command = if model.installed() {
                "Выбрать"
            } else {
                "Скачать"
            };
            action.set_label(command);
            action.add_css_class("new-recording");
            label.set_mnemonic_widget(Some(&action));
            action.set_tooltip_text(Some(&format!("{command} {name}")));
            action.connect_clicked(glib::clone!(
                #[weak(rename_to = list)]
                self,
                move |_| {
                    if model.installed() {
                        if let Err(error) = list.service.select(&model) {
                            list.error(error);
                        } else {
                            list.update_summary();
                            list.refresh();
                        }
                    } else {
                        list.download(model.name());
                    }
                }
            ));
        }
        row.append(&action);
        self.rows.append(&row);
    }

    fn download(self: &Rc<Self>, id: &str) {
        self.busy.set(true);
        self.rows.set_sensitive(false);
        self.cancel.set_visible(true);
        self.notice.remove_css_class("warning");
        let name = display_name(id);
        self.notice.set_text(&format!("Скачиваем {name}…"));
        let updates = self.service.download(self.kind, id.into());
        let cancel = updates.clone();
        let handler = self.cancel.connect_clicked(move |_| {
            cancel.close();
        });
        let list = self.clone();
        glib::spawn_future_local(async move {
            let result = loop {
                match updates.recv().await {
                    Ok(Download::Progress(percent)) => list
                        .notice
                        .set_text(&format!("Скачиваем {name}… {percent} %")),
                    Ok(Download::Finished(result)) => break result,
                    Err(_) => break Ok(()),
                }
            };
            list.cancel.disconnect(handler);
            list.cancel.set_visible(false);
            list.rows.set_sensitive(true);
            list.busy.set(false);
            match result {
                Ok(()) => {
                    list.update_summary();
                    list.refresh();
                }
                Err(error) => list.error(error),
            }
        });
    }
}

fn display_name(id: &str) -> String {
    if let Some(size) = id.strip_prefix("qwen3.5:") {
        return match size.split_once('-') {
            Some((scale, variant)) => format!("Qwen 3.5 {} · {variant}", scale.to_uppercase()),
            None => format!("Qwen 3.5 {}", size.to_uppercase()),
        };
    }
    match id {
        "tiny" => "Tiny",
        "base" => "Base",
        "small" => "Small",
        "medium" => "Medium",
        "large-v3" => "Large v3",
        "large-v3-turbo" => "Large v3 Turbo",
        _ => id,
    }
    .into()
}
