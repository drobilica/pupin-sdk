use megalink_client::{Link, describe};
use megalink_proto::{
    Body, Decoder, Envelope, FailureCode, FramePull, SessionAccess, State, StatePull,
};
use megalink_secure::store::Store;
use std::time::{Duration, Instant};

const STATE_TIMEOUT: Duration = Duration::from_millis(750);
const FRAME_WAIT: Duration = Duration::from_millis(160);

pub struct View {
    link: Link,
    decoder: Decoder,
    pending: Option<u32>,
}

impl View {
    pub fn open(store: &Store, address: &str) -> Result<Self, String> {
        if store.pin(address).map_err(|e| e.to_string())?.is_none() {
            return Err(format!("pair by running megalink-web --pair {address}"));
        }
        let link = Link::open_wifi_in(store, address, "megalink-web")?;
        match link.welcome().access() {
            SessionAccess::View => {}
            SessionAccess::Unreported => {
                return Err(
                    "the device needs a megaLink daemon built with SDK v0.19.1 or newer".into(),
                );
            }
            _ => {
                return Err(
                    "the browser needs a view grant. In Settings, use Pair for viewing.".into(),
                );
            }
        }
        Ok(Self {
            link,
            decoder: Decoder::new(),
            pending: None,
        })
    }

    pub fn frame(&mut self) -> Result<Option<&[u8]>, String> {
        if !self.state()?.screen_on {
            self.clear();
            return Ok(None);
        }
        if self.pending.is_none() {
            self.pending = Some(self.link.send(Body::FramePull(FramePull {
                full: !self.decoder.synced(),
            }))?);
        }
        let deadline = Instant::now() + FRAME_WAIT;
        while self.pending.is_some() {
            let left = deadline.saturating_duration_since(Instant::now());
            let Some(message) = self.link.receive(left)? else {
                break;
            };
            self.frame_reply(message)?;
        }
        if self.decoder.synced() && !self.state()?.screen_on {
            self.clear();
        }
        Ok(self.decoder.synced().then(|| self.decoder.frame()))
    }

    fn state(&mut self) -> Result<State, String> {
        let id = self.link.send(Body::StatePull(StatePull {}))?;
        let deadline = Instant::now() + STATE_TIMEOUT;
        while let Some(message) = self
            .link
            .receive(deadline.saturating_duration_since(Instant::now()))?
        {
            if message.id == id {
                return match message.body {
                    Some(Body::State(state)) => Ok(state),
                    Some(other) => Err(describe(&other)),
                    None => Err("empty device state reply".into()),
                };
            }
            self.frame_reply(message)?;
        }
        Err("the device did not report its display state".into())
    }

    fn frame_reply(&mut self, message: Envelope) -> Result<(), String> {
        if Some(message.id) != self.pending {
            return Ok(());
        }
        self.pending = None;
        match message.body {
            Some(Body::Frame(update)) => self.decoder.apply(&update).map_err(|e| e.to_string()),
            Some(Body::Failure(failure)) if failure.code() == FailureCode::Busy => {
                self.clear();
                Ok(())
            }
            Some(other) => Err(describe(&other)),
            None => Err("empty frame reply".into()),
        }
    }

    fn clear(&mut self) {
        self.decoder = Decoder::new();
        self.pending = None;
    }
}

#[cfg(test)]
mod tests;
