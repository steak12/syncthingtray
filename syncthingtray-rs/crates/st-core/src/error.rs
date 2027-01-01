//! Error type shared by the client, the state and the integration helpers.

use std::fmt;

pub type Result<T> = std::result::Result<T, Error>;

/// Everything that can go wrong in `st-core`.
#[derive(Debug)]
pub enum Error {
    /// Syncthing answered with a non-success HTTP status.
    Http {
        status: u16,
        url: String,
        body: String,
    },
    /// The request could not be sent or the response was cut off.
    Transport(reqwest::Error),
    /// Syncthing answered with something that is not the expected JSON.
    Json { url: String, message: String },
    /// The configured base URL is not a valid HTTP(S) URL.
    Url(String),
    /// The HTTPS certificate of Syncthing could not be read or parsed.
    Tls(String),
    /// File system problem (settings, autostart, ...).
    Io(std::io::Error),
    /// Settings file could not be read or written.
    Settings(String),
    /// Starting or stopping the Syncthing process failed.
    Launcher(String),
}

impl Error {
    /// HTTP status code when Syncthing answered.
    pub fn status(&self) -> Option<u16> {
        match self {
            Error::Http { status, .. } => Some(*status),
            _ => None,
        }
    }

    /// True when Syncthing rejected the API key or the credentials.
    pub fn is_unauthorized(&self) -> bool {
        matches!(self.status(), Some(401 | 403))
    }

    /// True when the route does not exist (for example a v1 route on a v2 server).
    pub fn is_not_found(&self) -> bool {
        self.status() == Some(404)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Http { status, url, body } => {
                if body.is_empty() {
                    write!(f, "HTTP {status} for {url}")
                } else {
                    write!(f, "HTTP {status} for {url}: {body}")
                }
            }
            Error::Transport(err) => write!(f, "request failed: {err}"),
            Error::Json { url, message } => write!(f, "invalid JSON from {url}: {message}"),
            Error::Url(url) => write!(f, "invalid Syncthing URL: {url}"),
            Error::Tls(message) => write!(f, "TLS error: {message}"),
            Error::Io(err) => write!(f, "I/O error: {err}"),
            Error::Settings(message) => write!(f, "settings error: {message}"),
            Error::Launcher(message) => write!(f, "Syncthing launcher error: {message}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Transport(err) => Some(err),
            Error::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<reqwest::Error> for Error {
    fn from(err: reqwest::Error) -> Self {
        Error::Transport(err)
    }
}

impl From<std::io::Error> for Error {
    fn from(err: std::io::Error) -> Self {
        Error::Io(err)
    }
}
