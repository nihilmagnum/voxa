use super::{Button, Controls, HEIGHT, Indicator, WIDTH};
use gtk::{
    cairo::{Context, Format, ImageSurface},
    gdk,
    prelude::*,
};
use x11rb::{
    connection::Connection,
    protocol::{Event, randr::ConnectionExt as _, xproto::*},
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub(super) struct Popup {
    connection: RustConnection,
    window: Window,
    gc: Gcontext,
    buffer: ImageSurface,
    center_x: i32,
    scale: u16,
    controls: Controls,
    first_frame: u64,
    confirm_press: Option<ButtonPressEvent>,
    hover: Option<Button>,
    pressed: Option<Button>,
}

impl Popup {
    pub(super) fn open() -> Result<Self> {
        let (connection, screen_number) = x11rb::connect(None)?;
        let screen = &connection.setup().roots[screen_number];
        let visual = screen
            .allowed_depths
            .iter()
            .filter(|depth| depth.depth == 32)
            .flat_map(|depth| &depth.visuals)
            .find(|visual| visual.class == VisualClass::TRUE_COLOR)
            .ok_or("No transparent X11 visual")?;

        let placement = Placement::on_primary(&connection, screen)?;
        let colormap = connection.generate_id()?;
        connection.create_colormap(ColormapAlloc::NONE, colormap, screen.root, visual.visual_id)?;
        let window = connection.generate_id()?;
        // Окно не должно получать фокус даже при нажатии на галочку.
        let attributes = CreateWindowAux::new()
            .override_redirect(1)
            .background_pixel(0)
            .border_pixel(0)
            .colormap(colormap)
            .event_mask(
                EventMask::BUTTON_PRESS
                    | EventMask::BUTTON_RELEASE
                    | EventMask::POINTER_MOTION
                    | EventMask::LEAVE_WINDOW,
            );
        let width = WIDTH * placement.scale;
        let height = HEIGHT * placement.scale;
        connection
            .create_window(
                32,
                window,
                screen.root,
                placement.x,
                placement.y,
                width,
                height,
                0,
                WindowClass::INPUT_OUTPUT,
                visual.visual_id,
                &attributes,
            )?
            .check()?;
        connection.change_property8(
            PropMode::REPLACE,
            window,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            b"Voxa",
        )?;
        let gc = connection.generate_id()?;
        connection.create_gc(gc, window, &CreateGCAux::new())?;
        let buffer = ImageSurface::create(Format::ARgb32, width.into(), height.into())?;
        connection.map_window(window)?;
        Ok(Self {
            connection,
            window,
            gc,
            buffer,
            center_x: i32::from(placement.x) + i32::from(width / 2),
            scale: placement.scale,
            controls: Controls::None,
            first_frame: 0,
            confirm_press: None,
            hover: None,
            pressed: None,
        })
    }

    pub(super) fn frame(&mut self, indicator: &Indicator) -> Result<Option<Button>> {
        let scale = f64::from(self.scale);
        let phase = indicator.phase;
        let width = phase.width() * self.scale;
        let resized = self.buffer.width() != i32::from(width);
        let changed = self.controls != phase.controls() || resized;
        if resized {
            self.connection.configure_window(
                self.window,
                &ConfigureWindowAux::new()
                    .x(self.center_x - i32::from(width / 2))
                    .width(u32::from(width)),
            )?;
            self.buffer = ImageSurface::create(Format::ARgb32, width.into(), self.buffer.height())?;
        }
        if changed {
            self.hover = None;
            self.pressed = None;
        }
        let hit = |x: i16, y: i16| phase.button_at(f64::from(x) / scale, f64::from(y) / scale);
        while let Some((event, sequence)) = self.connection.poll_for_event_with_sequence()? {
            // Событие X11 относится к последнему запросу, обработанному сервером к моменту клика.
            if changed || sequence < self.first_frame {
                continue;
            }
            match event {
                Event::MotionNotify(e) => self.hover = hit(e.event_x, e.event_y),
                Event::LeaveNotify(_) => self.hover = None,
                Event::ButtonPress(e) if e.detail == 1 => {
                    self.hover = hit(e.event_x, e.event_y);
                    self.pressed = match self.hover {
                        Some(Button::Confirm) => {
                            self.confirm_press = Some(e);
                            Some(Button::Confirm)
                        }
                        Some(Button::Copy) if self.repeats_confirm(&e) => None,
                        other => other,
                    };
                }
                Event::ButtonRelease(e) if e.detail == 1 => {
                    let pressed = self.pressed.take();
                    if pressed.is_some() && pressed == hit(e.event_x, e.event_y) {
                        return Ok(pressed);
                    }
                }
                _ => {}
            }
        }
        self.buffer.data()?.fill(0);
        let context = Context::new(&self.buffer)?;
        context.scale(scale, scale);
        indicator.draw(&context, self.hover, self.pressed)?;
        drop(context);
        let frame = self.connection.put_image(
            ImageFormat::Z_PIXMAP,
            self.window,
            self.gc,
            width,
            HEIGHT * self.scale,
            0,
            0,
            0,
            32,
            &self.buffer.data()?,
        )?;
        if changed {
            self.controls = phase.controls();
            self.first_frame = frame.sequence_number();
        }
        self.connection.flush()?;
        Ok(None)
    }

    fn repeats_confirm(&self, press: &ButtonPressEvent) -> bool {
        let (Some(first), Some(settings)) = (&self.confirm_press, gtk::Settings::default()) else {
            return false;
        };
        let distance = settings.gtk_double_click_distance() * i32::from(self.scale);
        press.time.wrapping_sub(first.time) <= settings.gtk_double_click_time() as u32
            && i32::from(press.root_x.abs_diff(first.root_x)) <= distance
            && i32::from(press.root_y.abs_diff(first.root_y)) <= distance
    }
}

struct Placement {
    x: i16,
    y: i16,
    scale: u16,
}

impl Placement {
    fn on_primary(connection: &RustConnection, screen: &Screen) -> Result<Self> {
        let monitors = connection
            .randr_get_monitors(screen.root, true)?
            .reply()?
            .monitors;
        let primary = monitors
            .iter()
            .find(|monitor| monitor.primary)
            .or_else(|| monitors.first())
            .ok_or("No monitors")?;
        let right = gdk::Display::default()
            .ok_or("No display")?
            .monitors()
            .iter::<gdk::Monitor>()
            .flatten()
            .map(|monitor| monitor.geometry())
            .map(|m| m.x() + m.width())
            .max()
            .ok_or("No monitors")?;
        // При дробном масштабе GNOME координаты XWayland и GTK различаются в целое число раз.
        let scale = ((i32::from(screen.width_in_pixels) + right / 2) / right.max(1)).max(1);
        let area = gdk::Rectangle::new(
            primary.x.into(),
            primary.y.into(),
            primary.width.into(),
            primary.height.into(),
        );
        let workspace = cardinals(connection, screen.root, "_NET_CURRENT_DESKTOP")?
            .first()
            .copied()
            .unwrap_or(0);
        let areas = cardinals(
            connection,
            screen.root,
            &format!("_GTK_WORKAREAS_D{workspace}"),
        )?;
        let usable = areas
            .as_chunks::<4>()
            .0
            .iter()
            .find_map(|&[x, y, width, height]| {
                area.intersect(&gdk::Rectangle::new(
                    x as i32,
                    y as i32,
                    width as i32,
                    height as i32,
                ))
            })
            .unwrap_or(area);
        Ok(Self {
            x: (usable.x() + (usable.width() - i32::from(WIDTH) * scale) / 2).try_into()?,
            y: (usable.y() + usable.height() - (i32::from(HEIGHT) + 14) * scale).try_into()?,
            scale: scale.try_into()?,
        })
    }
}

fn cardinals(connection: &RustConnection, window: Window, name: &str) -> Result<Vec<u32>> {
    let atom = connection.intern_atom(true, name.as_bytes())?.reply()?.atom;
    if atom == x11rb::NONE {
        return Ok(Vec::new());
    }
    let reply = connection
        .get_property(false, window, atom, AtomEnum::CARDINAL, 0, u32::MAX)?
        .reply()?;
    Ok(reply.value32().into_iter().flatten().collect())
}
