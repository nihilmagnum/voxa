use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperError,
};

pub struct Whisper(WhisperContext);

impl Whisper {
    pub fn load(path: String) -> Result<Self, WhisperError> {
        whisper_rs::install_logging_hooks();
        let mut options = WhisperContextParameters::default();
        #[cfg(feature = "vulkan")]
        if std::env::var_os("VOXA_CPU").is_none() {
            let model_size = std::fs::metadata(&path).map_or(0, |f| f.len() as usize);
            let device = whisper_rs::vulkan::list_devices().into_iter().find(|dev| {
                dev.vram.free > model_size + 768 * 1024 * 1024 && !dev.name.contains("llvmpipe")
            });
            if let Some(device) = device {
                options.gpu_device(device.id);
                if let Ok(context) = WhisperContext::new_with_params(&path, options) {
                    return Ok(Self(context));
                }
                options = WhisperContextParameters::default();
            }
        }
        options.use_gpu(false);
        WhisperContext::new_with_params(path, options).map(Self)
    }

    pub fn recognize(
        &mut self,
        audio: Vec<u8>,
        dictionary: &[String],
    ) -> Result<String, WhisperError> {
        let samples: Vec<_> = audio
            .as_chunks::<4>()
            .0
            .iter()
            .map(|chunk| f32::from_le_bytes(*chunk))
            .collect();
        drop(audio);
        if samples.is_empty() {
            return Ok(String::new());
        }
        let context = format!("Русский и English. {}", dictionary.join(", "));
        let tokens = self.0.tokenize(&context, context.len())?;
        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        params.set_tokens(&tokens);
        params.set_language(None);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        params.set_print_special(false);
        params.set_n_threads(
            std::thread::available_parallelism().map_or(4, |n| n.get().min(8)) as i32,
        );
        let mut state = self.0.create_state()?;
        state.full(params, &samples)?;
        let mut text = String::new();
        for segment in state.as_iter() {
            text.push_str(&segment.to_str_lossy()?);
        }
        Ok(text.trim().to_owned())
    }
}
