use super::{
    capsule::Capsule,
    dictionary::DictionaryEditor,
    locale::{Locale, Localized},
    models,
    shortcuts::Shortcuts,
    text::{self, Text},
    transcript::Transcript,
    waveform::waveform,
};
use futures_lite::future;
use gtk::{glib, prelude::*};
use std::rc::Rc;
use voxa::{
    application::{
        CloudProvider, DictionaryService, Event, Failure, InsertionOutcome, ModelService,
        ProcessingStage, RestoreFailure, ShortcutBinding, View,
    },
    domain::{Dictionary, EditFailure, ResultText},
    infrastructure::{Clipboard, MicrophoneLevel},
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
    status: Localized<gtk::Label>,
    ending_hint: gtk::Label,
    hint: Localized<gtk::Label>,
    wave: gtk::Box,
    spinner: gtk::Spinner,
    recording_status: Text,
    finish: gtk::Button,
    capsule: Capsule,
    transcript: Transcript,
    dictionary: Option<Rc<DictionaryEditor>>,
}

fn header(probe: bool, locale: &Locale, location: &gtk::Stack) -> gtk::HeaderBar {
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
    let title = if probe {
        locale.label(text::PROBE)
    } else {
        gtk::Label::new(Some("Voxa"))
    };
    brand.append(&title);
    bar.pack_start(&brand);

    let local = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    local.add_css_class("local");
    local.append(&gtk::Image::from_icon_name("changes-prevent-symbolic"));
    local.append(&locale.label(text::LOCAL));
    locale.bind(&local, "tooltip-text", text::LOCAL_HINT);
    location.add_named(&local, Some("Ollama"));
    for (name, title) in CloudProvider::ALL
        .map(|p| (p.name(), text::cloud_edit(p.name())))
        .into_iter()
        .chain([("compatible", text::CUSTOM_EDIT)])
    {
        let badge = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        badge.add_css_class("local");
        badge.add_css_class("accent");
        badge.append(&gtk::Image::from_icon_name(
            "network-transmit-receive-symbolic",
        ));
        badge.append(&locale.label(title));
        if name != "compatible" {
            locale.bind(&badge, "tooltip-text", text::cloud_notice(name));
        }
        location.add_named(&badge, Some(name));
    }
    bar
}

impl Window {
    pub fn new(
        app: &gtk::Application,
        mode: Mode,
        events: async_channel::Sender<Event>,
        level: MicrophoneLevel,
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
        let locale = Locale::new(&window);
        let location = gtk::Stack::new();
        let bar = header(probe, &locale, &location);
        if !probe {
            super::app_menu::add(app, &bar, &locale);
            super::tray::add(&window, &locale);
            window.set_hide_on_close(true);
            let commands = events.clone();
            window.connect_close_request(move |_| {
                let _ = commands.try_send(Event::CancelRecording);
                glib::Propagation::Proceed
            });
        }
        bar.pack_end(&location);
        window.set_titlebar(Some(&bar));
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
            &locale.label(text::STOP),
            "stop",
        );
        let stop_events = events.clone();
        finish.connect_clicked(move |_| {
            let _ = stop_events.try_send(Event::FinishManually);
        });
        finish.set_halign(gtk::Align::Center);
        finish.set_visible(false);
        let wave = waveform(&locale, &finish, (!probe).then(|| events.clone()));
        wave.add_css_class("accent");
        stage.append(&wave);
        let spinner = gtk::Spinner::new();
        spinner.add_css_class("accent");
        spinner.set_visible(false);
        stage.append(&spinner);
        let status = gtk::Label::builder()
            .wrap(true)
            .justify(gtk::Justification::Center)
            .build();
        status.add_css_class("headline");
        stage.append(&status);
        let add_hint = |label: gtk::Label| {
            label.set_wrap(true);
            label.set_justify(gtk::Justification::Center);
            label.add_css_class("subtle");
            stage.append(&label);
            label
        };
        let ending_hint = add_hint(locale.label(text::ENDING_HINT));
        ending_hint.set_visible(false);
        let hint = add_hint(gtk::Label::new(None));
        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        controls.set_halign(gtk::Align::Center);
        let cancel = locale.button(text::CANCEL_RECORDING);
        cancel.add_css_class("new-recording");
        cancel.set_margin_top(8);
        let cancel_events = events.clone();
        cancel.connect_clicked(move |_| {
            let _ = cancel_events.try_send(Event::CancelRecording);
        });
        controls.append(&cancel);
        controls.append(&finish);
        finish
            .bind_property("visible", &controls, "visible")
            .sync_create()
            .build();
        stage.append(&controls);
        panel.append(&stage);

        let status = locale.dynamic(status, "label");
        status.set(if probe {
            text::PROBE_SETUP
        } else {
            text::READY
        });
        let hint = locale.dynamic(hint, "label");
        hint.set(if probe {
            text::CONFIRM_SHORTCUTS
        } else {
            text::START_HINT
        });
        let capsule = Capsule::new(events.clone(), level, &status.widget, &locale);
        let transcript = Transcript::new(&locale, &panel, events, (!probe).then_some(&finish));
        let shortcuts = Shortcuts::new(&locale, &panel, &finish, retry_shortcuts);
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
                let model_settings =
                    models::add_page(&locale, &pages, &preferences, models, location);
                spinner
                    .bind_property("visible", &model_settings, "sensitive")
                    .invert_boolean()
                    .sync_create()
                    .build();
                preferences.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
                let editor = DictionaryEditor::new(&locale, &pages, &preferences, dictionary);
                preferences.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
                locale.add_setting(&preferences);
                Some(editor)
            }
        };
        Self {
            window,
            pages,
            shortcuts,
            wave,
            spinner,
            ending_hint,
            hint,
            status,
            finish,
            capsule,
            transcript,
            dictionary,
            recording_status: if probe {
                text::CHECKING_FIELD
            } else {
                text::RECORDING
            },
        }
    }

    pub fn present(&self) {
        self.window.present();
    }

    fn set_status(&self, text: Text) {
        self.pages.set_visible_child_name("dictation");
        self.ending_hint.set_visible(false);
        self.hint.widget.set_visible(false);
        self.spinner.set_spinning(false);
        self.spinner.set_visible(false);
        self.finish.set_visible(false);
        self.wave.remove_css_class("recording");
        self.wave.remove_css_class("warning");
        self.wave.set_visible(!self.transcript.visible());
        self.status.set(text);
    }
}

impl View for Window {
    fn is_active(&self) -> bool {
        self.window.is_visible() && self.window.is_active()
    }

    fn shortcuts(&self, bindings: Option<&[ShortcutBinding]>) {
        self.shortcuts.show(bindings);
        if self.dictionary.is_none() && self.hint.widget.get_visible() && !self.transcript.visible()
        {
            if bindings.is_none_or(|keys| keys.is_empty()) {
                self.wave.add_css_class("warning");
                self.status.set(text::PROBE_UNAVAILABLE);
                self.hint.set(text::ASSIGN_SHORTCUTS);
            } else {
                self.wave.remove_css_class("warning");
                self.status.set(text::PROBE_READY);
                self.hint.set(text::PROBE_HINT);
            }
        }
    }

    fn connecting(&self) {
        self.capsule.hide();
        self.set_status(text::CONNECTING);
        self.finish.set_visible(true);
    }

    fn cancelled(&self) {
        self.capsule.hide();
        self.set_status(text::CANCELLED);
    }

    fn recording(&self) {
        self.transcript.clear();
        self.set_status(self.recording_status.clone());
        self.wave.add_css_class("recording");
        self.finish.set_visible(true);
        self.capsule.show();
    }

    fn interrupted(&self) {
        self.status.set(text::STOP_HINT);
        self.present();
    }

    fn processing(&self, stage: ProcessingStage) {
        self.capsule.processing(&stage);
        self.status.set(match stage {
            ProcessingStage::LoadingModel => text::LOADING_MODEL,
            ProcessingStage::Recognition => text::TRANSCRIBING,
            ProcessingStage::Decoding { .. } => return,
            ProcessingStage::Editing { .. } => text::EDITING,
            ProcessingStage::Insertion => text::INSERTING,
        });
        self.finish.set_visible(false);
        self.wave.set_visible(false);
        self.spinner.set_visible(true);
        self.spinner.set_spinning(true);
    }

    fn show_result(&self, result: &ResultText, outcome: InsertionOutcome) {
        self.capsule.complete(result, outcome);
        self.transcript.show(result.text());
        self.set_status(match outcome {
            InsertionOutcome::Inserted => text::INSERTED,
            InsertionOutcome::Submitted => text::SUBMITTED,
            InsertionOutcome::Unconfirmed => text::UNCONFIRMED,
            InsertionOutcome::Manual if result.needs_ending_review() => text::CHECK_END,
            InsertionOutcome::Manual if result.edit_failure() == Some(EditFailure::Settings) => {
                text::ORIGINAL
            }
            InsertionOutcome::Manual => text::COPY_RESULT,
        });
        self.ending_hint.set_visible(result.needs_ending_review());
        if let Some(failure) = result.edit_failure() {
            self.hint.set(match failure {
                EditFailure::Local => text::REVISION_FAILED,
                EditFailure::Timeout => text::EDIT_TIMED_OUT,
                EditFailure::EmptyResponse => text::EMPTY_EDIT_RESPONSE,
                EditFailure::Rejected => text::EDIT_REJECTED,
                EditFailure::Cloud => text::CLOUD_FAILED,
                EditFailure::CloudLimit => text::API_LIMIT,
                EditFailure::CloudAccess => text::CLOUD_ACCESS,
                EditFailure::CredentialsUnavailable => text::KEYRING_FAILED,
                EditFailure::KeyChange => text::KEY_CHANGING,
                EditFailure::Settings => text::SETTINGS_FAILED,
            });
            self.hint.widget.set_visible(true);
        }
        if outcome == InsertionOutcome::Manual {
            self.present();
        }
    }

    fn result_deleted(&self) {
        self.capsule.hide();
        self.transcript.clear();
        self.set_status(text::READY);
        self.hint.set(text::START_HINT);
        self.hint.widget.set_visible(true);
    }

    fn restore_failed(&self, failure: RestoreFailure) {
        let warning = match failure {
            RestoreFailure::Clipboard => text::CLIPBOARD_RESTORE_FAILED,
            RestoreFailure::InputMethod => text::INPUT_METHOD_RESTORE_FAILED,
        };
        if let Some(app) = self.window.application() {
            let notification = gtk::gio::Notification::new("Voxa");
            notification.set_body(Some(warning.get(voxa::infrastructure::Language::load())));
            app.send_notification(None, &notification);
        }
    }

    fn failure(&self, failure: Failure) {
        self.capsule.hide();
        let (title, detail) = match failure {
            Failure::Model => (text::MODEL_UNAVAILABLE, text::MODEL_HINT),
            Failure::Microphone => (text::MIC_UNAVAILABLE, text::MIC_HINT),
            Failure::Recognition => (text::RECOGNITION_FAILED, text::RETRY),
            Failure::Silence => (text::SILENCE, text::VOLUME_HINT),
        };
        self.set_status(title);
        self.wave.add_css_class("warning");
        self.hint.set(detail);
        self.hint.widget.set_visible(true);
        self.window.present();
    }

    fn copy(&self, text: &str) -> async_channel::Receiver<bool> {
        self.capsule.copy_started();
        let window = self.window.clone();
        let text = text.to_owned();
        let (send, reply) = async_channel::bounded(1);
        glib::spawn_future_local(async move {
            let cancelled = async {
                send.closed().await;
                None
            };
            let Some(clipboard) = future::or(cancelled, Clipboard::acquire()).await else {
                return;
            };
            let success = if window.is_visible() && window.is_active() {
                window.clipboard().set_text(&text);
                true
            } else {
                clipboard.copy(&text).await
            };
            let _ = send.try_send(success);
        });
        reply
    }

    fn copy_finished(&self, success: bool) {
        self.capsule.copy_finished(success);
        if success {
            self.transcript.copied();
        } else {
            self.present();
        }
    }

    fn dictionary(&self) -> Dictionary {
        self.dictionary
            .as_deref()
            .map(DictionaryEditor::dictionary)
            .unwrap_or_default()
    }
}
