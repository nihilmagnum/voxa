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
use gtk::{gio, prelude::SettingsExt};
use std::collections::HashSet;

pub async fn run(
    app_id: &str,
    sender: async_channel::Sender<Event>,
    retry: async_channel::Receiver<()>,
) {
    let id = app_id.parse().expect("Invalid application ID");
    if let Err(e) = ashpd::register_host_app(id).await {
        eprintln!("Portal registration unavailable: {e}");
    }
    loop {
        if let Err(e) = listen(app_id, &sender).await {
            eprintln!("Global shortcuts unavailable: {e}");
        }
        if sender.send(Event::Unavailable).await.is_err() || retry.recv().await.is_err() {
            break;
        }
    }
}

async fn listen(app_id: &str, sender: &async_channel::Sender<Event>) -> Result<(), ashpd::Error> {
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
        let result = future::or(actions_removed(app_id), forward(&portal, &session, sender)).await;
        let _ = session.close().await;
        result
    };
    future::or(disconnected, connected).await
}

async fn actions_removed(app_id: &str) -> Result<(), ashpd::Error> {
    // В GNOME 50 удаление всех действий не вызывает ShortcutsChanged.
    let Some(schema) = gio::SettingsSchemaSource::default().and_then(|source| {
        source.lookup(
            "org.gnome.settings-daemon.global-shortcuts.application",
            true,
        )
    }) else {
        return std::future::pending().await;
    };
    let path = format!("/org/gnome/settings-daemon/global-shortcuts/{app_id}/");
    let settings = gio::Settings::new_full(&schema, gio::SettingsBackend::NONE, Some(&path));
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
) -> Result<(), ashpd::Error> {
    // Раздельные очереди теряют порядок нажатий и отпусканий во время привязки.
    let signals = portal.receive_all_signals().await?;
    let list = portal
        .list_shortcuts(session, Default::default())
        .await?
        .response()?;
    let bindings = if list.shortcuts().is_empty() {
        let shortcuts = [
            NewShortcut::new("hold", "Диктовать при удержании").preferred_trigger("CTRL+ALT+v"),
            NewShortcut::new("toggle", "Начать или завершить диктовку")
                .preferred_trigger("CTRL+ALT+b"),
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
    forward_signals(signals, sender).await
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

async fn forward_signals(
    mut signals: impl Stream<Item = Message> + Unpin,
    sender: &async_channel::Sender<Event>,
) -> Result<(), ashpd::Error> {
    let mut down = HashSet::new();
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
                    shortcut(pressed.shortcut_id()).filter(|key| down.insert(*key))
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
                    shortcut(released.shortcut_id()).filter(|key| down.remove(key))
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

fn shortcut(id: &str) -> Option<Shortcut> {
    match id {
        "hold" => Some(Shortcut::Hold),
        "toggle" => Some(Shortcut::Toggle),
        _ => None,
    }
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
