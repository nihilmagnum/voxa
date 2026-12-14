use gtk::{cairo::LineCap, glib, prelude::*};
use voxa::application::Event;

pub fn waveform(finish: &gtk::Button, events: Option<async_channel::Sender<Event>>) -> gtk::Box {
    let wave = gtk::Box::new(gtk::Orientation::Horizontal, 22);
    wave.set_halign(gtk::Align::Center);
    wave.set_margin_top(12);
    wave.set_margin_bottom(16);

    wave.append(&bars(&[
        6, 12, 8, 18, 30, 18, 12, 28, 54, 40, 24, 34, 64, 46, 22, 14, 26, 16, 8,
    ]));
    if let Some(events) = events {
        wave.append(&record_button(finish, events));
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

fn record_button(finish: &gtk::Button, events: async_channel::Sender<Event>) -> gtk::Button {
    let button = gtk::Button::new();
    button.add_css_class("microphone");
    button.set_cursor_from_name(Some("pointer"));
    let control = button.clone();
    let update = move |finish: &gtk::Button| {
        let (icon, label) = if finish.get_visible() {
            ("media-playback-stop-symbolic", "Завершить запись")
        } else {
            ("audio-input-microphone-symbolic", "Начать запись")
        };
        control.set_icon_name(icon);
        control.set_tooltip_text(Some(label));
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

fn bars(heights: &'static [i32]) -> gtk::DrawingArea {
    let bars = gtk::DrawingArea::builder().content_width(132).build();
    bars.set_draw_func(move |area, context, width, height| {
        let color = area.style_context().color();
        context.set_line_cap(LineCap::Round);
        context.set_line_width(4.);
        for (index, length) in heights.iter().enumerate() {
            let x = 3. + index as f64 * f64::from(width - 6) / (heights.len() - 1) as f64;
            let radius = f64::from(length - 4) / 2.;
            let center = f64::from(height) / 2.;
            context.set_source_rgba(
                color.red().into(),
                color.green().into(),
                color.blue().into(),
                0.22 + f64::from(*length) / 90.,
            );
            context.move_to(x, center - radius);
            context.line_to(x, center + radius);
            let _ = context.stroke();
        }
    });
    bars
}
