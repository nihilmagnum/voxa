use super::ResultText;
use std::mem;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shortcut {
    Hold,
    Toggle,
}

pub struct Capture<Recording, Field> {
    pub recording: Recording,
    pub target: Option<Field>,
}

#[derive(PartialEq, Eq)]
enum RecordingControl {
    Shortcut(Shortcut),
    Manual,
    ShortcutLost,
}

#[derive(Default)]
enum State<Recording, Field> {
    #[default]
    Idle,
    Capturing {
        confirmed: bool,
        control: RecordingControl,
        capture: Capture<Recording, Field>,
    },
    Finishing(Capture<Recording, Field>),
    Processing(Option<Field>),
}

pub struct Dictation<Recording, Field> {
    state: State<Recording, Field>,
    result: Option<ResultText>,
}

impl<R, F> Default for Dictation<R, F> {
    fn default() -> Self {
        Self {
            state: State::Idle,
            result: None,
        }
    }
}

pub struct Delivery<'a, Field> {
    pub result: &'a ResultText,
    pub target: Option<Field>,
}

pub enum Action {
    Connecting,
    Recording { interrupted: bool },
    Cancelled,
    ResultDeleted,
    Finish,
    Ignore,
}

impl<R, F> Dictation<R, F> {
    pub fn press<E>(
        &mut self,
        shortcut: Shortcut,
        start: impl FnOnce() -> Result<Capture<R, F>, E>,
    ) -> Result<Action, E> {
        if shortcut == Shortcut::Toggle && !matches!(self.state, State::Idle) {
            return Ok(self.stop(RecordingControl::Shortcut(shortcut)));
        }
        self.start(RecordingControl::Shortcut(shortcut), start)
    }

    pub fn start_manually<E>(
        &mut self,
        record: impl FnOnce() -> Result<R, E>,
    ) -> Result<Action, E> {
        self.start(RecordingControl::Manual, || {
            record().map(|recording| Capture {
                recording,
                target: None,
            })
        })
    }

    fn start<E>(
        &mut self,
        control: RecordingControl,
        capture: impl FnOnce() -> Result<Capture<R, F>, E>,
    ) -> Result<Action, E> {
        if !matches!(self.state, State::Idle) {
            return Ok(Action::Ignore);
        }
        self.state = State::Capturing {
            confirmed: false,
            control,
            capture: capture()?,
        };
        Ok(Action::Connecting)
    }

    pub fn pending_input(&self) -> Option<&R> {
        match &self.state {
            State::Capturing {
                confirmed: false,
                capture,
                ..
            } => Some(&capture.recording),
            _ => None,
        }
    }

    pub fn confirm_input(&mut self) -> Action {
        let State::Capturing {
            confirmed, control, ..
        } = &mut self.state
        else {
            return Action::Ignore;
        };
        if *confirmed {
            return Action::Ignore;
        }
        *confirmed = true;
        self.result = None;
        Action::Recording {
            interrupted: *control == RecordingControl::ShortcutLost,
        }
    }

    pub fn release(&mut self, shortcut: Shortcut) -> Action {
        match shortcut {
            Shortcut::Hold => self.stop(RecordingControl::Shortcut(shortcut)),
            Shortcut::Toggle => Action::Ignore,
        }
    }

    fn stop(&mut self, trigger: RecordingControl) -> Action {
        match mem::take(&mut self.state) {
            State::Capturing {
                confirmed,
                control,
                mut capture,
            } if control == trigger || trigger == RecordingControl::Manual => {
                if !confirmed {
                    return Action::Cancelled;
                }
                if trigger == RecordingControl::Manual {
                    capture.target = None;
                }
                self.state = State::Finishing(capture);
                Action::Finish
            }
            unchanged => {
                self.state = unchanged;
                Action::Ignore
            }
        }
    }

    pub fn shortcuts_lost(&mut self) -> bool {
        if let State::Capturing { control, .. } = &mut self.state
            && matches!(control, RecordingControl::Shortcut(_))
        {
            *control = RecordingControl::ShortcutLost;
            return true;
        }
        false
    }

    pub fn finish_manually(&mut self) -> Action {
        self.stop(RecordingControl::Manual)
    }

    pub fn confirm_recording(&mut self) -> Action {
        match self.state {
            State::Capturing {
                control: RecordingControl::Shortcut(shortcut),
                ..
            } => self.stop(RecordingControl::Shortcut(shortcut)),
            _ => self.finish_manually(),
        }
    }

    pub fn cancel(&mut self) -> Action {
        if !matches!(self.state, State::Capturing { .. } | State::Finishing(_)) {
            return Action::Ignore;
        }
        self.state = State::Idle;
        Action::Cancelled
    }

    pub fn begin_processing(&mut self) -> Option<R> {
        match mem::take(&mut self.state) {
            State::Finishing(capture) => {
                self.state = State::Processing(capture.target);
                Some(capture.recording)
            }
            unchanged => {
                self.state = unchanged;
                None
            }
        }
    }

    pub fn complete(&mut self, result: ResultText) -> Option<Delivery<'_, F>> {
        let State::Processing(target) = &mut self.state else {
            return None;
        };
        let target = target.take().filter(|_| result.may_insert());
        self.state = State::Idle;
        Some(Delivery {
            result: self.result.insert(result),
            target,
        })
    }

    pub fn failed(&mut self) {
        self.state = State::Idle;
    }

    pub fn result(&self) -> Option<&ResultText> {
        self.result.as_ref()
    }

    pub fn delete_result(&mut self) -> Action {
        if matches!(self.state, State::Idle) && self.result.take().is_some() {
            Action::ResultDeleted
        } else {
            Action::Ignore
        }
    }
}
