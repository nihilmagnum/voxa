use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperError,
    WhisperVadContext, WhisperVadParams,
};

#[cfg(feature = "vulkan")]
use super::worker::Worker;
use super::{Audio, gigaam::GigaAm};
use crate::{
    application::{Failure, RecognitionSettings, SearchMode, SpeechWeights, Transcription},
    domain::Dictionary,
};
use std::{path::Path, time::Duration};

pub struct Recognizer {
    pub(super) weights: SpeechWeights,
    backend: Backend,
}

enum Backend {
    #[cfg(feature = "vulkan")]
    WhisperGpu(Worker),
    WhisperCpu(Decoder),
    GigaAm(Box<GigaAm>),
}

impl Recognizer {
    const WINDOW_SAMPLES: usize = 30 * Audio::RATE;

    pub fn load(weights: SpeechWeights, executable: impl AsRef<Path>) -> Result<Self, Failure> {
        let executable = executable.as_ref();
        let backend = match &weights {
            SpeechWeights::Whisper(path) => {
                #[cfg(feature = "vulkan")]
                if !super::runtime::cpu_only()
                    && let Ok(worker) = Worker::whisper(executable, path)
                {
                    return Ok(Self {
                        weights,
                        backend: Backend::WhisperGpu(worker),
                    });
                }
                Self::cpu(path).map_err(|_| Failure::Model)?
            }
            SpeechWeights::GigaAm(path) => {
                Backend::GigaAm(Box::new(GigaAm::load(executable, path)?))
            }
        };
        Ok(Self { weights, backend })
    }

    pub(super) fn idle_timeout(&self) -> Option<Duration> {
        match self.backend {
            #[cfg(feature = "vulkan")]
            Backend::WhisperGpu(_) => Some(Duration::from_secs(5 * 60)),
            _ => None,
        }
    }

    pub fn recognize(
        &mut self,
        audio: Audio,
        dictionary: &Dictionary,
        settings: RecognitionSettings,
    ) -> Result<Transcription, Failure> {
        self.recognize_with_progress(audio, dictionary, settings, &|_| {})
    }

    pub(super) fn recognize_with_progress(
        &mut self,
        audio: Audio,
        dictionary: &Dictionary,
        settings: RecognitionSettings,
        progress: &(impl Fn(u8) + Sync),
    ) -> Result<Transcription, Failure> {
        if audio.sample_count() == 0 {
            return Ok("".into());
        }
        let context = || dictionary.terms().collect::<Vec<_>>().join(", ");
        match &mut self.backend {
            #[cfg(feature = "vulkan")]
            Backend::WhisperGpu(worker) => {
                match worker.transcribe(&audio, context(), settings, progress) {
                    Ok(text) => Ok(text),
                    Err(_) => {
                        self.backend =
                            Self::cpu(self.weights.path()).map_err(|_| Failure::Model)?;
                        self.recognize_with_progress(audio, dictionary, settings, progress)
                    }
                }
            }
            Backend::WhisperCpu(decoder) => decoder
                .create_state()
                .and_then(|state| decoder.decode(state, audio, &context(), settings, progress))
                .map_err(|_| Failure::Recognition),
            Backend::GigaAm(model) => model.recognize(audio, settings.vad, progress),
        }
    }

    fn cpu(path: &str) -> Result<Backend, WhisperError> {
        let mut options = WhisperContextParameters::default();
        options.use_gpu(false);
        Ok(Backend::WhisperCpu(Decoder::new(
            WhisperContext::new_with_params(path, options)?,
        )))
    }
}

pub(super) struct Decoder {
    model: WhisperContext,
    vad: VoiceDetector,
}

impl Decoder {
    pub(super) fn new(model: WhisperContext) -> Self {
        Self {
            model,
            vad: VoiceDetector::default(),
        }
    }

    pub(super) fn create_state(&self) -> Result<whisper_rs::WhisperState, WhisperError> {
        self.model.create_state()
    }

    pub(super) fn decode(
        &mut self,
        mut state: whisper_rs::WhisperState,
        audio: Audio,
        context: &str,
        settings: RecognitionSettings,
        progress: &(impl Fn(u8) + Sync),
    ) -> Result<Transcription, WhisperError> {
        let samples = audio.samples();
        let samples = if settings.vad && !samples.is_empty() {
            &samples[self.vad.range(&samples)]
        } else {
            &samples
        };
        if samples.is_empty() {
            return Ok("".into());
        }
        let mut text = transcribe(
            &self.model,
            &mut state,
            samples,
            context,
            settings.search,
            progress,
        )?;
        let ending = state.as_iter().last().and_then(|segment| {
            let end = usize::try_from(segment.end_timestamp()).ok()?;
            untranscribed_ending(samples, end * (Audio::RATE / 100))
        });
        if let Some(ending) = ending
            && let Ok(tail) = transcribe(
                &self.model,
                &mut state,
                ending,
                context,
                settings.search,
                &|_| {},
            )
            && !tail.is_empty()
        {
            text.push(' ');
            text.push_str(&tail);
        }
        Ok(Transcription {
            text,
            ending_checked_separately: ending.is_some(),
        })
    }
}

#[derive(Default)]
pub(super) struct VoiceDetector {
    vad: Option<WhisperVadContext>,
}

impl VoiceDetector {
    pub fn range(&mut self, samples: &[f32]) -> std::ops::Range<usize> {
        if self.vad.is_none() {
            self.vad = super::speech_models::vad_path()
                .and_then(|path| WhisperVadContext::new(&path, Default::default()).ok());
        }
        let Some(vad) = &mut self.vad else {
            return 0..samples.len();
        };
        let mut params = WhisperVadParams::new();
        params.set_min_speech_duration(100);
        params.set_speech_pad(200);
        let Some(segments) =
            super::runtime::checked_whisper_call(|| vad.segments_from_samples(params, samples))
        else {
            return 0..samples.len();
        };
        // Сохраняем паузы между словами и временные метки для проверки окончания.
        let Some(start) = segments.get_segment_start_timestamp(0) else {
            return 0..0;
        };
        let end = segments
            .get_segment_end_timestamp(segments.num_segments() - 1)
            .unwrap();
        let to_sample = |cs: f32| (cs as usize * (Audio::RATE / 100)).min(samples.len());
        to_sample(start)..to_sample(end)
    }
}

// После смены языка Whisper иногда завершает последний сегмент до конца речи.
// Пропускаем затухание последнего слова и проверяем, появился ли звук после паузы.
fn untranscribed_ending(samples: &[f32], end: usize) -> Option<&[f32]> {
    let rest = samples.get(end..)?;
    let (pause, tail) = rest.split_at_checked(Audio::RATE / 10)?;
    let (frames, _) = tail.as_chunks::<{ Audio::RATE / 4 }>();
    if frames.is_empty() {
        return None;
    }
    let energy = |slice: &[f32]| slice.iter().map(|x| x * x).sum::<f32>() / slice.len() as f32;
    let threshold = (energy(pause) * 4.0).max(energy(samples) / 16.0);
    frames
        .iter()
        .any(|frame| energy(frame) > threshold)
        .then_some(rest)
}

fn transcribe<F: Fn(u8) + Sync>(
    model: &WhisperContext,
    state: &mut whisper_rs::WhisperState,
    samples: &[f32],
    context: &str,
    search: SearchMode,
    progress: &F,
) -> Result<String, WhisperError> {
    let mut params = FullParams::new(match search {
        SearchMode::Greedy => SamplingStrategy::Greedy { best_of: 1 },
        SearchMode::Beam => SamplingStrategy::BeamSearch {
            beam_size: 3,
            patience: -1.,
        },
    });
    // В длинной диктовке Whisper может повторять предыдущие 30-секундные окна.
    // Без переноса контекста словарь применяется после правки.
    let tokens;
    if samples.len() > Recognizer::WINDOW_SAMPLES {
        params.set_n_max_text_ctx(0);
    } else if !context.is_empty() {
        tokens = model.tokenize(context, context.len())?;
        params.set_tokens(&tokens);
    }
    params.set_language(None);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);
    params.set_print_special(false);
    params.set_n_threads(std::thread::available_parallelism().map_or(4, |n| n.get().min(8)) as i32);
    // В whisper-rs 0.16 set_progress_callback_safe оставляет замыкание в памяти.
    // Синхронный full вызывает обработчик только до возврата, пока ссылка действительна.
    unsafe {
        params.set_progress_callback(Some(report_progress::<F>));
        params.set_progress_callback_user_data(std::ptr::from_ref(progress).cast_mut().cast());
    }
    state.full(params, samples)?;
    let mut text = String::new();
    for segment in state.as_iter() {
        text.push_str(&segment.to_str_lossy()?);
    }
    Ok(text.trim().to_owned())
}

unsafe extern "C" fn report_progress<F: Fn(u8) + Sync>(
    _: *mut whisper_rs::WhisperSysContext,
    _: *mut whisper_rs::WhisperSysState,
    percent: i32,
    data: *mut std::ffi::c_void,
) {
    let report = unsafe { &*data.cast::<F>() };
    report(percent.clamp(0, 100) as u8);
}

#[test]
fn the_ending_must_contain_a_new_burst_of_sound_after_the_last_segment() {
    let end = Audio::RATE;
    let mut samples = vec![0.2; end];
    samples.extend([0.001; Audio::RATE / 2]);
    assert!(untranscribed_ending(&samples, end).is_none());
    samples.extend([0.15; Audio::RATE / 2]);
    assert_eq!(untranscribed_ending(&samples, end), Some(&samples[end..]));
}
