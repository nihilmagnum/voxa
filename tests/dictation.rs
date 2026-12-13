use voxa::{Action, Dictation, Dictionary, Failure, ResultText, Shortcut, process_recording};

fn hold(text: &str, words: &str, edit: impl FnOnce(&str) -> Option<String>) -> Dictation {
    let mut voxa = Dictation::default();
    assert!(matches!(
        voxa.press(Shortcut::Hold),
        Action::Start(Shortcut::Hold)
    ));
    assert!(matches!(voxa.release(Shortcut::Hold), Action::Finish));
    let output = process_recording(
        &Dictionary::from_lines(words),
        |_| Ok(text.to_owned()),
        edit,
    )
    .unwrap();
    voxa.display(output).unwrap();
    voxa
}

#[test]
fn hold_to_dictate_then_copy_until_the_next_recording() {
    let mut voxa = hold("Привет, мир!", "", |_| None);
    let mut clipboard = String::new();
    voxa.copy(|text| clipboard = text.to_string());
    assert_eq!(clipboard, "Привет, мир!");
    voxa.press(Shortcut::Hold);
    assert!(voxa.result().is_none());
    voxa.copy(|_| panic!("Old result copied"));
    assert_eq!(clipboard, "Привет, мир!");
}

#[test]
fn toggle_keeps_recording_after_key_up_and_finishes_once() {
    let mut voxa = Dictation::default();
    assert!(matches!(
        voxa.press(Shortcut::Toggle),
        Action::Start(Shortcut::Toggle)
    ));
    assert!(matches!(voxa.release(Shortcut::Toggle), Action::Ignore));
    assert!(matches!(voxa.release(Shortcut::Hold), Action::Ignore));
    assert!(matches!(voxa.press(Shortcut::Toggle), Action::Finish));
    assert!(matches!(voxa.release(Shortcut::Toggle), Action::Ignore));
    let result = voxa
        .display(ResultText::Edited("Long message".into()))
        .unwrap();
    assert_eq!(result.text(), "Long message");
    voxa.press(Shortcut::Hold);
    assert!(voxa.result().is_none());
    assert!(
        voxa.display(ResultText::Original("Late result".into()))
            .is_none()
    );
    assert!(matches!(voxa.release(Shortcut::Hold), Action::Finish));
}

#[test]
fn failed_edit_keeps_the_unmodified_transcript_for_manual_copy() {
    let raw = "На вторник, ой, на среду.";
    let voxa = hold(raw, "", |_| None);
    assert!(!voxa.result().unwrap().may_insert());
    let mut clipboard = String::new();
    voxa.copy(|text| clipboard = text.into());
    assert_eq!(clipboard, raw);
}

#[test]
fn a_new_word_or_a_lost_negation_requires_manual_review() {
    for changed in ["Я просил об этом.", "Я не просил об этом в RabbitMQ."]
    {
        let original = "Я не просил об этом.";
        let voxa = hold(original, "RabbitMQ", |_| Some(changed.into()));
        let result = voxa.result().unwrap();
        assert!(!result.may_insert());
        assert_eq!(result.text(), original);
    }
}

#[test]
fn preferred_spelling_survives_editing_without_touching_other_words() {
    let voxa = hold(
        "Проверь c++ и delivery tag в rabbitmq",
        "RabbitMQ\nTagger\nC++",
        |_| Some("Проверь c++ и delivery tag в rabbitmq.".into()),
    );
    assert_eq!(
        voxa.result().unwrap().text(),
        "Проверь C++ и delivery tag в RabbitMQ."
    );
}

#[test]
fn the_addressee_and_latest_correction_must_survive_an_edit() {
    let raw = "Напиши Диме, что в пятницу, ой, в четверг будет релиз.";
    let expected = "Напиши Диме, что в четверг будет релиз.";
    for candidate in [
        "В пятницу будет релиз.",
        "Напиши Диме, что в пятницу будет релиз.",
        expected,
    ] {
        let voxa = hold(raw, "", |_| Some(candidate.into()));
        let result = voxa.result().unwrap();
        assert_eq!(result.may_insert(), candidate == expected);
        assert_eq!(
            result.text(),
            if candidate == expected { expected } else { raw }
        );
    }
}

#[test]
#[ignore = "requires local Ollama with qwen3.5:9b"]
fn spoken_request_is_text_and_the_latest_correction_wins() {
    let voxa = hold(
        "Напиши Диме, что в пятницу, ой, в четверг будет релиз.",
        "",
        voxa::revise,
    );
    assert_eq!(
        voxa.result().unwrap().text(),
        "Напиши Диме, что в четверг будет релиз."
    );
}

#[test]
#[ignore = "requires local Whisper weights and a 16 kHz mono float32 input"]
fn local_voice_to_text() {
    voxa::initialize_process();
    let audio = std::fs::read(std::env::var("VOXA_AUDIO").unwrap()).unwrap();
    let mut recognizer = voxa::Whisper::load(
        std::env::var("VOXA_MODEL").unwrap(),
        env!("CARGO_BIN_EXE_voxa"),
    )
    .unwrap();
    let mut voxa = Dictation::default();
    voxa.press(Shortcut::Hold);
    assert!(matches!(voxa.release(Shortcut::Hold), Action::Finish));
    let output = process_recording(
        &Dictionary::default(),
        |dictionary| {
            recognizer
                .recognize(audio, dictionary)
                .map_err(|_| Failure::Recognition)
        },
        voxa::revise,
    )
    .unwrap();
    let result = voxa.display(output).unwrap();
    assert!(result.text().to_lowercase().contains("привет"));
}
