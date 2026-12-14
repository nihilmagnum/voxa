use crate::application::Insertion;
use gio::{
    DBusCallFlags, DBusConnection, DBusConnectionFlags, DBusSignalFlags, SignalSubscription,
};
use gtk::{
    gio,
    glib::{self, Variant, prelude::*},
};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
    time::Duration,
};

const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const TEXT: &str = "org.a11y.atspi.Text";

struct Field {
    bus: DBusConnection,
    owner: String,
    path: String,
    since_ms: i64,
}

pub struct Focus {
    current: Rc<RefCell<Option<Rc<Field>>>>,
    _subscriptions: Vec<SignalSubscription>,
}

pub struct OriginalField(Weak<Field>);

impl Focus {
    pub fn watch() -> Result<Self, glib::Error> {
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
        for event in ["object:state-changed:focused", "window:deactivate"] {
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
            current,
            _subscriptions: vec![change, leave],
        })
    }
}

impl Insertion for Option<Focus> {
    type Field = glib::JoinHandle<Option<OriginalField>>;

    fn capture(&self, at: Duration) -> Option<Self::Field> {
        let field = {
            let current = self.as_ref()?.current.borrow();
            let field = current.as_ref()?;
            let now = glib::monotonic_time() / 1000;
            if !focused_at_press(field.since_ms, at, now) {
                return None;
            }
            OriginalField(Rc::downgrade(field))
        };
        Some(glib::spawn_future_local(async move {
            field.confirm().await?;
            Some(field)
        }))
    }

    async fn insert(&self, field: Self::Field, text: &str) -> bool {
        let Ok(Some(field)) = field.await else {
            return false;
        };
        field.insert(text).await.is_some()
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

impl OriginalField {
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

    async fn confirm(&self) -> Option<()> {
        const TEXT_ROLE: u32 = 61;
        const PARAGRAPH: u32 = 73;
        const ENTRY: u32 = 79;
        let role = self
            .call(ACCESSIBLE, "GetRole", None)
            .await?
            .child_get::<u32>(0);
        if !matches!(role, TEXT_ROLE | PARAGRAPH | ENTRY) {
            return None;
        }
        let state = self
            .call(ACCESSIBLE, "GetState", None)
            .await?
            .child_get::<Vec<u32>>(0);
        const EDITABLE: u32 = 1 << 7;
        const FOCUSED: u32 = 1 << 12;
        // GTK4 сообщает одну и ту же роль для обычного и скрытого GtkEntry.
        const MULTI_LINE: u32 = 1 << 17;
        let required = EDITABLE | FOCUSED | MULTI_LINE;
        (state.first()? & required == required).then_some(())
    }

    async fn insert(self, text: &str) -> Option<()> {
        let cursor = self
            .call(
                "org.freedesktop.DBus.Properties",
                "Get",
                Some(&(TEXT, "CaretOffset").to_variant()),
            )
            .await?
            .child_get::<Variant>(0)
            .get::<i32>()?;
        if cursor < 0 {
            return None;
        }
        self.confirm().await?;
        let inserted = self
            .call(
                "org.a11y.atspi.EditableText",
                "InsertText",
                Some(&(cursor, text, i32::try_from(text.len()).ok()?).to_variant()),
            )
            .await?;
        inserted.child_get::<bool>(0).then_some(())
    }
}

#[test]
fn focus_must_predate_the_press_even_when_the_clock_wraps() {
    let now = i64::from(u32::MAX) + 10;
    let press = Duration::from_millis(u64::from(u32::MAX) - 2);
    assert!(focused_at_press(now - 20, press, now));
    assert!(!focused_at_press(now - 10, press, now));
    assert!(!focused_at_press(0, Duration::ZERO, now));
}
