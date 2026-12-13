use voxa::{DictationService, Shortcut};

#[test]
fn hold_to_dictate_then_copy_until_the_next_recording() {
    let mut voxa = DictationService::default();
    let mut clipboard = String::from("before");
    voxa.press(Shortcut::Hold);
    let recording = voxa.release(Shortcut::Hold).unwrap();
    voxa.display(recording.transcribed("Привет, мир!".into()));
    assert_eq!(voxa.text(), Some("Привет, мир!"));
    assert_eq!(clipboard, "before");
    voxa.copy(|text| clipboard = text.into());
    assert_eq!(clipboard, "Привет, мир!");
    voxa.press(Shortcut::Hold);
    assert_eq!(voxa.text(), None);
    voxa.copy(|text| clipboard = text.into());
    assert_eq!(clipboard, "Привет, мир!");
}

#[test]
#[ignore = "requires local Whisper weights and a 16 kHz mono float32 input"]
fn local_voice_to_text() {
    let audio = std::fs::read(std::env::var("VOXA_AUDIO").unwrap()).unwrap();
    let mut voxa = DictationService::default();
    voxa.press(Shortcut::Hold);
    let recording = voxa.release(Shortcut::Hold).unwrap();
    let mut recognizer = voxa::Whisper::load(std::env::var("VOXA_MODEL").unwrap()).unwrap();
    let text = recognizer.recognize(audio, &[]).unwrap();
    voxa.display(recording.transcribed(text));
    assert!(voxa.text().unwrap().to_lowercase().contains("привет"));
}

#[test]
fn toggle_keeps_recording_after_key_up_and_finishes_once() {
    let mut voxa = DictationService::default();
    voxa.press(Shortcut::Toggle);
    assert!(voxa.release(Shortcut::Toggle).is_none());
    assert!(voxa.release(Shortcut::Hold).is_none());
    let recording = voxa.press(Shortcut::Toggle).unwrap();
    assert!(voxa.release(Shortcut::Toggle).is_none());
    voxa.display(recording.transcribed("Long message".into()));
    assert_eq!(voxa.text(), Some("Long message"));
    voxa.press(Shortcut::Hold);
    assert_eq!(voxa.text(), None);
    let next = voxa.release(Shortcut::Hold).unwrap();
    voxa.display(next.transcribed("Second".into()));
    assert_eq!(voxa.text(), Some("Second"));
}

#[test]
fn failed_edit_keeps_the_unmodified_transcript_for_manual_copy() {
    let mut voxa = DictationService::default();
    voxa.press(Shortcut::Hold);
    let recording = voxa.release(Shortcut::Hold).unwrap();
    let raw = "На вторник, ой, на среду.";
    let result = recording.transcribed(raw.into()).edit(|_| None);
    assert!(!result.may_insert());
    voxa.display(result);
    let mut clipboard = String::new();
    voxa.copy(|text| clipboard = text.into());
    assert_eq!(clipboard, raw);
}

#[test]
#[ignore = "requires local Ollama with qwen3.5:9b"]
fn spoken_request_is_text_and_the_latest_correction_wins() {
    let mut voxa = DictationService::default();
    voxa.press(Shortcut::Hold);
    let recording = voxa.release(Shortcut::Hold).unwrap();
    let raw = "Напиши Диме, что в пятницу, ой, в четверг будет релиз.";
    let result = recording.transcribed(raw.into()).edit(voxa::revise);
    assert!(result.may_insert());
    voxa.display(result);
    assert_eq!(voxa.text(), Some("Напиши Диме, что в четверг будет релиз."));
}

#[test]
fn a_new_word_or_a_lost_negation_requires_manual_review() {
    for changed in ["Я просил об этом.", "Я не просил об этом в RabbitMQ."]
    {
        let mut voxa = DictationService::default();
        voxa.press(Shortcut::Hold);
        let recording = voxa.release(Shortcut::Hold).unwrap();
        let original = "Я не просил об этом.";
        let result = recording
            .transcribed(original.into())
            .edit(|_| Some(changed.into()));
        assert!(!result.may_insert());
        voxa.display(result);
        assert_eq!(voxa.text(), Some(original));
    }
}

#[test]
fn preferred_spelling_survives_editing_without_touching_other_words() {
    let mut voxa = DictationService::default();
    voxa.press(Shortcut::Hold);
    let recording = voxa.release(Shortcut::Hold).unwrap();
    let result = recording
        .transcribed("Проверь delivery tag в rabbitmq".into())
        .edit(|_| Some("Проверь delivery tag в rabbitmq.".into()))
        .spell(&["RabbitMQ".into(), "Tagger".into()]);
    voxa.display(result);
    assert_eq!(voxa.text(), Some("Проверь delivery tag в RabbitMQ."));
}
