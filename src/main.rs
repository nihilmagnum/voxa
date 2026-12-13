mod focus;
mod hotkeys;
mod microphone;

use focus::{Focus, OriginalField};
use gtk::{glib, prelude::*};
use hotkeys::Event;
use microphone::Microphone;
use std::{env, fs, path::PathBuf, thread};
use voxa::{DictationService, Recording, ResultText, Shortcut, Whisper};

const APP_ID: &str = "io.github.nihilmagnum.Voxa";

fn main() -> glib::ExitCode {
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
    recording: Recording,
    microphone: Microphone,
    dictionary: Vec<String>,
}

fn model_path() -> String {
    env::var("VOXA_MODEL").unwrap_or_else(|_| {
        glib::user_data_dir()
            .join("voxa/ggml-large-v3-turbo.bin")
            .to_string_lossy()
            .into_owned()
    })
}

fn process(job: Job, recognizer: &mut Option<Whisper>) -> Result<ResultText, &'static str> {
    let audio = job
        .microphone
        .finish()
        .map_err(|_| "Проверьте устройство записи")?;
    if recognizer.is_none() {
        *recognizer =
            Some(Whisper::load(model_path()).map_err(|_| "Не удалось загрузить модель Whisper")?);
    }
    let raw = recognizer
        .as_mut()
        .unwrap()
        .recognize(audio, &job.dictionary)
        .map_err(|_| "Не удалось распознать речь")?;
    if raw.is_empty() {
        return Err("Речь не распознана");
    }
    Ok(job
        .recording
        .transcribed(raw)
        .edit(voxa::revise)
        .spell(&job.dictionary))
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
        let mut session = DictationService::default();
        let mut microphone = None;
        let mut field = OriginalField::default();
        while let Ok(event) = events.recv().await {
            let active = matches!(session, DictationService::Recording(_));
            let finished = match event {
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
                    if active {
                        microphone.take();
                        session = DictationService::Idle;
                        ui.idle("Запись прервана");
                    }
                    continue;
                }
                Event::Press(key) => session.press(key),
                Event::Release(key) => session.release(key),
            };
            if !active && matches!(session, DictationService::Recording(_)) {
                ui.clear();
                if !probe {
                    match Microphone::start() {
                        Ok(mic) => microphone = Some(mic),
                        Err(_) => {
                            session = DictationService::Idle;
                            ui.idle("Не удалось запустить parecord");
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
                ui.toggle.set_sensitive(matches!(
                    session,
                    DictationService::Recording(Shortcut::Toggle)
                ));
            }
            if let Some(recording) = finished {
                ui.status.set_text("Обработка…");
                ui.toggle.set_sensitive(false);
                let result = if probe {
                    Ok(ResultText::Edited("Проверка Voxa".into()))
                } else {
                    let job = Job {
                        recording,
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
                        let inserted = result.may_insert()
                            && std::mem::take(&mut field).insert(result.text()).is_some();
                        let hint = if inserted {
                            "Текст вставлен"
                        } else if result.may_insert() {
                            "Скопируйте результат"
                        } else {
                            "Правка недоступна · исходная расшифровка"
                        };
                        session.display(result);
                        ui.show_result(&session, hint);
                        if !inserted {
                            ui.window.present();
                        }
                    }
                    Err(message) => {
                        session = DictationService::Idle;
                        ui.idle(message);
                        ui.window.present();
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

struct Window {
    window: gtk::ApplicationWindow,
    keys: gtk::Label,
    status: gtk::Label,
    toggle: gtk::Button,
    copy: gtk::Button,
    result: gtk::Label,
    words: gtk::TextBuffer,
}

fn dictionary_path() -> PathBuf {
    glib::user_config_dir().join("voxa/dictionary.txt")
}

impl Window {
    fn new(app: &gtk::Application, probe: bool, keys: async_channel::Sender<Event>) -> Self {
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("Voxa")
            .default_width(510)
            .default_height(440)
            .build();
        let panel = gtk::Box::new(gtk::Orientation::Vertical, 16);
        panel.set_margin_top(24);
        panel.set_margin_bottom(24);
        panel.set_margin_start(24);
        panel.set_margin_end(24);
        window.set_child(Some(&panel));

        let heading = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        let icon = gtk::Image::from_icon_name("audio-input-microphone-symbolic");
        icon.set_pixel_size(26);
        heading.append(&icon);
        let title = gtk::Label::new(Some(if probe {
            "Проверка вставки"
        } else {
            "Диктовка"
        }));
        title.add_css_class("title-1");
        heading.append(&title);
        let badge = gtk::Label::builder()
            .label("На устройстве")
            .hexpand(true)
            .halign(gtk::Align::End)
            .build();
        badge.add_css_class("dim-label");
        heading.append(&badge);
        panel.append(&heading);
        let status = gtk::Label::builder()
            .label("Готово к записи")
            .xalign(0.)
            .wrap(true)
            .build();
        panel.append(&status);
        let result = gtk::Label::builder()
            .xalign(0.)
            .yalign(0.)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .margin_top(16)
            .margin_bottom(16)
            .margin_start(16)
            .margin_end(16)
            .build();
        let scroll = gtk::ScrolledWindow::builder()
            .vexpand(true)
            .min_content_height(120)
            .has_frame(true)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&result)
            .build();
        panel.append(&scroll);
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let copy = gtk::Button::with_label("Копировать");
        let requests = keys.clone();
        copy.connect_clicked(move |_| {
            let _ = requests.try_send(Event::Copy);
        });
        let toggle = gtk::Button::with_label(if probe {
            "Проверить"
        } else {
            "Начать запись"
        });
        toggle.set_hexpand(true);
        toggle.add_css_class("suggested-action");
        toggle.connect_clicked(move |_| {
            let _ = keys.try_send(Event::Press(Shortcut::Toggle));
        });
        buttons.append(&toggle);
        copy.set_sensitive(false);
        buttons.append(&copy);
        panel.append(&buttons);
        let keys = gtk::Label::builder()
            .label("Подключаем горячие клавиши…")
            .xalign(0.)
            .wrap(true)
            .build();
        keys.add_css_class("dim-label");
        panel.append(&keys);

        let expander = gtk::Expander::new(Some("Личный словарь"));
        let editor = gtk::TextView::builder()
            .top_margin(8)
            .left_margin(8)
            .right_margin(8)
            .bottom_margin(8)
            .build();
        let words = editor.buffer();
        let dictionary = dictionary_path();
        if let Ok(saved) = fs::read_to_string(&dictionary) {
            words.set_text(&saved);
        }
        let contents = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let help = gtk::Label::builder()
            .label("Одно имя или термин на строку")
            .xalign(0.)
            .build();
        let save = gtk::Button::with_label("Сохранить");
        let buffer = words.clone();
        let feedback = help.clone();
        save.connect_clicked(move |_| {
            let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
            let saved = fs::create_dir_all(dictionary.parent().unwrap())
                .and_then(|_| fs::write(&dictionary, text.as_bytes()));
            feedback.set_text(if saved.is_ok() {
                "Словарь сохранён"
            } else {
                "Не удалось сохранить словарь"
            });
        });
        contents.append(&help);
        contents.append(
            &gtk::ScrolledWindow::builder()
                .min_content_height(84)
                .has_frame(true)
                .child(&editor)
                .build(),
        );
        contents.append(&save);
        expander.set_child(Some(&contents));
        if !probe {
            panel.append(&expander);
        }
        Self {
            window,
            keys,
            status,
            toggle,
            copy,
            result,
            words,
        }
    }

    fn dictionary(&self) -> Vec<String> {
        self.words
            .text(&self.words.start_iter(), &self.words.end_iter(), false)
            .lines()
            .map(str::trim)
            .filter(|word| !word.is_empty())
            .map(String::from)
            .collect()
    }

    fn idle(&self, status: &str) {
        self.status.set_text(status);
        self.toggle.set_label("Начать запись");
        self.toggle.set_sensitive(true);
    }

    fn clear(&self) {
        self.result.set_text("");
        self.copy.set_sensitive(false);
    }

    fn show_result(&self, session: &DictationService, hint: &str) {
        self.idle(hint);
        self.result.set_text(session.text().unwrap_or_default());
        self.copy.set_sensitive(true);
    }
}
