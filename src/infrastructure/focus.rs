mod input_helper;

use super::hotkeys::Keyboard;
use crate::application::{Event, Insertion, InsertionAttempt, InsertionOutcome, RestoreFailure};
use gio::{
    DBusCallFlags, DBusConnection, DBusConnectionFlags, DBusSignalFlags, SignalSubscription,
    prelude::*,
};
use gtk::{
    gio,
    glib::{self, Variant},
};
pub use input_helper::Clipboard;
use input_helper::{HelperSignal, InputHelper};
use std::{
    cell::RefCell,
    collections::HashMap,
    rc::{Rc, Weak},
    time::Duration,
};

const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const TEXT: &str = "org.a11y.atspi.Text";
const EDITABLE_TEXT: &str = "org.a11y.atspi.EditableText";
const ACTION: &str = "org.a11y.atspi.Action";

struct Field {
    bus: DBusConnection,
    owner: String,
    path: String,
    since_ms: i64,
}

pub struct Focus {
    keyboard: Rc<Keyboard>,
    events: async_channel::Sender<Event>,
    current: Rc<RefCell<Option<Rc<Field>>>>,
    _subscriptions: Vec<SignalSubscription>,
}

struct FieldRef(Weak<Field>);

pub struct OriginalField {
    field: FieldRef,
    input: Input,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Input {
    Text,
    Terminal,
    Panel,
}

impl Focus {
    pub fn watch(
        keyboard: Rc<Keyboard>,
        events: async_channel::Sender<Event>,
    ) -> Result<Self, glib::Error> {
        let session = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
        let address = session.call_sync(
            Some("org.a11y.Bus"),
            "/org/a11y/bus",
            "org.a11y.Bus",
            "GetAddress",
            None,
            None,
            DBusCallFlags::NONE,
            1500,
            gio::Cancellable::NONE,
        )?;
        let bus = DBusConnection::for_address_sync(
            &address.child_get::<String>(0),
            DBusConnectionFlags::AUTHENTICATION_CLIENT
                | DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
            None,
            gio::Cancellable::NONE,
        )?;
        let current = Rc::new(RefCell::new(None));
        let focused = current.clone();
        let change = bus.subscribe_to_signal(
            None,
            Some("org.a11y.atspi.Event.Object"),
            Some("StateChanged"),
            None,
            Some("focused"),
            DBusSignalFlags::NONE,
            move |event| {
                *focused.borrow_mut() = (event.parameters.child_get::<i32>(1) == 1).then(|| {
                    Rc::new(Field {
                        bus: event.connection.clone(),
                        owner: event.sender_name.to_owned(),
                        path: event.object_path.to_owned(),
                        since_ms: glib::monotonic_time() / 1000,
                    })
                });
            },
        );
        let active = current.clone();
        let leave = bus.subscribe_to_signal(
            None,
            Some("org.a11y.atspi.Event.Window"),
            Some("Deactivate"),
            None,
            None,
            DBusSignalFlags::NONE,
            move |_| {
                active.borrow_mut().take();
            },
        );
        let enter = bus.subscribe_to_signal(
            None,
            Some("org.a11y.atspi.Event.Window"),
            Some("Activate"),
            None,
            None,
            DBusSignalFlags::NONE,
            |event| {
                // Chromium публикует дерево полей после запроса связей окна через AT-SPI.
                event.connection.call(
                    Some(event.sender_name),
                    event.object_path,
                    ACCESSIBLE,
                    "GetRelationSet",
                    None,
                    None,
                    DBusCallFlags::NO_AUTO_START,
                    300,
                    gio::Cancellable::NONE,
                    |_| {},
                );
            },
        );
        for event in [
            "object:state-changed:focused",
            "window:activate",
            "window:deactivate",
        ] {
            bus.call_sync(
                Some("org.a11y.atspi.Registry"),
                "/org/a11y/atspi/registry",
                "org.a11y.atspi.Registry",
                "RegisterEvent",
                Some(&(event, Vec::<String>::new(), "").to_variant()),
                None,
                DBusCallFlags::NONE,
                1500,
                gio::Cancellable::NONE,
            )?;
        }
        Ok(Self {
            keyboard,
            events,
            current,
            _subscriptions: vec![change, enter, leave],
        })
    }

    async fn monitor_paste(
        &self,
        clipboard: Clipboard,
        paste: InputHelper,
        authorized: bool,
    ) -> InsertionAttempt {
        paste.close_input();
        let events = self.events.clone();
        let (send, reply) = async_channel::bounded(1);
        glib::spawn_future_local(async move {
            if authorized {
                let _ = send.try_send(paste.outcome().await);
            }
            if paste.restoration_failed(authorized).await {
                let _ = events.try_send(Event::RestoreFailed(RestoreFailure::Clipboard));
            }
            drop(clipboard);
        });
        if !authorized {
            return InsertionAttempt::Complete(InsertionOutcome::Manual);
        }
        // Тайм-аут освобождает диктовку, но ответ приложения всё ещё может прийти.
        match glib::future_with_timeout(Duration::from_secs(2), reply.recv()).await {
            Ok(outcome) => {
                InsertionAttempt::Complete(outcome.unwrap_or(InsertionOutcome::Unconfirmed))
            }
            Err(_) => InsertionAttempt::Pending(reply),
        }
    }
}

impl Insertion for Option<Focus> {
    type Field = glib::JoinHandle<Option<OriginalField>>;

    fn capture(&self, at: Duration) -> Option<Self::Field> {
        let field = {
            let focus = self.as_ref()?;
            let current = focus.current.borrow();
            let field = current.as_ref()?;
            let now = glib::monotonic_time() / 1000;
            if !focused_at_press(field.since_ms, at, now) {
                return None;
            }
            focus.keyboard.begin_dictation();
            FieldRef(Rc::downgrade(field))
        };
        Some(glib::spawn_future_local(async move {
            let input = field.input().await?;
            Some(OriginalField { field, input })
        }))
    }

    async fn insert(&self, field: Self::Field, text: &str) -> InsertionAttempt {
        let Ok(Some(field)) = field.await else {
            return InsertionAttempt::Complete(InsertionOutcome::Manual);
        };
        let Some(focus) = self else {
            return InsertionAttempt::Complete(InsertionOutcome::Manual);
        };
        field
            .insert(text, focus)
            .await
            .unwrap_or(InsertionAttempt::Complete(InsertionOutcome::Manual))
    }
}

// GNOME Shell передаёт время в 32-битных миллисекундах монотонных часов.
fn focused_at_press(since_ms: i64, at: Duration, now_ms: i64) -> bool {
    let Ok(timestamp) = u32::try_from(at.as_millis()) else {
        return false;
    };
    let elapsed = (now_ms as u32).wrapping_sub(timestamp);
    timestamp != 0 && elapsed <= i32::MAX as u32 && i64::from(elapsed) < now_ms - since_ms
}

impl FieldRef {
    async fn call(&self, interface: &str, method: &str, args: Option<&Variant>) -> Option<Variant> {
        let field = self.0.upgrade()?;
        let request = field.bus.call_future(
            Some(&field.owner),
            &field.path,
            interface,
            method,
            args,
            None,
            DBusCallFlags::NO_AUTO_START,
            300,
        );
        // Только наблюдатель фокуса должен удерживать поле между ответами AT-SPI.
        drop(field);
        request.await.ok()
    }

    async fn input(&self) -> Option<Input> {
        let role = self
            .call(ACCESSIBLE, "GetRole", None)
            .await?
            .child_get::<u32>(0);
        let state = self
            .call(ACCESSIBLE, "GetState", None)
            .await?
            .child_get::<Vec<u32>>(0);
        self.0.upgrade()?;
        Input::from_atspi(role, &state)
    }

    async fn text_property(&self, property: &str) -> Option<i32> {
        self.call(
            "org.freedesktop.DBus.Properties",
            "Get",
            Some(&(TEXT, property).to_variant()),
        )
        .await?
        .child_get::<Variant>(0)
        .get::<i32>()
        .filter(|value| *value >= 0)
    }

    async fn accepts_text(&self, text: &str, replaces_selection: bool) -> Option<()> {
        let attributes = self
            .call(ACCESSIBLE, "GetAttributes", None)
            .await?
            .child_get::<HashMap<String, String>>(0);
        if matches!(
            attributes.get("text-input-type").map(String::as_str),
            Some("number" | "password" | "date" | "time" | "month" | "week" | "datetime-local")
        ) {
            return None;
        }
        let Some(limit) = attributes
            .get("maxlength")
            .or_else(|| attributes.get("max-length"))
        else {
            return Some(());
        };
        let limit = limit.parse::<usize>().ok()?;
        let available = if attributes.contains_key("maxlength") {
            html_existing_capacity(limit, text)?
        } else {
            limit.checked_sub(text.chars().count())?
        };
        let current = self.text_property("CharacterCount").await? as usize;
        if current <= available {
            return Some(());
        }
        if !replaces_selection
            || self
                .call(TEXT, "GetNSelections", None)
                .await?
                .child_get::<i32>(0)
                != 1
        {
            return None;
        }
        let range = self
            .call(TEXT, "GetSelection", Some(&(0i32,).to_variant()))
            .await?;
        let (start, end) = range.get::<(i32, i32)>()?;
        (start >= 0
            && end >= start
            && end as usize <= current
            && current - (end - start) as usize <= available)
            .then_some(())
    }

    async fn start_paste(&self, size: usize) -> Option<InputHelper> {
        // Обработчик клавиши вставки может сменить поле до передачи текста.
        let actions = self.call(ACTION, "GetActions", None).await?.child_value(0);
        let index = actions
            .iter()
            .position(|item| item.child_get::<String>(0) == "clipboard.paste")?;
        let field = self.0.upgrade()?;
        let args = [
            size.to_string(),
            field.owner.clone(),
            field.path.clone(),
            i32::try_from(index).ok()?.to_string(),
        ];
        InputHelper::start(include_str!("paste.py"), &args)
    }
}

impl OriginalField {
    async fn confirmed(&self) -> bool {
        self.field.input().await == Some(self.input)
    }

    async fn insert(self, text: &str, focus: &Focus) -> Option<InsertionAttempt> {
        let interfaces = self
            .field
            .call(ACCESSIBLE, "GetInterfaces", None)
            .await?
            .child_get::<Vec<String>>(0);
        if !self.confirmed().await {
            return None;
        }
        let cursor = if self.input == Input::Text
            && interfaces.iter().any(|name| name == TEXT)
            && interfaces.iter().any(|name| name == EDITABLE_TEXT)
        {
            self.field.text_property("CaretOffset").await
        } else {
            None
        };
        if self.input == Input::Text {
            self.field.accepts_text(text, cursor.is_none()).await?;
        }
        if let Some(cursor) = cursor {
            if !self.confirmed().await {
                return None;
            }
            let size = i32::try_from(text.len()).ok()?;
            let reply = self
                .field
                .call(
                    EDITABLE_TEXT,
                    "InsertText",
                    Some(&(cursor, text, size).to_variant()),
                )
                .await;
            match reply.and_then(|value| value.get::<(bool,)>()) {
                Some((true,)) => {
                    return Some(InsertionAttempt::Complete(InsertionOutcome::Inserted));
                }
                None => return Some(InsertionAttempt::Complete(InsertionOutcome::Unconfirmed)),
                Some((false,)) => {}
            }
        }
        self.submit(text, focus).await
    }

    async fn submit(&self, text: &str, focus: &Focus) -> Option<InsertionAttempt> {
        let ibus = InputHelper::start(include_str!("ibus.py"), &[])?;
        let ibus_terminal = match ibus.signal().await? {
            HelperSignal::Unavailable => return self.paste(text, focus).await,
            HelperSignal::Terminal => true,
            HelperSignal::Ready => false,
            HelperSignal::RestoreFailed => {
                let _ = focus
                    .events
                    .try_send(Event::RestoreFailed(RestoreFailure::InputMethod));
                return None;
            }
            _ => return None,
        };
        let fits =
            self.input == Input::Terminal || self.field.accepts_text(text, true).await.is_some();
        let payload = if fits && self.confirmed().await {
            self.input.content(text, ibus_terminal)
        } else {
            None
        };
        let outcome = ibus.commit(payload).await;
        if ibus
            .restoration_failed(outcome != InsertionOutcome::Manual)
            .await
        {
            let _ = focus
                .events
                .try_send(Event::RestoreFailed(RestoreFailure::InputMethod));
        }
        Some(InsertionAttempt::Complete(outcome))
    }

    async fn paste(&self, text: &str, focus: &Focus) -> Option<InsertionAttempt> {
        let data = self.input.content(text, false)?;
        let clipboard = Clipboard::acquire().await?;
        focus.keyboard.wait_for_release().await?;
        if !self.confirmed().await {
            return None;
        }
        let paste = self.field.start_paste(data.len()).await?;
        if paste.signal().await? != HelperSignal::Ready {
            return None;
        }
        if self.input == Input::Text {
            self.field.accepts_text(text, true).await?;
        }
        if !self.confirmed().await || !focus.keyboard.released() {
            return None;
        }
        paste.send(data).await?;
        let authorized = paste.signal().await == Some(HelperSignal::Offered)
            && self.confirmed().await
            && focus.keyboard.released()
            && paste.authorize_paste().await;
        Some(focus.monitor_paste(clipboard, paste, authorized).await)
    }
}

fn html_existing_capacity(maxlength: usize, text: &str) -> Option<usize> {
    // AT-SPI сообщает число кодовых точек. В HTML каждая из них может занимать две единицы UTF-16.
    Some(maxlength.checked_sub(text.encode_utf16().count())? / 2)
}

impl Input {
    fn content(self, text: &str, ibus_terminal: bool) -> Option<glib::Bytes> {
        let bytes = match (self, ibus_terminal) {
            (Self::Panel, false) => return None,
            (Self::Text, false) => glib::Bytes::from(text.as_bytes()),
            (Self::Terminal, _) | (_, true) => glib::Bytes::from_owned(terminal_line(text)),
        };
        (!bytes.is_empty()).then_some(bytes)
    }

    fn from_atspi(role: u32, state: &[u32]) -> Option<Self> {
        const PANEL: u32 = 39;
        const PASSWORD: u32 = 40;
        const SPIN_BUTTON: u32 = 52;
        const TERMINAL: u32 = 60;
        const TEXT_ROLE: u32 = 61;
        const EDITABLE: u32 = 1 << 7;
        const FOCUSED: u32 = 1 << 12;
        const MULTI_LINE: u32 = 1 << 17;
        const SINGLE_LINE: u32 = 1 << 26;
        const READ_ONLY: u32 = 1 << (43 - 32);
        let flags = *state.first()?;
        if flags & FOCUSED == 0 || state.get(1).is_some_and(|s| s & READ_ONLY != 0) {
            return None;
        }
        match role {
            PASSWORD | SPIN_BUTTON => None,
            TERMINAL => Some(Self::Terminal),
            // У обычного и скрытого GtkEntry одинаковые роль Text и состояния.
            TEXT_ROLE if flags & (SINGLE_LINE | MULTI_LINE) == 0 => None,
            _ if flags & EDITABLE != 0 => Some(Self::Text),
            PANEL => Some(Self::Panel),
            _ => None,
        }
    }
}

fn terminal_line(text: &str) -> String {
    text.split(|c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn a_late_paste_rejection_requests_manual_copy_after_a_successful_restore() {
    glib::MainContext::new().block_on(async {
        let (events, notifications) = async_channel::unbounded();
        let focus = Focus {
            keyboard: Rc::default(),
            events,
            current: Rc::default(),
            _subscriptions: Vec::new(),
        };
        let paste = InputHelper::start(
            "import time; time.sleep(2.2); print('N'); raise SystemExit(1)",
            &[],
        )
        .unwrap();
        let clipboard = Clipboard::acquire().await.unwrap();
        let InsertionAttempt::Pending(reply) = focus.monitor_paste(clipboard, paste, true).await
        else {
            panic!("Expected a pending paste");
        };
        assert!(
            futures_lite::future::poll_once(Clipboard::acquire())
                .await
                .is_none()
        );
        assert_eq!(reply.recv().await.unwrap(), InsertionOutcome::Manual);
        Clipboard::acquire().await.unwrap();
        assert!(notifications.is_empty());
    });
}

#[test]
fn html_limit_reserves_space_for_unread_emoji() {
    assert_eq!(html_existing_capacity(14, "Проверка Voxa"), Some(0));
    assert_eq!(html_existing_capacity(15, "Проверка Voxa"), Some(1));
}

#[test]
fn web_editors_must_be_focused_editable_and_distinct_from_passwords() {
    let focused = 1 << 12;
    let editable = 1 << 7;
    let single = 1 << 26;
    let multi = 1 << 17;
    assert_eq!(
        Input::from_atspi(79, &[focused | editable | single]),
        Some(Input::Text)
    );
    assert_eq!(
        Input::from_atspi(85, &[focused | editable | multi]),
        Some(Input::Text)
    );
    assert_eq!(Input::from_atspi(40, &[focused | editable | single]), None);
    assert_eq!(Input::from_atspi(52, &[focused | editable | single]), None);
    assert_eq!(Input::from_atspi(61, &[focused | editable]), None);
    assert_eq!(Input::from_atspi(79, &[focused | single]), None);
    assert_eq!(Input::from_atspi(85, &[editable | multi]), None);
}

#[test]
fn a_focused_panel_requires_terminal_confirmation_from_ibus() {
    let panel = Input::from_atspi(39, &[1 << 12]).unwrap();
    assert!(panel.content("hello", false).is_none());
    assert_eq!(
        panel.content("hello\nworld", true).unwrap().as_ref(),
        b"hello world"
    );
}

#[test]
fn terminal_input_cannot_submit_or_send_control_keys() {
    assert_eq!(Input::from_atspi(60, &[1 << 12]), Some(Input::Terminal));
    assert_eq!(
        terminal_line("Привет\r\nмир\t!\u{1b}\u{3}\n"),
        "Привет мир !"
    );
}

#[test]
fn focus_must_predate_the_press_even_when_the_clock_wraps() {
    let now = i64::from(u32::MAX) + 10;
    let press = Duration::from_millis(u64::from(u32::MAX) - 2);
    assert!(focused_at_press(now - 20, press, now));
    assert!(!focused_at_press(now - 10, press, now));
    assert!(!focused_at_press(0, Duration::ZERO, now));
}
