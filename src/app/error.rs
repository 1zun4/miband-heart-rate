//! Error types shared across the application.
//!
//! Every variant carries enough context to explain itself to a person who has
//! never read the source. [`Explain::hint`] turns an error into the "what do I
//! do about it" line that is printed underneath the message.

use std::path::PathBuf;

use miband_heart_rate::{BleError, Explain};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("could not work out where to keep the configuration file")]
    NoConfigDirectory,

    #[error("could not read {path}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("could not write {path}")]
    Write {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("{path} is not valid configuration")]
    Parse {
        path: PathBuf,
        #[source]
        source: toml::de::Error,
    },

    #[error("could not turn the configuration into TOML")]
    Serialize(#[from] toml::ser::Error),

    #[error("{field} is invalid: {reason}")]
    Invalid { field: &'static str, reason: String },
}

impl Explain for ConfigError {
    fn hint(&self) -> Option<String> {
        match self {
            Self::NoConfigDirectory => {
                Some("Pass --config <PATH> to choose the file location yourself.".into())
            }
            Self::Read { path, .. } => Some(format!(
                "Check that you can read {}, or pass --config <PATH>.",
                path.display()
            )),
            Self::Write { path, .. } => Some(format!(
                "Check that you can write to {}, or pass --config <PATH>.",
                path.display()
            )),
            Self::Parse { path, .. } => Some(format!(
                "Fix the file by hand, or delete {} and run the setup again.",
                path.display()
            )),
            Self::Serialize(_) => None,
            Self::Invalid { .. } => {
                Some("Run with --reconfigure to go through the setup again.".into())
            }
        }
    }
}

#[derive(Debug, Error)]
pub enum OscError {
    #[error("the OSC address must start with '/', got '{0}'")]
    BadOscAddress(String),

    #[error("could not open a UDP socket for OSC")]
    Bind(#[source] std::io::Error),

    #[error("could not build the OSC packet")]
    Encode(#[source] rosc::OscError),

    #[error("could not send the OSC packet to {target}")]
    Send {
        target: String,
        #[source]
        source: std::io::Error,
    },
}

impl Explain for OscError {
    fn hint(&self) -> Option<String> {
        match self {
            Self::BadOscAddress(_) => Some("OSC addresses look like /avatar/parameters/HR.".into()),
            Self::Bind(_) => Some("Another program may be holding the socket open.".into()),
            Self::Encode(_) => None,
            Self::Send { .. } => Some(
                "Check that the receiving computer is reachable and listening on that port.".into(),
            ),
        }
    }
}

#[derive(Debug, Error)]
pub enum ServeError {
    #[error("could not listen on {address}")]
    Bind {
        address: String,
        #[source]
        source: std::io::Error,
    },

    #[error("the web server stopped unexpectedly")]
    Serve(#[source] std::io::Error),

    #[error("could not render the widget page")]
    Render(#[from] askama::Error),
}

impl Explain for ServeError {
    fn hint(&self) -> Option<String> {
        match self {
            Self::Bind { address, .. } => Some(format!(
                "Something else is already using {address}. Pass --port <PORT> to pick another one."
            )),
            Self::Serve(_) | Self::Render(_) => None,
        }
    }
}

#[derive(Debug, Error)]
pub enum SetupError {
    #[error("the setup needs an interactive terminal")]
    NotATerminal,

    #[error("setup was cancelled")]
    Cancelled,

    #[error("could not read your answer")]
    Prompt(#[source] dialoguer::Error),

    #[error(transparent)]
    Ble(#[from] BleError),

    #[error(transparent)]
    Config(#[from] ConfigError),
}

impl Explain for SetupError {
    fn hint(&self) -> Option<String> {
        match self {
            Self::NotATerminal => Some(
                "Run it from a terminal once to create the configuration, or write the \
                 configuration file yourself."
                    .into(),
            ),
            Self::Cancelled => None,
            Self::Prompt(_) => None,
            Self::Ble(e) => e.hint(),
            Self::Config(e) => e.hint(),
        }
    }
}

impl From<dialoguer::Error> for SetupError {
    fn from(err: dialoguer::Error) -> Self {
        let dialoguer::Error::IO(io) = &err;
        if io.kind() == std::io::ErrorKind::Interrupted {
            Self::Cancelled
        } else {
            Self::Prompt(err)
        }
    }
}

/// Anything that can stop the program.
#[derive(Debug, Error)]
pub enum AppError {
    #[error(transparent)]
    Config(#[from] ConfigError),

    #[error(transparent)]
    Ble(#[from] BleError),

    #[error(transparent)]
    Osc(#[from] OscError),

    #[error(transparent)]
    Serve(#[from] ServeError),

    #[error(transparent)]
    Setup(#[from] SetupError),
}

impl Explain for AppError {
    fn hint(&self) -> Option<String> {
        match self {
            Self::Config(e) => e.hint(),
            Self::Ble(e) => e.hint(),
            Self::Osc(e) => e.hint(),
            Self::Serve(e) => e.hint(),
            Self::Setup(e) => e.hint(),
        }
    }
}
