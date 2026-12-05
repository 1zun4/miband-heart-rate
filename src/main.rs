//! Reads the heart rate a Xiaomi Smart Band broadcasts, shows it as a browser
//! overlay, and optionally forwards it over OSC.

mod app;

use std::path::Path;
use std::process::ExitCode;

use clap::Parser;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info};
use tracing_subscriber::EnvFilter;

use app::cli::Cli;
use app::config::Config;
use app::error::AppError;
use app::state::{self, AppState};
use app::{osc, setup, simulate, ui, web};
use miband_heart_rate::{self as ble, Link, Update};

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    init_logging(&cli);

    match run(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            ui::report(&err);
            ExitCode::FAILURE
        }
    }
}

fn init_logging(cli: &Cli) {
    // RUST_LOG wins when it is set, so a user can ask for something specific.
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(cli.log_filter()));

    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .with_writer(std::io::stderr)
        .compact()
        .init();
}

async fn run(cli: Cli) -> Result<(), AppError> {
    let config_path = match &cli.config {
        Some(path) => path.clone(),
        None => Config::default_path()?,
    };

    if cli.print_config_path {
        println!("{}", config_path.display());
        return Ok(());
    }

    ui::banner();

    let mut config = load_or_set_up(&cli, &config_path).await?;
    cli.overlay(&mut config);
    config.validate()?;

    let state = AppState::new(&config.widget);
    let shutdown = CancellationToken::new();

    // Bind the server before announcing anything, so a port clash is reported
    // as a clear error instead of a URL that does not work.
    let listener = web::bind(config.server.socket_addr()).await?;

    summarise(&cli, &config);

    let mut tasks = tokio::task::JoinSet::new();

    tasks.spawn(announce(state.clone(), shutdown.clone()));

    {
        let state = state.clone();
        let shutdown = shutdown.clone();
        tasks.spawn(async move {
            if let Err(err) = web::serve(listener, state, shutdown.clone()).await {
                ui::report(&err);
                shutdown.cancel();
            }
        });
    }

    if config.osc.enabled {
        let settings = config.osc.clone();
        let state = state.clone();
        let shutdown = shutdown.clone();
        tasks.spawn(async move {
            if let Err(err) = osc::run(settings, state, shutdown.clone()).await {
                ui::report(&err);
                ui::warn("Carrying on without OSC.");
            }
        });
    }

    if cli.simulate {
        tasks.spawn(simulate::run(state.clone(), shutdown.clone()));
    } else {
        let saved = config
            .device
            .as_ref()
            .expect("setup guarantees a device outside simulate mode");
        let target = ble::Target {
            id: saved.id.clone(),
            name: saved.name.clone(),
        };
        let adapter = ble::adapter().await?;
        let state = state.clone();
        tasks.spawn(ble::run(
            adapter,
            target,
            shutdown.clone(),
            move |update| match update {
                Update::Link(link) => state.set_link(link),
                Update::Reading { bpm, contact } => state.push_sample(bpm, contact),
            },
        ));
    }

    wait_for_stop(&shutdown).await;

    ui::info("Stopping...");
    shutdown.cancel();

    // Give the tasks a moment to close their connections cleanly.
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while tasks.join_next().await.is_some() {}
    })
    .await;

    ui::ok("Stopped.");
    Ok(())
}

/// Loads the saved settings, running the setup when there are none to load.
async fn load_or_set_up(cli: &Cli, path: &Path) -> Result<Config, AppError> {
    let stored = Config::load(path)?;

    // Simulated runs never touch Bluetooth, so they never need the setup.
    if cli.simulate && !cli.reconfigure {
        return Ok(stored.unwrap_or_default());
    }

    let has_band = stored
        .as_ref()
        .is_some_and(|config| config.device.is_some());
    if has_band && !cli.reconfigure {
        debug!(path = %path.display(), "using the saved settings");
        return Ok(stored.unwrap_or_default());
    }

    let adapter = ble::adapter().await?;
    let configured = setup::run(&adapter, stored.unwrap_or_default()).await?;

    configured.save(path)?;
    ui::heading("Ready");
    ui::ok(format!("Settings saved to {}", path.display()));

    Ok(configured)
}

/// Prints what is about to happen, once, before the tasks start.
fn summarise(cli: &Cli, config: &Config) {
    ui::heading("Running");

    ui::field("Widget", config.server.url());

    if config.osc.enabled {
        ui::field(
            "OSC",
            format!("{} to {}", config.osc.address, config.osc.target()),
        );
    } else {
        ui::field("OSC", "off");
    }

    if cli.simulate {
        ui::field("Source", "made-up readings (--simulate)");
    } else {
        let band = config
            .device
            .as_ref()
            .and_then(|device| device.name.clone())
            .unwrap_or_else(|| "your band".to_string());
        ui::field("Band", band);
    }

    println!();
    ui::detail("Add the widget address as a Browser Source in OBS.");
    ui::detail("Press Ctrl+C to stop.");
    println!();
}

/// Turns connection changes into one readable line each.
async fn announce(state: AppState, shutdown: CancellationToken) {
    let mut events = state.subscribe();
    let mut reported: Option<Link> = None;
    let mut seen_a_reading = false;

    loop {
        let event = tokio::select! {
            biased;
            () = shutdown.cancelled() => return,
            event = events.recv() => event,
        };

        match event {
            Ok(state::Event::Link(snapshot)) => {
                if reported.as_ref() == Some(&snapshot.link) {
                    continue;
                }
                describe(&snapshot.link);
                // Announce the next real reading again, so recovering from a
                // gap is as visible as falling into one.
                seen_a_reading = false;
                reported = Some(snapshot.link.clone());
            }
            Ok(state::Event::Sample(snapshot)) => {
                if !seen_a_reading && let Some(sample) = snapshot.current {
                    seen_a_reading = true;
                    ui::ok(format!("Receiving readings ({} bpm).", sample.bpm));
                }
            }
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
            Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
        }
    }
}

fn describe(link: &Link) {
    match link {
        Link::Idle => {}
        Link::Scanning => ui::info("Looking for your band..."),
        Link::Connecting => ui::info("Connecting to your band..."),
        Link::Streaming => info!("connected"),
        Link::Searching => {
            ui::warn("The band is connected but not reading a pulse.");
            ui::detail("Put it back on your wrist; it will pick up again on its own.");
        }
        Link::Simulated => {}
        Link::Reconnecting {
            attempt,
            retry_in_seconds,
        } => ui::warn(format!(
            "Cannot reach the band. Trying again in {retry_in_seconds} s (attempt {attempt})."
        )),
        Link::Failed { reason } => ui::warn(format!("Not connected: {reason}.")),
    }
}

/// Waits for Ctrl+C, or for something else to have asked everything to stop.
async fn wait_for_stop(shutdown: &CancellationToken) {
    tokio::select! {
        () = shutdown.cancelled() => {}
        result = tokio::signal::ctrl_c() => {
            if let Err(err) = result {
                // Without a signal handler there is nothing to wait for, so
                // stopping now is better than hanging forever.
                ui::warn(format!("Could not listen for Ctrl+C: {err}"));
            }
            println!();
        }
    }
}
