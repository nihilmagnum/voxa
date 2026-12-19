use super::{
    DownloadTarget, Locale, Localized, ModelError, ModelService, mode_buttons, mode_row,
    model_error, row, text, track_download,
};
use gtk::{glib, prelude::*};
use std::rc::Rc;
use voxa::application::{RecognitionSettings, SearchMode};

pub(super) fn add(locale: &Locale, panel: &gtk::Box, service: &Rc<ModelService>) -> gtk::Box {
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

    let search = gtk::Box::new(gtk::Orientation::Vertical, 0);
    add_search(locale, &search, service, settings.search, &error);
    search.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    card.append(&search);
    add_vad(locale, &card, service, settings.vad, error);
    search
}

fn add_search(
    locale: &Locale,
    card: &gtk::Box,
    service: &Rc<ModelService>,
    selected: SearchMode,
    error: &Localized<gtk::Label>,
) {
    let service = service.clone();
    let error = error.clone();
    let buttons = mode_buttons(
        locale,
        [SearchMode::Greedy, SearchMode::Beam],
        selected,
        move |search| {
            save(
                &service,
                RecognitionSettings {
                    search,
                    ..service.recognition()
                },
                &error,
            )
        },
    );
    card.append(&mode_row(
        locale,
        text::SEARCH_MODE,
        text::SEARCH_HINT,
        &buttons,
    ));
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
