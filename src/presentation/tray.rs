use super::{locale::Locale, text};
use gtk::{glib, prelude::*};
use ksni::{MenuItem, TrayMethods, menu::StandardItem};
use voxa::infrastructure::Language;

enum Command {
    Open { token: Option<String> },
    Quit,
    Language(Language),
}

struct Tray {
    language: Language,
    commands: async_channel::Sender<Command>,
}

impl Tray {
    fn open(&mut self) {
        let _ = self.commands.try_send(Command::Open {
            token: ksni::current_xdg_activation_token(),
        });
    }
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        crate::APP_ID.into()
    }

    fn title(&self) -> String {
        "Voxa".into()
    }

    fn icon_name(&self) -> String {
        crate::APP_ID.into()
    }

    fn activate(&mut self, _: i32, _: i32) {
        self.open();
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            StandardItem {
                label: text::OPEN.get(self.language).into(),
                activate: Box::new(Self::open),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: text::QUIT.get(self.language).into(),
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.commands.try_send(Command::Quit);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

pub fn add(window: &gtk::ApplicationWindow, locale: &Locale) {
    let (commands, requests) = async_channel::unbounded();
    let updates = commands.clone();
    let language = locale.subscribe(move |language| {
        let _ = updates.try_send(Command::Language(language));
    });
    let tray = Tray { language, commands };
    let window = window.downgrade();
    glib::spawn_future_local(async move {
        // При входе в GNOME расширение панели может запуститься позже Voxa.
        let handle = match tray.assume_sni_available(true).spawn().await {
            Ok(handle) => handle,
            Err(error) => {
                eprintln!("Voxa tray unavailable: {error}");
                return;
            }
        };
        while let Ok(command) = requests.recv().await {
            let Some(window) = window.upgrade() else {
                break;
            };
            match command {
                Command::Open { token } => {
                    if let Some(token) = token {
                        window.set_startup_id(&token);
                    }
                    window.present();
                }
                Command::Quit => {
                    let _ = WidgetExt::activate_action(&window, "app.quit", None);
                }
                Command::Language(language) => {
                    handle.update(|tray| tray.language = language).await;
                }
            }
        }
    });
}
