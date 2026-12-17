use serde::{Serialize, de::DeserializeOwned};
use std::{
    io::{self, BufRead, BufReader, Write},
    process::{Child, ChildStdout, Command, Stdio},
};

// Ошибки выделения памяти Vulkan могут завершить процесс внутри ggml.
// До ответа рабочего процесса исходная запись остаётся у вызывающей стороны.
pub(super) struct Worker {
    child: Child,
    replies: BufReader<ChildStdout>,
}

impl Worker {
    pub fn start(command: &mut Command) -> io::Result<Self> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let replies = BufReader::new(child.stdout.take().unwrap());
        let mut worker = Self { child, replies };
        let mut ready = String::new();
        worker.replies.read_line(&mut ready)?;
        if ready != "ready\n" {
            return Err(io::Error::other("Speech worker unavailable"));
        }
        Ok(worker)
    }

    pub fn send(&mut self, header: &impl Serialize, audio: &[u8]) -> io::Result<()> {
        let input = self.child.stdin.as_mut().unwrap();
        writeln!(input, "{}", serde_json::to_string(header)?)?;
        input.write_all(audio)
    }

    pub fn receive<T: DeserializeOwned>(&mut self) -> io::Result<T> {
        let mut reply = String::new();
        self.replies.read_line(&mut reply)?;
        Ok(serde_json::from_str(&reply)?)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        super::child::terminate(&mut self.child);
    }
}
