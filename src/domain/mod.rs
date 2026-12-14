mod dictation;
mod dictionary;
mod revision;

pub use dictation::{Action, Capture, Delivery, Dictation, Shortcut};
pub use dictionary::Dictionary;
pub(crate) use revision::CORRECTIONS;
pub use revision::{ResultText, ReviewReason};
