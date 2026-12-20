use super::{Link, Store, WirelessOpenError, WirelessTarget, check_session};
use megalink_proto::{Body, Decoder, EngineCall, FramePull, SessionAccess, StatePull, Welcome};
use prost::Message;
use pupin_engine::api::wifi;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

impl WirelessTarget {
    pub fn remember(address: &str, ble: &str) -> Result<(), String> {
        let wifi = Link::open_wifi(address, "megalink-setup")?;
        let bond = Link::open_ble(ble, "megalink-setup")?;
        check_session(wifi.welcome(), bond.welcome())?;
        Store::client()
            .and_then(|store| store.save_target(address, ble))
            .map_err(|e| e.to_string())
    }

    pub fn saved() -> Result<(String, String), String> {
        Store::client()
            .and_then(|store| store.target())
            .map_err(|e| e.to_string())
    }
}

pub(super) enum Recovery {
    Waiting(Instant),
    Checking(JoinHandle<Result<(Instant, Link), WirelessOpenError>>),
    Disabled,
}

pub(crate) fn verify_return(
    mut candidate: Link,
    previous: &Welcome,
    viewer: bool,
) -> Result<(Instant, Link), WirelessOpenError> {
    check_session(previous, candidate.welcome()).map_err(WirelessOpenError::Other)?;
    for round in 0..2 {
        if round > 0 {
            thread::sleep(Duration::from_secs(1));
        }
        let state = candidate.request(Body::StatePull(StatePull {}), Duration::from_secs(2))?;
        let Body::State(display) = state else {
            return Err(WirelessOpenError::Other(super::describe(&state)));
        };
        if viewer && round == 1 && display.screen_on {
            let response = candidate.request(
                Body::FramePull(FramePull { full: true }),
                candidate.frame_timeout(),
            )?;
            let Body::Frame(frame) = response else {
                return Err(WirelessOpenError::Unreachable(super::describe(&response)));
            };
            Decoder::new()
                .apply(&frame)
                .map_err(|e| WirelessOpenError::Other(e.to_string()))?;
        }
    }
    Ok((Instant::now(), candidate))
}

fn should_wake(state: &wifi::State) -> bool {
    state.present && !state.radio && state.job == wifi::Job::None as i32
}

impl Link {
    fn radio(&mut self, op: wifi::Op) -> Result<wifi::State, WirelessOpenError> {
        let data = wifi::call(op);
        let reply = self.request(
            Body::EngineCall(EngineCall {
                engine: wifi::NAME.into(),
                control: wifi::needs_control(&data),
                data,
            }),
            Duration::from_secs(3),
        )?;
        match reply {
            Body::EngineReply(reply) => wifi::State::decode(reply.data.as_slice())
                .map_err(|e| WirelessOpenError::Other(e.to_string())),
            other => Err(WirelessOpenError::Other(super::describe(&other))),
        }
    }

    pub(crate) fn wake_radio(&mut self) -> Result<(), WirelessOpenError> {
        if self.welcome.access() != SessionAccess::Control {
            return Ok(());
        }
        for i in 0..4 {
            if i > 0 {
                thread::sleep(Duration::from_millis(300));
            }
            let state = self.radio(wifi::Op::Get(wifi::Get {}))?;
            if should_wake(&state) {
                self.radio(wifi::Op::SetRadio(wifi::SetRadio { on: true }))?;
            }
            if state.job != wifi::Job::Reading as i32 {
                break;
            }
        }
        Ok(())
    }

    /// Poll between complete operations. A successful handoff invalidates stream state.
    pub fn maintain_wifi(&mut self, address: &str, viewer: bool) -> bool {
        if !self.is_ble() {
            return false;
        }
        let now = Instant::now();
        match self.recovery.take() {
            None => {
                if let Err(e) = self.wake_radio() {
                    eprintln!("megalink: Wi-Fi wake unavailable ({e}), continuing on BLE");
                }
                self.recovery = Some(Recovery::Waiting(Instant::now() + Duration::from_secs(3)));
            }
            Some(Recovery::Waiting(next)) if now >= next => {
                let address = address.to_owned();
                let previous = self.welcome.clone();
                self.recovery = Some(Recovery::Checking(thread::spawn(move || {
                    let link = Self::open_wifi_checked(&address, "megalink-return")?;
                    verify_return(link, &previous, viewer)
                })));
            }
            Some(Recovery::Checking(worker)) if worker.is_finished() => match worker.join() {
                Ok(Ok((checked, mut next))) if checked.elapsed() < Duration::from_secs(2) => {
                    next.reopen = self.reopen.take();
                    *self = next;
                    return true;
                }
                Ok(Err(WirelessOpenError::Other(error))) => {
                    eprintln!("megalink: Wi-Fi check failed ({error}), keeping BLE");
                    self.recovery = Some(Recovery::Disabled);
                }
                _ => self.recovery = Some(Recovery::Waiting(now + Duration::from_secs(10))),
            },
            pending => self.recovery = pending,
        }
        false
    }
}
