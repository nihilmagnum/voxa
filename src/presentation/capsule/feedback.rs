use crate::presentation::text::{self, Text};
use std::time::Duration;
use voxa::{
    application::InsertionOutcome,
    domain::{EditFailure, ResultText},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Success,
    Warning,
    Copy,
    Copying,
}

pub(super) struct Feedback {
    pub title: Text,
    pub detail: Option<Text>,
    pub kind: Kind,
}

impl Feedback {
    pub fn new(result: &ResultText, outcome: InsertionOutcome) -> Self {
        let detail = if result.needs_ending_review() {
            Some(text::CHECK_END)
        } else {
            result.edit_failure().map(|failure| match failure {
                EditFailure::Timeout => text::PANEL_EDIT_TIMEOUT,
                EditFailure::EmptyResponse => text::PANEL_EMPTY_RESPONSE,
                EditFailure::Rejected => text::PANEL_EDIT_REJECTED,
                EditFailure::KeyChange => text::PANEL_EDIT_SKIPPED,
                _ => text::PANEL_EDIT_FAILED,
            })
        };
        let delivered = if detail.is_some() {
            Kind::Warning
        } else {
            Kind::Success
        };
        let (title, kind) = match outcome {
            InsertionOutcome::Inserted => (text::PANEL_INSERTED, delivered),
            InsertionOutcome::Submitted => (text::PANEL_SUBMITTED, delivered),
            InsertionOutcome::Unconfirmed => (text::UNCONFIRMED, Kind::Warning),
            InsertionOutcome::Manual => (text::PANEL_COPY, Kind::Copy),
        };
        Self {
            title,
            detail,
            kind,
        }
    }

    pub fn copying() -> Self {
        Self {
            title: text::PANEL_COPYING,
            detail: None,
            kind: Kind::Copying,
        }
    }

    pub fn copy_finished(success: bool) -> Self {
        if success {
            Self {
                title: text::COPIED,
                detail: None,
                kind: Kind::Success,
            }
        } else {
            Self {
                title: text::PANEL_COPY_FAILED,
                detail: None,
                kind: Kind::Warning,
            }
        }
    }

    pub fn duration(&self) -> Option<Duration> {
        match self.kind {
            Kind::Copying => None,
            Kind::Copy => Some(Duration::from_secs(5)),
            Kind::Warning => Some(Duration::from_secs(3)),
            Kind::Success => Some(Duration::from_millis(1350)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use voxa::{
        domain::{Dictionary, EditSettings},
        infrastructure::Language,
    };

    #[test]
    fn edit_failure_keeps_the_delivery_status_and_only_manual_copy_is_actionable() {
        let result = ResultText::prepare(
            "Тест".into(),
            Err(EditFailure::Local),
            &Dictionary::default(),
            &EditSettings::default(),
        );
        let inserted = Feedback::new(&result, InsertionOutcome::Inserted);
        assert_eq!(inserted.title.get(Language::Russian), "Вставлено");
        assert_eq!(
            inserted.detail.unwrap().get(Language::Russian),
            "Правка недоступна"
        );
        let pending = Feedback::new(&result, InsertionOutcome::Unconfirmed);
        assert!(pending.kind == Kind::Warning);
        let manual = Feedback::new(&result, InsertionOutcome::Manual);
        assert!(manual.kind == Kind::Copy);
    }
}
