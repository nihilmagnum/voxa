// В transcribe.cpp и whisper.cpp разные версии ggml с одинаковыми символами.
#[path = "../infrastructure/pcm.rs"]
mod pcm;

use rustix::process::{DumpableBehavior, set_dumpable_behavior};
use std::{
    env,
    io::{self, BufRead, Read},
    path::Path,
    process::ExitCode,
};
use transcribe_cpp::{Backend, BackendMask, Model, ModelOptions, RunOptions, SessionOptions};

// Минимальное окно stt.frontend.win_length у GigaAM v4 F16.
const FRAME_SAMPLES: usize = 320;

fn main() -> ExitCode {
    if serve().is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn serve() -> Result<(), Box<dyn std::error::Error>> {
    set_dumpable_behavior(DumpableBehavior::NotDumpable)?;
    transcribe_cpp::disable_logging();
    let path = env::args_os().nth(1).ok_or("Missing GigaAM model")?;
    let backend = if env::var_os("VOXA_CPU").is_some() {
        Backend::Cpu
    } else {
        Backend::Vulkan
    };
    transcribe_cpp::init_backends_with(None::<&Path>, BackendMask::for_backend(backend))?;
    let mut options = ModelOptions {
        backend,
        ..Default::default()
    };
    if backend == Backend::Vulkan {
        let device = transcribe_cpp::devices()
            .into_iter()
            .find(|dev| dev.kind == "vulkan" && !dev.description.contains("llvmpipe"))
            .ok_or("Vulkan unavailable")?;
        options.device = Some(device);
    }
    let model = Model::load_with(path, &options)?;
    let session_options = SessionOptions {
        n_threads: std::thread::available_parallelism().map_or(4, |n| n.get().min(8)) as i32,
        ..Default::default()
    };
    println!("ready");
    let mut input = io::stdin().lock();
    let mut header = String::new();
    while input.read_line(&mut header)? != 0 {
        let mut audio = vec![0; header.trim().parse::<usize>()?];
        header.clear();
        input.read_exact(&mut audio)?;
        let samples = pcm::samples(&audio);
        let text = if samples.len() < FRAME_SAMPLES {
            String::new()
        } else {
            model
                .session_with(&session_options)?
                .run(&samples, &RunOptions::default())?
                .text
        };
        println!("{}", serde_json::to_string(text.trim())?);
    }
    Ok(())
}
