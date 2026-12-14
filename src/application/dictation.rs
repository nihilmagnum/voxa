use super::Failure;
use crate::domain::{Action, Capture, Dictation, Dictionary, ResultText, Shortcut};
use std::time::Duration;

pub struct ShortcutBinding {
    pub shortcut: Shortcut,
    pub trigger: String,
}

pub enum Event {
    Press { shortcut: Shortcut, at: Duration },
    Release(Shortcut),
    Bound(Vec<ShortcutBinding>),
    Unavailable,
    StartManually,
    FinishManually,
    Processed(Result<ResultText, Failure>),
    Copy,
}

enum Update {
    Input(Result<(), Failure>),
    Command(Option<Event>),
}

pub trait Recorder {
    type Recording;

    fn start(&self) -> Result<Self::Recording, Failure>;
    fn wait_for_audio(
        &self,
        recording: &Self::Recording,
    ) -> impl Future<Output = Result<(), Failure>>;
    fn finish(
        &self,
        recording: Self::Recording,
        dictionary: impl FnOnce() -> Dictionary,
    ) -> Result<(), Failure>;
}

pub trait Insertion {
    type Field;

    fn capture(&self, at: Duration) -> Option<Self::Field>;
    fn insert(&self, field: Self::Field, text: &str) -> impl Future<Output = bool>;
}

pub trait View {
    fn is_active(&self) -> bool;
    fn shortcuts(&self, bindings: Option<&[ShortcutBinding]>);
    fn connecting(&self);
    fn cancelled(&self);
    fn recording(&self);
    fn interrupted(&self);
    fn processing(&self);
    fn show_result(&self, result: &ResultText, inserted: bool);
    fn failure(&self, failure: Failure);
    fn copy(&self, text: &str);
    fn dictionary_text(&self) -> String;
}

pub struct DictationService<R: Recorder, I: Insertion, V> {
    session: Dictation<R::Recording, I::Field>,
    recorder: R,
    insertion: I,
    view: V,
}

impl<R: Recorder, I: Insertion, V: View> DictationService<R, I, V> {
    pub fn new(recorder: R, insertion: I, view: V) -> Self {
        Self {
            session: Dictation::default(),
            recorder,
            insertion,
            view,
        }
    }

    pub async fn run(&mut self, events: async_channel::Receiver<Event>) {
        loop {
            let command = async { Update::Command(events.recv().await.ok()) };
            let update = match self.session.pending_input() {
                Some(recording) => {
                    futures_lite::future::or(
                        async { Update::Input(self.recorder.wait_for_audio(recording).await) },
                        command,
                    )
                    .await
                }
                None => command.await,
            };
            match update {
                Update::Command(Some(event)) => self.handle(event).await,
                Update::Command(None) => return,
                Update::Input(Err(failure)) => self.failed(failure),
                Update::Input(Ok(())) => {
                    let action = self.session.confirm_input();
                    self.apply(action);
                }
            }
        }
    }

    async fn handle(&mut self, event: Event) {
        match event {
            Event::Bound(bindings) => self.view.shortcuts(Some(&bindings)),
            Event::Unavailable => {
                self.view.shortcuts(None);
                if self.session.shortcuts_lost() {
                    self.view.interrupted();
                }
            }
            Event::Press { shortcut, at } => {
                let action = self.session.press(shortcut, || {
                    let recording = self.recorder.start()?;
                    let target = if self.view.is_active() {
                        None
                    } else {
                        self.insertion.capture(at)
                    };
                    Ok(Capture { recording, target })
                });
                self.apply_start(action);
            }
            Event::Release(shortcut) => {
                let action = self.session.release(shortcut);
                self.apply(action);
            }
            Event::StartManually => {
                let action = self.session.start_manually(|| self.recorder.start());
                self.apply_start(action);
            }
            Event::FinishManually => {
                let action = self.session.finish_manually();
                self.apply(action);
            }
            Event::Processed(Ok(result)) => {
                if let Some(delivery) = self.session.complete(result) {
                    let inserted = match delivery.target {
                        Some(field) => self.insertion.insert(field, delivery.result.text()).await,
                        None => false,
                    };
                    self.view.show_result(delivery.result, inserted);
                }
            }
            Event::Processed(Err(failure)) => self.failed(failure),
            Event::Copy => {
                if let Some(result) = self.session.result() {
                    self.view.copy(result.text());
                }
            }
        }
    }

    fn apply_start(&mut self, result: Result<Action<R::Recording>, Failure>) {
        match result {
            Ok(action) => self.apply(action),
            Err(failure) => self.view.failure(failure),
        }
    }

    fn apply(&mut self, action: Action<R::Recording>) {
        match action {
            Action::Connecting => self.view.connecting(),
            Action::Recording { interrupted } => {
                self.view.recording();
                if interrupted {
                    self.view.interrupted();
                }
            }
            Action::Cancelled => self.view.cancelled(),
            Action::Finish(recording) => {
                self.view.processing();
                if let Err(failure) = self.recorder.finish(recording, || {
                    super::parse_dictionary(&self.view.dictionary_text())
                }) {
                    self.failed(failure);
                }
            }
            Action::Ignore => {}
        }
    }

    fn failed(&mut self, failure: Failure) {
        self.session.failed();
        self.view.failure(failure);
    }
}
