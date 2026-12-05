//! Parser for the Bluetooth "Heart Rate Measurement" characteristic (0x2A37).
//!
//! The layout is a flags byte followed by a run of optional fields, so every
//! field has to be read in order and every read has to be bounds checked.

use std::time::Duration;

use thiserror::Error;

/// Below this a reading is treated as a sensor artefact rather than a pulse.
pub const MIN_PLAUSIBLE_BPM: u16 = 20;
/// Above this a reading is treated as a sensor artefact rather than a pulse.
pub const MAX_PLAUSIBLE_BPM: u16 = 250;

const FLAG_VALUE_IS_U16: u8 = 1 << 0;
const FLAG_CONTACT_DETECTED: u8 = 1 << 1;
const FLAG_CONTACT_SUPPORTED: u8 = 1 << 2;
const FLAG_ENERGY_EXPENDED: u8 = 1 << 3;
const FLAG_RR_INTERVALS: u8 = 1 << 4;

/// Whether the band can tell it is being worn, and if so, whether it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize),
    serde(rename_all = "kebab-case")
)]
pub enum Contact {
    /// The band does not report contact at all.
    Unknown,
    /// The band reports contact and is not touching skin.
    NotDetected,
    /// The band reports contact and is touching skin.
    Detected,
}

impl Contact {
    /// True when the band actively says it is not on a wrist.
    pub fn is_lost(self) -> bool {
        matches!(self, Self::NotDetected)
    }
}

/// One decoded notification from the band.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Measurement {
    pub bpm: u16,
    pub contact: Contact,
    /// Cumulative energy expenditure in kilojoules, when the band reports it.
    pub energy_expended_kj: Option<u16>,
    /// Beat-to-beat intervals, oldest first, when the band reports them.
    pub rr_intervals: Vec<Duration>,
}

impl Measurement {
    /// Whether the rate is inside the range a human pulse can occupy.
    ///
    /// Bands emit 0 while they are searching for a pulse, and occasionally emit
    /// wild values when the sensor loses skin contact.
    pub fn is_plausible(&self) -> bool {
        (MIN_PLAUSIBLE_BPM..=MAX_PLAUSIBLE_BPM).contains(&self.bpm)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ParseError {
    #[error("the notification was empty")]
    Empty,

    #[error("the notification is {actual} bytes but {field} needs {expected}")]
    Truncated {
        field: &'static str,
        expected: usize,
        actual: usize,
    },

    #[error("the notification has {trailing} unexpected trailing bytes")]
    TrailingBytes { trailing: usize },
}

/// Decodes a 0x2A37 notification payload.
pub fn parse(data: &[u8]) -> Result<Measurement, ParseError> {
    let flags = *data.first().ok_or(ParseError::Empty)?;
    let mut cursor = 1usize;

    let bpm = if flags & FLAG_VALUE_IS_U16 != 0 {
        u16::from_le_bytes(take::<2>(data, &mut cursor, "the heart rate")?)
    } else {
        u16::from(take::<1>(data, &mut cursor, "the heart rate")?[0])
    };

    let contact = match (
        flags & FLAG_CONTACT_SUPPORTED != 0,
        flags & FLAG_CONTACT_DETECTED != 0,
    ) {
        (false, _) => Contact::Unknown,
        (true, true) => Contact::Detected,
        (true, false) => Contact::NotDetected,
    };

    let energy_expended_kj = if flags & FLAG_ENERGY_EXPENDED != 0 {
        Some(u16::from_le_bytes(take::<2>(
            data,
            &mut cursor,
            "the energy expended",
        )?))
    } else {
        None
    };

    let mut rr_intervals = Vec::new();
    if flags & FLAG_RR_INTERVALS != 0 {
        let remaining = data.len() - cursor;
        if remaining == 0 || !remaining.is_multiple_of(2) {
            return Err(ParseError::Truncated {
                field: "an RR interval",
                expected: cursor + remaining.next_multiple_of(2).max(2),
                actual: data.len(),
            });
        }
        while cursor < data.len() {
            // Transmitted in units of 1/1024 s.
            let raw = u16::from_le_bytes(take::<2>(data, &mut cursor, "an RR interval")?);
            rr_intervals.push(Duration::from_micros(u64::from(raw) * 1_000_000 / 1024));
        }
    } else if cursor < data.len() {
        return Err(ParseError::TrailingBytes {
            trailing: data.len() - cursor,
        });
    }

    Ok(Measurement {
        bpm,
        contact,
        energy_expended_kj,
        rr_intervals,
    })
}

fn take<const N: usize>(
    data: &[u8],
    cursor: &mut usize,
    field: &'static str,
) -> Result<[u8; N], ParseError> {
    let end = *cursor + N;
    let slice = data.get(*cursor..end).ok_or(ParseError::Truncated {
        field,
        expected: end,
        actual: data.len(),
    })?;
    *cursor = end;
    let mut out = [0u8; N];
    out.copy_from_slice(slice);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_uint8_value() {
        let m = parse(&[0b0000_0000, 78]).expect("valid");
        assert_eq!(m.bpm, 78);
        assert_eq!(m.contact, Contact::Unknown);
        assert_eq!(m.energy_expended_kj, None);
        assert!(m.rr_intervals.is_empty());
    }

    #[test]
    fn parses_uint16_value() {
        // 0x012C = 300, little endian, so the low byte comes first.
        let m = parse(&[0b0000_0001, 0x2C, 0x01]).expect("valid");
        assert_eq!(m.bpm, 300);
    }

    #[test]
    fn parses_sensor_contact_supported_and_detected() {
        let m = parse(&[0b0000_0110, 65]).expect("valid");
        assert_eq!(m.contact, Contact::Detected);
    }

    #[test]
    fn reports_contact_lost_when_supported_but_not_detected() {
        let m = parse(&[0b0000_0100, 65]).expect("valid");
        assert_eq!(m.contact, Contact::NotDetected);
        assert!(m.contact.is_lost());
    }

    #[test]
    fn contact_is_unknown_when_unsupported() {
        // Bit 1 is set but bit 2 is not, so bit 1 carries no meaning.
        let m = parse(&[0b0000_0010, 65]).expect("valid");
        assert_eq!(m.contact, Contact::Unknown);
        assert!(!m.contact.is_lost());
    }

    #[test]
    fn parses_energy_expended() {
        // 0x0190 = 400 kJ
        let m = parse(&[0b0000_1000, 72, 0x90, 0x01]).expect("valid");
        assert_eq!(m.bpm, 72);
        assert_eq!(m.energy_expended_kj, Some(400));
    }

    #[test]
    fn parses_rr_intervals() {
        // 1024/1024 s = 1 s, 512/1024 s = 0.5 s
        let m = parse(&[0b0001_0000, 60, 0x00, 0x04, 0x00, 0x02]).expect("valid");
        assert_eq!(m.rr_intervals.len(), 2);
        assert_eq!(m.rr_intervals[0], Duration::from_millis(1000));
        assert_eq!(m.rr_intervals[1], Duration::from_millis(500));
    }

    #[test]
    fn parses_energy_and_rr_together() {
        let m = parse(&[0b0001_1000, 88, 0x64, 0x00, 0x00, 0x04]).expect("valid");
        assert_eq!(m.bpm, 88);
        assert_eq!(m.energy_expended_kj, Some(100));
        assert_eq!(m.rr_intervals, vec![Duration::from_millis(1000)]);
    }

    #[test]
    fn parses_every_optional_field_at_once() {
        let m = parse(&[
            0b0001_1111, // u16 value, contact supported + detected, energy, rr
            0x2C,
            0x01, // 300 bpm
            0x90,
            0x01, // 400 kJ
            0x00,
            0x04, // 1 s
            0x00,
            0x02, // 0.5 s
        ])
        .expect("valid");
        assert_eq!(m.bpm, 300);
        assert_eq!(m.contact, Contact::Detected);
        assert_eq!(m.energy_expended_kj, Some(400));
        assert_eq!(m.rr_intervals.len(), 2);
    }

    #[test]
    fn rejects_an_empty_payload() {
        assert_eq!(parse(&[]), Err(ParseError::Empty));
    }

    #[test]
    fn rejects_a_flags_byte_with_no_value() {
        assert!(matches!(
            parse(&[0b0000_0000]),
            Err(ParseError::Truncated { .. })
        ));
    }

    #[test]
    fn rejects_a_truncated_uint16_value() {
        assert!(matches!(
            parse(&[0b0000_0001, 0x2C]),
            Err(ParseError::Truncated { .. })
        ));
    }

    #[test]
    fn rejects_truncated_energy_expended() {
        assert!(matches!(
            parse(&[0b0000_1000, 70, 0x90]),
            Err(ParseError::Truncated { .. })
        ));
    }

    #[test]
    fn rejects_a_dangling_rr_byte() {
        assert!(matches!(
            parse(&[0b0001_0000, 70, 0x00, 0x04, 0x00]),
            Err(ParseError::Truncated { .. })
        ));
    }

    #[test]
    fn rejects_an_rr_flag_with_no_intervals() {
        assert!(matches!(
            parse(&[0b0001_0000, 70]),
            Err(ParseError::Truncated { .. })
        ));
    }

    #[test]
    fn rejects_trailing_bytes_nothing_asked_for() {
        assert_eq!(
            parse(&[0b0000_0000, 70, 0xFF]),
            Err(ParseError::TrailingBytes { trailing: 1 })
        );
    }

    #[test]
    fn flags_implausible_rates() {
        // Bands emit 0 while they are still looking for a pulse.
        let searching = parse(&[0b0000_0000, 0]).expect("structurally valid");
        assert!(!searching.is_plausible());

        let nonsense = parse(&[0b0000_0001, 0x2C, 0x01]).expect("structurally valid");
        assert!(!nonsense.is_plausible());

        let normal = parse(&[0b0000_0000, 72]).expect("structurally valid");
        assert!(normal.is_plausible());
    }

    #[test]
    fn accepts_the_edges_of_the_plausible_range() {
        for bpm in [MIN_PLAUSIBLE_BPM, MAX_PLAUSIBLE_BPM] {
            let bytes = [0b0000_0001, (bpm & 0xFF) as u8, (bpm >> 8) as u8];
            assert!(parse(&bytes).expect("valid").is_plausible(), "{bpm} bpm");
        }
    }
}
