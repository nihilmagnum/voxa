use super::{
    dictionary::DictionaryEditor, models, shortcuts::Shortcuts, transcript::Transcript,
    waveform::waveform,
};
use gtk::prelude::*;
use std::rc::Rc;
use voxa::{
    application::{DictionaryService, Event, Failure, ModelService, ShortcutBinding, View},
    domain::{ResultText, ReviewReason},
};

pub enum Mode {
    Probe,
    Dictation {
        dictionary: DictionaryService,
        models: Rc<ModelService>,
    },
}

pub struct Window {
    window: gtk::ApplicationWindow,
    pages: gtk::Stack,
    shortcuts: Shortcuts,
    status: gtk::Label,
    hint: gtk::Label,
    wave: gtk::Box,
    spinner: gtk::Spinner,
    recording_status: &'static str,
    finish: gtk::Button,
    transcript: Transcript,
    dictionary: Option<DictionaryEditor>,
}

fn header(probe: bool) -> gtk::HeaderBar {
    let bar = gtk::HeaderBar::new();
    bar.set_title_widget(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));
    let brand = gtk::Box::new(gtk::Orientation::Horizontal, 9);
    brand.add_css_class("brand");
    let image = gtk::Image::from_icon_name("audio-input-microphone-symbolic");
    if let Ok(icon) = gtk::gdk_pixbuf::Pixbuf::from_read(
        &include_bytes!("../../io.github.nihilmagnum.Voxa.svg")[..],
    ) {
        image.set_from_pixbuf(Some(&icon));
    }
    image.set_pixel_size(28);
    brand.append(&image);
    brand.append(&gtk::Label::new(Some(if probe {
        "Проверка вставки"
    } else {
        "Voxa"
    })));
    bar.pack_start(&brand);

    let local = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    local.add_css_class("local");
    local.append(&gtk::Image::from_icon_name("changes-prevent-symbolic"));
    local.append(&gtk::Label::new(Some("На устройстве")));
    local.set_tooltip_text(Some("Распознавание и правка работают на этом компьютере"));
    bar.pack_end(&local);
    bar
}

impl Window {
    pub fn new(
        app: &gtk::Application,
        mode: Mode,
        events: async_channel::Sender<Event>,
        retry_shortcuts: impl Fn() + 'static,
    ) -> Self {
        let probe = matches!(mode, Mode::Probe);
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("Voxa")
            .default_width(540)
            .default_height(if probe { 454 } else { 592 })
            .build();
        window.add_css_class("voxa");
        let css = gtk::CssProvider::new();
        css.load_from_data(include_str!("voxa.css"));
        gtk::style_context_add_provider_for_display(
            &gtk::prelude::WidgetExt::display(&window),
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        window.set_titlebar(Some(&header(probe)));
        let pages = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::SlideLeftRight)
            .transition_duration(170)
            .build();
        window.set_child(Some(&pages));
        let panel = gtk::Box::new(gtk::Orientation::Vertical, 14);
        panel.add_css_class("panel");
        pages.add_named(&panel, Some("dictation"));

        let stage = gtk::Box::new(gtk::Orientation::Vertical, 8);
        stage.set_vexpand(true);
        stage.set_valign(gtk::Align::Center);
        stage.add_css_class("stage");
        let finish = super::button(
            "media-playback-stop-symbolic",
            &gtk::Label::new(Some("Завершить запись")),
            "stop",
        );
        let stop_events = events.clone();
        finish.connect_clicked(move |_| {
            let _ = stop_events.try_send(Event::FinishManually);
        });
        finish.set_halign(gtk::Align::Center);
        finish.set_visible(false);
        let wave = waveform(&finish, (!probe).then(|| events.clone()));
        wave.add_css_class("accent");
        stage.append(&wave);
        let spinner = gtk::Spinner::new();
        spinner.add_css_class("accent");
        spinner.set_visible(false);
        stage.append(&spinner);
        let status = gtk::Label::builder()
            .label(if probe {
                "Настройка проверки"
            } else {
                "Готово к записи"
            })
            .wrap(true)
            .justify(gtk::Justification::Center)
            .build();
        status.add_css_class("headline");
        stage.append(&status);
        let hint = gtk::Label::builder()
            .label(if probe {
                "Подтвердите сочетания клавиш в GNOME"
            } else {
                "Нажмите на микрофон, чтобы начать диктовку"
            })
            .wrap(true)
            .justify(gtk::Justification::Center)
            .build();
        hint.add_css_class("subtle");
        stage.append(&hint);
        stage.append(&finish);
        panel.append(&stage);

        let transcript = Transcript::new(&panel, events, (!probe).then_some(&finish));
        let shortcuts = Shortcuts::new(&panel, &finish, retry_shortcuts);
        let dictionary = match mode {
            Mode::Probe => None,
            Mode::Dictation { dictionary, models } => {
                let preferences = gtk::Box::new(gtk::Orientation::Vertical, 0);
                preferences.add_css_class("surface");
                panel.append(&preferences);
                finish
                    .bind_property("visible", &preferences, "sensitive")
                    .invert_boolean()
                    .sync_create()
                    .build();
                models::add_page(&pages, &preferences, models);
                preferences.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
                Some(DictionaryEditor::new(&pages, &preferences, dictionary))
            }
        };
        Self {
            window,
            pages,
            shortcuts,
            wave,
            spinner,
            hint,
            status,
            finish,
            transcript,
            dictionary,
            recording_status: if probe {
                "Проверка поля"
            } else {
                "Идёт запись…"
            },
        }
    }

    pub fn present(&self) {
        self.window.present();
    }

    fn set_status(&self, text: &str) {
        self.pages.set_visible_child_name("dictation");
        self.hint.set_visible(false);
        self.spinner.set_spinning(false);
        self.spinner.set_visible(false);
        self.finish.set_visible(false);
        self.wave.remove_css_class("recording");
        self.wave.remove_css_class("warning");
        self.wave.set_visible(!self.transcript.visible());
        self.status.set_text(text);
    }
}

impl View for Window {
    fn is_active(&self) -> bool {
        self.window.is_active()
    }

    fn copy(&self, text: &str) {
        self.window.clipboard().set_text(text);
        self.transcript.copied();
    }

    fn shortcuts(&self, bindings: Option<&[ShortcutBinding]>) {
        self.shortcuts.show(bindings);
        if self.dictionary.is_none() && self.hint.get_visible() && !self.transcript.visible() {
            if bindings.is_none_or(|keys| keys.is_empty()) {
                self.wave.add_css_class("warning");
                self.status.set_text("Проверка недоступна");
                self.hint.set_text("Назначьте горячие клавиши в GNOME");
            } else {
                self.wave.remove_css_class("warning");
                self.status.set_text("Готово к проверке");
                self.hint
                    .set_text("Поставьте курсор в поле ввода и нажмите сочетание клавиш");
            }
        }
    }

    fn dictionary_text(&self) -> String {
        self.dictionary
            .as_ref()
            .map(DictionaryEditor::text)
            .unwrap_or_default()
    }

    fn connecting(&self) {
        self.set_status("Подключаем микрофон…");
        self.finish.set_visible(true);
    }

    fn cancelled(&self) {
        self.set_status("Запись отменена");
    }

    fn recording(&self) {
        self.transcript.clear();
        self.set_status(self.recording_status);
        self.wave.add_css_class("recording");
        self.finish.set_visible(true);
    }

    fn interrupted(&self) {
        self.status.set_text("Завершите запись кнопкой");
        self.present();
    }

    fn processing(&self) {
        self.set_status("Обработка…");
        self.wave.set_visible(false);
        self.spinner.set_visible(true);
        self.spinner.set_spinning(true);
    }

    fn show_result(&self, result: &ResultText, inserted: bool) {
        self.transcript.show(result.text());
        self.set_status(if inserted {
            "Текст вставлен"
        } else {
            match result.review_reason() {
                None => "Скопируйте результат",
                Some(ReviewReason::SpeechEnding) => "Проверьте конец фразы",
                Some(_) => "Исходная расшифровка",
            }
        });
        if let Some(reason) = result.review_reason() {
            self.hint.set_text(match reason {
                ReviewReason::Revision => "Правка недоступна. Проверьте текст перед копированием",
                ReviewReason::Settings => {
                    "Не удалось прочитать настройки моделей. Текст можно скопировать вручную"
                }
                ReviewReason::SpeechEnding => {
                    "Последний фрагмент распознавался отдельно. Проверьте его перед копированием"
                }
            });
            self.hint.set_visible(true);
        }
        if !inserted {
            self.present();
        }
    }

    fn failure(&self, failure: Failure) {
        let (title, detail) = match failure {
            Failure::Model => (
                "Модель недоступна",
                "Откройте «Модели» и проверьте выбор Whisper",
            ),
            Failure::Microphone => (
                "Микрофон недоступен",
                "Проверьте устройство записи и parecord",
            ),
            Failure::Recognition => (
                "Не удалось распознать речь",
                "Попробуйте продиктовать фразу ещё раз",
            ),
            Failure::Silence => (
                "Речь не распознана",
                "Проверьте уровень громкости микрофона",
            ),
        };
        self.set_status(title);
        self.wave.add_css_class("warning");
        self.hint.set_text(detail);
        self.hint.set_visible(true);
        self.window.present();
    }
}
