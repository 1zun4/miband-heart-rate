use thiserror::Error;

/// Something the user can be told to do about a failure.
pub trait Explain {
    /// A short, actionable suggestion, or `None` when there is nothing useful
    /// to add beyond the message itself.
    fn hint(&self) -> Option<String>;
}

#[derive(Debug, Error)]
pub enum BleError {
    #[error("no Bluetooth adapter is available")]
    NoAdapter,

    #[error("the Bluetooth adapter never became available")]
    AdapterUnavailable,

    #[error("no heart rate device appeared within {0} seconds")]
    ScanTimedOut(u64),

    #[error("the saved device is not reachable")]
    DeviceNotFound,

    #[error("could not connect to the band")]
    ConnectFailed(#[source] bluest::Error),

    #[error("connecting to the band took longer than {0} seconds")]
    ConnectTimedOut(u64),

    #[error("the band does not expose a heart rate service")]
    NoHeartRateService,

    #[error("the band does not expose a heart rate measurement characteristic")]
    NoMeasurementCharacteristic,

    #[error("the heart rate characteristic cannot send notifications")]
    NotifyUnsupported,

    #[error("the band refused the connection because it is not paired")]
    NotAuthorized,

    #[error("Bluetooth error")]
    Bluetooth(#[from] bluest::Error),
}

impl Explain for BleError {
    fn hint(&self) -> Option<String> {
        match self {
            Self::NoAdapter => {
                Some("Make sure your computer has Bluetooth and that it is switched on.".into())
            }
            Self::AdapterUnavailable => {
                Some("Switch Bluetooth on and run the program again.".into())
            }
            Self::ScanTimedOut(_) | Self::DeviceNotFound => Some(
                "On the band, open Settings -> Share heart rate and start sharing, \
                 then keep the band close to your computer."
                    .into(),
            ),
            Self::ConnectFailed(_) | Self::ConnectTimedOut(_) => Some(
                "Move the band closer, make sure nothing else is connected to it, and try again."
                    .into(),
            ),
            Self::NoHeartRateService | Self::NoMeasurementCharacteristic => Some(
                "Heart rate sharing is probably switched off on the band. \
                 Open Settings -> Share heart rate and start sharing."
                    .into(),
            ),
            Self::NotifyUnsupported => {
                Some("This device is not a heart rate monitor this program can read.".into())
            }
            Self::NotAuthorized => {
                Some("Pair the band with your computer, then run --reconfigure.".into())
            }
            Self::Bluetooth(_) => None,
        }
    }
}

/// Maps a [`bluest::Error`] onto our own vocabulary so the supervisor can make
/// a recovery decision instead of retrying everything the same way.
pub(crate) fn classify(err: bluest::Error) -> BleError {
    use bluest::error::ErrorKind;
    match err.kind() {
        ErrorKind::AdapterUnavailable => BleError::AdapterUnavailable,
        ErrorKind::NotFound => BleError::DeviceNotFound,
        ErrorKind::NotAuthorized => BleError::NotAuthorized,
        ErrorKind::ConnectionFailed | ErrorKind::NotConnected => BleError::ConnectFailed(err),
        _ => BleError::Bluetooth(err),
    }
}
