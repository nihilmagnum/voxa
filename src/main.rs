mod presentation;

use std::rc::Rc;

use gtk::{gio, glib, prelude::*};
use presentation::{Mode, Window};
use voxa::{
    application::{DictationService, DictionaryService, Event, ModelService, Recorder},
    infrastructure::{
        self, DictionaryFile, Focus, LocalModels, LocalRecorder, MicrophoneLevel, Probe, hotkeys,
    },
};

const APP_ID: &str = "io.github.nihilmagnum.Voxa";

fn main() -> glib::ExitCode {
    infrastructure::initialize_process();
    let app = gtk::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    app.connect_startup(|app| {
        if std::env::args_os().skip(1).any(|arg| arg == "--probe") {
            launch(app, Mode::Probe, |events, _| Probe(events));
        } else {
            let models = Rc::new(ModelService::open(
                LocalModels,
                infrastructure::Keyring,
                std::env::var("VOXA_MODEL").ok(),
            ));
            let mode = Mode::Dictation {
                dictionary: DictionaryService::open(DictionaryFile::default()),
                models: models.clone(),
            };
            launch(app, mode, move |events, level| {
                LocalRecorder::new(events, models, level)
            });
        }
    });
    app.connect_activate(|app| {
        if let Some(window) = app.windows().first() {
            window.present();
        }
    });
    app.connect_command_line(|app, command| {
        if !command.arguments().iter().any(|arg| arg == "--background") {
            app.activate();
        }
        glib::ExitCode::SUCCESS
    });
    app.run()
}

fn launch<R: Recorder + 'static>(
    app: &gtk::Application,
    mode: Mode,
    recorder: impl FnOnce(async_channel::Sender<Event>, MicrophoneLevel) -> R,
) {
    let (sender, events) = async_channel::unbounded();
    let (retry, requests) = async_channel::bounded(1);
    let level = MicrophoneLevel::default();
    let window = Window::new(app, mode, sender.clone(), level.clone(), move || {
        let _ = retry.try_send(());
    });
    let keyboard = Rc::new(hotkeys::Keyboard::default());
    let focus = Focus::watch(keyboard.clone(), sender.clone()).ok();
    glib::spawn_future_local(hotkeys::run(
        APP_ID,
        sender.clone(),
        requests,
        keyboard,
        presentation::shortcut_labels,
        std::env::args_os().skip(1).any(|arg| arg == "--background"),
    ));
    let mut service = DictationService::new(recorder(sender, level), focus, window);
    let dictation = glib::spawn_future_local(async move {
        service.run(events).await;
    });
    app.connect_shutdown(move |_| dictation.abort());
}
