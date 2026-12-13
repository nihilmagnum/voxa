use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperError,
};

use crate::Dictionary;

pub struct Whisper(Backend);

enum Backend {
    #[cfg(feature = "vulkan")]
    Gpu(crate::gpu::Worker, String),
    Cpu(WhisperContext),
}

impl Whisper {
    pub fn load(
        path: String,
        executable: impl AsRef<std::ffi::OsStr>,
    ) -> Result<Self, WhisperError> {
        #[cfg(feature = "vulkan")]
        if std::env::var_os("VOXA_CPU").is_none()
            && let Ok(worker) = crate::gpu::Worker::start(executable, &path)
        {
            return Ok(Self(Backend::Gpu(worker, path)));
        }
        #[cfg(not(feature = "vulkan"))]
        let _ = executable;
        Self::cpu(&path)
    }

    fn cpu(path: &str) -> Result<Self, WhisperError> {
        let mut options = WhisperContextParameters::default();
        options.use_gpu(false);
        Ok(Self(Backend::Cpu(WhisperContext::new_with_params(
            path, options,
        )?)))
    }

    pub fn recognize(
        &mut self,
        audio: Vec<u8>,
        dictionary: &Dictionary,
    ) -> Result<String, WhisperError> {
        if audio.is_empty() {
            return Ok(String::new());
        }
        let context = format!(
            "English. {}",
            dictionary.terms().collect::<Vec<_>>().join(", ")
        );
        match &mut self.0 {
            #[cfg(feature = "vulkan")]
            Backend::Gpu(worker, path) => match worker.transcribe(&audio, &context) {
                Ok(text) => Ok(text),
                Err(_) => {
                    *self = Self::cpu(path)?;
                    self.recognize(audio, dictionary)
                }
            },
            Backend::Cpu(model) => decode(model, model.create_state()?, audio, &context),
        }
    }
}

pub(crate) fn decode(
    model: &WhisperContext,
    mut state: whisper_rs::WhisperState,
    audio: Vec<u8>,
    context: &str,
) -> Result<String, WhisperError> {
    let samples: Vec<_> = audio
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| f32::from_le_bytes(*chunk))
        .collect();
    drop(audio);
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    // В длинной диктовке Whisper может повторять предыдущие 30-секундные окна.
    // Без переноса контекста словарь применяется после правки.
    let tokens;
    if samples.len() > 30 * 16_000 {
        params.set_n_max_text_ctx(0);
    } else {
        tokens = model.tokenize(context, context.len())?;
        params.set_tokens(&tokens);
    }
    params.set_language(None);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);
    params.set_print_special(false);
    params.set_n_threads(std::thread::available_parallelism().map_or(4, |n| n.get().min(8)) as i32);
    state.full(params, &samples)?;
    let mut text = String::new();
    for segment in state.as_iter() {
        text.push_str(&segment.to_str_lossy()?);
    }
    Ok(text.trim().to_owned())
}
