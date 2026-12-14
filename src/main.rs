mod presentation;

use std::rc::Rc;

use gtk::{glib, prelude::*};
use presentation::{Mode, Window};
use voxa::{
    application::{DictationService, DictionaryService, Event, ModelService, Recorder},
    infrastructure::{self, DictionaryFile, Focus, LocalModels, LocalRecorder, Probe, hotkeys},
};

const APP_ID: &str = "io.github.nihilmagnum.Voxa";

fn main() -> glib::ExitCode {
    infrastructure::initialize_process();
    let probe = std::env::args().skip(1).any(|arg| arg == "--probe");
    let app = gtk::Application::builder().application_id(APP_ID).build();
    app.connect_activate(move |app| {
        if let Some(window) = app.active_window() {
            window.present();
            return;
        }
        if probe {
            launch(app, Mode::Probe, Probe);
        } else {
            let models = Rc::new(ModelService::open(
                LocalModels,
                std::env::var("VOXA_MODEL").ok(),
            ));
            let mode = Mode::Dictation {
                dictionary: DictionaryService::open(DictionaryFile),
                models: models.clone(),
            };
            launch(app, mode, move |events| LocalRecorder::new(events, models));
        }
    });
    app.run_with_args(&["voxa"])
}

fn launch<R: Recorder + 'static>(
    app: &gtk::Application,
    mode: Mode,
    recorder: impl FnOnce(async_channel::Sender<Event>) -> R,
) {
    let (sender, events) = async_channel::unbounded();
    let (retry, requests) = async_channel::bounded(1);
    let window = Window::new(app, mode, sender.clone(), move || {
        let _ = retry.try_send(());
    });
    let focus = Focus::watch().ok();
    window.present();
    glib::spawn_future_local(hotkeys::run(APP_ID, sender.clone(), requests));
    let mut service = DictationService::new(recorder(sender), focus, window);
    glib::spawn_future_local(async move {
        service.run(events).await;
    });
}
