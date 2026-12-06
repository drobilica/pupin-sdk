use crate::{CallError, Client};
use std::os::fd::{AsRawFd, RawFd};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const CALL_WAIT: Duration = Duration::from_secs(1);
const RETRY_AFTER: Duration = Duration::from_secs(5);

#[derive(Debug, PartialEq)]
pub enum LinkNews {
    Connected(Vec<u8>),
    Event(Vec<u8>),
    /// An event read before the state snapshot in the reply.
    BeforeReply(Vec<u8>),
    Reply(Vec<u8>),
    Failed(String),
    /// The old connection was lost. A new snapshot follows in this batch.
    Reconnecting,
    Unreachable,
}

pub struct EngineLink {
    engine: &'static str,
    socket: PathBuf,
    get: Vec<u8>,
    client: Option<Client>,
    retry_at: Option<Instant>,
}

impl EngineLink {
    pub fn open(engine: &'static str, socket: PathBuf, get: Vec<u8>, now: Instant) -> (Self, Vec<LinkNews>) {
        let mut link = Self { engine, socket, get, client: None, retry_at: None };
        let news = link.reconnect(now);
        (link, news)
    }

    pub fn fd(&self) -> Option<RawFd> {
        self.client.as_ref().map(AsRawFd::as_raw_fd)
    }

    pub fn retry_at(&self) -> Option<Instant> {
        self.retry_at
    }

    pub fn is_up(&self) -> bool {
        self.client.is_some()
    }

    pub fn poll(&mut self, now: Instant) -> Vec<LinkNews> {
        let Some(client) = self.client.as_mut() else {
            return if self.retry_at.is_some_and(|t| now >= t) { self.reconnect(now) } else { Vec::new() };
        };
        match client.events_now() {
            Ok(events) => events.into_iter().map(|e| LinkNews::Event(e.data)).collect(),
            Err(e) => self.lost(&e, now),
        }
    }

    pub fn call(&mut self, data: Vec<u8>, control: bool, now: Instant) -> Vec<LinkNews> {
        let mut news = if self.client.is_none() { self.reconnect(now) } else { Vec::new() };
        let Some(client) = self.client.as_mut() else {
            news.push(LinkNews::Failed(format!("the {} engine is not running", self.engine)));
            return news;
        };
        match client.call(self.engine, data, control, CALL_WAIT) {
            Ok(reply) => {
                news.extend(client.take_queued_events().map(|e| LinkNews::BeforeReply(e.data)));
                news.push(LinkNews::Reply(reply));
            }
            Err(e @ CallError::Refused(..)) => {
                news.extend(client.take_queued_events().map(|e| LinkNews::Event(e.data)));
                news.push(LinkNews::Failed(e.to_string()));
            }
            Err(e) => {
                news.extend(self.lost(&e, now));
                news.push(LinkNews::Failed(e.to_string()));
                return news;
            }
        }
        news.extend(self.poll(now));
        news
    }

    fn reconnect(&mut self, now: Instant) -> Vec<LinkNews> {
        let connected = Client::at(&self.socket).map_err(CallError::from).and_then(|mut c| {
            c.watch(self.engine, CALL_WAIT)?;
            let reply = c.call(self.engine, self.get.clone(), false, CALL_WAIT)?;
            drop(c.take_queued_events());
            let events = c.events_now()?;
            Ok((c, reply, events))
        });
        match connected {
            Ok((c, reply, events)) => {
                self.client = Some(c);
                self.retry_at = None;
                let mut news = vec![LinkNews::Connected(reply)];
                news.extend(events.into_iter().map(|e| LinkNews::Event(e.data)));
                news
            }
            Err(_) => {
                self.retry_at = Some(now + RETRY_AFTER);
                vec![LinkNews::Unreachable]
            }
        }
    }

    fn lost(&mut self, e: &CallError, now: Instant) -> Vec<LinkNews> {
        eprintln!("{} engine: {e}", self.engine);
        self.client = None;
        let mut news = self.reconnect(now);
        if self.client.is_some() {
            news.insert(0, LinkNews::Reconnecting);
        }
        news
    }
}
