//! On-disk configuration.
//!
//! The file is written once by the setup wizard and read on every later start,
//! so that a normal run needs no questions and no flags.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};

use bluest::DeviceId;
use serde::{Deserialize, Serialize};

use crate::app::error::ConfigError;

/// Smallest history window the widget will accept, in seconds.
pub const MIN_HISTORY_SECONDS: u32 = 10;
/// Largest history window the widget will accept, in seconds (one hour).
pub const MAX_HISTORY_SECONDS: u32 = 3600;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// The band chosen during setup. Absent until setup has run.
    pub device: Option<Device>,
    pub server: Server,
    pub widget: Widget,
    pub osc: Osc,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Device {
    /// Platform-specific handle for the band. Not portable between computers.
    pub id: DeviceId,
    /// Only used to show a friendly name in the console.
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Server {
    /// Address the widget is served on. Loopback keeps it on this computer.
    pub host: IpAddr,
    pub port: u16,
}

impl Default for Server {
    fn default() -> Self {
        Self {
            host: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 3030,
        }
    }
}

impl Server {
    pub fn socket_addr(&self) -> SocketAddr {
        SocketAddr::new(self.host, self.port)
    }

    /// The URL to paste into an OBS browser source.
    pub fn url(&self) -> String {
        match self.host {
            IpAddr::V4(v4) if v4.is_unspecified() => {
                format!("http://127.0.0.1:{}", self.port)
            }
            IpAddr::V6(v6) if v6.is_unspecified() => format!("http://[::1]:{}", self.port),
            IpAddr::V6(v6) => format!("http://[{v6}]:{}", self.port),
            IpAddr::V4(v4) => format!("http://{v4}:{}", self.port),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Widget {
    /// How much history the graph at the bottom shows.
    pub history_seconds: u32,
    /// Bottom of the range the ring fills across.
    pub min_bpm: u16,
    /// Top of the range the ring fills across.
    pub max_bpm: u16,
    /// After this long without a reading the widget stops showing a number.
    pub stale_after_seconds: u32,
}

impl Default for Widget {
    fn default() -> Self {
        Self {
            history_seconds: 60,
            min_bpm: 50,
            max_bpm: 180,
            stale_after_seconds: 10,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Osc {
    pub enabled: bool,
    /// Where to send to. Loopback means "an application on this computer".
    pub host: IpAddr,
    pub port: u16,
    pub address: String,
}

impl Default for Osc {
    fn default() -> Self {
        Self {
            enabled: false,
            host: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 9000,
            address: "/avatar/parameters/HR".to_string(),
        }
    }
}

impl Osc {
    pub fn target(&self) -> SocketAddr {
        SocketAddr::new(self.host, self.port)
    }
}

impl Config {
    /// Where the configuration lives when the user did not choose a path.
    pub fn default_path() -> Result<PathBuf, ConfigError> {
        let dirs = directories::ProjectDirs::from("", "", "miband-heart-rate")
            .ok_or(ConfigError::NoConfigDirectory)?;
        Ok(dirs.config_dir().join("config.toml"))
    }

    /// Reads the configuration, or returns `None` when the file does not exist.
    pub fn load(path: &Path) -> Result<Option<Self>, ConfigError> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => {
                return Err(ConfigError::Read {
                    path: path.to_path_buf(),
                    source,
                });
            }
        };

        let config: Self = toml::from_str(&text).map_err(|source| ConfigError::Parse {
            path: path.to_path_buf(),
            source,
        })?;
        config.validate()?;
        Ok(Some(config))
    }

    /// Writes the configuration, creating the directory if it is missing.
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        self.validate()?;

        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| ConfigError::Write {
                path: parent.to_path_buf(),
                source,
            })?;
        }

        let text = toml::to_string_pretty(self)?;
        std::fs::write(path, text).map_err(|source| ConfigError::Write {
            path: path.to_path_buf(),
            source,
        })
    }

    /// Rejects values that would produce a broken widget or a silent OSC sink.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.server.port == 0 {
            return Err(ConfigError::Invalid {
                field: "server.port",
                reason: "port 0 would pick a random port nobody can find".into(),
            });
        }

        let history = self.widget.history_seconds;
        if !(MIN_HISTORY_SECONDS..=MAX_HISTORY_SECONDS).contains(&history) {
            return Err(ConfigError::Invalid {
                field: "widget.history_seconds",
                reason: format!(
                    "must be between {MIN_HISTORY_SECONDS} and {MAX_HISTORY_SECONDS}, got {history}"
                ),
            });
        }

        if self.widget.min_bpm >= self.widget.max_bpm {
            return Err(ConfigError::Invalid {
                field: "widget.min_bpm",
                reason: format!(
                    "must be below widget.max_bpm ({}), got {}",
                    self.widget.max_bpm, self.widget.min_bpm
                ),
            });
        }

        if self.widget.stale_after_seconds == 0 {
            return Err(ConfigError::Invalid {
                field: "widget.stale_after_seconds",
                reason: "must be at least 1 second".into(),
            });
        }

        if self.osc.enabled {
            if self.osc.port == 0 {
                return Err(ConfigError::Invalid {
                    field: "osc.port",
                    reason: "port 0 cannot receive anything".into(),
                });
            }
            if !self.osc.address.starts_with('/') {
                return Err(ConfigError::Invalid {
                    field: "osc.address",
                    reason: format!("OSC addresses start with '/', got '{}'", self.osc.address),
                });
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid() {
        Config::default()
            .validate()
            .expect("defaults must validate");
    }

    #[test]
    fn defaults_keep_everything_on_this_computer() {
        let config = Config::default();
        assert!(config.server.host.is_loopback());
        assert!(config.osc.host.is_loopback());
        assert!(!config.osc.enabled);
    }

    #[test]
    fn round_trips_through_toml() {
        let mut config = Config::default();
        config.server.port = 4040;
        config.widget.history_seconds = 120;
        config.osc.enabled = true;
        config.osc.address = "/custom/hr".into();

        let text = toml::to_string_pretty(&config).expect("serialize");
        let parsed: Config = toml::from_str(&text).expect("deserialize");

        assert_eq!(parsed.server.port, 4040);
        assert_eq!(parsed.widget.history_seconds, 120);
        assert!(parsed.osc.enabled);
        assert_eq!(parsed.osc.address, "/custom/hr");
    }

    #[test]
    fn an_empty_file_yields_the_defaults() {
        let parsed: Config = toml::from_str("").expect("empty is valid");
        assert_eq!(parsed.server.port, Config::default().server.port);
        assert!(parsed.device.is_none());
    }

    #[test]
    fn unknown_keys_are_rejected() {
        let err = toml::from_str::<Config>("[server]\nprot = 3030\n");
        assert!(err.is_err(), "typos should not be silently ignored");
    }

    #[test]
    fn rejects_a_history_window_outside_the_allowed_range() {
        let mut config = Config::default();
        config.widget.history_seconds = 5;
        assert!(config.validate().is_err());

        config.widget.history_seconds = MAX_HISTORY_SECONDS + 1;
        assert!(config.validate().is_err());
    }

    #[test]
    fn rejects_an_inverted_bpm_range() {
        let mut config = Config::default();
        config.widget.min_bpm = 200;
        config.widget.max_bpm = 100;
        assert!(config.validate().is_err());
    }

    #[test]
    fn rejects_an_osc_address_without_a_leading_slash() {
        let mut config = Config::default();
        config.osc.enabled = true;
        config.osc.address = "avatar/parameters/HR".into();
        assert!(config.validate().is_err());
    }

    #[test]
    fn ignores_osc_problems_while_osc_is_off() {
        let mut config = Config::default();
        config.osc.enabled = false;
        config.osc.address = "nonsense".into();
        config
            .validate()
            .expect("osc is off, so it cannot break anything");
    }

    #[test]
    fn loading_a_missing_file_is_not_an_error() {
        let path = Path::new("/nonexistent/miband-heart-rate/config.toml");
        assert!(Config::load(path).expect("missing file is fine").is_none());
    }

    #[test]
    fn builds_a_pastable_url() {
        let mut server = Server {
            port: 3030,
            ..Server::default()
        };
        assert_eq!(server.url(), "http://127.0.0.1:3030");

        server.host = IpAddr::V4(Ipv4Addr::UNSPECIFIED);
        assert_eq!(server.url(), "http://127.0.0.1:3030");
    }
}
