use super::{
    microphone::{Microphone, MicrophoneLevel},
    processor::{LocalProcessor, PendingRecording},
};
use crate::{
    application::{Event, Failure, ModelService, ProcessingStage, Recorder},
    domain::{Dictionary, ResultText},
};
use async_channel::Sender;
use futures_lite::future;
use std::{rc::Rc, time::Duration};

pub struct LocalRecorder {
    processor: LocalProcessor,
    models: Rc<ModelService>,
    level: MicrophoneLevel,
}

pub struct Recording {
    microphone: Microphone,
    pending: PendingRecording,
}

impl LocalRecorder {
    pub fn new(events: Sender<Event>, models: Rc<ModelService>, level: MicrophoneLevel) -> Self {
        Self {
            processor: LocalProcessor::new(events),
            models,
            level,
        }
    }
}

impl Recorder for LocalRecorder {
    type Recording = Recording;

    fn start(&self) -> Result<Self::Recording, Failure> {
        // При запуске приложения порталу GNOME ещё нужен доступ к /proc/<pid>/root.
        super::disable_crash_dumps();
        let plan = self.models.begin_dictation().ok_or(Failure::Model)?;
        let microphone = Microphone::start(self.level.clone()).map_err(|_| Failure::Microphone)?;
        let pending = self.processor.prepare(plan)?;
        Ok(Recording {
            microphone,
            pending,
        })
    }

    async fn wait_for_audio(&self, recording: &Recording) -> Result<(), Failure> {
        recording
            .microphone
            .wait_for_audio()
            .await
            .map_err(|_| Failure::Microphone)
    }

    fn wait_for_ending(&self) -> future::BoxedLocal<()> {
        gtk::glib::timeout_future(Duration::from_millis(200))
    }

    fn finish(
        &self,
        recording: Recording,
        dictionary: impl FnOnce() -> Dictionary,
    ) -> Result<ProcessingStage, Failure> {
        let audio = recording
            .microphone
            .finish()
            .map_err(|_| Failure::Microphone)?;
        recording.pending.submit(audio, dictionary())
    }
}

pub struct Probe(pub Sender<Event>);

impl Recorder for Probe {
    type Recording = ();

    fn start(&self) -> Result<(), Failure> {
        Ok(())
    }

    async fn wait_for_audio(&self, _: &()) -> Result<(), Failure> {
        Ok(())
    }

    fn wait_for_ending(&self) -> future::BoxedLocal<()> {
        Box::pin(future::ready(()))
    }

    fn finish(&self, (): (), _: impl FnOnce() -> Dictionary) -> Result<ProcessingStage, Failure> {
        let sample = "Проверка Voxa";
        let result = ResultText::prepare(sample.into(), Ok(sample.into()), &Dictionary::default());
        self.0
            .try_send(Event::Processed(Ok(result)))
            .map_err(|_| Failure::Recognition)?;
        Ok(ProcessingStage::Recognition)
    }
}
