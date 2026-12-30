//! One error type for the whole engine: what happened, and what to do about it.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum Code {
    Locked,
    Invalid,
    NotFound,
    Conflict,
    Denied,
    Unreachable,
    Timeout,
    AuthFailed,
    Tls,
    HostKeyChanged,
    Algorithms,
    /// The device answered with an error.
    Refused,
    Busy,
    Cancelled,
    Internal,
}

impl Code {
    /// A few words for a list of failures.
    pub fn label(self) -> &'static str {
        match self {
            Self::AuthFailed => "rejected the login",
            Self::Unreachable | Self::Timeout => "unreachable",
            Self::Algorithms => "with SSH too old",
            Self::HostKeyChanged => "with a changed identity",
            Self::Denied | Self::Refused => "refused",
            Self::Invalid | Self::NotFound => "not set up",
            _ => "with other errors",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS, thiserror::Error)]
#[serde(rename_all = "camelCase")]
#[error("{message}")]
#[ts(rename = "Failure")]
pub struct Error {
    pub code: Code,
    pub message: String,
    /// What the person can do next.
    pub hint: Option<String>,
    /// Technical detail for a support case. Never contains secrets.
    pub detail: Option<String>,
    /// Finds the entry in PRISM's log. Only errors that should never happen have one.
    pub reference: Option<String>,
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    pub fn new(code: Code, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), hint: None, detail: None, reference: None }
    }
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(Code::Invalid, message)
    }
    pub fn denied(message: impl Into<String>) -> Self {
        Self::new(Code::Denied, message)
    }
    pub fn missing(what: &str) -> Self {
        Self::new(Code::NotFound, format!("That {what} no longer exists."))
    }
    pub fn internal(detail: impl ToString) -> Self {
        Self::new(Code::Internal, "Something went wrong inside PRISM.").detail(detail)
    }
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
    pub fn detail(mut self, detail: impl ToString) -> Self {
        self.detail = Some(detail.to_string());
        self
    }

    /// Write what should never happen to the log, and leave people something to find it by.
    pub(crate) fn noted(mut self, during: &str) -> Self {
        if self.code == Code::Internal && self.reference.is_none() {
            let reference = format!("{:08x}", rand::random::<u32>());
            tracing::error!(%reference, during, detail = self.detail.as_deref(), "{}", self.message);
            self.reference = Some(reference);
        }
        self
    }
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        match e {
            rusqlite::Error::QueryReturnedNoRows => Self::missing("record"),
            rusqlite::Error::SqliteFailure(f, _)
                if f.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                Self::new(Code::Conflict, "Something with that name already exists.").detail(e)
            }
            e => Self::new(Code::Internal, "The local database reported an error.").detail(e),
        }
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Self::new(Code::Invalid, "The data was not in the expected form.").detail(e)
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::new(Code::Internal, "A file could not be read or written.").detail(e)
    }
}

impl From<tokio::task::JoinError> for Error {
    fn from(e: tokio::task::JoinError) -> Self {
        Self::internal(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<u8>>>);

    impl Write for Log {
        fn write(&mut self, text: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().write(text)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn people_and_the_log_get_the_same_reference() {
        let log = Log::default();
        let writer = log.clone();
        let subscriber = tracing_subscriber::fmt().with_writer(move || writer.clone()).finish();
        let (unexpected, expected) = tracing::subscriber::with_default(subscriber, || {
            let e = Error::internal("the disk is full").noted("devices.list");
            // Passed on through another layer, it stays the same event.
            (e.noted("somewhere else"), Error::missing("device").noted("devices.get"))
        });
        let text = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
        let reference = unexpected.reference.expect("a reference");
        assert_eq!(reference.len(), 8);
        assert_eq!(text.lines().count(), 1, "{text}");
        assert!(text.contains(&reference) && text.contains("the disk is full"), "{text}");
        assert!(text.contains("devices.list"), "{text}");
        assert_eq!(expected.reference, None, "what people can cause is not an event");
    }
}
