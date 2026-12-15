use super::Audio;
use std::{
    io::{self, Read},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    thread::{self, JoinHandle},
};

#[derive(Clone, Default)]
pub struct MicrophoneLevel(Arc<AtomicU32>);

impl MicrophoneLevel {
    pub fn take_peak(&self) -> f32 {
        f32::from_bits(self.0.swap(0, Ordering::Relaxed))
    }

    fn observe(&self, pcm: &[u8]) {
        let (samples, _) = pcm.as_chunks::<4>();
        let peak = samples
            .iter()
            .map(|bytes| f32::from_le_bytes(*bytes).abs())
            .fold(0., f32::max);
        self.0.fetch_max(peak.min(1.).to_bits(), Ordering::Relaxed);
    }
}

pub struct Microphone {
    child: Child,
    first_sample: async_channel::Receiver<()>,
    reader: Option<JoinHandle<io::Result<Vec<u8>>>>,
}

impl Microphone {
    pub fn start(level: MicrophoneLevel) -> io::Result<Self> {
        Self::spawn(
            Command::new("parecord").args([
                "--raw",
                "--format=float32le",
                &format!("--rate={}", Audio::RATE),
                "--channels=1",
                "--latency-msec=30",
                "--client-name=Voxa",
            ]),
            level,
        )
    }

    fn spawn(command: &mut Command, level: MicrophoneLevel) -> io::Result<Self> {
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut stream = child.stdout.take().unwrap();
        let (ready, first_sample) = async_channel::bounded(1);
        level.take_peak();
        let reader = thread::spawn(move || {
            let mut audio = vec![0; size_of::<f32>()];
            stream.read_exact(&mut audio)?;
            let _ = ready.try_send(());
            let mut chunk = [0; 4096];
            let mut measured = 0;
            loop {
                let count = match stream.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(count) => count,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) => return Err(error),
                };
                audio.extend_from_slice(&chunk[..count]);
                let end = audio.len() / 4 * 4;
                level.observe(&audio[measured..end]);
                measured = end;
            }
            Ok(audio)
        });
        Ok(Self {
            child,
            first_sample,
            reader: Some(reader),
        })
    }

    pub async fn wait_for_audio(&self) -> io::Result<()> {
        self.first_sample
            .recv()
            .await
            .map_err(|_| io::Error::other("Microphone failed to start"))
    }

    pub fn finish(mut self) -> io::Result<Audio> {
        if self.child.try_wait()?.is_some() {
            return Err(io::Error::other("Microphone disconnected"));
        }
        self.child.kill()?;
        self.reader
            .take()
            .unwrap()
            .join()
            .map_err(|_| io::Error::other("Audio capture failed"))?
            .map(Audio::from_pcm)
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        super::child::terminate(&mut self.child);
    }
}

#[test]
fn meter_keeps_the_loudest_sample_until_the_next_frame() {
    let level = MicrophoneLevel::default();
    level.observe(&(-0.75_f32).to_le_bytes());
    level.observe(&0.25_f32.to_le_bytes());
    assert_eq!(level.take_peak(), 0.75);
    assert_eq!(level.take_peak(), 0.);
}

#[test]
fn a_process_that_exits_before_sending_audio_does_not_confirm_recording() {
    let microphone =
        Microphone::spawn(&mut Command::new("false"), MicrophoneLevel::default()).unwrap();
    assert!(futures_lite::future::block_on(microphone.wait_for_audio()).is_err());
}
