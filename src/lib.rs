mod dictionary;
mod editor;
#[cfg(feature = "vulkan")]
mod gpu;
mod revision;
mod speech;
pub use dictionary::Dictionary;
pub use editor::revise;
pub use revision::ResultText;
pub use speech::Whisper;

pub fn initialize_process() {
    use rustix::process::{DumpableBehavior, set_dumpable_behavior};
    set_dumpable_behavior(DumpableBehavior::NotDumpable).expect("Cannot disable crash dumps");
    whisper_rs::install_logging_hooks();
    #[cfg(feature = "vulkan")]
    gpu::run_if_requested();
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    Hold,
    Toggle,
}

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Recording(Shortcut),
    Processing,
    Ready(ResultText),
}

#[derive(Default)]
pub struct Dictation {
    state: State,
}

pub enum Action {
    Start(Shortcut),
    Finish,
    Ignore,
}

#[derive(Debug)]
pub enum Failure {
    Microphone,
    Model,
    Recognition,
    Silence,
}

pub fn process_recording(
    dictionary: &Dictionary,
    recognize: impl FnOnce(&Dictionary) -> Result<String, Failure>,
    revise: impl FnOnce(&str) -> Option<String>,
) -> Result<ResultText, Failure> {
    let raw = recognize(dictionary)?;
    if raw.is_empty() {
        return Err(Failure::Silence);
    }
    Ok(ResultText::prepare(raw, dictionary, revise))
}

impl Dictation {
    pub fn press(&mut self, shortcut: Shortcut) -> Action {
        match (&self.state, shortcut) {
            (State::Recording(Shortcut::Toggle), Shortcut::Toggle) => self.stop(),
            (State::Idle | State::Ready(_), _) => {
                self.state = State::Recording(shortcut);
                Action::Start(shortcut)
            }
            _ => Action::Ignore,
        }
    }

    pub fn release(&mut self, shortcut: Shortcut) -> Action {
        if matches!(self.state, State::Recording(Shortcut::Hold)) && shortcut == Shortcut::Hold {
            self.stop()
        } else {
            Action::Ignore
        }
    }

    fn stop(&mut self) -> Action {
        self.state = State::Processing;
        Action::Finish
    }

    pub fn cancel(&mut self) -> bool {
        if matches!(self.state, State::Recording(_) | State::Processing) {
            self.state = State::Idle;
            return true;
        }
        false
    }

    pub fn display(&mut self, result: ResultText) -> Option<&ResultText> {
        if !matches!(self.state, State::Processing) {
            return None;
        }
        self.state = State::Ready(result);
        self.result()
    }

    pub fn result(&self) -> Option<&ResultText> {
        match &self.state {
            State::Ready(text) => Some(text),
            _ => None,
        }
    }

    pub fn copy(&self, copy: impl FnOnce(&str)) {
        if let Some(result) = self.result() {
            copy(result.text());
        }
    }
}
