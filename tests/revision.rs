use voxa::application::{DEFAULT_EDITOR, Postprocessing, parse_dictionary, process_recording};
use voxa::domain::{EditFailure, EditMode};

fn check_mode(mode: EditMode, corpus: &str) {
    let dictionary = parse_dictionary("NoSQL\nRabbitMQ = Rabbit MQ | рэббит эм кью\nМВт");
    let mut errors = Vec::new();
    for line in corpus.lines() {
        let mut fields = line.split('\t');
        let raw = fields.next().unwrap();
        let preferred = fields.next().unwrap();
        let rejected = fields.next();
        assert!(fields.next().is_none());
        let check = |candidate: &str| {
            process_recording(
                &dictionary,
                |_| Ok(raw.into()),
                &Postprocessing::Enabled {
                    editor: DEFAULT_EDITOR.into(),
                    mode,
                },
                |_, selected, _| {
                    assert_eq!(selected, mode);
                    Ok(candidate.into())
                },
            )
            .unwrap()
        };
        let result = check(preferred);
        if result.edit_failure().is_some() || !result.may_insert() || result.text() != preferred {
            errors.push(format!(
                "{mode:?}: expected {preferred:?}, got {:?} for {raw:?}",
                result.text()
            ));
        }
        if let Some(unsafe_edit) = rejected {
            let result = check(unsafe_edit);
            if result.edit_failure() != Some(EditFailure::Rejected)
                || !result.may_insert()
                || result.text() != dictionary.apply(raw)
            {
                errors.push(format!(
                    "{mode:?}: unsafe edit {raw:?} -> {:?}",
                    result.text()
                ));
            }
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn concise_editing_allows_rephrasing_but_preserves_details() {
    let corpus = include_str!("corpus/concise.tsv");
    check_mode(EditMode::Concise, corpus);
    check_mode(
        EditMode::Gentle,
        "Ну, короче, проверь сборку\tНу, короче, проверь сборку.\tПроверь сборку.",
    );
}

#[test]
fn development_edits() {
    for mode in [EditMode::Gentle, EditMode::Concise] {
        check_mode(mode, include_str!("corpus/development.tsv"));
    }
}

#[test]
fn validation_edits() {
    for mode in [EditMode::Gentle, EditMode::Concise] {
        check_mode(mode, include_str!("corpus/validation.tsv"));
    }
}

#[test]
fn russian_spelling_and_punctuation_preserve_words_and_technical_notation() {
    let corpus = concat!(
        "Скажи что все готово\tСкажи, что всё готово.\tСкажи, что всё почти готово.\n",
        "Все всё знают\tВсе всё знают.\tВсе знают.\n",
        "Я думаю это какая то ошибка\tЯ думаю, это какая-то ошибка.\tЯ думаю, это какая-то проблема.\n",
        "Это все таки не ошибка\tЭто всё-таки не ошибка.\tЭто всё-таки ошибка.\n",
        "Моя цель закончить сегодня\tМоя цель — закончить сегодня.\n",
        "Температура –5\tТемпература –5.\tТемпература 5.\n",
        "Открой /tmp/отчет\tОткрой /tmp/отчет.\tОткрой /tmp/отчёт.\n",
        "Запусти cargo test\tЗапусти cargo test.\tЗапусти cargo-test.\n",
        "Выполни cargo test\tВыполни cargo test.\tВыполни cargo — test.\n",
    );
    for mode in [EditMode::Gentle, EditMode::Concise] {
        check_mode(mode, corpus);
    }
}

#[test]
fn ambiguous_corrections_need_context() {
    check_mode(
        EditMode::Gentle,
        concat!(
            "When I say stop I mean wait\tWhen I say stop, I mean wait.\tWhen I say wait.\n",
            "Встреча в пятницу точнее в субботу\tВстреча в субботу.\n",
            "Meet in May, sorry, in June\tMeet in June.\n",
        ),
    );
}
