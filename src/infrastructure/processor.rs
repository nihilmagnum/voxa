use super::{Audio, Whisper, revise};
use crate::{
    application::{Event, Failure, ModelService, ProcessingPlan, process_recording},
    domain::{Dictionary, ResultText},
};
use async_channel::Sender;
use std::{env, rc::Rc, thread};

struct Job {
    audio: Audio,
    dictionary: Dictionary,
    plan: ProcessingPlan,
}

pub(super) struct LocalProcessor {
    jobs: Sender<Job>,
    models: Rc<ModelService>,
}

impl LocalProcessor {
    pub fn new(events: Sender<Event>, models: Rc<ModelService>) -> Self {
        let (jobs, pending) = async_channel::bounded(1);
        thread::spawn(move || {
            let mut recognizer = None;
            while let Ok(job) = pending.recv_blocking() {
                let result = process(job, &mut recognizer);
                if events.send_blocking(Event::Processed(result)).is_err() {
                    break;
                }
            }
        });
        Self { jobs, models }
    }

    pub fn submit(&self, audio: Audio, dictionary: Dictionary) -> Result<(), Failure> {
        let plan = self.models.plan().ok_or(Failure::Model)?;
        self.jobs
            .try_send(Job {
                audio,
                dictionary,
                plan,
            })
            .map_err(|_| Failure::Recognition)
    }
}

fn process(job: Job, recognizer: &mut Option<Whisper>) -> Result<ResultText, Failure> {
    let ProcessingPlan {
        path,
        postprocessing,
    } = job.plan;
    if recognizer
        .as_ref()
        .is_some_and(|active| active.path() != path)
    {
        *recognizer = None;
    }
    let recognizer = match recognizer {
        Some(ready) => ready,
        empty => empty.insert(Whisper::load(
            path,
            env::current_exe().map_err(|_| Failure::Model)?,
        )?),
    };
    process_recording(
        &job.dictionary,
        |terms| recognizer.recognize(job.audio, terms),
        &postprocessing,
        revise,
    )
}
