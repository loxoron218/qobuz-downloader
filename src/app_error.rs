//! Top-level application error type shared across modules.

use std::{
    error::Error,
    fmt::{Display, Formatter, Result as FmtResult},
    io::Error as IoError,
};

use {
    oo7::Error as KeyringError, qobuz_api::errors::QobuzApiError, serde_json::Error as SerdeError,
};

/// Application-level error type.
#[derive(Debug)]
pub enum AppError {
    /// API library error.
    Api(QobuzApiError),
    /// Keyring access error.
    Keyring(Box<KeyringError>),
    /// Settings file I/O error.
    Settings(IoError),
    /// Settings JSON parse error.
    SettingsParse(SerdeError),
    /// Download-specific error.
    Download {
        /// Error description.
        message: String,
        /// Whether the download was cancelled by the user.
        cancelled: bool,
    },
    /// Operation requires authentication.
    NotAuthenticated,
}

impl Display for AppError {
    /// Formats the error for reporting.
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        match self {
            Self::Api(error) => write!(f, "API error: {error}"),
            Self::Keyring(error) => write!(f, "Keyring error: {error}"),
            Self::Settings(error) => write!(f, "Settings I/O error: {error}"),
            Self::SettingsParse(error) => write!(f, "Settings parse error: {error}"),
            Self::Download { message, .. } => write!(f, "Download error: {message}"),
            Self::NotAuthenticated => write!(f, "Not authenticated"),
        }
    }
}

impl Error for AppError {
    /// Returns the underlying cause, if any.
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Api(error) => Some(error),
            Self::Keyring(error) => Some(error.as_ref()),
            Self::Settings(error) => Some(error),
            Self::SettingsParse(error) => Some(error),
            Self::Download { .. } | Self::NotAuthenticated => None,
        }
    }

    /// Deprecated description hook; kept for the denied missing-method lint.
    fn description(&self) -> &'static str {
        "app error"
    }

    /// Deprecated cause hook; forwards to `source`.
    fn cause(&self) -> Option<&dyn Error> {
        self.source()
    }
}

impl From<QobuzApiError> for AppError {
    /// Wraps an API library failure.
    fn from(error: QobuzApiError) -> Self {
        Self::Api(error)
    }
}

impl From<IoError> for AppError {
    /// Wraps a settings file I/O failure.
    fn from(error: IoError) -> Self {
        Self::Settings(error)
    }
}

impl From<SerdeError> for AppError {
    /// Wraps a settings JSON parse failure.
    fn from(error: SerdeError) -> Self {
        Self::SettingsParse(error)
    }
}
