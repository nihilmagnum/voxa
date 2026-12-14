use voxa::application::{DictionaryError, DictionaryService, DictionaryStore, parse_dictionary};

struct UnreadableFile;

impl DictionaryStore for UnreadableFile {
    fn load(&self) -> Result<String, DictionaryError> {
        Err(DictionaryError::Unreadable)
    }

    fn save(&self, _: &str) -> Result<(), DictionaryError> {
        panic!("An unreadable dictionary must not be overwritten")
    }
}

#[test]
fn saving_requires_a_successful_read() {
    let dictionary = DictionaryService::open(UnreadableFile);
    assert!(dictionary.initial_terms().is_none());
    assert!(matches!(
        dictionary.save("Voxa"),
        Err(DictionaryError::Unreadable)
    ));
}

#[test]
fn only_explicit_variants_join_separate_words() {
    let dictionary =
        parse_dictionary("NoSQL\nRabbitMQ = Rabbit MQ | рэббит эм кью\nRabbit\nVoxa = RabbitMQ");
    assert_eq!(
        dictionary.terms().collect::<Vec<_>>(),
        ["NoSQL", "RabbitMQ", "Rabbit", "Voxa"]
    );
    assert_eq!(
        dictionary.apply("no SQL, nosql, rabbit mq, рэббит эм кью, rabbit_mq, NoSQLDriver"),
        "no SQL, NoSQL, RabbitMQ, RabbitMQ, rabbit_mq, NoSQLDriver"
    );
}

#[test]
fn only_unit_symbols_keep_their_original_case_after_numbers() {
    let dictionary = parse_dictionary("RabbitMQ\niPhone\nМВт\nMB");
    assert_eq!(
        dictionary.apply("В версии 2.0 rabbitmq, 2 iphone, 5 мВт, 32 Mb"),
        "В версии 2.0 RabbitMQ, 2 iPhone, 5 мВт, 32 Mb"
    );
}
