use crate::{
    application::{Event, ShortcutBinding},
    domain::Shortcut,
};
use ashpd::desktop::global_shortcuts::{
    Activated, Deactivated, GlobalShortcuts, NewShortcut, Shortcut as PortalShortcut,
    ShortcutsChanged,
};
use ashpd::zbus::Message;
use futures_lite::{Stream, StreamExt, future};
use gtk::{gio, glib, prelude::SettingsExt};
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    rc::Rc,
    time::Duration,
};

#[derive(Default)]
pub struct Keyboard {
    down: RefCell<HashSet<Shortcut>>,
    release: Cell<Option<async_channel::Sender<()>>>,
    lost_release: Cell<bool>,
}

impl Keyboard {
    pub(super) fn begin_dictation(&self) {
        self.lost_release.set(false);
    }

    pub(super) fn released(&self) -> bool {
        !self.lost_release.get() && self.down.borrow().is_empty()
    }

    pub(super) async fn wait_for_release(&self) -> Option<()> {
        if self.lost_release.get() {
            return None;
        }
        if !self.down.borrow().is_empty() {
            let (send, released) = async_channel::bounded(1);
            self.release.set(Some(send));
            glib::future_with_timeout(Duration::from_secs(2), released.recv())
                .await
                .ok()?
                .ok()?;
        }
        self.released().then_some(())
    }

    fn press(&self, shortcut: Shortcut) -> bool {
        self.down.borrow_mut().insert(shortcut)
    }

    fn release(&self, shortcut: Shortcut) -> bool {
        let mut down = self.down.borrow_mut();
        let removed = down.remove(&shortcut);
        if down.is_empty()
            && let Some(send) = self.release.take()
        {
            let _ = send.try_send(());
        }
        removed
    }

    fn disconnect(&self) {
        if !self.down.take().is_empty() {
            self.lost_release.set(true);
        }
        self.release.take();
    }
}

pub struct ShortcutLabels {
    pub hold: String,
    pub toggle: String,
}

pub async fn run(
    app_id: &str,
    sender: async_channel::Sender<Event>,
    retry: async_channel::Receiver<()>,
    keyboard: Rc<Keyboard>,
    labels: fn() -> ShortcutLabels,
    background: bool,
) {
    let id = app_id.parse().expect("Invalid application ID");
    if let Err(e) = ashpd::register_host_app(id).await {
        eprintln!("Portal registration unavailable: {e}");
    }
    // В новой сессии портал может вернуть пустой список и для сохранённых сочетаний.
    let mut defer_setup = background
        && shortcut_settings(app_id)
            .is_some_and(|settings| settings.value("shortcuts").n_children() == 0);
    loop {
        if !defer_setup && let Err(e) = listen(app_id, &sender, &keyboard, labels).await {
            eprintln!("Global shortcuts unavailable: {e}");
        }
        keyboard.disconnect();
        if sender.send(Event::Unavailable).await.is_err() || retry.recv().await.is_err() {
            break;
        }
        defer_setup = false;
    }
}

async fn listen(
    app_id: &str,
    sender: &async_channel::Sender<Event>,
    keyboard: &Keyboard,
    labels: fn() -> ShortcutLabels,
) -> Result<(), ashpd::Error> {
    let portal = GlobalShortcuts::new().await?;
    let mut owners = portal.receive_owner_changed().await?;
    let session = portal.create_session(Default::default()).await?;
    let mut closed = session.receive_closed().await?;
    let disconnected = async {
        future::or(
            async {
                owners.next().await;
            },
            async {
                closed.next().await;
            },
        )
        .await;
        Ok(())
    };
    let connected = async {
        let result = future::or(
            actions_removed(app_id),
            forward(&portal, &session, sender, keyboard, labels),
        )
        .await;
        let _ = session.close().await;
        result
    };
    future::or(disconnected, connected).await
}

fn shortcut_settings(app_id: &str) -> Option<gio::Settings> {
    let schema = gio::SettingsSchemaSource::default()?.lookup(
        "org.gnome.settings-daemon.global-shortcuts.application",
        true,
    )?;
    let path = format!("/org/gnome/settings-daemon/global-shortcuts/{app_id}/");
    Some(gio::Settings::new_full(
        &schema,
        gio::SettingsBackend::NONE,
        Some(&path),
    ))
}

async fn actions_removed(app_id: &str) -> Result<(), ashpd::Error> {
    // В GNOME 50 удаление всех действий не вызывает ShortcutsChanged.
    let Some(settings) = shortcut_settings(app_id) else {
        return std::future::pending().await;
    };
    let (removed, events) = async_channel::bounded(1);
    settings.connect_changed(Some("shortcuts"), move |settings, key| {
        if settings.value(key).n_children() == 0 {
            let _ = removed.try_send(());
        }
    });
    settings.value("shortcuts");
    let _ = events.recv().await;
    Ok(())
}

async fn forward(
    portal: &GlobalShortcuts,
    session: &ashpd::desktop::Session<GlobalShortcuts>,
    sender: &async_channel::Sender<Event>,
    keyboard: &Keyboard,
    labels: fn() -> ShortcutLabels,
) -> Result<(), ashpd::Error> {
    // Раздельные очереди теряют порядок нажатий и отпусканий во время привязки.
    let signals = portal.receive_all_signals().await?;
    let list = portal
        .list_shortcuts(session, Default::default())
        .await?
        .response()?;
    let bindings = if list.shortcuts().is_empty() {
        let ShortcutLabels { hold, toggle } = labels();
        let shortcuts = [
            NewShortcut::new("hold", &hold).preferred_trigger("CTRL+ALT+v"),
            NewShortcut::new("toggle", &toggle).preferred_trigger("CTRL+ALT+b"),
        ];
        portal
            .bind_shortcuts(session, &shortcuts, None, Default::default())
            .await?
            .response()?
            .shortcuts()
            .to_vec()
    } else {
        list.shortcuts().to_vec()
    };
    if sender.send(bound(&bindings)).await.is_err() {
        return Ok(());
    }
    forward_signals(signals, sender, keyboard).await
}

async fn forward_signals(
    mut signals: impl Stream<Item = Message> + Unpin,
    sender: &async_channel::Sender<Event>,
    keyboard: &Keyboard,
) -> Result<(), ashpd::Error> {
    while let Some(signal) = signals.next().await {
        let header = signal.header();
        let event = match header.member().map(|member| member.as_str()) {
            Some("ShortcutsChanged") => {
                let changed: ShortcutsChanged = signal.body().deserialize()?;
                bound(changed.shortcuts())
            }
            Some("Activated") => {
                let pressed: Activated = signal.body().deserialize()?;
                let Some(shortcut) =
                    shortcut(pressed.shortcut_id()).filter(|key| keyboard.press(*key))
                else {
                    continue;
                };
                Event::Press {
                    shortcut,
                    at: pressed.timestamp(),
                }
            }
            Some("Deactivated") => {
                let released: Deactivated = signal.body().deserialize()?;
                let Some(shortcut) =
                    shortcut(released.shortcut_id()).filter(|key| keyboard.release(*key))
                else {
                    continue;
                };
                Event::Release(shortcut)
            }
            _ => continue,
        };
        if sender.send(event).await.is_err() {
            break;
        }
    }
    Ok(())
}

fn bound(bindings: &[PortalShortcut]) -> Event {
    let bindings = bindings
        .iter()
        .filter_map(|binding| {
            Some(ShortcutBinding {
                shortcut: shortcut(binding.id())?,
                trigger: binding.trigger_description().to_owned(),
            })
        })
        .collect();
    Event::Bound(bindings)
}

fn shortcut(id: &str) -> Option<Shortcut> {
    match id {
        "hold" => Some(Shortcut::Hold),
        "toggle" => Some(Shortcut::Toggle),
        _ => None,
    }
}

#[test]
fn losing_a_held_key_blocks_paste_for_the_current_dictation() {
    let keyboard = Keyboard::default();
    keyboard.press(Shortcut::Hold);
    keyboard.begin_dictation();
    keyboard.disconnect();
    assert_eq!(future::block_on(keyboard.wait_for_release()), None);
    assert!(keyboard.press(Shortcut::Hold));
    keyboard.begin_dictation();
    assert!(keyboard.release(Shortcut::Hold));
    assert_eq!(future::block_on(keyboard.wait_for_release()), Some(()));
}

#[test]
fn paste_waits_for_release_and_does_not_consume_the_next_shortcut() {
    let keyboard = Keyboard::default();
    glib::MainContext::new().block_on(async {
        assert!(keyboard.press(Shortcut::Toggle));
        let mut released = std::pin::pin!(keyboard.wait_for_release());
        assert!(future::poll_once(&mut released).await.is_none());
        assert!(keyboard.release(Shortcut::Toggle));
        assert_eq!(released.await, Some(()));
        assert!(keyboard.press(Shortcut::Hold));
        assert!(keyboard.release(Shortcut::Hold));
    });
}

#[test]
fn shortcut_changes_update_the_displayed_binding() {
    use ashpd::zvariant::{ObjectPath, Value};
    use std::collections::HashMap;

    let (sender, events) = async_channel::unbounded();
    let trigger = "Press <Shift><Control>F8";
    let properties = HashMap::from([
        ("description", Value::from("Hold to dictate")),
        ("trigger_description", Value::from(trigger)),
    ]);
    let changed = Message::signal(
        "/",
        "org.freedesktop.portal.GlobalShortcuts",
        "ShortcutsChanged",
    )
    .unwrap()
    .build(&(
        ObjectPath::try_from("/session").unwrap(),
        vec![("hold", properties)],
    ))
    .unwrap();
    future::block_on(forward_signals(
        futures_lite::stream::iter([changed]),
        &sender,
        &Keyboard::default(),
    ))
    .unwrap();
    let Event::Bound(bindings) = events.try_recv().unwrap() else {
        panic!("Expected updated shortcut bindings");
    };
    assert_eq!(bindings.len(), 1);
    assert!(matches!(bindings[0].shortcut, Shortcut::Hold));
    assert_eq!(bindings[0].trigger, trigger);
}

#[test]
fn queued_toggle_presses_keep_their_releases_and_ignore_auto_repeat() {
    use ashpd::zvariant::{ObjectPath, OwnedValue};
    let (sender, events) = async_channel::unbounded();
    let messages = [
        "Activated",
        "Activated",
        "Deactivated",
        "Activated",
        "Deactivated",
    ]
    .map(|member| {
        Message::signal("/", "org.freedesktop.portal.GlobalShortcuts", member)
            .unwrap()
            .build(&(
                ObjectPath::try_from("/session").unwrap(),
                "toggle",
                10u64,
                std::collections::HashMap::<String, OwnedValue>::new(),
            ))
            .unwrap()
    });
    future::block_on(forward_signals(
        futures_lite::stream::iter(messages),
        &sender,
        &Keyboard::default(),
    ))
    .unwrap();
    for _ in 0..2 {
        assert!(matches!(
            events.try_recv(),
            Ok(Event::Press {
                shortcut: Shortcut::Toggle,
                ..
            })
        ));
        assert!(matches!(
            events.try_recv(),
            Ok(Event::Release(Shortcut::Toggle))
        ));
    }
    assert!(events.is_empty());
}
