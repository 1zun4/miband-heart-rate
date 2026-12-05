//! The guided first run.
//!
//! It asks as little as possible: the things it can work out for itself, it
//! works out for itself.

use std::net::SocketAddr;
use std::time::Duration;

use bluest::Adapter;
use dialoguer::theme::ColorfulTheme;
use dialoguer::{Confirm, Input, Select};
use miband_heart_rate::{self as ble, Pairing};
use tokio::net::TcpListener;

use crate::app::config::{Config, Device};
use crate::app::error::SetupError;
use crate::app::ui;

const STEPS: usize = 4;
/// A band that is sharing sends a reading every second or so.
const READING_TIMEOUT: Duration = Duration::from_secs(30);

/// Runs the setup and returns settings ready to be saved.
pub async fn run(adapter: &Adapter, base: Config) -> Result<Config, SetupError> {
    if !console::Term::stdout().is_term() {
        return Err(SetupError::NotATerminal);
    }

    let theme = ColorfulTheme::default();
    let mut config = base;

    ui::heading("Setup");
    ui::detail("This runs once. Everything is saved when it finishes.");

    let device = find_band(adapter, &theme).await?;
    let bpm = check_reading(adapter, &device, &theme).await?;
    ui::detail(format!("Reading {bpm} bpm."));

    config.device = Some(device);
    config.server.port = choose_port(&config, &theme).await?;
    configure_osc(&mut config, &theme)?;

    Ok(config)
}

/// Steps 1 and 2: get sharing turned on, then find the band.
async fn find_band(adapter: &Adapter, theme: &ColorfulTheme) -> Result<Device, SetupError> {
    loop {
        ui::step(1, STEPS, "Turn on heart rate sharing");
        ui::info("On the band, open Settings and find \"Share heart rate\".");
        ui::info("Start sharing, then keep the band on your wrist and nearby.");
        println!();

        if !Confirm::with_theme(theme)
            .with_prompt("Sharing is on")
            .default(true)
            .interact()?
        {
            return Err(SetupError::Cancelled);
        }

        ui::step(2, STEPS, "Find your band");
        let spinner = ui::Spinner::start("Looking for a heart rate device...");
        let found = ble::discover(adapter, ble::SCAN_TIMEOUT).await?;

        match found.len() {
            0 => {
                spinner.fail("No heart rate device turned up.");
                ui::detail("Sharing may not be on yet, or the band may be out of range.");
                println!();

                if !Confirm::with_theme(theme)
                    .with_prompt("Look again")
                    .default(true)
                    .interact()?
                {
                    return Err(SetupError::Cancelled);
                }
            }
            1 => {
                let band = found.into_iter().next().expect("exactly one device");
                spinner.succeed(format!("Found {}", band.label()));
                return pair_with(adapter, band).await;
            }
            count => {
                spinner.succeed(format!("Found {count} heart rate devices"));
                println!();

                let labels: Vec<String> = found.iter().map(ble::Found::label).collect();
                let chosen = Select::with_theme(theme)
                    .with_prompt("Which one is yours")
                    .items(&labels)
                    .default(0)
                    .interact()?;

                let band = found.into_iter().nth(chosen).expect("a listed device");
                return pair_with(adapter, band).await;
            }
        }
    }
}

/// Pairs if the platform wants it, and says what happened either way.
///
/// Deliberately does not connect: that happens in the next step, where a
/// failure can be explained in terms of what the user should do about it.
async fn pair_with(adapter: &Adapter, band: ble::Found) -> Result<Device, SetupError> {
    let device = ble::open(adapter, &band.id).await?;

    match ble::pair(&device).await {
        Pairing::AlreadyPaired => ui::ok("Already paired."),
        Pairing::Paired => ui::ok("Paired."),
        Pairing::HandledBySystem => {}
        Pairing::NotPossible => {
            ui::warn("Could not pair, carrying on anyway.");
            ui::detail("The heart rate broadcast is not encrypted, so pairing is optional.");
        }
    }

    Ok(Device {
        id: band.id,
        name: band.name,
    })
}

/// Step 3: prove the band is really sending something.
async fn check_reading(
    adapter: &Adapter,
    device: &Device,
    theme: &ColorfulTheme,
) -> Result<u16, SetupError> {
    loop {
        ui::step(3, STEPS, "Check the reading");
        let spinner = ui::Spinner::start("Connecting to the band...");

        let connected = match ble::connect(adapter, &device.id).await {
            Ok(connected) => connected,
            Err(err) => {
                spinner.fail("Could not reach the band.");
                ui::detail(ui::describe(&err));
                ui::detail("Bands only accept a connection while they are sharing.");
                ui::detail("Start sharing again on the band, then retry.");
                println!();

                if Confirm::with_theme(theme)
                    .with_prompt("Try again")
                    .default(true)
                    .interact()?
                {
                    continue;
                }
                return Err(SetupError::Cancelled);
            }
        };

        spinner.succeed("Connected.");

        let spinner = ui::Spinner::start("Waiting for a heart rate...");
        match ble::first_reading(&connected, READING_TIMEOUT).await {
            Ok(bpm) => {
                spinner.succeed(format!("{bpm} bpm"));
                let _ = adapter.disconnect_device(&connected).await;
                return Ok(bpm);
            }
            Err(err) => {
                spinner.fail("No reading arrived.");
                ui::detail(ui::describe(&err));
                ui::detail("Heart rate sharing usually switches itself off after a while.");
                ui::detail("Start it again on the band, keep it on your wrist, and retry.");
                let _ = adapter.disconnect_device(&connected).await;
                println!();

                if !Confirm::with_theme(theme)
                    .with_prompt("Try again")
                    .default(true)
                    .interact()?
                {
                    return Err(SetupError::Cancelled);
                }
            }
        }
    }
}

/// Picks the widget's port, only asking when the usual one is taken.
async fn choose_port(config: &Config, theme: &ColorfulTheme) -> Result<u16, SetupError> {
    let preferred = config.server.socket_addr();
    if port_is_free(preferred).await {
        return Ok(config.server.port);
    }

    ui::warn(format!(
        "Something is already using port {}.",
        config.server.port
    ));

    loop {
        let port: u16 = Input::with_theme(theme)
            .with_prompt("Port for the widget")
            .default(config.server.port + 1)
            .interact_text()?;

        if port == 0 {
            ui::warn("Pick a port between 1 and 65535.");
            continue;
        }

        if port_is_free(SocketAddr::new(config.server.host, port)).await {
            return Ok(port);
        }

        ui::warn(format!("Port {port} is taken too."));
    }
}

async fn port_is_free(address: SocketAddr) -> bool {
    TcpListener::bind(address).await.is_ok()
}

/// Step 4: the one genuinely optional feature.
fn configure_osc(config: &mut Config, theme: &ColorfulTheme) -> Result<(), SetupError> {
    ui::step(4, STEPS, "Send readings elsewhere");
    ui::detail("OSC forwards each reading to another program, such as VRChat.");
    ui::detail("Skip this if you only want the overlay.");
    println!();

    config.osc.enabled = Confirm::with_theme(theme)
        .with_prompt("Send readings over OSC")
        .default(config.osc.enabled)
        .interact()?;

    if !config.osc.enabled {
        return Ok(());
    }

    loop {
        let host: String = Input::with_theme(theme)
            .with_prompt("Address to send to (127.0.0.1 for this computer)")
            .default(config.osc.host.to_string())
            .interact_text()?;

        match host.trim().parse() {
            Ok(parsed) => {
                config.osc.host = parsed;
                break;
            }
            Err(_) => ui::warn(format!("'{}' is not an IP address.", host.trim())),
        }
    }

    config.osc.port = Input::with_theme(theme)
        .with_prompt("Port to send to")
        .default(config.osc.port)
        .interact_text()?;

    loop {
        let address: String = Input::with_theme(theme)
            .with_prompt("OSC address")
            .default(config.osc.address.clone())
            .interact_text()?;

        let address = address.trim().to_string();
        if address.starts_with('/') {
            config.osc.address = address;
            break;
        }

        ui::warn("OSC addresses start with '/', like /avatar/parameters/HR.");
    }

    Ok(())
}
