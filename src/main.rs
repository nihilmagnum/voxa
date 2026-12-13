mod focus;
mod hotkeys;
mod microphone;
mod window;

use focus::{Focus, OriginalField};
use gtk::{glib, prelude::*};
use hotkeys::Event;
use microphone::Microphone;
use std::{env, thread};
use voxa::{Action, Dictation, Dictionary, Failure, ResultText, Shortcut, Whisper};
use window::Window;

const APP_ID: &str = "io.github.nihilmagnum.Voxa";

fn main() -> glib::ExitCode {
    voxa::initialize_process();
    let probe = env::args().skip(1).any(|arg| arg == "--probe");
    let app = gtk::Application::builder().application_id(APP_ID).build();
    app.connect_activate(move |app| {
        if let Some(window) = app.active_window() {
            window.present();
            return;
        }
        launch(app, probe);
    });
    app.run_with_args(&["voxa"])
}

struct Job {
    microphone: Microphone,
    dictionary: Dictionary,
}

fn model_path() -> String {
    env::var("VOXA_MODEL").unwrap_or_else(|_| {
        glib::user_data_dir()
            .join("voxa/ggml-large-v3.bin")
            .to_string_lossy()
            .into_owned()
    })
}

fn process(job: Job, recognizer: &mut Option<Whisper>) -> Result<ResultText, Failure> {
    let audio = job.microphone.finish().map_err(|_| Failure::Microphone)?;
    let recognizer = match recognizer {
        Some(ready) => ready,
        empty => empty.insert(
            Whisper::load(
                model_path(),
                env::current_exe().map_err(|_| Failure::Model)?,
            )
            .map_err(|_| Failure::Model)?,
        ),
    };
    voxa::process_recording(
        &job.dictionary,
        |dictionary| {
            recognizer
                .recognize(audio, dictionary)
                .map_err(|_| Failure::Recognition)
        },
        voxa::revise,
    )
}

fn launch(app: &gtk::Application, probe: bool) {
    let (keys, events) = async_channel::unbounded();
    let (jobs, pending) = async_channel::bounded(1);
    let (results, completed) = async_channel::bounded(1);
    let ui = Window::new(app, probe, keys.clone());
    let focus = Focus::watch().ok();
    ui.window.present();
    thread::spawn(move || {
        let mut recognizer = None;
        while let Ok(job) = pending.recv_blocking() {
            if results
                .send_blocking(process(job, &mut recognizer))
                .is_err()
            {
                break;
            }
        }
    });
    thread::spawn(move || {
        if let Err(e) = futures_lite::future::block_on(hotkeys::listen(keys.clone())) {
            eprintln!("Global shortcuts unavailable: {e}");
        }
        let _ = keys.send_blocking(Event::Unavailable);
    });
    glib::spawn_future_local(async move {
        let mut session = Dictation::default();
        let mut microphone = None;
        let mut field = OriginalField::default();
        while let Ok(event) = events.recv().await {
            let action = match event {
                Event::Copy => {
                    session.copy(|text| ui.window.clipboard().set_text(text));
                    continue;
                }
                Event::Bound(text) => {
                    ui.keys.set_text(&text);
                    continue;
                }
                Event::Unavailable => {
                    ui.keys.set_text("Горячие клавиши недоступны");
                    if session.cancel() {
                        microphone.take();
                        ui.idle("Запись прервана");
                    }
                    continue;
                }
                Event::Press(key) => session.press(key),
                Event::Release(key) => session.release(key),
            };
            if let Action::Start(key) = action {
                ui.clear();
                if !probe {
                    match Microphone::start() {
                        Ok(mic) => microphone = Some(mic),
                        Err(_) => {
                            session.cancel();
                            ui.failure(Failure::Microphone);
                            continue;
                        }
                    }
                }
                field = focus
                    .as_ref()
                    .filter(|_| !ui.window.is_active())
                    .and_then(Focus::capture)
                    .unwrap_or_default();
                ui.status.set_text(if probe {
                    "Проверка поля"
                } else {
                    "Идёт запись…"
                });
                ui.toggle.set_label("Завершить");
                ui.toggle.set_sensitive(key == Shortcut::Toggle);
            }
            if let Action::Finish = action {
                ui.status.set_text("Обработка…");
                ui.toggle.set_sensitive(false);
                let result = if probe {
                    Ok(ResultText::Edited("Проверка Voxa".into()))
                } else {
                    let job = Job {
                        microphone: microphone.take().unwrap(),
                        dictionary: ui.dictionary(),
                    };
                    if jobs.send(job).await.is_err() {
                        break;
                    }
                    match completed.recv().await {
                        Ok(result) => result,
                        Err(_) => break,
                    }
                };
                match result {
                    Ok(result) => {
                        let Some(result) = session.display(result) else {
                            continue;
                        };
                        let inserted = result.may_insert()
                            && std::mem::take(&mut field).insert(result.text()).is_some();
                        let hint = if inserted {
                            "Текст вставлен"
                        } else if result.may_insert() {
                            "Скопируйте результат"
                        } else {
                            "Правка недоступна · исходная расшифровка"
                        };
                        ui.show_result(result.text(), hint);
                        if !inserted {
                            ui.window.present();
                        }
                    }
                    Err(message) => {
                        session.cancel();
                        ui.failure(message);
                    }
                }
                while let Ok(event) = events.try_recv() {
                    if matches!(event, Event::Unavailable) {
                        ui.keys.set_text("Горячие клавиши недоступны");
                    }
                }
            }
        }
    });
}
