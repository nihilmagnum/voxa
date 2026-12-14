use futures_lite::future::{block_on, poll_once};
use std::cell::RefCell;
use voxa::{
    application::{DictationService, Event, Failure, ShortcutBinding, View},
    domain::ResultText,
    infrastructure::{Focus, Probe},
};

struct CopyView<'a> {
    commands: async_channel::Sender<Event>,
    copied: &'a RefCell<Vec<String>>,
}

impl View for CopyView<'_> {
    fn is_active(&self) -> bool {
        true
    }
    fn shortcuts(&self, _: Option<&[ShortcutBinding]>) {}
    fn connecting(&self) {}
    fn cancelled(&self) {
        panic!("Unexpected cancellation");
    }
    fn recording(&self) {}
    fn interrupted(&self) {
        panic!("Unexpected interruption");
    }
    fn processing(&self) {}
    fn failure(&self, failure: Failure) {
        panic!("{failure:?}");
    }
    fn dictionary_text(&self) -> String {
        String::new()
    }

    fn show_result(&self, _: &ResultText, inserted: bool) {
        assert!(!inserted);
        assert!(self.copied.borrow().is_empty());
        self.commands.try_send(Event::Copy).unwrap();
        self.commands.try_send(Event::Copy).unwrap();
        self.commands.close();
    }

    fn copy(&self, text: &str) {
        self.copied.borrow_mut().push(text.to_owned());
    }
}

#[test]
fn the_copy_action_delivers_the_last_result_on_every_click() {
    let (commands, events) = async_channel::unbounded();
    let copied = RefCell::new(Vec::new());
    let view = CopyView {
        commands: commands.clone(),
        copied: &copied,
    };
    let mut service = DictationService::new(Probe(commands.clone()), None::<Focus>, view);
    commands.try_send(Event::StartManually).unwrap();
    commands.try_send(Event::FinishManually).unwrap();
    block_on(poll_once(service.run(events))).expect("Missing dictation result");
    assert_eq!(*copied.borrow(), ["Проверка Voxa", "Проверка Voxa"]);
}
