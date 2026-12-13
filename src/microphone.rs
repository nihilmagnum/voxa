use std::{
    io::{self, Read},
    process::{Child, Command, Stdio},
    thread::{self, JoinHandle},
};

pub struct Microphone {
    child: Child,
    reader: Option<JoinHandle<io::Result<Vec<u8>>>>,
}

impl Microphone {
    pub fn start() -> io::Result<Self> {
        let mut child = Command::new("parecord")
            .args([
                "--raw",
                "--format=float32le",
                "--rate=16000",
                "--channels=1",
                "--latency-msec=30",
                "--client-name=Voxa",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut stream = child.stdout.take().unwrap();
        let reader = thread::spawn(move || {
            let mut audio = Vec::new();
            stream.read_to_end(&mut audio)?;
            Ok(audio)
        });
        Ok(Self {
            child,
            reader: Some(reader),
        })
    }

    pub fn finish(mut self) -> io::Result<Vec<u8>> {
        if self.child.try_wait()?.is_some() {
            return Err(io::Error::other("Microphone disconnected"));
        }
        self.child.kill()?;
        self.reader
            .take()
            .unwrap()
            .join()
            .map_err(|_| io::Error::other("Audio capture failed"))?
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
