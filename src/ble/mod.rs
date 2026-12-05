//! Talking to the band.
//!
//! [`run`] owns the whole lifecycle: find the device, connect, subscribe, read
//! until something goes wrong, then back off and try again. Every failure is
//! classified so the wait before the next attempt matches the reason.

pub mod error;
pub mod measurement;

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bluest::btuuid::{characteristics, services};
use bluest::{Adapter, Characteristic, ConnectionEvent, Device, DeviceId};
use futures_util::StreamExt;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

use error::{BleError, classify};
use measurement::{Contact, Measurement};

/// How long the setup waits for a band to show up.
pub const SCAN_TIMEOUT: Duration = Duration::from_secs(20);
/// Once something has been found, how much longer to listen for others before
/// moving on. Scanning never ends by itself, so without this the setup would
/// always sit through the full [`SCAN_TIMEOUT`].
const SCAN_SETTLE: Duration = Duration::from_secs(3);
/// How long to wait for a connection before treating it as failed. Bands can
/// be slow to answer when they have gone to sleep.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// Give the system a moment to stop scanning; connecting while a scan is still
/// running is unreliable on Linux.
const SCAN_STOP_GRACE: Duration = Duration::from_millis(300);
/// How long to wait for the saved device to reappear before scanning instead.
const OPEN_TIMEOUT: Duration = Duration::from_secs(10);
/// Silence longer than this means the link is dead.
///
/// This is the mechanism that actually catches a dropped connection. When the
/// link goes away the notification stream neither ends nor errors: it simply
/// stops producing readings. BlueZ did not report the drop through
/// [`ConnectionEvent`] either, so without a deadline here the program would
/// wait forever on a connection that is never coming back.
///
/// Bands send about one reading a second, so this is many times longer than a
/// healthy gap while still noticing a real drop quickly.
const NOTIFY_TIMEOUT: Duration = Duration::from_secs(15);

const BACKOFF_BASE: Duration = Duration::from_secs(1);
const BACKOFF_MAX: Duration = Duration::from_secs(30);

/// The band chosen during setup.
#[derive(Debug, Clone)]
pub struct Target {
    pub id: DeviceId,
    pub name: Option<String>,
}

/// What the BLE side is currently doing.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize),
    serde(tag = "state", rename_all = "kebab-case")
)]
pub enum Link {
    /// Nothing has started yet.
    Idle,
    /// Looking for a band.
    Scanning,
    /// A band was found and is being connected to.
    Connecting,
    /// Connected and receiving readings.
    Streaming,
    /// Connected, but the band is sending nothing usable. It reports zero
    /// while it cannot find a pulse, which is what happens when it is not
    /// being worn.
    Searching,
    /// The connection dropped and will be retried.
    Reconnecting { attempt: u32, retry_in_seconds: u64 },
    /// Gave up. The reason is written for a person to read.
    Failed { reason: String },
    /// Readings are synthetic, because --simulate was passed.
    Simulated,
}

/// Something [`run`] reports as it happens.
#[derive(Debug, Clone)]
pub enum Update {
    Link(Link),
    Reading { bpm: u16, contact: Contact },
}

/// A band found while scanning.
#[derive(Debug, Clone)]
pub struct Found {
    pub id: DeviceId,
    pub name: Option<String>,
}

impl From<Found> for Target {
    fn from(found: Found) -> Self {
        Self {
            id: found.id,
            name: found.name,
        }
    }
}

impl Found {
    /// What to show the user when asking them to pick a device.
    pub fn label(&self) -> String {
        match &self.name {
            Some(name) => format!("{name}  ({})", self.id),
            None => format!("Unnamed device  ({})", self.id),
        }
    }
}

/// Opens the system Bluetooth adapter and waits for it to be usable.
pub async fn adapter() -> Result<Adapter, BleError> {
    let adapter = Adapter::default().await.map_err(|_| BleError::NoAdapter)?;
    adapter
        .wait_available()
        .await
        .map_err(|_| BleError::AdapterUnavailable)?;
    Ok(adapter)
}

/// Collects the heart rate devices that appear, up to `timeout`.
///
/// Already-connected devices come back first, so a band that the operating
/// system is holding open is still found. Returns as soon as the results stop
/// changing rather than always waiting for the full timeout.
///
/// A device turning up here only means it advertises a heart rate service. On
/// Linux the system remembers devices it has seen before, so a band can be
/// listed while heart rate sharing is switched off.
pub async fn discover(adapter: &Adapter, timeout: Duration) -> Result<Vec<Found>, BleError> {
    let mut found: Vec<Found> = Vec::new();
    let deadline = tokio::time::Instant::now() + timeout;

    {
        let mut stream = adapter
            .discover_devices(&[services::HEART_RATE])
            .await
            .map_err(classify)?;

        loop {
            let now = tokio::time::Instant::now();
            if now >= deadline {
                break;
            }

            let remaining = deadline - now;
            let budget = if found.is_empty() {
                remaining
            } else {
                remaining.min(SCAN_SETTLE)
            };

            let next = match tokio::time::timeout(budget, stream.next()).await {
                // Nothing new arrived in the budget: we have everything nearby.
                Err(_) => break,
                Ok(None) => break,
                Ok(Some(next)) => next,
            };

            let device = match next {
                Ok(device) => device,
                Err(err) => {
                    debug!(%err, "ignoring a device that could not be read");
                    continue;
                }
            };

            let id = device.id();
            if found.iter().any(|existing| existing.id == id) {
                continue;
            }

            let name = device.name_async().await.ok();
            info!(device = %id, name = ?name, "found a heart rate device");
            found.push(Found { id, name });
        }
    }

    // The stream is dropped above, which stops the scan.
    tokio::time::sleep(SCAN_STOP_GRACE).await;

    Ok(found)
}

/// How pairing went, so the setup can say something useful either way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pairing {
    /// The band was already paired.
    AlreadyPaired,
    /// Pairing was carried out now.
    Paired,
    /// The platform handles pairing by itself; there was nothing to do.
    HandledBySystem,
    /// Pairing failed, but the heart rate broadcast does not require it.
    NotPossible,
}

/// Pairs with the band if the platform both needs it and supports it.
///
/// macOS pairs implicitly, and Windows refuses outside of a packaged app, so a
/// failure here is reported rather than treated as fatal: the heart rate
/// broadcast itself is unencrypted.
pub async fn pair(device: &Device) -> Pairing {
    match device.is_paired().await {
        Ok(true) => return Pairing::AlreadyPaired,
        Ok(false) => {}
        Err(err) => {
            debug!(%err, "the platform does not report pairing state");
            return Pairing::HandledBySystem;
        }
    }

    match device.pair().await {
        Ok(()) => Pairing::Paired,
        Err(err) => {
            debug!(%err, "pairing was refused");
            Pairing::NotPossible
        }
    }
}

/// Looks a device up without connecting to it.
pub async fn open(adapter: &Adapter, id: &DeviceId) -> Result<Device, BleError> {
    adapter.open_device(id).await.map_err(classify)
}

/// Connects to a device, waiting no longer than [`CONNECT_TIMEOUT`].
pub async fn connect(adapter: &Adapter, id: &DeviceId) -> Result<Device, BleError> {
    let device = open(adapter, id).await?;

    if !device.is_connected().await {
        tokio::time::timeout(CONNECT_TIMEOUT, adapter.connect_device(&device))
            .await
            .map_err(|_| BleError::ConnectTimedOut(CONNECT_TIMEOUT.as_secs()))?
            .map_err(classify)?;
    }

    Ok(device)
}

/// Waits for one usable reading, to prove the band is really sharing.
pub async fn first_reading(device: &Device, timeout: Duration) -> Result<u16, BleError> {
    let characteristic = measurement_characteristic(device).await?;
    let mut updates = characteristic.notify().await.map_err(classify)?;

    let wait = async {
        while let Some(next) = updates.next().await {
            let payload = match next {
                Ok(payload) => payload,
                Err(err) => {
                    debug!(%err, "a notification could not be read");
                    continue;
                }
            };

            match measurement::parse(&payload) {
                Ok(reading) if reading.is_plausible() => return Ok(reading.bpm),
                // A band that is still finding the pulse sends zeroes first.
                Ok(reading) => debug!(bpm = reading.bpm, "still waiting for a pulse"),
                Err(err) => debug!(%err, "ignoring a malformed notification"),
            }
        }
        Err(BleError::DeviceNotFound)
    };

    tokio::time::timeout(timeout, wait)
        .await
        .map_err(|_| BleError::ScanTimedOut(timeout.as_secs()))?
}

/// Reads from the band until told to stop, reconnecting as often as needed.
pub async fn run(
    adapter: Adapter,
    target: Target,
    shutdown: CancellationToken,
    on_update: impl FnMut(Update),
) {
    let mut backoff = Backoff::default();
    let mut reporter = Reporter {
        last: None,
        on_update,
    };

    loop {
        if shutdown.is_cancelled() {
            return;
        }

        match session(&adapter, &target, &mut reporter, &shutdown).await {
            Ok(Ended::Shutdown) => {
                reporter.set_link(Link::Idle);
                return;
            }
            Ok(Ended::LinkLost) => {
                warn!("the band stopped sending readings");
            }
            Err(BleError::AdapterUnavailable) => {
                reporter.set_link(Link::Failed {
                    reason: "Bluetooth is switched off".into(),
                });
                warn!("Bluetooth is unavailable, waiting for it to come back");
                if adapter.wait_available().await.is_ok() {
                    backoff.reset();
                    continue;
                }
            }
            Err(err) => {
                warn!(%err, "could not reach the band");
                if matches!(err, BleError::NotAuthorized) {
                    reporter.set_link(Link::Failed {
                        reason: "the band is not paired with this computer".into(),
                    });
                }
            }
        }

        let delay = backoff.next();
        reporter.set_link(Link::Reconnecting {
            attempt: backoff.attempt,
            retry_in_seconds: delay.as_secs().max(1),
        });
        debug!(
            attempt = backoff.attempt,
            ?delay,
            "waiting before the next attempt"
        );

        tokio::select! {
            biased;
            () = shutdown.cancelled() => {
                reporter.set_link(Link::Idle);
                return;
            }
            () = tokio::time::sleep(delay) => {}
        }
    }
}

/// Why a single connection attempt finished.
enum Ended {
    /// The program is shutting down.
    Shutdown,
    /// The band stopped sending; worth reconnecting.
    LinkLost,
}

async fn session(
    adapter: &Adapter,
    target: &Target,
    reporter: &mut Reporter<impl FnMut(Update)>,
    shutdown: &CancellationToken,
) -> Result<Ended, BleError> {
    reporter.set_link(Link::Connecting);
    let device = resolve(adapter, target, reporter).await?;

    if !device.is_connected().await {
        tokio::time::timeout(CONNECT_TIMEOUT, adapter.connect_device(&device))
            .await
            .map_err(|_| BleError::ConnectTimedOut(CONNECT_TIMEOUT.as_secs()))?
            .map_err(classify)?;
    }

    let characteristic = measurement_characteristic(&device).await?;
    let mut updates = characteristic.notify().await.map_err(classify)?;

    // A faster signal than the notification deadline where it works, but not
    // to be relied on: BlueZ stayed silent through a forced disconnect during
    // testing, so [`NOTIFY_TIMEOUT`] remains the real safety net.
    let mut connection = match adapter.device_connection_events(&device).await {
        Ok(stream) => Some(stream),
        Err(err) => {
            debug!(%err, "connection events are not available on this platform");
            None
        }
    };

    info!(device = %device.id(), "receiving heart rate readings");
    reporter.set_link(Link::Streaming);

    let outcome = loop {
        let next = tokio::select! {
            biased;
            () = shutdown.cancelled() => break Ended::Shutdown,

            event = async {
                let stream = connection.as_mut().expect("only polled while present");
                stream.next().await
            }, if connection.is_some() => {
                match event {
                    Some(ConnectionEvent::Disconnected) => {
                        debug!("the system reported the band as disconnected");
                        break Ended::LinkLost;
                    }
                    Some(ConnectionEvent::Connected) => continue,
                    // Stop polling an exhausted stream, or the select would spin.
                    None => {
                        connection = None;
                        continue;
                    }
                }
            }

            next = tokio::time::timeout(NOTIFY_TIMEOUT, updates.next()) => next,
        };

        let Ok(next) = next else {
            warn!("no reading arrived for {NOTIFY_TIMEOUT:?}, treating the link as dead");
            break Ended::LinkLost;
        };

        match next {
            Some(Ok(payload)) => handle_payload(&payload, reporter),
            // One bad packet is not worth dropping the connection over.
            Some(Err(err)) => warn!(%err, "a notification could not be read"),
            None => break Ended::LinkLost,
        }
    };

    // Leaving the device connected would keep it unavailable to everything else.
    if let Err(err) = adapter.disconnect_device(&device).await {
        debug!(%err, "could not cleanly disconnect");
    }

    Ok(outcome)
}

fn handle_payload(payload: &[u8], reporter: &mut Reporter<impl FnMut(Update)>) {
    match measurement::parse(payload) {
        Ok(reading) => record(reading, reporter),
        Err(err) => debug!(%err, payload = ?payload, "ignoring a malformed notification"),
    }
}

fn record(reading: Measurement, reporter: &mut Reporter<impl FnMut(Update)>) {
    if !reading.is_plausible() {
        // Bands send zero while they hunt for a pulse, which is what a band
        // sitting on a desk sends forever. Publishing it would make the widget
        // flash zero, and dropping it silently would leave both the widget and
        // the console claiming everything is fine.
        debug!(bpm = reading.bpm, "ignoring an implausible reading");
        reporter.set_link(Link::Searching);
        return;
    }

    reporter.set_link(Link::Streaming);
    reporter.push_sample(reading.bpm, reading.contact);
}

/// Finds the saved band, falling back to a scan when it cannot be opened
/// directly.
///
/// The fallback only accepts a device that is recognisably the same band. A
/// heart rate monitor belonging to someone else in the room is a real
/// possibility, and silently streaming from it would be worse than failing.
async fn resolve(
    adapter: &Adapter,
    target: &Target,
    reporter: &mut Reporter<impl FnMut(Update)>,
) -> Result<Device, BleError> {
    match tokio::time::timeout(OPEN_TIMEOUT, adapter.open_device(&target.id)).await {
        Ok(Ok(device)) => return Ok(device),
        Ok(Err(err)) => debug!(%err, "could not open the saved device"),
        Err(_) => debug!("opening the saved device timed out"),
    }

    debug!("scanning for the band instead");
    reporter.set_link(Link::Scanning);

    let found = discover(adapter, SCAN_TIMEOUT).await?;

    let chosen = found
        .iter()
        .find(|candidate| candidate.id == target.id)
        .or_else(|| {
            // Bands can come back under a new address. Matching on the name
            // recovers from that without picking up a stranger's device.
            target.name.as_ref().and_then(|wanted| {
                found
                    .iter()
                    .find(|candidate| candidate.name.as_ref() == Some(wanted))
            })
        })
        .ok_or(BleError::DeviceNotFound)?;

    if chosen.id != target.id {
        warn!(
            expected = %target.id,
            using = %chosen.id,
            "the band is using a new address"
        );
    }

    adapter.open_device(&chosen.id).await.map_err(classify)
}

async fn measurement_characteristic(device: &Device) -> Result<Characteristic, BleError> {
    let services = device
        .discover_services_with_uuid(services::HEART_RATE)
        .await
        .map_err(classify)?;
    let service = services.first().ok_or(BleError::NoHeartRateService)?;

    let characteristics = service
        .discover_characteristics_with_uuid(characteristics::HEART_RATE_MEASUREMENT)
        .await
        .map_err(classify)?;
    let characteristic = characteristics
        .first()
        .ok_or(BleError::NoMeasurementCharacteristic)?;

    if !characteristic.properties().await.map_err(classify)?.notify {
        return Err(BleError::NotifyUnsupported);
    }

    Ok(characteristic.clone())
}

struct Reporter<F> {
    last: Option<Link>,
    on_update: F,
}

impl<F: FnMut(Update)> Reporter<F> {
    fn set_link(&mut self, link: Link) {
        if self.last.as_ref() == Some(&link) {
            return;
        }
        self.last = Some(link.clone());
        (self.on_update)(Update::Link(link));
    }

    fn push_sample(&mut self, bpm: u16, contact: Contact) {
        (self.on_update)(Update::Reading { bpm, contact });
    }
}

/// Exponential backoff with jitter, so a band that is out of range does not
/// turn into a busy loop and several restarts do not line up.
#[derive(Debug, Default)]
struct Backoff {
    attempt: u32,
}

impl Backoff {
    fn reset(&mut self) {
        self.attempt = 0;
    }

    fn next(&mut self) -> Duration {
        self.attempt = self.attempt.saturating_add(1);

        let exponential = BACKOFF_BASE
            .saturating_mul(2u32.saturating_pow(self.attempt.saturating_sub(1).min(15)))
            .min(BACKOFF_MAX);

        exponential + jitter(exponential)
    }
}

/// Up to a quarter of the delay, spread out using the wall clock. Precise
/// randomness is not needed here, only that two processes disagree.
fn jitter(base: Duration) -> Duration {
    let span = base.as_millis() as u64 / 4;
    if span == 0 {
        return Duration::ZERO;
    }

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos();

    Duration::from_millis(u64::from(nanos) % span)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_and_then_settles_at_the_maximum() {
        let mut backoff = Backoff::default();
        let mut previous = Duration::ZERO;

        for _ in 0..6 {
            let delay = backoff.next();
            assert!(delay >= previous, "the wait should not shrink");
            assert!(
                delay <= BACKOFF_MAX + BACKOFF_MAX / 4,
                "the wait should stay bounded, got {delay:?}"
            );
            previous = delay;
        }

        for _ in 0..10 {
            let delay = backoff.next();
            assert!(delay >= BACKOFF_MAX, "later attempts wait the full maximum");
        }
    }

    #[test]
    fn backoff_starts_over_after_a_reset() {
        let mut backoff = Backoff::default();
        for _ in 0..8 {
            backoff.next();
        }
        backoff.reset();

        assert_eq!(backoff.attempt, 0);
        assert!(backoff.next() < BACKOFF_BASE * 2);
    }

    #[test]
    fn jitter_never_exceeds_a_quarter_of_the_delay() {
        for base in [Duration::from_millis(100), Duration::from_secs(30)] {
            assert!(jitter(base) <= base / 4);
        }
        assert_eq!(jitter(Duration::from_millis(3)), Duration::ZERO);
    }
}
