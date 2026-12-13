use std::{
    env,
    ffi::OsStr,
    io::{self, BufRead, BufReader, Read, Write},
    process::{self, Child, ChildStdout, Command, Stdio},
};
use whisper_rs::{WhisperContext, WhisperContextParameters};

const WORKER: &str = "--gpu-worker";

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

    pub fn transcribe(&mut self, audio: &[u8], context: &str) -> io::Result<String> {
        let input = self.child.stdin.as_mut().unwrap();
        writeln!(input, "{}", serde_json::to_string(&(audio.len(), context))?)?;
        input.write_all(audio)?;
        let mut reply = String::new();
        self.replies.read_line(&mut reply)?;
        Ok(serde_json::from_str(&reply)?)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub(crate) fn run_if_requested() {
    let mut args = env::args().skip(1);
    if args.next().as_deref() == Some(WORKER) {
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
    let model = WhisperContext::new_with_params(path, options)?;
    let mut state = model.create_state()?;
    println!("ready");
    let mut input = io::stdin().lock();
    let mut header = String::new();
    while input.read_line(&mut header)? != 0 {
        let (size, context): (usize, String) = serde_json::from_str(&header)?;
        header.clear();
        let mut audio = vec![0; size];
        input.read_exact(&mut audio)?;
        let text = crate::speech::decode(&model, state, audio, &context)?;
        // Резервируем рабочую память до загрузки Ollama, освобождая данные прошлой записи.
        state = model.create_state()?;
        println!("{}", serde_json::to_string(&text)?);
    }
    Ok(())
}
