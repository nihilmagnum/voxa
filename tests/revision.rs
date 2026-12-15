use voxa::application::{DEFAULT_EDITOR, Postprocessing, parse_dictionary, process_recording};
use voxa::domain::EditFailure;

fn check_edits(corpus: &str) {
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
                &Postprocessing::Enabled(DEFAULT_EDITOR.into()),
                |_, _| Ok(candidate.into()),
            )
            .unwrap()
        };
        let result = check(preferred);
        if result.edit_failure().is_some() || !result.may_insert() || result.text() != preferred {
            errors.push(format!(
                "Expected {preferred:?}, got {:?} for {raw:?}",
                result.text()
            ));
        }
        if let Some(unsafe_edit) = rejected {
            let result = check(unsafe_edit);
            if result.edit_failure() != Some(EditFailure::Rejected)
                || !result.may_insert()
                || result.text() != dictionary.apply(raw)
            {
                errors.push(format!("Unsafe edit {raw:?} -> {:?}", result.text()));
            }
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn development_edits() {
    check_edits(include_str!("corpus/development.tsv"));
}

#[test]
fn validation_edits() {
    check_edits(include_str!("corpus/validation.tsv"));
}

#[test]
fn ambiguous_corrections_need_context() {
    check_edits(concat!(
        "When I say stop I mean wait\tWhen I say stop, I mean wait.\tWhen I say wait.\n",
        "Встреча в пятницу точнее в субботу\tВстреча в субботу.\n",
        "Meet in May, sorry, in June\tMeet in June.\n",
    ));
}
