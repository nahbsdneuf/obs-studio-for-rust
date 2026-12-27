//! Error type shared by the core runtime, plugins and frontends.

use std::fmt;

#[derive(Debug)]
pub enum ObsError {
    SourceNotFound(String),
    SourceExists(String),
    UnknownSourceType(String),
    UnknownFilter(String),
    UnknownTransition(String),
    UnknownService(String),
    UnknownEncoder(String),
    UnknownOutput(String),
    OutputNotFound(String),
    InvalidSettings(String),
    Encoding(String),
    /// Bad input text, for example invalid JSON in a profile or collection.
    Parse(String),
    Io(std::io::Error),
}

impl fmt::Display for ObsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ObsError::SourceNotFound(name) => write!(f, "source not found: {name}"),
            ObsError::SourceExists(name) => write!(f, "source already exists: {name}"),
            ObsError::UnknownSourceType(id) => write!(f, "unknown source type: {id}"),
            ObsError::UnknownFilter(id) => write!(f, "unknown filter: {id}"),
            ObsError::UnknownTransition(id) => write!(f, "unknown transition: {id}"),
            ObsError::UnknownService(id) => write!(f, "unknown service: {id}"),
            ObsError::UnknownEncoder(id) => write!(f, "unknown encoder: {id}"),
            ObsError::UnknownOutput(id) => write!(f, "unknown output: {id}"),
            ObsError::OutputNotFound(name) => write!(f, "output not found: {name}"),
            ObsError::InvalidSettings(msg) => write!(f, "invalid settings: {msg}"),
            ObsError::Encoding(msg) => write!(f, "encoding error: {msg}"),
            ObsError::Parse(msg) => write!(f, "parse error: {msg}"),
            ObsError::Io(err) => write!(f, "I/O error: {err}"),
        }
    }
}

impl std::error::Error for ObsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ObsError::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<std::io::Error> for ObsError {
    fn from(err: std::io::Error) -> Self {
        ObsError::Io(err)
    }
}

pub type Result<T> = std::result::Result<T, ObsError>;
