mod feedback;
mod popup;
mod progress;

use super::{locale::Locale, waveform::Meter};
use feedback::{Feedback, Kind};
use gtk::{
    cairo::{self, Context, LineCap, LineJoin},
    gdk::RGBA,
    glib,
    pango::Layout,
    prelude::*,
};
use popup::Popup;
use progress::Progress;
use std::{
    cell::RefCell,
    f64::consts::PI,
    rc::Rc,
    time::{Duration, Instant},
};
use voxa::{
    application::{Event, InsertionOutcome, ProcessingStage},
    domain::ResultText,
    infrastructure::{Language, MicrophoneLevel},
};

const WIDTH: u16 = 162;
const HEIGHT: u16 = 56;
const CENTER: f64 = 27.;
const RADIUS: f64 = 15.;
const CANCEL_X: f64 = 31.;
const CONFIRM_X: f64 = WIDTH as f64 - CANCEL_X;
const ICON_X: f64 = 33.;
const LABEL_LEFT: f64 = 56.;
const LABEL_RIGHT: f64 = 24.;
const SINGLE_LINE: f64 = 18.;
const TITLE_HEIGHT: f64 = 17.;
const DETAIL_HEIGHT: f64 = 15.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Button {
    Cancel,
    Confirm,
    Copy,
}

impl Button {
    fn event(self) -> Event {
        match self {
            Self::Cancel => Event::CancelRecording,
            Self::Confirm => Event::ConfirmRecording,
            Self::Copy => Event::Copy,
        }
    }

    fn draw(
        self,
        ctx: &Context,
        x: f64,
        tint: RGBA,
        hover: Option<Button>,
        pressed: Option<Button>,
    ) -> Result<(), cairo::Error> {
        let hovered = hover == Some(self);
        let down = hovered && pressed == Some(self);
        let alpha = if down {
            0.32
        } else if hovered {
            0.22
        } else {
            0.13
        };
        ctx.set_source_color(&with_alpha(tint, alpha));
        ctx.arc(x, CENTER, if down { 13.5 } else { RADIUS }, 0., 2. * PI);
        ctx.fill_preserve()?;
        ctx.set_source_color(&with_alpha(tint, if hovered { 0.6 } else { 0.25 }));
        ctx.set_line_width(1.);
        ctx.stroke()?;
        ctx.set_source_color(&tint);
        ctx.set_line_width(1.7);
        match self {
            Button::Cancel => {
                ctx.move_to(x - 6., CENTER - 6.);
                ctx.line_to(x + 6., CENTER + 6.);
                ctx.move_to(x + 6., CENTER - 6.);
                ctx.line_to(x - 6., CENTER + 6.);
            }
            Button::Confirm => check_mark(ctx, x),
            Button::Copy => {
                ctx.rectangle(x - 3., CENTER - 3., 9., 10.);
                ctx.move_to(x - 6., CENTER + 3.);
                ctx.line_to(x - 6., CENTER - 6.);
                ctx.line_to(x + 2., CENTER - 6.);
            }
        }
        ctx.stroke()
    }
}

enum Phase {
    Recording,
    Processing(Progress),
    Result {
        progress: Progress,
        feedback: FeedbackLayout,
        until: Option<Instant>,
    },
}

impl Phase {
    fn width(&self) -> u16 {
        match self {
            Self::Result { feedback, .. } => feedback.width(),
            _ => WIDTH,
        }
    }

    fn radius(&self) -> f64 {
        match self {
            Self::Result { feedback, .. } if feedback.detail.is_some() => 24.5,
            _ => 20.5,
        }
    }

    fn half_width(&self) -> f64 {
        match self {
            Self::Processing(_) => 65.,
            _ => f64::from(self.width()) / 2. - 8.5,
        }
    }

    fn visible_feedback(&self) -> Option<Kind> {
        let Self::Result {
            feedback, until, ..
        } = self
        else {
            return None;
        };
        until
            .is_none_or(|end| Instant::now() < end)
            .then_some(feedback.message.kind)
    }

    fn controls(&self) -> Controls {
        match self {
            Self::Recording => Controls::Recording,
            Self::Result { feedback, .. } if feedback.message.kind == Kind::Copy => Controls::Copy,
            _ => Controls::None,
        }
    }

    fn button_at(&self, x: f64, y: f64) -> Option<Button> {
        let dy = y - CENTER;
        match self.controls() {
            Controls::Recording if (x - CANCEL_X).hypot(dy) <= RADIUS + 3. => Some(Button::Cancel),
            Controls::Recording if (x - CONFIRM_X).hypot(dy) <= RADIUS + 3. => {
                Some(Button::Confirm)
            }
            Controls::Copy => {
                let center = f64::from(self.width()) / 2.;
                let dx = ((x - center).abs() - (self.half_width() - self.radius())).max(0.);
                (dx.hypot(dy) <= self.radius()).then_some(Button::Copy)
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Controls {
    None,
    Recording,
    Copy,
}

struct FeedbackLayout {
    message: Feedback,
    title: Layout,
    detail: Option<Layout>,
}

impl FeedbackLayout {
    fn new(message: Feedback, status: &gtk::Label, language: Language) -> Self {
        let layout = Self {
            title: status.create_pango_layout(None),
            detail: message
                .detail
                .as_ref()
                .map(|_| status.create_pango_layout(None)),
            message,
        };
        layout.translate(language);
        layout
    }

    fn translate(&self, language: Language) {
        self.title.set_text(self.message.title.get(language));
        if let (Some(layout), Some(text)) = (&self.detail, &self.message.detail) {
            layout.set_text(text.get(language));
        }
    }

    fn width(&self) -> u16 {
        let scaled_width = |layout: &Layout, height: f64| {
            let (w, h) = layout.pixel_size();
            f64::from(w) * height / f64::from(h)
        };
        let width = match &self.detail {
            Some(detail) => {
                scaled_width(&self.title, TITLE_HEIGHT).max(scaled_width(detail, DETAIL_HEIGHT))
            }
            None => scaled_width(&self.title, SINGLE_LINE),
        };
        (LABEL_LEFT + width.ceil() + LABEL_RIGHT).max(144.) as u16
    }
}

fn check_mark(ctx: &Context, x: f64) {
    ctx.move_to(x - 7., CENTER);
    ctx.line_to(x - 2., CENTER + 5.);
    ctx.line_to(x + 7.5, CENTER - 5.5);
}

pub struct Capsule {
    events: async_channel::Sender<Event>,
    level: MicrophoneLevel,
    animation: RefCell<Option<glib::JoinHandle<()>>>,
    phase: Rc<RefCell<Phase>>,
    status: gtk::Label,
    locale: Locale,
}

impl Capsule {
    pub fn new(
        events: async_channel::Sender<Event>,
        level: MicrophoneLevel,
        status: &gtk::Label,
        locale: &Locale,
    ) -> Self {
        let phase = Rc::new(RefCell::new(Phase::Recording));
        let current = phase.clone();
        locale.subscribe(move |language| {
            if let Phase::Result { feedback, .. } = &*current.borrow() {
                feedback.translate(language);
            }
        });
        Self {
            events,
            level,
            animation: RefCell::default(),
            phase,
            status: status.clone(),
            locale: locale.clone(),
        }
    }

    pub fn show(&self) {
        self.phase.replace(Phase::Recording);
        self.animate();
    }

    pub fn processing(&self, stage: &ProcessingStage) {
        let previous = match *self.phase.borrow() {
            Phase::Processing(progress) => Some(progress),
            _ => None,
        };
        self.phase.replace(Phase::Processing(Progress::advance(
            previous,
            stage,
            Instant::now(),
        )));
    }

    pub fn complete(&self, result: &ResultText, outcome: InsertionOutcome) {
        self.show_feedback(Feedback::new(result, outcome));
    }

    pub fn copy_started(&self) {
        if self.phase.borrow().visible_feedback() == Some(Kind::Copy) {
            self.show_feedback(Feedback::copying());
        }
    }

    pub fn copy_finished(&self, success: bool) {
        if self.phase.borrow().visible_feedback() == Some(Kind::Copying) {
            self.show_feedback(Feedback::copy_finished(success));
        }
    }

    pub fn hide(&self) {
        if let Some(handle) = self.animation.take() {
            handle.abort();
        }
    }

    fn show_feedback(&self, feedback: Feedback) {
        let now = Instant::now();
        let progress = match *self.phase.borrow() {
            Phase::Recording => return,
            Phase::Processing(progress) => progress.finish(now),
            Phase::Result {
                progress, until, ..
            } => {
                if until.is_some_and(|until| now >= until) {
                    self.hide();
                    self.animate();
                }
                progress
            }
        };
        self.phase.replace(Phase::Result {
            progress,
            until: feedback.duration().map(|duration| now + duration),
            feedback: FeedbackLayout::new(feedback, &self.status, self.locale.current()),
        });
    }

    fn animate(&self) {
        let mut popup = match Popup::open() {
            Ok(popup) => popup,
            Err(error) => {
                eprintln!("Recording panel unavailable: {error}");
                return;
            }
        };
        let level = self.level.clone();
        let events = self.events.clone();
        let phase = self.phase.clone();
        let status = self.status.clone();
        let mut meter = Meter::default();
        let handle = glib::spawn_future_local(async move {
            loop {
                match *phase.borrow() {
                    Phase::Recording => meter.push(level.take_peak()),
                    Phase::Result {
                        until: Some(until), ..
                    } if Instant::now() >= until => return,
                    _ => {}
                }
                match popup.frame(&Indicator {
                    meter: &meter,
                    phase: &phase.borrow(),
                    status: &status,
                }) {
                    Ok(Some(button)) => {
                        let _ = events.try_send(button.event());
                    }
                    Ok(None) => {}
                    Err(error) => {
                        eprintln!("Recording panel closed: {error}");
                        return;
                    }
                }
                glib::timeout_future(Duration::from_millis(32)).await;
            }
        });
        self.animation.replace(Some(handle));
    }
}

impl Drop for Capsule {
    fn drop(&mut self) {
        self.hide();
    }
}

struct Indicator<'a> {
    meter: &'a Meter,
    phase: &'a Phase,
    status: &'a gtk::Label,
}

impl Indicator<'_> {
    fn draw(
        &self,
        ctx: &Context,
        hover: Option<Button>,
        pressed: Option<Button>,
    ) -> Result<(), cairo::Error> {
        let style = self.status.style_context();
        let color = |name| style.lookup_color(name).unwrap_or_else(|| style.color());
        let ink = style.color();
        let jade = color("jade");
        let phase = self.phase;
        let center = f64::from(phase.width()) / 2.;
        let half_width = phase.half_width();
        let radius = phase.radius();
        ctx.arc(
            center - half_width + radius,
            CENTER,
            radius,
            PI / 2.,
            PI * 1.5,
        );
        ctx.arc(
            center + half_width - radius,
            CENTER,
            radius,
            -PI / 2.,
            PI / 2.,
        );
        ctx.close_path();
        ctx.set_source_color(&color("card"));
        ctx.fill_preserve()?;
        ctx.set_source_color(&with_alpha(ink, 0.19));
        ctx.set_line_width(1.);
        ctx.stroke_preserve()?;
        ctx.clip();

        ctx.set_line_cap(LineCap::Round);
        ctx.set_line_join(LineJoin::Round);
        match phase {
            Phase::Processing(progress) => {
                ctx.translate(center, 0.);
                Self::fill_progress(ctx, half_width, jade, *progress, 0.26)?;
                let label = self.status.layout().copy();
                label.set_width(-1);
                return self.draw_label(
                    ctx,
                    &label,
                    0.,
                    CENTER,
                    SINGLE_LINE,
                    half_width * 2. - 26.,
                );
            }
            Phase::Result {
                progress, feedback, ..
            } => {
                let kind = feedback.message.kind;
                let accent = if kind == Kind::Warning || feedback.detail.is_some() {
                    color("warning_ink")
                } else {
                    jade
                };
                let alpha = if hover == Some(Button::Copy) {
                    0.24
                } else {
                    0.12
                };
                ctx.save()?;
                ctx.translate(center, 0.);
                Self::fill_progress(ctx, half_width, accent, *progress, alpha)?;
                ctx.restore()?;
                if matches!(kind, Kind::Copy | Kind::Copying) {
                    Button::Copy.draw(ctx, ICON_X, jade, hover, pressed)?;
                } else {
                    Self::draw_icon(ctx, accent, kind)?;
                }
                return self.draw_feedback(ctx, feedback);
            }
            Phase::Recording => {}
        }

        ctx.save()?;
        ctx.translate(center, CENTER);
        ctx.scale(0.46, 0.46);
        self.meter.draw(ctx, color("coral"))?;
        ctx.restore()?;
        Button::Cancel.draw(ctx, CANCEL_X, ink, hover, pressed)?;
        Button::Confirm.draw(ctx, CONFIRM_X, jade, hover, pressed)
    }

    fn draw_icon(ctx: &Context, accent: RGBA, kind: Kind) -> Result<(), cairo::Error> {
        ctx.set_source_color(&with_alpha(accent, 0.18));
        ctx.arc(ICON_X, CENTER, 13., 0., 2. * PI);
        ctx.fill()?;
        ctx.set_source_color(&accent);
        ctx.set_line_width(2.);
        if kind == Kind::Warning {
            ctx.move_to(ICON_X, CENTER - 6.);
            ctx.line_to(ICON_X, CENTER + 1.);
            ctx.move_to(ICON_X, CENTER + 5.);
            ctx.line_to(ICON_X, CENTER + 5.);
        } else {
            check_mark(ctx, ICON_X);
        }
        ctx.stroke()
    }

    fn draw_feedback(&self, ctx: &Context, feedback: &FeedbackLayout) -> Result<(), cairo::Error> {
        let width = f64::from(feedback.width()) - LABEL_LEFT - LABEL_RIGHT;
        let x = LABEL_LEFT + width / 2.;
        if let Some(detail) = &feedback.detail {
            self.draw_label(ctx, &feedback.title, x, CENTER - 8., TITLE_HEIGHT, width)?;
            self.draw_label(ctx, detail, x, CENTER + 9., DETAIL_HEIGHT, width)
        } else {
            self.draw_label(ctx, &feedback.title, x, CENTER, SINGLE_LINE, width)
        }
    }

    fn fill_progress(
        ctx: &Context,
        half_width: f64,
        tint: RGBA,
        progress: Progress,
        alpha: f32,
    ) -> Result<(), cairo::Error> {
        let width = half_width * 2. * progress.fraction(Instant::now());
        ctx.set_source_color(&with_alpha(tint, alpha));
        ctx.rectangle(-half_width, 0., width, f64::from(HEIGHT));
        ctx.fill()
    }

    fn draw_label(
        &self,
        ctx: &Context,
        layout: &Layout,
        x: f64,
        y: f64,
        height: f64,
        width: f64,
    ) -> Result<(), cairo::Error> {
        ctx.save()?;
        ctx.translate(x, y);
        let (_, bounds) = layout.pixel_extents();
        let scale = (height / f64::from(bounds.height())).min(width / f64::from(bounds.width()));
        ctx.scale(scale, scale);
        gtk::render_layout(
            &self.status.style_context(),
            ctx,
            -f64::from(bounds.x()) - f64::from(bounds.width()) / 2.,
            -f64::from(bounds.y()) - f64::from(bounds.height()) / 2.,
            layout,
        );
        ctx.restore()
    }
}

fn with_alpha(mut color: RGBA, alpha: f32) -> RGBA {
    color.set_alpha(alpha);
    color
}
