//! The `test` engine itself, for tests and `pupin-system --test-engine`.

use crate::api::test::{self as api, Event, Op, Reply};
use crate::engine::{Engine, Outcome, Refusal};
use prost::Message;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct TestEngine {
    value: u32,
    job_until: Option<Instant>,
}

impl TestEngine {
    fn value_reply(&self) -> Vec<u8> {
        Reply { pong: String::new(), value: self.value }.encode_to_vec()
    }
}

impl Engine for TestEngine {
    fn name(&self) -> &'static str {
        api::NAME
    }

    fn needs_control(&self, call: &[u8]) -> bool {
        api::needs_control(call)
    }

    fn handle(&mut self, call: &[u8], now: Instant) -> Result<Outcome, Refusal> {
        Ok(match api::decode(call).ok_or_else(|| Refusal::bad_request("not a test call"))? {
            Op::Ping(_) => Outcome::reply(Reply { pong: "pong".into(), value: self.value }.encode_to_vec()),
            Op::Get(_) => Outcome::reply(self.value_reply()),
            Op::Set(s) => {
                self.value = s.value;
                Outcome::reply(self.value_reply()).with_event(Event { value: self.value, job_done: false }.encode_to_vec())
            }
            Op::Job(j) => {
                self.job_until = Some(now + Duration::from_millis(j.ms.into()));
                Outcome::reply(self.value_reply())
            }
        })
    }

    fn deadline(&self) -> Option<Instant> {
        self.job_until
    }

    fn ready(&mut self, now: Instant) -> Vec<Vec<u8>> {
        match self.job_until {
            Some(t) if now >= t => {
                self.job_until = None;
                vec![Event { value: self.value, job_done: true }.encode_to_vec()]
            }
            _ => Vec::new(),
        }
    }

    fn busy(&self) -> bool {
        self.job_until.is_some()
    }
}
