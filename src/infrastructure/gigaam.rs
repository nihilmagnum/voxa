use super::{Audio, pcm, runtime, speech::VoiceDetector, worker::Worker};
use crate::application::{Failure, Transcription};
use std::{io, path::Path, process::Command};

pub(super) struct GigaAm {
    worker: Worker,
    cpu_retry: Option<Command>,
    vad: VoiceDetector,
}

impl GigaAm {
    pub fn load(executable: &Path, path: &str) -> Result<Self, Failure> {
        let mut command = Command::new(executable.with_file_name("voxa-gigaam"));
        command.arg(path).env_remove("TRANSCRIBE_DUMP_DIR");
        let vad = VoiceDetector::default();
        if cfg!(feature = "vulkan")
            && !runtime::cpu_only()
            && let Ok(worker) = Worker::start(&mut command)
        {
            command.env("VOXA_CPU", "1");
            return Ok(Self {
                worker,
                cpu_retry: Some(command),
                vad,
            });
        }
        let worker = Worker::start(command.env("VOXA_CPU", "1")).map_err(|_| Failure::Model)?;
        Ok(Self {
            worker,
            cpu_retry: None,
            vad,
        })
    }

    pub fn recognize(
        &mut self,
        audio: Audio,
        vad: bool,
        progress: &impl Fn(u8),
    ) -> Result<Transcription, Failure> {
        let mut pcm = audio.audible_bytes();
        if vad && !pcm.is_empty() {
            let range = self.vad.range(&pcm::samples(pcm));
            pcm = pcm.as_chunks::<4>().0[range].as_flattened();
        }
        if pcm.is_empty() {
            return Ok("".into());
        }
        let text = match self.transcribe(pcm) {
            Ok(text) => text,
            Err(_) => {
                let mut command = self.cpu_retry.take().ok_or(Failure::Recognition)?;
                self.worker = Worker::start(&mut command).map_err(|_| Failure::Model)?;
                self.transcribe(pcm).map_err(|_| Failure::Recognition)?
            }
        };
        progress(100);
        Ok(text.as_str().into())
    }

    fn transcribe(&mut self, pcm: &[u8]) -> io::Result<String> {
        self.worker.send(&pcm.len(), pcm)?;
        self.worker.receive()
    }
}
