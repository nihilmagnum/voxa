use super::Failure;
use crate::domain::{Action, Capture, Dictation, Dictionary, ResultText, Shortcut};
use futures_lite::future;
use std::time::Duration;

pub struct ShortcutBinding {
    pub shortcut: Shortcut,
    pub trigger: String,
}

pub enum ProcessingStage {
    LoadingModel,
    Recognition,
    Decoding { percent: u8, editing: bool },
    Editing { estimate: Duration },
    Insertion,
}

pub enum Event {
    Press { shortcut: Shortcut, at: Duration },
    Release(Shortcut),
    Bound(Vec<ShortcutBinding>),
    Unavailable,
    StartManually,
    FinishManually,
    ConfirmRecording,
    CancelRecording,
    Processing(ProcessingStage),
    Processed(Result<ResultText, Failure>),
    RestoreFailed(RestoreFailure),
    Copy,
    DeleteResult,
}

pub enum RestoreFailure {
    Clipboard,
    InputMethod,
}

enum Update {
    Input(Result<(), Failure>),
    EndingCaptured,
    PasteReply(InsertionOutcome),
    CopyFinished(bool),
    Command(Option<Event>),
}

pub trait Recorder {
    type Recording;

    fn start(&self) -> Result<Self::Recording, Failure>;
    fn wait_for_audio(
        &self,
        recording: &Self::Recording,
    ) -> impl Future<Output = Result<(), Failure>>;
    fn wait_for_ending(&self) -> future::BoxedLocal<()>;
    fn finish(
        &self,
        recording: Self::Recording,
        dictionary: impl FnOnce() -> Dictionary,
    ) -> Result<ProcessingStage, Failure>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InsertionOutcome {
    Manual,
    Inserted,
    Submitted,
    Unconfirmed,
}

pub enum InsertionAttempt {
    Complete(InsertionOutcome),
    Pending(async_channel::Receiver<InsertionOutcome>),
}

pub trait Insertion {
    type Field;

    fn capture(&self, at: Duration) -> Option<Self::Field>;
    fn insert(&self, field: Self::Field, text: &str) -> impl Future<Output = InsertionAttempt>;
}

pub trait View {
    fn is_active(&self) -> bool;
    fn shortcuts(&self, bindings: Option<&[ShortcutBinding]>);
    fn connecting(&self);
    fn cancelled(&self);
    fn recording(&self);
    fn interrupted(&self);
    fn processing(&self, stage: ProcessingStage);
    fn show_result(&self, result: &ResultText, outcome: InsertionOutcome);
    fn result_deleted(&self);
    fn restore_failed(&self, failure: RestoreFailure);
    fn failure(&self, failure: Failure);
    fn copy(&self, text: &str) -> async_channel::Receiver<bool>;
    fn copy_finished(&self, success: bool);
    fn dictionary(&self) -> Dictionary;
}

pub struct DictationService<R: Recorder, I: Insertion, V> {
    session: Dictation<R::Recording, I::Field>,
    ending: Option<future::BoxedLocal<()>>,
    pending_paste: Option<async_channel::Receiver<InsertionOutcome>>,
    pending_copy: Option<async_channel::Receiver<bool>>,
    recorder: R,
    insertion: I,
    view: V,
}

impl<R: Recorder, I: Insertion, V: View> DictationService<R, I, V> {
    pub fn new(recorder: R, insertion: I, view: V) -> Self {
        Self {
            session: Dictation::default(),
            ending: None,
            pending_paste: None,
            pending_copy: None,
            recorder,
            insertion,
            view,
        }
    }

    pub async fn run(&mut self, events: async_channel::Receiver<Event>) {
        loop {
            let command = async { Update::Command(events.recv().await.ok()) };
            match future::or(self.recording_update(), command).await {
                Update::Command(Some(event)) => self.handle(event).await,
                Update::Command(None) => return,
                Update::EndingCaptured => self.begin_processing(),
                Update::CopyFinished(success) => {
                    self.pending_copy = None;
                    self.view.copy_finished(success);
                }
                Update::PasteReply(outcome) => {
                    self.pending_paste = None;
                    if let Some(result) = self.session.result() {
                        self.view.show_result(result, outcome);
                    }
                }
                Update::Input(Err(failure)) => self.failed(failure),
                Update::Input(Ok(())) => {
                    let action = self.session.confirm_input();
                    self.apply(action);
                }
            }
        }
    }

    async fn recording_update(&mut self) -> Update {
        if let Some(recording) = self.session.pending_input() {
            return Update::Input(self.recorder.wait_for_audio(recording).await);
        }
        if let Some(ending) = &mut self.ending {
            ending.await;
            self.ending = None;
            return Update::EndingCaptured;
        }
        let paste = async {
            let Some(reply) = &self.pending_paste else {
                return future::pending().await;
            };
            Update::PasteReply(reply.recv().await.unwrap_or(InsertionOutcome::Unconfirmed))
        };
        let copy = async {
            let Some(reply) = &self.pending_copy else {
                return future::pending().await;
            };
            Update::CopyFinished(reply.recv().await.unwrap_or(false))
        };
        future::or(copy, paste).await
    }

    fn begin_processing(&mut self) {
        let Some(recording) = self.session.begin_processing() else {
            return;
        };
        match self.recorder.finish(recording, || self.view.dictionary()) {
            Ok(stage) => self.view.processing(stage),
            Err(failure) => self.failed(failure),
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
            Event::ConfirmRecording => {
                let action = self.session.confirm_recording();
                self.apply(action);
            }
            Event::CancelRecording => {
                let action = self.session.cancel();
                self.apply(action);
            }
            Event::Processing(stage) => self.view.processing(stage),
            Event::Processed(Ok(result)) => {
                if let Some(delivery) = self.session.complete(result) {
                    let outcome = match delivery.target {
                        Some(field) => {
                            self.view.processing(ProcessingStage::Insertion);
                            match self.insertion.insert(field, delivery.result.text()).await {
                                InsertionAttempt::Complete(outcome) => outcome,
                                InsertionAttempt::Pending(reply) => {
                                    self.pending_paste = Some(reply);
                                    InsertionOutcome::Unconfirmed
                                }
                            }
                        }
                        None => InsertionOutcome::Manual,
                    };
                    self.view.show_result(delivery.result, outcome);
                }
            }
            Event::Processed(Err(failure)) => self.failed(failure),
            Event::RestoreFailed(failure) => self.view.restore_failed(failure),
            Event::DeleteResult => {
                let action = self.session.delete_result();
                self.apply(action);
            }
            Event::Copy => {
                if self.pending_copy.is_none()
                    && let Some(result) = self.session.result()
                {
                    self.pending_copy = Some(self.view.copy(result.text()));
                }
            }
        }
    }

    fn apply_start(&mut self, result: Result<Action, Failure>) {
        match result {
            Ok(action) => self.apply(action),
            Err(failure) => self.view.failure(failure),
        }
    }

    fn apply(&mut self, action: Action) {
        match action {
            Action::Connecting => {
                self.pending_paste = None;
                self.view.connecting();
            }
            Action::Recording { interrupted } => {
                self.pending_copy = None;
                self.view.recording();
                if interrupted {
                    self.view.interrupted();
                }
            }
            Action::Cancelled => {
                self.ending = None;
                self.view.cancelled();
            }
            Action::ResultDeleted => {
                self.pending_copy = None;
                self.pending_paste = None;
                self.view.result_deleted();
            }
            Action::Finish => self.ending = Some(self.recorder.wait_for_ending()),
            Action::Ignore => {}
        }
    }

    fn failed(&mut self, failure: Failure) {
        self.session.failed();
        self.view.failure(failure);
    }
}
