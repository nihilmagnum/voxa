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
use transcribe_cpp::{
    Backend, BackendMask, Error, Model, ModelOptions, RunOptions, Session, SessionOptions,
};

const SAMPLE_RATE: usize = 16_000;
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
    let path = env::args_os().nth(1).ok_or("Missing GGUF model")?;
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
            transcribe(&mut model.session_with(&session_options)?, &samples)?
        };
        println!("{}", serde_json::to_string(text.trim())?);
    }
    Ok(())
}

fn transcribe(session: &mut Session, mut samples: &[f32]) -> Result<String, Error> {
    let ms = session.limits()?.effective_max_audio_ms;
    let mut limit = if ms > 0 {
        (ms as usize).saturating_mul(SAMPLE_RATE / 1000)
    } else {
        samples.len()
    };
    let mut text = String::new();
    while !samples.is_empty() {
        let end = chunk_end(samples, limit);
        match session.run(&samples[..end], &RunOptions::default()) {
            Ok(result) => {
                let part = result.text.trim();
                if !part.is_empty() {
                    if !text.is_empty() {
                        text.push(' ');
                    }
                    text.push_str(part);
                }
                samples = &samples[end..];
            }
            // Лимит декодера может закончиться раньше лимита аудио.
            Err(
                Error::InputTooLong(_)
                | Error::OutputTruncated { .. }
                | Error::OutputRepetition { .. },
            ) if end > 2 * SAMPLE_RATE => limit = end / 2,
            Err(error) => return Err(error),
        }
    }
    Ok(text)
}

fn chunk_end(samples: &[f32], limit: usize) -> usize {
    if samples.len() <= limit {
        return samples.len();
    }
    // Уравниваем длину фрагментов, чтобы не оставить короткий хвост после последней паузы.
    let target = samples.len() / samples.len().div_ceil(limit);
    let radius = SAMPLE_RATE.min(target / 4);
    let start = target - radius;
    let stop = (target + radius).min(limit);
    let energy = |frame: &[f32; FRAME_SAMPLES]| frame.iter().map(|s| s * s).sum::<f32>();
    samples[start..stop]
        .as_chunks::<FRAME_SAMPLES>()
        .0
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| energy(a).total_cmp(&energy(b)))
        .map_or(target, |(index, _)| {
            start + index * FRAME_SAMPLES + FRAME_SAMPLES / 2
        })
}

#[test]
fn long_recording_splits_in_a_pause_without_a_short_tail() {
    let mut samples = vec![0.4; 90 * SAMPLE_RATE];
    samples[45 * SAMPLE_RATE..45 * SAMPLE_RATE + FRAME_SAMPLES].fill(0.);
    let limit = 81_920 * (SAMPLE_RATE / 1000);
    let end = chunk_end(&samples, limit);
    assert_eq!(end, 45 * SAMPLE_RATE + FRAME_SAMPLES / 2);
    assert_eq!(chunk_end(&samples[end..], limit), samples.len() - end);
}
