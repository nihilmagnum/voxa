use crate::application::InsertionOutcome;
use async_lock::{Mutex, MutexGuard};
use gtk::{
    gio::{self, Subprocess, SubprocessFlags, prelude::*},
    glib,
};
use std::time::Duration;

pub struct Clipboard {
    _guard: MutexGuard<'static, ()>,
}

impl Clipboard {
    pub async fn acquire() -> Option<Self> {
        static CLIPBOARD: Mutex<()> = Mutex::new(());
        let guard = glib::future_with_timeout(Duration::from_secs(2), CLIPBOARD.lock())
            .await
            .ok()?;
        Some(Self { _guard: guard })
    }

    pub async fn copy(&self, text: &str) -> bool {
        let args = [text.len().to_string(), "--copy".to_owned()];
        let Some(helper) = InputHelper::start(include_str!("../paste.py"), &args) else {
            return false;
        };
        let data = glib::Bytes::from(text.as_bytes());
        helper.0.communicate_future(Some(&data)).await.is_ok() && helper.0.is_successful()
    }
}

#[derive(PartialEq, Eq)]
pub(super) enum HelperSignal {
    Unavailable,
    Ready,
    Terminal,
    Offered,
    Rejected,
    Submitted,
    RestoreFailed,
}

pub(super) struct InputHelper(Subprocess);

impl InputHelper {
    pub(super) fn start(script: &str, args: &[String]) -> Option<Self> {
        let mut command = vec!["/usr/bin/python3", "-I", "-c", script];
        command.extend(args.iter().map(String::as_str));
        let argv = command.iter().map(|arg| arg.as_ref()).collect::<Vec<_>>();
        Subprocess::newv(
            &argv,
            SubprocessFlags::STDIN_PIPE | SubprocessFlags::STDOUT_PIPE,
        )
        .ok()
        .map(Self)
    }

    pub(super) async fn signal(&self) -> Option<HelperSignal> {
        let signal = self
            .0
            .stdout_pipe()?
            .read_bytes_future(1, glib::Priority::DEFAULT)
            .await
            .ok()?;
        match signal.as_ref() {
            b"-" => Some(HelperSignal::Unavailable),
            b"+" => Some(HelperSignal::Ready),
            b"T" => Some(HelperSignal::Terminal),
            b"?" => Some(HelperSignal::Offered),
            b"N" => Some(HelperSignal::Rejected),
            b"S" => Some(HelperSignal::Submitted),
            b"R" => Some(HelperSignal::RestoreFailed),
            _ => None,
        }
    }

    pub(super) async fn send(&self, data: glib::Bytes) -> Option<()> {
        let (_, _, error) = self
            .0
            .stdin_pipe()?
            .write_all_future(data, glib::Priority::DEFAULT)
            .await
            .ok()?;
        error.is_none().then_some(())
    }

    pub(super) async fn authorize_paste(&self) -> bool {
        self.send(glib::Bytes::from_static(b"+")).await.is_some()
    }

    pub(super) async fn commit(&self, data: Option<glib::Bytes>) -> InsertionOutcome {
        let sent = match data {
            Some(data) => self.send(data).await.is_some(),
            None => false,
        };
        self.close_input();
        if sent {
            self.outcome().await
        } else {
            InsertionOutcome::Manual
        }
    }

    pub(super) async fn outcome(&self) -> InsertionOutcome {
        match self.signal().await {
            Some(HelperSignal::Submitted) => InsertionOutcome::Submitted,
            Some(HelperSignal::Rejected | HelperSignal::RestoreFailed) => InsertionOutcome::Manual,
            _ => InsertionOutcome::Unconfirmed,
        }
    }

    pub(super) async fn restoration_failed(&self, submitted: bool) -> bool {
        if self.0.wait_future().await.is_err() || !self.0.has_exited() {
            return submitted;
        }
        match self.0.exit_status() {
            0 | 1 => false,
            2 => true,
            _ => submitted,
        }
    }

    pub(super) fn close_input(&self) {
        if let Some(pipe) = self.0.stdin_pipe() {
            let _ = pipe.close(gio::Cancellable::NONE);
        }
    }
}

impl Drop for InputHelper {
    fn drop(&mut self) {
        self.close_input();
    }
}

#[test]
fn losing_the_reply_after_sending_text_does_not_request_a_second_paste() {
    glib::MainContext::new().block_on(async {
        let helper = InputHelper::start("import sys; sys.stdin.buffer.read()", &[]).unwrap();
        let text = glib::Bytes::from_static(b"probe");
        assert_eq!(
            helper.commit(Some(text)).await,
            InsertionOutcome::Unconfirmed
        );
    });
}
