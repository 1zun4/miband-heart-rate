//! Sends the current heart rate out over OSC.
//!
//! One socket is opened at start-up and the target address is resolved once, so
//! sending a reading is a single syscall rather than a bind/resolve/send dance.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use rosc::{OscMessage, OscPacket, OscType, encoder};
use tokio::net::UdpSocket;
use tokio_util::sync::CancellationToken;
use tracing::{debug, warn};

use crate::app::config;
use crate::app::error::OscError;
use crate::app::state::{AppState, Event};

/// How long to stay quiet after complaining about a send failure, so that an
/// unreachable target does not produce a line per heartbeat.
const COMPLAINT_INTERVAL: Duration = Duration::from_secs(30);

/// Builds the OSC packet for one reading.
pub fn encode(address: &str, bpm: u16) -> Result<Vec<u8>, OscError> {
    if !address.starts_with('/') {
        return Err(OscError::BadOscAddress(address.to_string()));
    }

    let packet = OscPacket::Message(OscMessage {
        addr: address.to_string(),
        args: vec![OscType::Int(i32::from(bpm))],
    });

    encoder::encode(&packet).map_err(OscError::Encode)
}

pub struct Sender {
    socket: UdpSocket,
    target: SocketAddr,
    address: String,
    last_sent: Option<u16>,
    last_complaint: Option<Instant>,
}

impl Sender {
    /// Opens the socket and checks the settings up front, so that a typo is
    /// reported at start-up rather than being silently dropped forever.
    pub async fn bind(settings: &config::Osc) -> Result<Self, OscError> {
        if !settings.address.starts_with('/') {
            return Err(OscError::BadOscAddress(settings.address.clone()));
        }

        let target = settings.target();
        // Bind a wildcard address of the same family as the target.
        let bind_addr: SocketAddr = if target.is_ipv4() {
            "0.0.0.0:0".parse().expect("a literal address")
        } else {
            "[::]:0".parse().expect("a literal address")
        };

        let socket = UdpSocket::bind(bind_addr).await.map_err(OscError::Bind)?;

        Ok(Self {
            socket,
            target,
            address: settings.address.clone(),
            last_sent: None,
            last_complaint: None,
        })
    }

    pub fn target(&self) -> SocketAddr {
        self.target
    }

    /// Sends a reading, skipping the send when the value has not moved.
    pub async fn send(&mut self, bpm: u16) -> Result<(), OscError> {
        if self.last_sent == Some(bpm) {
            return Ok(());
        }

        let packet = encode(&self.address, bpm)?;
        self.socket
            .send_to(&packet, self.target)
            .await
            .map_err(|source| OscError::Send {
                target: self.target.to_string(),
                source,
            })?;

        self.last_sent = Some(bpm);
        Ok(())
    }

    /// True when enough time has passed to complain about a failure again.
    fn should_complain(&mut self) -> bool {
        let now = Instant::now();
        match self.last_complaint {
            Some(last) if now.duration_since(last) < COMPLAINT_INTERVAL => false,
            _ => {
                self.last_complaint = Some(now);
                true
            }
        }
    }
}

/// Forwards every reading to the configured OSC target until shutdown.
pub async fn run(
    settings: config::Osc,
    state: AppState,
    shutdown: CancellationToken,
) -> Result<(), OscError> {
    let mut sender = Sender::bind(&settings).await?;
    let mut events = state.subscribe();
    debug!(target = %sender.target(), address = %settings.address, "OSC output started");

    loop {
        let event = tokio::select! {
            biased;
            () = shutdown.cancelled() => return Ok(()),
            event = events.recv() => event,
        };

        match event {
            Ok(Event::Sample(snapshot)) => {
                if let Some(sample) = snapshot.current
                    && let Err(err) = sender.send(sample.bpm).await
                    && sender.should_complain()
                {
                    warn!(%err, "could not send the heart rate over OSC");
                }
            }
            Ok(Event::Link(_)) => {}
            // Falling behind only means some readings were skipped; the next
            // one is what matters, so carry on.
            Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                debug!(skipped, "OSC output fell behind");
            }
            Err(tokio::sync::broadcast::error::RecvError::Closed) => return Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_a_reading_as_an_osc_message() {
        let bytes = encode("/avatar/parameters/HR", 78).expect("valid");

        // OSC is 4-byte aligned: address, then the ",i" type tag, then the int.
        assert_eq!(bytes.len() % 4, 0);
        assert_eq!(
            &bytes[..24],
            b"/avatar/parameters/HR\0\0\0",
            "the address is padded to a multiple of four"
        );
        assert_eq!(&bytes[24..28], b",i\0\0", "one integer argument");
        assert_eq!(
            &bytes[28..32],
            &78i32.to_be_bytes(),
            "OSC integers are big endian"
        );
    }

    #[test]
    fn round_trips_through_the_decoder() {
        let bytes = encode("/custom/hr", 123).expect("valid");
        let (rest, packet) = rosc::decoder::decode_udp(&bytes).expect("decodes");
        assert!(rest.is_empty());

        match packet {
            OscPacket::Message(message) => {
                assert_eq!(message.addr, "/custom/hr");
                assert_eq!(message.args, vec![OscType::Int(123)]);
            }
            other => panic!("expected a message, got {other:?}"),
        }
    }

    #[test]
    fn refuses_an_address_without_a_leading_slash() {
        assert!(matches!(
            encode("avatar/parameters/HR", 60),
            Err(OscError::BadOscAddress(_))
        ));
    }

    #[tokio::test]
    async fn sends_only_when_the_value_changes() {
        let receiver = UdpSocket::bind("127.0.0.1:0").await.expect("bind receiver");
        let port = receiver.local_addr().expect("local addr").port();

        let mut sender = Sender::bind(&config::Osc {
            enabled: true,
            port,
            ..config::Osc::default()
        })
        .await
        .expect("bind sender");

        sender.send(70).await.expect("first send");
        sender.send(70).await.expect("repeat is skipped");
        sender.send(71).await.expect("changed value is sent");

        let mut buf = [0u8; 128];
        let mut received = Vec::new();
        for _ in 0..2 {
            let len = tokio::time::timeout(Duration::from_secs(2), receiver.recv(&mut buf))
                .await
                .expect("a packet should arrive")
                .expect("recv");
            let (_, packet) = rosc::decoder::decode_udp(&buf[..len]).expect("decodes");
            if let OscPacket::Message(message) = packet {
                received.push(message.args);
            }
        }

        assert_eq!(
            received,
            vec![vec![OscType::Int(70)], vec![OscType::Int(71)]],
            "the repeated 70 should not have been sent again"
        );
    }

    #[tokio::test]
    async fn refuses_to_start_with_a_bad_address() {
        let result = Sender::bind(&config::Osc {
            enabled: true,
            address: "no-leading-slash".into(),
            ..config::Osc::default()
        })
        .await;

        assert!(matches!(result, Err(OscError::BadOscAddress(_))));
    }
}
