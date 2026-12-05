//! Command line arguments.
//!
//! Flags exist so an already-configured install can be tweaked or scripted.
//! A first run needs none of them.

use std::net::IpAddr;
use std::path::PathBuf;

use clap::{ArgAction, Parser};

use crate::app::config::Config;

#[derive(Debug, Parser)]
#[command(
    name = "miband-heart-rate",
    version,
    about = "Shows your Mi Band's heart rate as a browser overlay and sends it over OSC.",
    long_about = None,
)]
pub struct Cli {
    /// Go through the guided setup again
    #[arg(long)]
    pub reconfigure: bool,

    /// Show made-up readings instead of connecting to a band
    #[arg(long)]
    pub simulate: bool,

    /// Read and write settings somewhere other than the usual place
    #[arg(long, value_name = "FILE")]
    pub config: Option<PathBuf>,

    /// Print where the settings are kept, then exit
    #[arg(long)]
    pub print_config_path: bool,

    /// Address to serve the widget on
    #[arg(long, value_name = "ADDRESS")]
    pub host: Option<IpAddr>,

    /// Port to serve the widget on
    #[arg(long, value_name = "PORT", alias = "http-port")]
    pub port: Option<u16>,

    /// Seconds of history the graph shows
    #[arg(long, value_name = "SECONDS")]
    pub history: Option<u32>,

    /// Send readings over OSC
    #[arg(long)]
    pub osc: bool,

    /// Do not send readings over OSC
    #[arg(long, conflicts_with = "osc")]
    pub no_osc: bool,

    /// Where to send OSC to
    #[arg(long, value_name = "ADDRESS", alias = "osc-ip")]
    pub osc_host: Option<IpAddr>,

    /// Which port to send OSC to
    #[arg(long, value_name = "PORT")]
    pub osc_port: Option<u16>,

    /// Which OSC address to send on
    #[arg(long, value_name = "PATH")]
    pub osc_address: Option<String>,

    /// Show more about what is happening; repeat for even more
    #[arg(short, long, action = ArgAction::Count)]
    pub verbose: u8,
}

impl Cli {
    /// Applies the flags on top of the saved settings.
    ///
    /// Flags never change the file; they only affect the run they were given
    /// to, so a one-off `--port` cannot quietly become permanent.
    pub fn overlay(&self, config: &mut Config) {
        if let Some(host) = self.host {
            config.server.host = host;
        }
        if let Some(port) = self.port {
            config.server.port = port;
        }
        if let Some(history) = self.history {
            config.widget.history_seconds = history;
        }

        if self.osc {
            config.osc.enabled = true;
        }
        if self.no_osc {
            config.osc.enabled = false;
        }
        if let Some(host) = self.osc_host {
            config.osc.host = host;
            config.osc.enabled = !self.no_osc;
        }
        if let Some(port) = self.osc_port {
            config.osc.port = port;
        }
        if let Some(address) = &self.osc_address {
            config.osc.address = address.clone();
        }
    }

    /// The `tracing` filter matching how chatty the user asked for.
    pub fn log_filter(&self) -> &'static str {
        match self.verbose {
            0 => "miband_heart_rate=warn",
            1 => "miband_heart_rate=info",
            2 => "miband_heart_rate=debug",
            _ => "debug",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::net::Ipv4Addr;

    fn parse(args: &[&str]) -> Cli {
        let mut argv = vec!["miband-heart-rate"];
        argv.extend_from_slice(args);
        Cli::try_parse_from(argv).expect("valid arguments")
    }

    #[test]
    fn no_arguments_means_a_normal_run() {
        let cli = parse(&[]);
        assert!(!cli.reconfigure);
        assert!(!cli.simulate);
        assert!(!cli.osc && !cli.no_osc);
        assert_eq!(cli.verbose, 0);
    }

    #[test]
    fn flags_do_not_touch_settings_they_were_not_given_for() {
        let mut config = Config::default();
        config.server.port = 9999;

        parse(&["--history", "120"]).overlay(&mut config);

        assert_eq!(config.server.port, 9999, "the port was not asked about");
        assert_eq!(config.widget.history_seconds, 120);
    }

    #[test]
    fn overrides_the_server_address() {
        let mut config = Config::default();
        parse(&["--host", "0.0.0.0", "--port", "8080"]).overlay(&mut config);

        assert_eq!(config.server.host, IpAddr::V4(Ipv4Addr::UNSPECIFIED));
        assert_eq!(config.server.port, 8080);
    }

    #[test]
    fn keeps_working_with_the_old_flag_names() {
        let mut config = Config::default();
        parse(&["--http-port", "4000", "--osc-ip", "192.168.1.50"]).overlay(&mut config);

        assert_eq!(config.server.port, 4000);
        assert_eq!(config.osc.host, IpAddr::V4(Ipv4Addr::new(192, 168, 1, 50)));
    }

    #[test]
    fn naming_an_osc_target_turns_osc_on() {
        let mut config = Config::default();
        assert!(!config.osc.enabled);

        parse(&["--osc-host", "127.0.0.1"]).overlay(&mut config);
        assert!(config.osc.enabled);
    }

    #[test]
    fn osc_can_be_turned_off_for_one_run() {
        let mut config = Config::default();
        config.osc.enabled = true;

        parse(&["--no-osc"]).overlay(&mut config);
        assert!(!config.osc.enabled);
    }

    #[test]
    fn osc_cannot_be_turned_on_and_off_at_once() {
        assert!(Cli::try_parse_from(["miband-heart-rate", "--osc", "--no-osc"]).is_err());
    }

    #[test]
    fn verbosity_stacks() {
        assert_eq!(parse(&[]).log_filter(), "miband_heart_rate=warn");
        assert_eq!(parse(&["-v"]).log_filter(), "miband_heart_rate=info");
        assert_eq!(parse(&["-vv"]).log_filter(), "miband_heart_rate=debug");
        assert_eq!(parse(&["-vvv"]).log_filter(), "debug");
    }

    #[test]
    fn rejects_a_port_that_is_not_a_number() {
        assert!(Cli::try_parse_from(["miband-heart-rate", "--port", "http"]).is_err());
    }

    #[test]
    fn rejects_an_address_that_is_not_an_address() {
        assert!(Cli::try_parse_from(["miband-heart-rate", "--host", "localhost"]).is_err());
    }
}
