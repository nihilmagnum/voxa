use super::{Audio, worker::Worker};
use crate::application::{RecognitionSettings, Transcription};
use serde::{Deserialize, Serialize};
use std::{
    env,
    io::{self, BufRead, Read, Write},
    process::{self, Command},
};
use whisper_rs::{WhisperContext, WhisperContextParameters};

const WORKER: &str = "--gpu-worker";

#[derive(Serialize, Deserialize)]
struct Request {
    audio_bytes: usize,
    context: String,
    settings: RecognitionSettings,
}

#[derive(Serialize, Deserialize)]
enum Reply {
    Progress(u8),
    Done(Transcription),
}

impl Reply {
    fn send(self) -> io::Result<()> {
        writeln!(io::stdout().lock(), "{}", serde_json::to_string(&self)?)
    }
}

impl Worker {
    pub fn whisper(executable: &std::path::Path, path: &str) -> io::Result<Self> {
        Self::start(Command::new(executable).arg(WORKER).arg(path))
    }

    pub fn transcribe(
        &mut self,
        audio: &Audio,
        context: String,
        settings: RecognitionSettings,
        progress: &impl Fn(u8),
    ) -> io::Result<Transcription> {
        let header = Request {
            audio_bytes: audio.bytes().len(),
            context,
            settings,
        };
        self.send(&header, audio.bytes())?;
        loop {
            match self.receive()? {
                Reply::Progress(percent) => progress(percent),
                Reply::Done(text) => return Ok(text),
            }
        }
    }
}

pub(crate) fn run_if_requested() {
    let mut args = env::args().skip(1);
    if args.next().as_deref() == Some(WORKER) {
        super::disable_crash_dumps();
        let success = args.next().is_some_and(|path| serve(&path).is_ok());
        process::exit(if success { 0 } else { 1 });
    }
}

fn serve(path: &str) -> Result<(), Box<dyn std::error::Error>> {
    let model_size = std::fs::metadata(path)?.len() as usize;
    // Регистрация перехватывает исключения отсутствующего драйвера внутри ggml.
    if unsafe { whisper_rs::whisper_rs_sys::ggml_backend_vk_reg().is_null() } {
        return Ok(());
    }
    let Some(device) = whisper_rs::vulkan::list_devices().into_iter().find(|dev| {
        dev.vram.free > model_size + 1024 * 1024 * 1024 && !dev.name.contains("llvmpipe")
    }) else {
        return Ok(());
    };
    let mut options = WhisperContextParameters::default();
    options.gpu_device(device.id);
    let mut model = super::speech::Decoder::new(WhisperContext::new_with_params(path, options)?);
    let mut state = model.create_state()?;
    println!("ready");
    let mut input = io::stdin().lock();
    let mut header = String::new();
    while input.read_line(&mut header)? != 0 {
        let request: Request = serde_json::from_str(&header)?;
        header.clear();
        let mut audio = vec![0; request.audio_bytes];
        input.read_exact(&mut audio)?;
        let text = model.decode(
            state,
            Audio::from_pcm(audio),
            &request.context,
            request.settings,
            &|percent| {
                let _ = Reply::Progress(percent).send();
            },
        )?;
        // Резервируем рабочую память до загрузки Ollama, освобождая данные прошлой записи.
        state = model.create_state()?;
        Reply::Done(text).send()?;
    }
    Ok(())
}
