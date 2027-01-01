use super::{Audio, Recognizer, revise};
use crate::{
    application::{
        Editor, Event, Failure, Postprocessing, ProcessingPlan, ProcessingStage,
        RecognitionSettings, SpeechWeights, process_recording,
    },
    domain::{Dictionary, ResultText},
};
use async_channel::{Receiver, Sender};
use std::{
    env,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

struct Job {
    audio: Audio,
    dictionary: Dictionary,
    loading: bool,
}

#[derive(Default)]
struct EditingPace {
    editor: Option<Editor>,
    seconds_per_character: f64,
}

impl EditingPace {
    fn estimate(&self, editor: &Editor, characters: usize) -> Duration {
        let pace = if self.editor.as_ref() == Some(editor) {
            self.seconds_per_character
        } else {
            0.02
        };
        Duration::from_secs_f64(pace * Self::work(characters))
    }

    fn observe(&mut self, editor: &Editor, characters: usize, elapsed: Duration) {
        let measured = elapsed.as_secs_f64() / Self::work(characters);
        if self.editor.as_ref() == Some(editor) {
            self.seconds_per_character += (measured - self.seconds_per_character) * 0.3;
        } else {
            self.editor = Some(editor.clone());
            self.seconds_per_character = measured;
        }
    }

    fn work(characters: usize) -> f64 {
        // Даже для одного слова редактору нужно обработать инструкцию.
        characters as f64 + 40.
    }
}

pub(super) struct LocalProcessor {
    requests: mpsc::Sender<ModelRequest>,
}

struct ModelRequest {
    plan: ProcessingPlan,
    recording: Receiver<Job>,
    ready: Arc<AtomicBool>,
}

pub(super) struct PendingRecording {
    submit: Sender<Job>,
    ready: Arc<AtomicBool>,
}

impl PendingRecording {
    pub fn submit(self, audio: Audio, dictionary: Dictionary) -> Result<ProcessingStage, Failure> {
        let loading = !self.ready.load(Ordering::Relaxed);
        self.submit
            .try_send(Job {
                audio,
                dictionary,
                loading,
            })
            .map_err(|_| Failure::Recognition)?;
        Ok(if loading {
            ProcessingStage::LoadingModel
        } else {
            ProcessingStage::Recognition
        })
    }
}

impl LocalProcessor {
    pub fn new(events: Sender<Event>) -> Self {
        let (requests, pending) = mpsc::channel();
        thread::spawn(move || {
            let mut recognizer = None;
            let mut pace = EditingPace::default();
            while let Ok(request) = next_request(&pending, &mut recognizer) {
                let ModelRequest {
                    plan,
                    recording,
                    ready,
                } = request;
                if recording.is_closed() && recording.is_empty() {
                    continue;
                }
                let model = recognizer_for(&mut recognizer, plan.weights);
                ready.store(model.is_ok(), Ordering::Relaxed);
                // При отмене отправитель исчезает, пока модель ещё может загружаться.
                let Ok(job) = recording.recv_blocking() else {
                    continue;
                };
                let result = model.and_then(|model| {
                    process(
                        job,
                        model,
                        plan.recognition,
                        plan.postprocessing,
                        &mut pace,
                        &events,
                    )
                });
                if matches!(result, Err(Failure::Recognition | Failure::Model)) {
                    recognizer = None;
                }
                if events.send_blocking(Event::Processed(result)).is_err() {
                    break;
                }
            }
        });
        Self { requests }
    }

    pub fn prepare(&self, plan: ProcessingPlan) -> Result<PendingRecording, Failure> {
        let (submit, recording) = async_channel::bounded(1);
        let ready = Arc::new(AtomicBool::new(false));
        self.requests
            .send(ModelRequest {
                plan,
                recording,
                ready: ready.clone(),
            })
            .map_err(|_| Failure::Recognition)?;
        Ok(PendingRecording { submit, ready })
    }
}

fn next_request(
    pending: &mpsc::Receiver<ModelRequest>,
    recognizer: &mut Option<Recognizer>,
) -> Result<ModelRequest, mpsc::RecvError> {
    if let Some(timeout) = recognizer.as_ref().and_then(Recognizer::idle_timeout) {
        match pending.recv_timeout(timeout) {
            Ok(request) => return Ok(request),
            Err(mpsc::RecvTimeoutError::Timeout) => *recognizer = None,
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(mpsc::RecvError),
        }
    }
    pending.recv()
}

fn recognizer_for(
    recognizer: &mut Option<Recognizer>,
    weights: SpeechWeights,
) -> Result<&mut Recognizer, Failure> {
    if recognizer
        .as_ref()
        .is_some_and(|active| active.weights != weights)
    {
        *recognizer = None;
    }
    match recognizer {
        Some(ready) => Ok(ready),
        empty => {
            let model = Recognizer::load(weights, env::current_exe().map_err(|_| Failure::Model)?)?;
            Ok(empty.insert(model))
        }
    }
}

fn process(
    job: Job,
    recognizer: &mut Recognizer,
    recognition: RecognitionSettings,
    postprocessing: Postprocessing,
    pace: &mut EditingPace,
    events: &Sender<Event>,
) -> Result<ResultText, Failure> {
    if job.loading {
        let _ = events.try_send(Event::Processing(ProcessingStage::Recognition));
    }
    let editing = matches!(postprocessing, Postprocessing::Enabled { .. });
    let progress = |percent| {
        let _ = events.try_send(Event::Processing(ProcessingStage::Decoding {
            percent,
            editing,
        }));
    };
    process_recording(
        &job.dictionary,
        |terms| recognizer.recognize_with_progress(job.audio, terms, recognition, &progress),
        &postprocessing,
        |editor, editing, text| {
            let characters = text.chars().count();
            let estimate = pace.estimate(editor, characters);
            let _ = events.try_send(Event::Processing(ProcessingStage::Editing { estimate }));
            let start = Instant::now();
            let result = revise(editor, editing, text);
            if result.is_ok() {
                pace.observe(editor, characters, start.elapsed());
            }
            result
        },
    )
}

#[test]
fn cancelling_during_preload_keeps_the_next_recording_separate() {
    let (requests, pending) = mpsc::channel();
    let processor = LocalProcessor { requests };
    let start = || {
        processor
            .prepare(ProcessingPlan {
                weights: SpeechWeights::Whisper("model.bin".into()),
                recognition: RecognitionSettings::default(),
                postprocessing: Postprocessing::Disabled,
            })
            .unwrap()
    };
    let first = start();
    let cancelled = pending.try_recv().unwrap();
    drop(first);

    let next = start();
    let current = pending.try_recv().unwrap();
    current.ready.store(true, Ordering::Relaxed);
    let stage = next
        .submit(Audio::from_pcm(vec![]), Dictionary::default())
        .unwrap();

    assert!(matches!(stage, ProcessingStage::Recognition));
    assert!(matches!(
        cancelled.recording.try_recv(),
        Err(async_channel::TryRecvError::Closed)
    ));
    assert!(current.recording.try_recv().is_ok());
}

#[test]
fn editing_estimate_uses_text_length_and_the_active_editors_speed() {
    let mut pace = EditingPace::default();
    let editor = Editor::from("first");
    let initial = pace.estimate(&editor, 60);
    pace.observe(&editor, 60, Duration::from_secs(5));
    let learned = pace.estimate(&editor, 60);
    assert!(learned > initial);
    assert!(pace.estimate(&editor, 120) > learned);
    assert_eq!(pace.estimate(&Editor::from("other"), 60), initial);
}
