use super::{Link, WirelessOpenError};
use megalink_proto::{Body, StatePull, Welcome};
use std::time::Duration;

/// Providing both addresses explicitly authorizes fallback to that bonded peer.
#[derive(Clone)]
pub enum WirelessTarget {
    Wifi {
        address: String,
        fallback: Option<String>,
    },
    Ble(String),
}

impl WirelessTarget {
    pub fn new(wifi: Option<String>, ble: Option<String>) -> Option<Self> {
        match wifi {
            Some(address) => Some(Self::Wifi {
                address,
                fallback: ble,
            }),
            None => ble.map(Self::Ble),
        }
    }

    fn select<T>(
        &self,
        failed_wifi: bool,
        mut open: impl FnMut(bool, &str) -> Result<T, WirelessOpenError>,
    ) -> Result<T, WirelessOpenError> {
        match self {
            Self::Ble(address) => open(true, address),
            Self::Wifi {
                address,
                fallback: Some(ble),
            } if failed_wifi => match open(true, ble) {
                Err(WirelessOpenError::Unreachable(_)) => open(false, address),
                result => result,
            },
            Self::Wifi { address, fallback } => match (open(false, address), fallback) {
                (Err(WirelessOpenError::Unreachable(_)), Some(ble)) => open(true, ble),
                (result, _) => result,
            },
        }
    }

    /// One connection round for streaming clients that manage their own decoder.
    /// After a Wi-Fi feed stalls, try the enrolled fallback before Wi-Fi can
    /// win another handshake without delivering frames.
    pub fn open_once(&self, client: &str, failed_wifi: bool) -> Result<Link, WirelessOpenError> {
        self.select(failed_wifi, |ble, address| open_peer(ble, address, client))
    }

    /// Recover synchronous read requests. Streaming send/receive remain session-local.
    pub fn connect(self, client: &str) -> Result<Link, String> {
        let client = client.to_owned();
        self.connect_with(move |ble, address| open_peer(ble, address, &client))
    }

    fn connect_with(
        self,
        open: impl Fn(bool, &str) -> Result<Link, WirelessOpenError> + Send + Sync + 'static,
    ) -> Result<Link, String> {
        let mut link = retry(|| self.select(false, &open))?;
        link.reopen = Some(Box::new(move |previous, failed_wifi| {
            // A handshake alone doesn't prove the device is answering requests.
            retry(|| {
                self.select(failed_wifi, |ble, address| {
                    let mut next = open(ble, address)?;
                    check_session(previous, &next.welcome).map_err(WirelessOpenError::Other)?;
                    let state =
                        next.request(Body::StatePull(StatePull {}), Duration::from_secs(5))?;
                    if !matches!(state, Body::State(_)) {
                        return Err(WirelessOpenError::Other(super::describe(&state)));
                    }
                    Ok((next, state))
                })
            })
        }));
        Ok(link)
    }
}

fn open_peer(ble: bool, address: &str, client: &str) -> Result<Link, WirelessOpenError> {
    if ble {
        Link::open_ble_checked(address, client)
    } else {
        Link::open_wifi_checked(address, client)
    }
}

fn retry<T>(mut open: impl FnMut() -> Result<T, WirelessOpenError>) -> Result<T, String> {
    let mut result = open();
    for delay in [250, 750] {
        if !matches!(result, Err(WirelessOpenError::Unreachable(_))) {
            break;
        }
        std::thread::sleep(Duration::from_millis(delay));
        result = open();
    }
    result.map_err(|e| e.to_string())
}

pub fn check_session(previous: &Welcome, next: &Welcome) -> Result<(), String> {
    if previous.device != next.device
        || previous.version != next.version
        || previous.access != next.access
    {
        return Err("device, protocol or access changed during reconnect".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
