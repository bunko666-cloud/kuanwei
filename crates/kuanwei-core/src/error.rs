use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KwError(pub String);

impl KwError {
    pub fn new<S: Into<String>>(msg: S) -> Self {
        Self(msg.into())
    }
}

impl fmt::Display for KwError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for KwError {}

pub type KwResult<T> = Result<T, KwError>;
