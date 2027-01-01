use voxa::{
    application::{
        DEFAULT_EDITOR, Failure, ModelStore, Postprocessing, SpeechModel, SpeechWeights,
        Transcription, parse_dictionary, process_recording,
    },
    domain::{
        Action, Capture, Dictation, Dictionary, EditFailure, EditSettings, ResultText, Shortcut,
    },
    infrastructure::{self, Audio, LocalModels, Recognizer, revise},
};

fn start() -> Result<Capture<(), u32>, Failure> {
    Ok(Capture {
        recording: (),
        target: Some(42),
    })
}

fn edit(text: &str, words: &str, revise: impl FnOnce(&str) -> Option<String>) -> ResultText {
    process_recording(
        &parse_dictionary(words),
        |_| Ok(text.into()),
        &Postprocessing::Enabled {
            editor: DEFAULT_EDITOR.into(),
            editing: EditSettings::default(),
        },
        |_, _, raw| revise(raw).ok_or(EditFailure::Local),
    )
    .unwrap()
}

#[test]
fn the_previous_result_survives_a_failed_start() {
    let mut session = Dictation::default();
    assert!(matches!(
        session.press(Shortcut::Hold, start),
        Ok(Action::Connecting)
    ));
    session.confirm_input();
    assert!(matches!(session.release(Shortcut::Hold), Action::Finish));
    session.begin_processing().unwrap();
    let output = edit("Привет", "", |_| Some("Привет!".into()));
    assert_eq!(session.complete(output).unwrap().target, Some(42));
    assert!(
        session
            .press(Shortcut::Hold, || Err(Failure::Microphone))
            .is_err()
    );
    assert_eq!(session.result().unwrap().text(), "Привет!");
    session.press(Shortcut::Hold, start).unwrap();
    assert_eq!(session.result().unwrap().text(), "Привет!");
    session.failed();
    assert_eq!(session.result().unwrap().text(), "Привет!");
    session.press(Shortcut::Hold, start).unwrap();
    session.confirm_input();
    assert!(session.result().is_none());
}

#[test]
fn toggle_keeps_recording_after_key_up_and_finishes_once() {
    let mut session = Dictation::default();
    assert!(matches!(
        session.press(Shortcut::Toggle, start),
        Ok(Action::Connecting)
    ));
    session.confirm_input();
    assert!(matches!(session.release(Shortcut::Toggle), Action::Ignore));
    assert!(matches!(session.release(Shortcut::Hold), Action::Ignore));
    assert!(matches!(
        session.press(Shortcut::Toggle, start),
        Ok(Action::Finish)
    ));
    assert!(matches!(session.release(Shortcut::Toggle), Action::Ignore));
    assert!(matches!(
        session.press(Shortcut::Hold, start),
        Ok(Action::Ignore)
    ));
    assert!(session.begin_processing().is_some());
    assert!(session.begin_processing().is_none());
}

#[test]
fn manual_dictation_ignores_shortcuts_and_keeps_the_result_for_copying() {
    let mut session = Dictation::default();
    assert!(matches!(
        session.start_manually(|| Ok::<_, Failure>(())),
        Ok(Action::Connecting)
    ));
    assert!(!session.shortcuts_lost());
    assert!(matches!(
        session.confirm_input(),
        Action::Recording { interrupted: false }
    ));
    assert!(matches!(
        session.press(Shortcut::Toggle, start),
        Ok(Action::Ignore)
    ));
    assert!(matches!(session.finish_manually(), Action::Finish));
    session.begin_processing().unwrap();
    let output = edit("Диктовка", "", |raw| Some(raw.into()));
    assert_eq!(session.complete(output).unwrap().target, None);
    assert_eq!(session.result().unwrap().text(), "Диктовка");
}

#[test]
fn cancelling_drops_the_recording_and_confirming_preserves_the_original_target() {
    let mut session = Dictation::default();
    session.press(Shortcut::Hold, start).unwrap();
    session.confirm_input();
    assert!(matches!(session.cancel(), Action::Cancelled));
    assert!(matches!(session.release(Shortcut::Hold), Action::Ignore));
    assert!(matches!(session.confirm_recording(), Action::Ignore));
    assert!(session.result().is_none());
    session.press(Shortcut::Toggle, start).unwrap();
    session.confirm_input();
    session.confirm_recording();
    assert!(matches!(session.cancel(), Action::Cancelled));
    assert!(session.begin_processing().is_none());
    session.press(Shortcut::Toggle, start).unwrap();
    session.confirm_input();
    assert!(matches!(session.confirm_recording(), Action::Finish));
    session.begin_processing().unwrap();
    assert!(matches!(session.cancel(), Action::Ignore));
    let output = edit("Диктовка", "", |raw| Some(raw.into()));
    assert_eq!(session.complete(output).unwrap().target, Some(42));
}

#[test]
fn the_stop_button_works_during_connection_and_after_the_first_sample() {
    let mut session = Dictation::default();
    session.press(Shortcut::Toggle, start).unwrap();
    assert!(matches!(session.finish_manually(), Action::Cancelled));
    session.press(Shortcut::Hold, start).unwrap();
    session.confirm_input();
    assert!(matches!(session.finish_manually(), Action::Finish));
    assert!(matches!(session.release(Shortcut::Hold), Action::Ignore));
    session.begin_processing().unwrap();
    let output = edit("Диктовка", "", |raw| Some(raw.into()));
    assert_eq!(session.complete(output).unwrap().target, None);
}

#[test]
fn losing_the_shortcut_requires_a_manual_stop_and_copy() {
    let mut session = Dictation::default();
    session.press(Shortcut::Hold, start).unwrap();
    session.confirm_input();
    assert!(session.shortcuts_lost());
    assert!(matches!(session.release(Shortcut::Hold), Action::Ignore));
    assert!(matches!(session.finish_manually(), Action::Finish));
    assert!(matches!(session.finish_manually(), Action::Ignore));
    session.begin_processing().unwrap();
    let output = edit("Сохрани этот текст", "", |raw| {
        Some(raw.into())
    });
    assert!(output.may_insert());
    assert_eq!(session.complete(output).unwrap().target, None);
    assert_eq!(session.result().unwrap().text(), "Сохрани этот текст");
}

#[test]
fn disabling_revision_keeps_dictionary_spelling_and_the_original_target() {
    let mut session = Dictation::default();
    session.press(Shortcut::Hold, start).unwrap();
    session.confirm_input();
    session.release(Shortcut::Hold);
    session.begin_processing().unwrap();
    let result = process_recording(
        &parse_dictionary("RabbitMQ = рэббит эм кью"),
        |_| Ok("Ну, проверь рэббит эм кью".into()),
        &Postprocessing::Disabled,
        |_, _, _| panic!("Unexpected revision request"),
    )
    .unwrap();
    assert_eq!(result.text(), "Ну, проверь RabbitMQ");
    assert_eq!(session.complete(result).unwrap().target, Some(42));
}

#[test]
fn failed_edit_keeps_the_original_field_and_dictionary_spelling() {
    let mut session = Dictation::default();
    session.press(Shortcut::Hold, start).unwrap();
    session.confirm_input();
    session.release(Shortcut::Hold);
    session.begin_processing().unwrap();
    let result = edit("Открой кодекс", "Codex = кодекс", |_| {
        None
    });
    let delivery = session.complete(result).unwrap();
    assert_eq!(delivery.target, Some(42));
    assert_eq!(delivery.result.text(), "Открой Codex");
}

#[test]
fn rejected_word_replacement_delivers_the_transcript_to_the_original_field() {
    let mut session = Dictation::default();
    session.press(Shortcut::Toggle, start).unwrap();
    session.confirm_input();
    session.release(Shortcut::Toggle);
    session.press(Shortcut::Toggle, start).unwrap();
    session.begin_processing().unwrap();
    let raw = "Вставь текст в кодекс.";
    let result = edit(raw, "Codex = кодекс", |_| {
        Some("Вставь текст в код.".into())
    });
    let delivery = session.complete(result).unwrap();
    assert_eq!(delivery.result.text(), "Вставь текст в Codex.");
    assert_eq!(delivery.target, Some(42));
}

#[test]
fn preferred_spelling_survives_editing_without_touching_other_words() {
    let result = edit(
        "Проверь c++ и delivery tag в рэббит эм кью",
        "RabbitMQ = Rabbit MQ | рэббит эм кью\nTagger\nC++",
        |_| Some("Проверь c++ и delivery tag в Rabbit MQ.".into()),
    );
    assert_eq!(result.text(), "Проверь C++ и delivery tag в RabbitMQ.");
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
        let result = edit(raw, "", |_| Some(candidate.into()));
        assert!(result.may_insert());
        assert_eq!(result.edit_failure().is_none(), candidate == expected);
        assert_eq!(
            result.text(),
            if candidate == expected { expected } else { raw }
        );
    }
}

#[test]
#[ignore = "requires local Ollama with qwen3.5:9b"]
fn spoken_request_is_text_and_the_latest_correction_wins() {
    let result = edit(
        "Напиши Диме, что в пятницу, ой, в четверг будет релиз.",
        "",
        |raw| revise(&DEFAULT_EDITOR.into(), &EditSettings::default(), raw).ok(),
    );
    assert_eq!(result.text(), "Напиши Диме, что в четверг будет релиз.");
}

#[test]
#[ignore = "requires local Whisper weights and a 16 kHz mono float32 input"]
fn local_voice_to_text() {
    infrastructure::initialize_process();
    infrastructure::disable_crash_dumps();
    let audio = std::fs::read(std::env::var("VOXA_AUDIO").unwrap()).unwrap();
    let mut recognizer = Recognizer::load(
        SpeechWeights::Whisper(std::env::var("VOXA_MODEL").unwrap()),
        env!("CARGO_BIN_EXE_voxa"),
    )
    .unwrap();
    let result = process_recording(
        &Dictionary::default(),
        |dictionary| recognizer.recognize(Audio::from_pcm(audio), dictionary, Default::default()),
        &Postprocessing::Enabled {
            editor: DEFAULT_EDITOR.into(),
            editing: EditSettings::default(),
        },
        revise,
    )
    .unwrap();
    assert!(result.text().to_lowercase().contains("привет"));
}

#[test]
#[ignore = "requires installed GigaAM v4 weights and a 16 kHz mono float32 greeting"]
fn gigaam_keeps_recognizing_after_a_short_click() {
    let model = SpeechModel::try_from("gigaam-v4-e2e-rnnt".to_owned()).unwrap();
    let weights = LocalModels.speech_weights(&model).unwrap();
    let mut model = Recognizer::load(weights, env!("CARGO_BIN_EXE_voxa")).unwrap();
    let mut recognize = |pcm| {
        model
            .recognize(
                Audio::from_pcm(pcm),
                &Dictionary::default(),
                Default::default(),
            )
            .unwrap()
            .text
    };
    let mut click = vec![0.0_f32; Audio::RATE];
    click[100..419].fill(0.001);
    assert!(recognize(click.into_iter().flat_map(f32::to_le_bytes).collect()).is_empty());
    let greeting = std::fs::read(std::env::var("VOXA_AUDIO").unwrap()).unwrap();
    assert!(recognize(greeting).to_lowercase().contains("привет"));
}

#[test]
fn a_recovered_ending_always_needs_review() {
    for edit in [
        Ok("Проверь очередь RabbitMQ.".into()),
        Err(EditFailure::Cloud),
    ] {
        let failure = edit.as_ref().err().copied();
        let result = process_recording(
            &Dictionary::default(),
            |_| {
                Ok(Transcription {
                    text: "Проверь очередь RabbitMQ".into(),
                    ending_checked_separately: true,
                })
            },
            &Postprocessing::Enabled {
                editor: DEFAULT_EDITOR.into(),
                editing: EditSettings::default(),
            },
            |_, _, _| edit,
        )
        .unwrap();
        assert_eq!(result.edit_failure(), failure);
        assert!(result.needs_ending_review());
        assert!(!result.may_insert());
    }
}
