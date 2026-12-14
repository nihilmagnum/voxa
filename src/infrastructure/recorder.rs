use super::{microphone::Microphone, processor::LocalProcessor};
use crate::{
    application::{Event, Failure, ModelService, Recorder},
    domain::{Dictionary, ResultText},
};
use async_channel::Sender;
use std::rc::Rc;

pub struct LocalRecorder {
    processor: LocalProcessor,
}

impl LocalRecorder {
    pub fn new(events: Sender<Event>, models: Rc<ModelService>) -> Self {
        Self {
            processor: LocalProcessor::new(events, models),
        }
    }
}

impl Recorder for LocalRecorder {
    type Recording = Microphone;

    fn start(&self) -> Result<Self::Recording, Failure> {
        // При запуске приложения порталу GNOME ещё нужен доступ к /proc/<pid>/root.
        super::disable_crash_dumps();
        Microphone::start().map_err(|_| Failure::Microphone)
    }

    async fn wait_for_audio(&self, recording: &Microphone) -> Result<(), Failure> {
        recording
            .wait_for_audio()
            .await
            .map_err(|_| Failure::Microphone)
    }

    fn finish(
        &self,
        recording: Microphone,
        dictionary: impl FnOnce() -> Dictionary,
    ) -> Result<(), Failure> {
        let audio = recording.finish().map_err(|_| Failure::Microphone)?;
        self.processor.submit(audio, dictionary())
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

    fn finish(&self, (): (), _: impl FnOnce() -> Dictionary) -> Result<(), Failure> {
        let sample = "Проверка Voxa";
        let result =
            ResultText::prepare(sample.into(), Some(sample.into()), &Dictionary::default());
        self.0
            .try_send(Event::Processed(Ok(result)))
            .map_err(|_| Failure::Recognition)
    }
}
