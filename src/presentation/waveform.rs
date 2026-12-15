use super::{locale::Locale, text};
use gtk::{
    cairo::{self, Context, LineCap},
    gdk::RGBA,
    glib,
    prelude::*,
};
use voxa::application::Event;

const BAR_COUNT: usize = 19;
const HEIGHTS: [i32; BAR_COUNT] = [
    6, 12, 8, 18, 30, 18, 12, 28, 54, 40, 24, 34, 64, 46, 22, 14, 26, 16, 8,
];
const WIDTH: i32 = 132;

pub fn waveform(
    locale: &Locale,
    finish: &gtk::Button,
    events: Option<async_channel::Sender<Event>>,
) -> gtk::Box {
    let wave = gtk::Box::new(gtk::Orientation::Horizontal, 22);
    wave.set_halign(gtk::Align::Center);
    wave.set_margin_top(12);
    wave.set_margin_bottom(16);

    wave.append(&bars(&HEIGHTS));
    if let Some(events) = events {
        wave.append(&record_button(locale, finish, events));
    } else {
        let microphone = gtk::Image::from_icon_name("audio-input-microphone-symbolic");
        microphone.set_pixel_size(36);
        microphone.add_css_class("microphone");
        wave.append(&microphone);
    }
    wave.append(&bars(&[
        8, 18, 26, 14, 24, 44, 58, 30, 20, 42, 64, 34, 16, 10, 22, 28, 14, 10, 6,
    ]));
    wave
}

fn record_button(
    locale: &Locale,
    finish: &gtk::Button,
    events: async_channel::Sender<Event>,
) -> gtk::Button {
    let button = gtk::Button::new();
    button.add_css_class("microphone");
    button.set_cursor_from_name(Some("pointer"));
    let control = locale.dynamic(button.clone(), "tooltip-text");
    let update = move |finish: &gtk::Button| {
        let (icon, label) = if finish.get_visible() {
            ("media-playback-stop-symbolic", text::STOP)
        } else {
            ("audio-input-microphone-symbolic", text::START)
        };
        control.widget.set_icon_name(icon);
        control.set(label);
    };
    update(finish);
    finish.connect_visible_notify(update);
    button.connect_clicked(glib::clone!(
        #[weak]
        finish,
        move |_| {
            let _ = events.try_send(if finish.get_visible() {
                Event::FinishManually
            } else {
                Event::StartManually
            });
        }
    ));
    button
}

fn bars(heights: &'static [i32; BAR_COUNT]) -> gtk::DrawingArea {
    let bars = gtk::DrawingArea::builder().content_width(WIDTH).build();
    bars.set_draw_func(move |area, context, width, height| {
        let color = area.style_context().color();
        context.translate(0., f64::from(height) / 2.);
        let _ = draw_bars(context, color, width, heights, &[1.; BAR_COUNT]);
    });
    bars
}

fn draw_bars(
    context: &Context,
    color: RGBA,
    width: i32,
    heights: &[i32; BAR_COUNT],
    levels: &[f64; BAR_COUNT],
) -> Result<(), cairo::Error> {
    context.set_line_cap(LineCap::Round);
    context.set_line_width(4.);
    for (index, length) in heights.iter().enumerate() {
        let x = 3. + index as f64 * f64::from(width - 6) / (heights.len() - 1) as f64;
        let radius = f64::from(length - 4) * levels[index] / 2.;
        context.set_source_rgba(
            color.red().into(),
            color.green().into(),
            color.blue().into(),
            0.22 + f64::from(*length) / 90.,
        );
        context.move_to(x, -radius);
        context.line_to(x, radius);
        context.stroke()?;
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct Meter {
    levels: [f64; BAR_COUNT],
}

impl Meter {
    pub fn push(&mut self, peak: f32) {
        self.levels.rotate_left(1);
        let level = f64::from((peak - 0.006).max(0.)).sqrt();
        let last = self.levels.len() - 1;
        self.levels[last] = level.max(self.levels[last - 1] * 0.72);
    }

    pub fn draw(&self, context: &Context, color: RGBA) -> Result<(), cairo::Error> {
        context.translate(-f64::from(WIDTH) / 2., 0.);
        draw_bars(context, color, WIDTH, &HEIGHTS, &self.levels)
    }
}
