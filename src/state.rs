//! The single place where the current reading, its recent history and the
//! connection status live. The BLE task writes to it; the web and OSC tasks
//! read from it.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tokio::sync::broadcast;

use crate::ble::measurement::Contact;
use crate::config;

/// How many samples to keep per second of history before older ones are
/// dropped. Bands send roughly one per second; this leaves generous headroom
/// without letting a chatty device grow the buffer without bound.
const SAMPLES_PER_SECOND: usize = 4;

/// Milliseconds since the Unix epoch, which is what the widget's clock speaks.
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// One reading, with the moment it arrived.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Sample {
    pub bpm: u16,
    pub contact: Contact,
    /// Milliseconds since the Unix epoch.
    pub t: u64,
}

/// What the BLE side is currently doing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "kebab-case")]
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

impl Link {
    fn is_live(&self) -> bool {
        matches!(self, Self::Streaming | Self::Simulated)
    }
}

/// What the widget should show. Derived from the link plus how old the last
/// reading is, so that a dropped connection never leaves a stale number on
/// screen pretending to be live.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum WidgetState {
    /// A recent reading from a band that is being worn.
    Live,
    /// A recent reading, but the band says it is not on a wrist.
    NoContact,
    /// Connected, but nothing has arrived for a while.
    Stale,
    /// Not connected.
    Offline,
}

impl WidgetState {
    /// The value the widget's `data-state` attribute takes.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::NoContact => "no-contact",
            Self::Stale => "stale",
            Self::Offline => "offline",
        }
    }
}

impl std::fmt::Display for WidgetState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The widget settings the page needs in order to draw itself.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Settings {
    pub history_seconds: u32,
    pub min_bpm: u16,
    pub max_bpm: u16,
    pub stale_after_seconds: u32,
}

impl From<&config::Widget> for Settings {
    fn from(widget: &config::Widget) -> Self {
        Self {
            history_seconds: widget.history_seconds,
            min_bpm: widget.min_bpm,
            max_bpm: widget.max_bpm,
            stale_after_seconds: widget.stale_after_seconds,
        }
    }
}

/// Everything a freshly connected widget needs to draw a complete picture.
#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    /// The server's clock, so the page can correct for any offset in its own.
    pub now: u64,
    pub display: WidgetState,
    pub link: Link,
    pub current: Option<Sample>,
    pub history: Vec<Sample>,
    pub settings: Settings,
}

/// Pushed to every connected widget as things happen.
#[derive(Debug, Clone)]
pub enum Event {
    Sample(Box<Snapshot>),
    Link(Box<Snapshot>),
}

struct Inner {
    settings: Settings,
    capacity: usize,
    window: Duration,
    history: Mutex<VecDeque<Sample>>,
    link: Mutex<Link>,
    events: broadcast::Sender<Event>,
}

/// Shared handle to the current state. Cheap to clone.
#[derive(Clone)]
pub struct AppState {
    inner: Arc<Inner>,
}

impl AppState {
    pub fn new(widget: &config::Widget) -> Self {
        let settings = Settings::from(widget);
        let capacity = (widget.history_seconds as usize).saturating_mul(SAMPLES_PER_SECOND);
        let (events, _) = broadcast::channel(64);

        Self {
            inner: Arc::new(Inner {
                settings,
                capacity,
                window: Duration::from_secs(u64::from(widget.history_seconds)),
                history: Mutex::new(VecDeque::with_capacity(capacity.min(1024))),
                link: Mutex::new(Link::Idle),
                events,
            }),
        }
    }

    pub fn settings(&self) -> Settings {
        self.inner.settings
    }

    /// Subscribes to state changes. Widgets that fall behind are told to
    /// resynchronise rather than being fed a partial history.
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.inner.events.subscribe()
    }

    /// Records a reading and tells every connected widget about it.
    pub fn push_sample(&self, bpm: u16, contact: Contact) {
        let sample = Sample {
            bpm,
            contact,
            t: now_ms(),
        };

        {
            let mut history = self.lock_history();
            history.push_back(sample);

            let cutoff = sample
                .t
                .saturating_sub(self.inner.window.as_millis() as u64);
            while history.front().is_some_and(|oldest| oldest.t < cutoff) {
                history.pop_front();
            }
            while history.len() > self.inner.capacity {
                history.pop_front();
            }
        }

        let _ = self
            .inner
            .events
            .send(Event::Sample(Box::new(self.snapshot())));
    }

    /// Updates the connection status. Repeating the same status is a no-op, so
    /// a retry loop cannot flood the widgets.
    pub fn set_link(&self, link: Link) {
        {
            let mut current = self.lock_link();
            if *current == link {
                return;
            }
            *current = link;
        }

        let _ = self
            .inner
            .events
            .send(Event::Link(Box::new(self.snapshot())));
    }

    pub fn link(&self) -> Link {
        self.lock_link().clone()
    }

    pub fn current(&self) -> Option<Sample> {
        self.lock_history().back().copied()
    }

    pub fn history(&self) -> Vec<Sample> {
        self.lock_history().iter().copied().collect()
    }

    /// Works out what the widget should be showing right now.
    pub fn display(&self) -> WidgetState {
        let link = self.link();

        // The band is there and talking; it just has nothing to report.
        if link == Link::Searching {
            return WidgetState::NoContact;
        }

        if !link.is_live() {
            return WidgetState::Offline;
        }

        let Some(current) = self.current() else {
            return WidgetState::Stale;
        };

        let age_ms = now_ms().saturating_sub(current.t);
        if age_ms > u64::from(self.inner.settings.stale_after_seconds) * 1000 {
            return WidgetState::Stale;
        }

        if current.contact.is_lost() {
            return WidgetState::NoContact;
        }

        WidgetState::Live
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            now: now_ms(),
            display: self.display(),
            link: self.link(),
            current: self.current(),
            history: self.history(),
            settings: self.inner.settings,
        }
    }

    /// A poisoned lock only means some other thread panicked while holding it.
    /// The data behind it is a plain buffer, so carrying on is safe and much
    /// better than taking the whole program down with it.
    fn lock_history(&self) -> std::sync::MutexGuard<'_, VecDeque<Sample>> {
        self.inner
            .history
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn lock_link(&self) -> std::sync::MutexGuard<'_, Link> {
        self.inner
            .link
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(history_seconds: u32) -> AppState {
        AppState::new(&config::Widget {
            history_seconds,
            ..config::Widget::default()
        })
    }

    #[test]
    fn starts_offline_and_empty() {
        let state = state(60);
        assert_eq!(state.link(), Link::Idle);
        assert_eq!(state.display(), WidgetState::Offline);
        assert!(state.current().is_none());
        assert!(state.history().is_empty());
    }

    #[test]
    fn keeps_the_most_recent_sample_as_current() {
        let state = state(60);
        state.push_sample(70, Contact::Detected);
        state.push_sample(75, Contact::Detected);
        assert_eq!(state.current().expect("a sample").bpm, 75);
        assert_eq!(state.history().len(), 2);
    }

    #[test]
    fn drops_samples_beyond_the_capacity() {
        let state = state(MIN_WINDOW);
        let capacity = MIN_WINDOW as usize * SAMPLES_PER_SECOND;
        for i in 0..capacity + 25 {
            state.push_sample(60 + (i % 20) as u16, Contact::Detected);
        }
        assert_eq!(state.history().len(), capacity);
    }

    const MIN_WINDOW: u32 = 10;

    #[test]
    fn is_live_only_while_streaming_with_a_recent_reading() {
        let state = state(60);
        state.push_sample(72, Contact::Detected);
        assert_eq!(
            state.display(),
            WidgetState::Offline,
            "a reading without a live link is not live"
        );

        state.set_link(Link::Streaming);
        assert_eq!(state.display(), WidgetState::Live);
    }

    #[test]
    fn reports_no_contact_when_the_band_is_off_the_wrist() {
        let state = state(60);
        state.set_link(Link::Streaming);
        state.push_sample(72, Contact::NotDetected);
        assert_eq!(state.display(), WidgetState::NoContact);
    }

    #[test]
    fn a_band_that_cannot_find_a_pulse_reads_as_no_contact() {
        let state = state(60);
        state.set_link(Link::Searching);
        assert_eq!(
            state.display(),
            WidgetState::NoContact,
            "the band is connected, it just has nothing to report"
        );
    }

    #[test]
    fn finding_a_pulse_again_goes_back_to_live() {
        let state = state(60);
        state.set_link(Link::Searching);
        assert_eq!(state.display(), WidgetState::NoContact);

        state.set_link(Link::Streaming);
        state.push_sample(74, Contact::Detected);
        assert_eq!(state.display(), WidgetState::Live);
    }

    #[test]
    fn is_stale_while_streaming_without_any_reading() {
        let state = state(60);
        state.set_link(Link::Streaming);
        assert_eq!(state.display(), WidgetState::Stale);
    }

    #[test]
    fn goes_offline_again_when_the_link_drops() {
        let state = state(60);
        state.set_link(Link::Streaming);
        state.push_sample(72, Contact::Detected);
        assert_eq!(state.display(), WidgetState::Live);

        state.set_link(Link::Reconnecting {
            attempt: 1,
            retry_in_seconds: 2,
        });
        assert_eq!(state.display(), WidgetState::Offline);
    }

    #[tokio::test]
    async fn tells_subscribers_about_samples_and_link_changes() {
        let state = state(60);
        let mut events = state.subscribe();

        state.set_link(Link::Streaming);
        state.push_sample(80, Contact::Detected);

        assert!(matches!(
            events.recv().await.expect("link event"),
            Event::Link(_)
        ));
        match events.recv().await.expect("sample event") {
            Event::Sample(snapshot) => {
                assert_eq!(snapshot.current.expect("a sample").bpm, 80);
                assert_eq!(snapshot.display, WidgetState::Live);
            }
            other => panic!("expected a sample, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn repeating_a_link_status_sends_nothing() {
        let state = state(60);
        state.set_link(Link::Streaming);

        let mut events = state.subscribe();
        state.set_link(Link::Streaming);
        state.push_sample(64, Contact::Detected);

        assert!(
            matches!(events.recv().await.expect("event"), Event::Sample(_)),
            "the repeated link status should not have produced an event"
        );
    }

    #[test]
    fn snapshot_carries_the_widget_settings() {
        let state = state(90);
        let snapshot = state.snapshot();
        assert_eq!(snapshot.settings.history_seconds, 90);
        assert_eq!(snapshot.settings.min_bpm, config::Widget::default().min_bpm);
    }
}
