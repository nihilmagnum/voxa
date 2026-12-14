use super::Audio;
use std::{
    io::{self, Read},
    process::{Child, Command, Stdio},
    thread::{self, JoinHandle},
};

pub struct Microphone {
    child: Child,
    first_sample: async_channel::Receiver<()>,
    reader: Option<JoinHandle<io::Result<Vec<u8>>>>,
}

impl Microphone {
    pub fn start() -> io::Result<Self> {
        Self::spawn(Command::new("parecord").args([
            "--raw",
            "--format=float32le",
            &format!("--rate={}", Audio::RATE),
            "--channels=1",
            "--latency-msec=30",
            "--client-name=Voxa",
        ]))
    }

    fn spawn(command: &mut Command) -> io::Result<Self> {
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut stream = child.stdout.take().unwrap();
        let (ready, first_sample) = async_channel::bounded(1);
        let reader = thread::spawn(move || {
            let mut audio = vec![0; size_of::<f32>()];
            stream.read_exact(&mut audio)?;
            let _ = ready.try_send(());
            stream.read_to_end(&mut audio)?;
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
fn a_process_that_exits_before_sending_audio_does_not_confirm_recording() {
    let microphone = Microphone::spawn(&mut Command::new("false")).unwrap();
    assert!(futures_lite::future::block_on(microphone.wait_for_audio()).is_err());
}
