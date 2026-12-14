use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperError,
};

use super::Audio;
use crate::{
    application::{Failure, Transcription},
    domain::Dictionary,
};

pub struct Whisper {
    path: String,
    backend: Backend,
}

enum Backend {
    #[cfg(feature = "vulkan")]
    Gpu(super::gpu::Worker),
    Cpu(WhisperContext),
}

impl Whisper {
    pub fn load(path: String, executable: impl AsRef<std::ffi::OsStr>) -> Result<Self, Failure> {
        #[cfg(feature = "vulkan")]
        if !super::runtime::cpu_only()
            && let Ok(worker) = super::gpu::Worker::start(executable, &path)
        {
            return Ok(Self {
                path,
                backend: Backend::Gpu(worker),
            });
        }
        #[cfg(not(feature = "vulkan"))]
        let _ = executable;
        let backend = Self::cpu(&path).map_err(|_| Failure::Model)?;
        Ok(Self { path, backend })
    }

    pub(super) fn path(&self) -> &str {
        &self.path
    }

    fn cpu(path: &str) -> Result<Backend, WhisperError> {
        let mut options = WhisperContextParameters::default();
        options.use_gpu(false);
        Ok(Backend::Cpu(WhisperContext::new_with_params(
            path, options,
        )?))
    }

    pub fn recognize(
        &mut self,
        audio: Audio,
        dictionary: &Dictionary,
    ) -> Result<Transcription, Failure> {
        if audio.is_empty() {
            return Ok("".into());
        }
        let context = dictionary.terms().collect::<Vec<_>>().join(", ");
        match &mut self.backend {
            #[cfg(feature = "vulkan")]
            Backend::Gpu(worker) => match worker.transcribe(&audio, context) {
                Ok(text) => Ok(text),
                Err(_) => {
                    self.backend = Self::cpu(&self.path).map_err(|_| Failure::Model)?;
                    self.recognize(audio, dictionary)
                }
            },
            Backend::Cpu(model) => model
                .create_state()
                .and_then(|state| decode(model, state, audio, &context))
                .map_err(|_| Failure::Recognition),
        }
    }
}

pub(crate) fn decode(
    model: &WhisperContext,
    mut state: whisper_rs::WhisperState,
    audio: Audio,
    context: &str,
) -> Result<Transcription, WhisperError> {
    let samples = audio.samples();
    if samples.is_empty() {
        return Ok("".into());
    }
    let mut text = transcribe(model, &mut state, &samples, context)?;
    let ending = state.as_iter().last().and_then(|segment| {
        let end = usize::try_from(segment.end_timestamp()).ok()?;
        untranscribed_ending(&samples, end * (Audio::RATE / 100))
    });
    if let Some(ending) = ending
        && let Ok(tail) = transcribe(model, &mut state, ending, context)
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

fn transcribe(
    model: &WhisperContext,
    state: &mut whisper_rs::WhisperState,
    samples: &[f32],
    context: &str,
) -> Result<String, WhisperError> {
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    // В длинной диктовке Whisper может повторять предыдущие 30-секундные окна.
    // Без переноса контекста словарь применяется после правки.
    let tokens;
    if samples.len() > 30 * Audio::RATE {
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
    state.full(params, samples)?;
    let mut text = String::new();
    for segment in state.as_iter() {
        text.push_str(&segment.to_str_lossy()?);
    }
    Ok(text.trim().to_owned())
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
