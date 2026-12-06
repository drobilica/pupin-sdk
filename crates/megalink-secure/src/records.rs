use snow::TransportState;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::os::fd::{AsRawFd, RawFd};
use std::time::Duration;

const BLOCK: usize = 16_384;
const TAG: usize = 16;

pub struct SecureStream {
    tcp: TcpStream,
    noise: TransportState,
    receive: Vec<u8>,
    plaintext: Vec<u8>,
    read_at: usize,
    send: Vec<u8>,
    sent: usize,
}

impl SecureStream {
    pub(super) fn new(tcp: TcpStream, noise: TransportState) -> Self {
        Self {
            tcp,
            noise,
            receive: Vec::new(),
            plaintext: Vec::new(),
            read_at: 0,
            send: Vec::new(),
            sent: 0,
        }
    }

    pub fn set_nonblocking(&self, enabled: bool) -> io::Result<()> {
        self.tcp.set_nonblocking(enabled)
    }

    pub fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.tcp.set_write_timeout(timeout)
    }

    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.tcp.set_read_timeout(timeout)
    }

    pub fn socket(&self) -> &TcpStream {
        &self.tcp
    }

    pub fn wants_write(&self) -> bool {
        self.sent < self.send.len()
    }

    fn receive_block(&mut self) -> io::Result<bool> {
        loop {
            let remaining = if self.receive.len() < 2 {
                2 - self.receive.len()
            } else {
                let size = u16::from_be_bytes([self.receive[0], self.receive[1]]) as usize;
                if !(TAG + 1..=BLOCK + TAG).contains(&size) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "invalid secure record length",
                    ));
                }
                let left = 2 + size - self.receive.len();
                if left == 0 {
                    self.plaintext.resize(size - TAG, 0);
                    let size = self
                        .noise
                        .read_message(&self.receive[2..], &mut self.plaintext)
                        .map_err(|_| {
                            io::Error::new(
                                io::ErrorKind::InvalidData,
                                "secure record authentication failed",
                            )
                        })?;
                    self.plaintext.truncate(size);
                    self.receive.clear();
                    self.read_at = 0;
                    return Ok(true);
                }
                left
            };
            let mut bytes = [0; 4096];
            let remaining = remaining.min(bytes.len());
            let count = self.tcp.read(&mut bytes[..remaining])?;
            if count == 0 && self.receive.is_empty() {
                return Ok(false);
            }
            if count == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "incomplete secure record",
                ));
            }
            self.receive.extend_from_slice(&bytes[..count]);
        }
    }
}

impl AsRawFd for SecureStream {
    fn as_raw_fd(&self) -> RawFd {
        self.tcp.as_raw_fd()
    }
}

impl Read for SecureStream {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if output.is_empty() || self.read_at == self.plaintext.len() && !self.receive_block()? {
            return Ok(0);
        }
        let length = output.len().min(self.plaintext.len() - self.read_at);
        output[..length].copy_from_slice(&self.plaintext[self.read_at..self.read_at + length]);
        self.read_at += length;
        Ok(length)
    }
}

impl Write for SecureStream {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        if input.is_empty() {
            return Ok(0);
        }
        self.flush()?;
        let length = input.len().min(BLOCK);
        self.send.resize(2 + length + TAG, 0);
        let size = self
            .noise
            .write_message(&input[..length], &mut self.send[2..])
            .map_err(io::Error::other)?;
        self.send[..2].copy_from_slice(&(size as u16).to_be_bytes());
        self.send.truncate(2 + size);
        match self.flush() {
            Ok(()) => Ok(length),
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => Ok(length),
            Err(err) => Err(err),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        while self.wants_write() {
            match self.tcp.write(&self.send[self.sent..]) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "connection closed",
                    ));
                }
                Ok(count) => self.sent += count,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) => return Err(err),
            }
        }
        self.send.clear();
        self.sent = 0;
        Ok(())
    }
}
