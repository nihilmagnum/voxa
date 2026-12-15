use super::{
    DownloadTarget, Locale, Localized, ModelError, ModelService, Text, model_error, text,
    track_download,
};
use gtk::{glib, prelude::*};
use std::rc::Rc;
use voxa::application::{RecognitionSettings, SearchMode};

pub(super) fn add(locale: &Locale, panel: &gtk::Box, service: &Rc<ModelService>) {
    let settings = service.recognition();
    let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
    card.add_css_class("surface");
    panel.append(&card);
    let error = gtk::Label::builder()
        .visible(false)
        .wrap(true)
        .xalign(0.)
        .build();
    error.add_css_class("warning");
    error.add_css_class("caption");
    panel.append(&error);
    let error = locale.dynamic(error, "label");

    add_search(locale, &card, service, settings.search, &error);
    card.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    add_vad(locale, &card, service, settings.vad, error);
}

fn add_search(
    locale: &Locale,
    card: &gtk::Box,
    service: &Rc<ModelService>,
    selected: SearchMode,
    error: &Localized<gtk::Label>,
) {
    let choices = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    choices.add_css_class("linked");
    choices.add_css_class("segments");
    let fast = gtk::ToggleButton::new();
    locale.bind(&fast, "label", text::GREEDY);
    let beam = gtk::ToggleButton::with_label("Beam Search");
    beam.set_group(Some(&fast));
    choices.append(&fast);
    choices.append(&beam);
    card.append(&row(
        locale,
        text::SEARCH_MODE,
        &locale.label(text::SEARCH_HINT),
        &choices,
    ));

    fast.set_active(selected == SearchMode::Greedy);
    beam.set_active(selected == SearchMode::Beam);
    for (button, other, search) in [
        (&fast, &beam, SearchMode::Greedy),
        (&beam, &fast, SearchMode::Beam),
    ] {
        let service = service.clone();
        let error = error.clone();
        let other = other.downgrade();
        button.connect_toggled(move |button| {
            if !button.is_active() {
                return;
            }
            let current = service.recognition();
            if current.search != search
                && !save(&service, RecognitionSettings { search, ..current }, &error)
                && let Some(previous) = other.upgrade()
            {
                previous.set_active(true);
            }
        });
    }
}

fn add_vad(
    locale: &Locale,
    card: &gtk::Box,
    service: &Rc<ModelService>,
    enabled: bool,
    error: Localized<gtk::Label>,
) {
    let download_size = service.vad_download_size();
    let vad = gtk::Switch::builder()
        .active(download_size.is_none() && enabled)
        .valign(gtk::Align::Center)
        .build();
    vad.add_css_class("revision");
    vad.connect_active_notify(glib::clone!(
        #[strong]
        service,
        #[strong]
        error,
        move |switch| {
            let current = service.recognition();
            let vad = switch.is_active();
            if current.vad != vad && !save(&service, RecognitionSettings { vad, ..current }, &error)
            {
                switch.set_active(current.vad);
            }
        }
    ));
    let Some(bytes) = download_size else {
        card.append(&row(locale, text::VAD, &locale.label(text::VAD_HINT), &vad));
        return;
    };
    let download = locale.button(text::VAD_DOWNLOAD);
    download.add_css_class("new-recording");
    let control = gtk::Stack::builder().hhomogeneous(false).build();
    control.add_child(&download);
    control.add_child(&vad);
    let hint = locale.dynamic(gtk::Label::new(None), "label");
    hint.set(text::vad_download_hint(bytes));
    card.append(&row(locale, text::VAD, &hint.widget, &control));
    download.connect_clicked(glib::clone!(
        #[strong]
        service,
        #[weak]
        control,
        #[weak]
        vad,
        move |button| {
            button.set_sensitive(false);
            error.widget.set_visible(false);
            let updates = service.download(DownloadTarget::Vad);
            let hint = hint.clone();
            let button = button.clone();
            let error = error.clone();
            glib::spawn_future_local(async move {
                match track_download(updates, "Silero", &hint)
                    .await
                    .unwrap_or(Err(ModelError::Download))
                {
                    Ok(()) => {
                        hint.set(text::VAD_HINT);
                        control.set_visible_child(&vad);
                        vad.set_active(true);
                    }
                    Err(reason) => {
                        error.set(model_error(reason));
                        error.widget.set_visible(true);
                        hint.set(text::vad_download_hint(bytes));
                        button.set_sensitive(true);
                    }
                }
            });
        }
    ));
}

fn row(
    locale: &Locale,
    title: Text,
    hint: &gtk::Label,
    control: &impl IsA<gtk::Widget>,
) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.add_css_class("recognition-row");
    let labels = gtk::Box::new(gtk::Orientation::Vertical, 3);
    labels.set_hexpand(true);
    let title = locale.label(title);
    title.set_xalign(0.);
    title.set_mnemonic_widget(Some(control));
    labels.append(&title);
    hint.set_xalign(0.);
    hint.set_wrap(true);
    hint.add_css_class("caption");
    labels.append(hint);
    row.append(&labels);
    control.set_valign(gtk::Align::Center);
    row.append(control);
    row
}

fn save(
    service: &ModelService,
    settings: RecognitionSettings,
    error: &Localized<gtk::Label>,
) -> bool {
    let result = service.set_recognition(settings);
    if result.is_err() {
        error.set(text::MODEL_SAVE_FAILED);
    }
    error.widget.set_visible(result.is_err());
    result.is_ok()
}
