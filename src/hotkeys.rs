use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
use futures_lite::StreamExt;
use voxa::Shortcut;

pub enum Event {
    Copy,
    Press(Shortcut),
    Release(Shortcut),
    Bound(String),
    Unavailable,
}

pub async fn listen(sender: async_channel::Sender<Event>) -> Result<(), ashpd::Error> {
    if let Err(e) = ashpd::register_host_app(crate::APP_ID.parse()?).await {
        eprintln!("Portal registration unavailable: {e}");
    }
    let portal = GlobalShortcuts::new().await?;
    let session = portal.create_session(Default::default()).await?;
    let pressed = portal
        .receive_activated()
        .await?
        .map(|e| (e.shortcut_id().to_owned(), true));
    let released = portal
        .receive_deactivated()
        .await?
        .map(|e| (e.shortcut_id().to_owned(), false));
    let closed = session
        .receive_closed()
        .await?
        .map(|_| (String::new(), false));
    let mut keys = pressed.or(released).or(closed);
    let list = portal
        .list_shortcuts(&session, Default::default())
        .await?
        .response()?;
    let bindings = if list.shortcuts().is_empty() {
        let shortcuts = [
            NewShortcut::new("hold", "Диктовать при удержании").preferred_trigger("CTRL+ALT+v"),
            NewShortcut::new("toggle", "Начать или завершить диктовку")
                .preferred_trigger("CTRL+ALT+b"),
        ];
        portal
            .bind_shortcuts(&session, &shortcuts, None, Default::default())
            .await?
            .response()?
            .shortcuts()
            .to_vec()
    } else {
        list.shortcuts().to_vec()
    };
    let descriptions = bindings
        .iter()
        .map(|b| format!("{} · {}", b.trigger_description(), b.description()))
        .collect::<Vec<_>>()
        .join("\n");
    let _ = sender.send(Event::Bound(descriptions)).await;
    while let Some((id, down)) = keys.next().await {
        let key = match id.as_str() {
            "hold" => Shortcut::Hold,
            "toggle" => Shortcut::Toggle,
            "" => break,
            _ => continue,
        };
        let event = if down {
            Event::Press(key)
        } else {
            Event::Release(key)
        };
        if sender.send(event).await.is_err() {
            break;
        }
    }
    Ok(())
}
