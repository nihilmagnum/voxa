use super::Audio;
use crate::application::{RecognitionSettings, Transcription};
use serde::{Deserialize, Serialize};
use std::{
    env,
    ffi::OsStr,
    io::{self, BufRead, BufReader, Read, Write},
    process::{self, Child, ChildStdout, Command, Stdio},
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

// Ошибки выделения памяти Vulkan могут завершить процесс внутри ggml.
// До ответа рабочего процесса исходная запись остаётся у вызывающей стороны.
pub(crate) struct Worker {
    child: Child,
    replies: BufReader<ChildStdout>,
}

impl Worker {
    pub fn start(executable: impl AsRef<OsStr>, path: &str) -> io::Result<Self> {
        let mut child = Command::new(executable)
            .args([WORKER, path])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let replies = BufReader::new(child.stdout.take().unwrap());
        let mut worker = Self { child, replies };
        let mut ready = String::new();
        worker.replies.read_line(&mut ready)?;
        if ready != "ready\n" {
            return Err(io::Error::other("GPU unavailable"));
        }
        Ok(worker)
    }

    pub fn transcribe(
        &mut self,
        audio: &Audio,
        context: String,
        settings: RecognitionSettings,
        progress: &impl Fn(u8),
    ) -> io::Result<Transcription> {
        let input = self.child.stdin.as_mut().unwrap();
        let header = Request {
            audio_bytes: audio.bytes().len(),
            context,
            settings,
        };
        writeln!(input, "{}", serde_json::to_string(&header)?)?;
        input.write_all(audio.bytes())?;
        let mut reply = String::new();
        loop {
            self.replies.read_line(&mut reply)?;
            match serde_json::from_str(&reply)? {
                Reply::Progress(percent) => progress(percent),
                Reply::Done(text) => return Ok(text),
            }
            reply.clear();
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        super::child::terminate(&mut self.child);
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
