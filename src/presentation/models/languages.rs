use super::{Locale, text};
use gtk::prelude::*;
use voxa::application::{ErrorRate, LanguageCode, SpeechInfo, SpeechLanguage};
use voxa::infrastructure::Language;

pub(super) fn find<'a>(
    info: &'a SpeechInfo,
    query: &str,
    exact: Option<&LanguageCode>,
) -> Option<&'a str> {
    info.languages
        .iter()
        .map(|lang| lang.code.as_str())
        .find(|code| {
            if let Some(exact) = exact {
                return *code == exact.as_str();
            }
            let name = text::language_name(code);
            [Language::Russian, Language::English]
                .into_iter()
                .any(|locale| name.get(locale).to_lowercase().contains(query))
        })
}

pub(super) fn button(
    locale: &Locale,
    info: &SpeechInfo,
    whisper: bool,
    first: &str,
) -> gtk::MenuButton {
    let mut info = info.clone();
    info.languages
        .sort_by_key(|lang| lang.code.as_str() != first);
    let mut summary = info
        .languages
        .iter()
        .take(3)
        .map(|language| language.code.as_str().to_ascii_uppercase())
        .collect::<Vec<_>>()
        .join(" · ");
    if info.languages.len() > 3 {
        summary.push_str(&format!("  +{}", info.languages.len() - 3));
    }
    let button = gtk::MenuButton::builder()
        .label(summary)
        .halign(gtk::Align::Start)
        .build();
    button.add_css_class("languages");
    locale.bind(&button, "tooltip-text", text::SPEECH_LANGUAGES);
    let locale = locale.clone();
    let first = first.to_owned();
    button.set_create_popup_func(move |button| {
        button.set_popover(Some(&details(&locale, &info, whisper, &first)));
    });
    button
}

fn details(locale: &Locale, info: &SpeechInfo, whisper: bool, first: &str) -> gtk::Popover {
    let panel = gtk::Box::new(gtk::Orientation::Vertical, 8);
    panel.add_css_class("language-scores");
    let heading = locale.label(text::SPEECH_LANGUAGES);
    heading.set_xalign(0.);
    panel.append(&heading);
    let available = info.languages.iter().any(|lang| lang.error_rate.is_some());
    let explanation = locale.label(if available {
        text::speech_scores(whisper)
    } else {
        text::NO_SCORES
    });
    explanation.set_xalign(0.);
    explanation.set_wrap(true);
    explanation.set_max_width_chars(40);
    explanation.add_css_class("caption");
    panel.append(&explanation);
    panel.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    let list = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let mut languages: Vec<_> = info.languages.iter().collect();
    let current = locale.current();
    languages.sort_by_cached_key(|lang| {
        let code = lang.code.as_str();
        (
            code != first,
            code != current.code(),
            text::language_name(code).get(current).to_lowercase(),
        )
    });
    for lang in languages {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let label = locale.label(text::language_name(lang.code.as_str()));
        label.set_hexpand(true);
        label.set_xalign(0.);
        let code = gtk::Label::new(Some(&lang.code.as_str().to_ascii_uppercase()));
        code.set_width_chars(4);
        code.set_xalign(0.);
        code.add_css_class("caption");
        line.append(&label);
        line.append(&code);
        let score = gtk::Label::new(Some(&score_text(lang, current)));
        score.set_width_chars(13);
        score.set_xalign(1.);
        line.append(&score);
        list.append(&line);
    }
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(219)
        .child(&list)
        .build();
    panel.append(&scroll);
    panel.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    let add_source = |title: text::Text, repository: &str| {
        let label = locale.label(title.map(|name| format!("{name} · {repository}")));
        label.set_xalign(0.);
        label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        label.add_css_class("caption");
        label.set_tooltip_text(Some(repository));
        panel.append(&label);
    };
    add_source(text::WEIGHTS_SOURCE, &info.repository);
    if available && let Some(source) = &info.benchmark_repository {
        add_source(text::BENCHMARK_SOURCE, source);
    }
    gtk::Popover::builder().child(&panel).build()
}

fn score_text(language: &SpeechLanguage, locale: Language) -> String {
    let score = match language.error_rate {
        Some(ErrorRate::Words(rate)) => format!("WER {rate:.2}%"),
        Some(ErrorRate::Characters(rate)) => format!("CER {rate:.2}%"),
        None => return "—".into(),
    };
    match locale {
        Language::Russian => score.replace('.', ","),
        Language::English => score,
    }
}
