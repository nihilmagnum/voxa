use std::time::{Duration, Instant};
use voxa::application::ProcessingStage;

const RECOGNITION_SHARE: f64 = 0.70;
const BEFORE_RESULT: f64 = 0.98;
const TRANSITION: Duration = Duration::from_millis(150);

#[derive(Clone, Copy)]
pub(super) struct Progress {
    started: Instant,
    from: f64,
    target: f64,
    editing_estimate: Option<Duration>,
}

impl Progress {
    pub fn advance(previous: Option<Self>, stage: &ProcessingStage, now: Instant) -> Self {
        let from = previous.map_or(0., |p| p.fraction(now));
        let mut next = Self {
            started: now,
            from,
            target: previous.map_or(0., |p| p.target),
            editing_estimate: None,
        };
        match *stage {
            ProcessingStage::LoadingModel | ProcessingStage::Recognition => {}
            ProcessingStage::Decoding { percent, editing } => {
                let share = if editing { RECOGNITION_SHARE } else { 1. };
                let decoded = share * f64::from(percent) / 100.;
                next.target = decoded.clamp(next.target, BEFORE_RESULT);
            }
            ProcessingStage::Editing { estimate } => {
                next.target = RECOGNITION_SHARE;
                next.editing_estimate = Some(estimate);
            }
            ProcessingStage::Insertion => next.target = BEFORE_RESULT,
        }
        next
    }

    pub fn finish(self, now: Instant) -> Self {
        Self {
            started: now,
            from: self.fraction(now),
            target: 1.,
            editing_estimate: None,
        }
    }

    pub fn fraction(&self, now: Instant) -> f64 {
        let elapsed = now.duration_since(self.started).as_secs_f64();
        let transition = (elapsed / TRANSITION.as_secs_f64()).min(1.);
        let target = self.editing_estimate.map_or(self.target, |estimate| {
            let remaining = (-1.6 * elapsed / estimate.as_secs_f64().max(0.2)).exp();
            BEFORE_RESULT - (BEFORE_RESULT - self.target) * remaining
        });
        self.from + (target - self.from) * transition
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decoding(percent: u8, editing: bool) -> ProcessingStage {
        ProcessingStage::Decoding { percent, editing }
    }

    #[test]
    fn a_cpu_retry_and_a_slow_editor_keep_the_same_bar() {
        let start = Instant::now();
        let elapsed = |seconds| start + Duration::from_secs(seconds);
        let gpu = Progress::advance(None, &decoding(60, true), start);
        let cpu = Progress::advance(Some(gpu), &decoding(0, true), elapsed(1));
        assert!(cpu.fraction(elapsed(3)) >= gpu.fraction(elapsed(1)));
        let recognized = Progress::advance(Some(cpu), &decoding(100, true), elapsed(3));
        assert_eq!(recognized.fraction(elapsed(4)), RECOGNITION_SHARE);
        let editing = Progress::advance(
            Some(recognized),
            &ProcessingStage::Editing {
                estimate: Duration::from_secs(2),
            },
            elapsed(4),
        );
        assert_eq!(editing.fraction(elapsed(4)), RECOGNITION_SHARE);
        assert!(editing.fraction(elapsed(6)) > RECOGNITION_SHARE);
        assert!(editing.fraction(elapsed(60)) < 1.);
        let done = editing.finish(elapsed(60));
        assert_eq!(done.fraction(elapsed(60) + TRANSITION), 1.);
    }

    #[test]
    fn recognition_stops_at_the_last_whisper_update_when_editing_is_off() {
        let start = Instant::now();
        let recognition = Progress::advance(None, &decoding(0, false), start);
        let later = start + Duration::from_secs(5);
        assert_eq!(recognition.fraction(later), 0.);
        let progress = Progress::advance(Some(recognition), &decoding(90, false), later);
        assert_eq!(progress.fraction(later + Duration::from_secs(5)), 0.9);
    }
}
