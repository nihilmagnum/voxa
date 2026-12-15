use futures_lite::future::{block_on, poll_once};
use std::cell::{Cell, RefCell};
use voxa::{
    application::{
        DictationService, Event, Failure, InsertionOutcome, ProcessingStage, RestoreFailure,
        ShortcutBinding, View,
    },
    domain::{Dictionary, ResultText, Shortcut},
    infrastructure::{Focus, Probe},
};

#[derive(Default)]
struct CopyView {
    recordings: Cell<usize>,
    copied: RefCell<Vec<String>>,
    reply: RefCell<Option<async_channel::Sender<bool>>>,
    confirmed: Cell<bool>,
}

impl View for &CopyView {
    fn is_active(&self) -> bool {
        true
    }
    fn shortcuts(&self, _: Option<&[ShortcutBinding]>) {}
    fn connecting(&self) {}
    fn cancelled(&self) {
        panic!("Unexpected cancellation");
    }
    fn recording(&self) {
        self.recordings.set(self.recordings.get() + 1);
    }
    fn interrupted(&self) {
        panic!("Unexpected interruption");
    }
    fn processing(&self, stage: ProcessingStage) {
        assert!(matches!(stage, ProcessingStage::Recognition));
    }

    fn show_result(&self, _: &ResultText, outcome: InsertionOutcome) {
        assert!(outcome == InsertionOutcome::Manual);
        assert!(self.copied.borrow().is_empty());
    }

    fn restore_failed(&self, _: RestoreFailure) {
        panic!("Unexpected restore failure");
    }

    fn failure(&self, failure: Failure) {
        panic!("{failure:?}");
    }

    fn copy(&self, text: &str) -> async_channel::Receiver<bool> {
        self.copied.borrow_mut().push(text.to_owned());
        let (send, reply) = async_channel::bounded(1);
        self.reply.replace(Some(send));
        reply
    }

    fn copy_finished(&self, success: bool) {
        self.confirmed.set(success);
    }

    fn dictionary(&self) -> Dictionary {
        Dictionary::default()
    }
}

#[test]
fn the_copy_action_delivers_the_last_result_on_every_click() {
    let (commands, events) = async_channel::unbounded();
    let view = CopyView::default();
    let mut service = DictationService::new(Probe(commands.clone()), None::<Focus>, &view);
    let mut task = std::pin::pin!(service.run(events));
    commands.try_send(Event::StartManually).unwrap();
    commands.try_send(Event::FinishManually).unwrap();
    block_on(poll_once(&mut task));
    for _ in 0..2 {
        commands.try_send(Event::Copy).unwrap();
        block_on(poll_once(&mut task));
        view.reply.take().unwrap().try_send(true).unwrap();
        block_on(poll_once(&mut task));
        assert!(view.confirmed.replace(false));
    }
    assert_eq!(*view.copied.borrow(), ["Проверка Voxa", "Проверка Voxa"]);
}

#[test]
fn a_pending_copy_does_not_delay_the_next_recording_or_update_its_status() {
    let (commands, events) = async_channel::unbounded();
    let view = CopyView::default();
    let mut service = DictationService::new(Probe(commands.clone()), None::<Focus>, &view);
    let mut task = std::pin::pin!(service.run(events));
    commands.try_send(Event::StartManually).unwrap();
    commands.try_send(Event::FinishManually).unwrap();
    block_on(poll_once(&mut task));
    commands.try_send(Event::Copy).unwrap();
    commands
        .try_send(Event::Press {
            shortcut: Shortcut::Hold,
            at: std::time::Duration::ZERO,
        })
        .unwrap();
    block_on(poll_once(&mut task));
    assert_eq!(view.recordings.get(), 2);
    assert!(view.reply.take().unwrap().is_closed());
    assert!(!view.confirmed.get());
}
