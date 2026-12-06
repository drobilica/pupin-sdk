//! OPAQUE enrolment and mutually authenticated Noise sessions for megaLink over Wi-Fi.

mod pair;
mod records;
pub mod store;

pub use pair::{OpenedPairing, Pairing, PairingTicket};
pub use records::SecureStream;

use hkdf::Hkdf;
use sha2::Sha256;
use snow::{Builder, HandshakeState, TransportState};
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::time::{Duration, Instant};
use zeroize::{Zeroize, Zeroizing};

pub type PublicKey = [u8; 32];
pub const PORT: u16 = 7878;
const PROLOGUE: &[u8] = b"pupin-megalink-wifi-v1";
const PAIRING_PATTERN: &str = "Noise_XXpsk2_25519_ChaChaPoly_SHA256";
const CONNECT_PATTERN: &str = "Noise_IK_25519_ChaChaPoly_SHA256";
const MAX_HANDSHAKE: usize = 2048;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(6);
const ACCEPTED: &[u8] = b"ok";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    View,
    Control,
}

impl Role {
    pub fn name(self) -> &'static str {
        match self {
            Self::View => "view",
            Self::Control => "control",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "view" => Some(Self::View),
            "control" => Some(Self::Control),
            _ => None,
        }
    }
}

pub struct Identity {
    private: Zeroizing<[u8; 32]>,
    public: PublicKey,
}

impl Identity {
    pub fn generate() -> io::Result<Self> {
        let mut key = builder(CONNECT_PATTERN)?.generate_keypair().map_err(auth)?;
        let private = Zeroizing::new(key.private.as_slice().try_into().map_err(auth)?);
        key.private.zeroize();
        let public = key.public.as_slice().try_into().map_err(auth)?;
        Ok(Self { private, public })
    }

    pub fn public_key(&self) -> PublicKey {
        self.public
    }

    pub fn to_bytes(&self) -> Zeroizing<[u8; 64]> {
        let mut bytes = Zeroizing::new([0; 64]);
        bytes[..32].copy_from_slice(self.private.as_slice());
        bytes[32..].copy_from_slice(&self.public);
        bytes
    }

    pub fn from_bytes(bytes: &[u8; 64]) -> Self {
        let (private, public) = bytes.split_at(32);
        Self {
            private: Zeroizing::new(private.try_into().unwrap()),
            public: public.try_into().unwrap(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Peer {
    pub key: PublicKey,
    pub name: String,
    pub role: Role,
}

pub enum Greeting {
    Pair,
    Connect,
}

pub struct Handshake {
    stream: TcpStream,
    deadline: Instant,
}

impl Handshake {
    fn start(stream: TcpStream) -> io::Result<Self> {
        stream.set_nonblocking(false)?;
        stream.set_nodelay(true)?;
        Ok(Self {
            stream,
            deadline: Instant::now() + HANDSHAKE_TIMEOUT,
        })
    }

    pub fn accept(stream: TcpStream) -> io::Result<(Self, Greeting)> {
        let mut channel = Self::start(stream)?;
        let frame = channel.read_frame()?;
        let greeting = match frame.as_slice() {
            b"megalink/wifi/1/pair" => Greeting::Pair,
            b"megalink/wifi/1/connect" => Greeting::Connect,
            _ => return Err(auth(())),
        };
        Ok((channel, greeting))
    }

    fn read_frame(&mut self) -> io::Result<Vec<u8>> {
        let mut header = [0; 2];
        self.read_exact(&mut header)?;
        let size = u16::from_be_bytes(header) as usize;
        if size == 0 || size > MAX_HANDSHAKE {
            return Err(auth(()));
        }
        let mut frame = vec![0; size];
        self.read_exact(&mut frame)?;
        Ok(frame)
    }

    fn write_frame(&mut self, data: &[u8]) -> io::Result<()> {
        if data.is_empty() || data.len() > MAX_HANDSHAKE {
            return Err(auth(()));
        }
        self.write_all(&(data.len() as u16).to_be_bytes())?;
        self.write_all(data)
    }

    fn read_exact(&mut self, mut buf: &mut [u8]) -> io::Result<()> {
        while !buf.is_empty() {
            self.stream.set_read_timeout(Some(self.remaining()?))?;
            match self.stream.read(buf) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "connection closed",
                    ));
                }
                Ok(count) => buf = &mut buf[count..],
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }

    fn write_all(&mut self, mut buf: &[u8]) -> io::Result<()> {
        while !buf.is_empty() {
            self.stream.set_write_timeout(Some(self.remaining()?))?;
            match self.stream.write(buf) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "connection closed",
                    ));
                }
                Ok(count) => buf = &buf[count..],
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }

    fn remaining(&self) -> io::Result<Duration> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "megaLink Wi-Fi handshake expired",
            ))
        } else {
            Ok(left)
        }
    }

    fn read_noise(&mut self, noise: &mut HandshakeState) -> io::Result<()> {
        let input = self.read_frame()?;
        let mut payload = [0; MAX_HANDSHAKE];
        if noise.read_message(&input, &mut payload).map_err(auth)? != 0 {
            return Err(auth(()));
        }
        Ok(())
    }

    fn write_noise(&mut self, noise: &mut HandshakeState) -> io::Result<()> {
        let mut output = [0; MAX_HANDSHAKE];
        let size = noise.write_message(&[], &mut output).map_err(auth)?;
        self.write_frame(&output[..size])
    }

    fn secure(self, noise: HandshakeState) -> io::Result<SecureStream> {
        self.stream.set_read_timeout(None)?;
        self.stream.set_write_timeout(None)?;
        Ok(SecureStream::new(
            self.stream,
            noise.into_transport_mode().map_err(auth)?,
        ))
    }

    fn read_sealed(&mut self, noise: &mut TransportState) -> io::Result<Zeroizing<Vec<u8>>> {
        let input = self.read_frame()?;
        let mut output = Zeroizing::new(vec![0; input.len()]);
        let size = noise.read_message(&input, &mut output).map_err(auth)?;
        output.truncate(size);
        Ok(output)
    }

    fn write_sealed(&mut self, noise: &mut TransportState, data: &[u8]) -> io::Result<()> {
        let mut output = [0; MAX_HANDSHAKE];
        let size = noise.write_message(data, &mut output).map_err(auth)?;
        self.write_frame(&output[..size])
    }

    pub fn pair(
        mut self,
        identity: &Identity,
        ticket: impl FnOnce() -> Option<PairingTicket>,
        commit: impl FnOnce(u64, Peer) -> io::Result<()>,
    ) -> io::Result<()> {
        let request =
            opaque_ke::CredentialRequest::deserialize(&self.read_frame()?).map_err(auth)?;
        let ticket = ticket().ok_or_else(|| auth(()))?;
        let key = ticket.authenticate(&mut self, request)?;
        let mut noise = pairing_builder(identity, &key)?
            .build_responder()
            .map_err(auth)?;
        self.read_noise(&mut noise)?;
        self.write_noise(&mut noise)?;
        self.read_noise(&mut noise)?;
        let client = peer_key(&noise)?;
        let mut transport = noise.into_transport_mode().map_err(auth)?;
        let name = self.read_sealed(&mut transport)?;
        let name = std::str::from_utf8(&name).map_err(auth)?;
        validate_name(name)?;
        self.remaining()?;
        commit(
            ticket.id(),
            Peer {
                key: client,
                name: name.into(),
                role: ticket.role(),
            },
        )?;
        self.write_sealed(&mut transport, ACCEPTED)?;
        let _ = self.stream.shutdown(Shutdown::Write);
        Ok(())
    }

    pub fn connect(
        mut self,
        identity: &Identity,
        authorize: impl FnOnce(&PublicKey) -> Option<Role>,
    ) -> io::Result<(SecureStream, PublicKey, Role)> {
        let mut noise = builder(CONNECT_PATTERN)?
            .local_private_key(identity.private.as_slice())
            .map_err(auth)?
            .build_responder()
            .map_err(auth)?;
        self.read_noise(&mut noise)?;
        let peer = peer_key(&noise)?;
        let role = authorize(&peer).ok_or_else(|| auth(()))?;
        self.write_noise(&mut noise)?;
        Ok((self.secure(noise)?, peer, role))
    }
}

pub fn pair_client(
    stream: TcpStream,
    identity: &Identity,
    code: &str,
    name: &str,
    save_pin: impl FnOnce(PublicKey) -> io::Result<()>,
) -> io::Result<()> {
    validate_name(name)?;
    let mut channel = Handshake::start(stream)?;
    channel.write_frame(b"megalink/wifi/1/pair")?;
    let key = pair::authenticate_client(&mut channel, code)?;
    let mut noise = pairing_builder(identity, &key)?
        .build_initiator()
        .map_err(auth)?;
    channel.write_noise(&mut noise)?;
    channel.read_noise(&mut noise)?;
    let device = peer_key(&noise)?;
    channel.write_noise(&mut noise)?;
    let mut transport = noise.into_transport_mode().map_err(auth)?;
    save_pin(device)?;
    channel.write_sealed(&mut transport, name.as_bytes())?;
    if channel.read_sealed(&mut transport)?.as_slice() != ACCEPTED {
        return Err(auth(()));
    }
    Ok(())
}

pub fn connect_client(
    stream: TcpStream,
    identity: &Identity,
    device: &PublicKey,
) -> io::Result<SecureStream> {
    let mut channel = Handshake::start(stream)?;
    channel.write_frame(b"megalink/wifi/1/connect")?;
    let mut noise = builder(CONNECT_PATTERN)?
        .local_private_key(identity.private.as_slice())
        .map_err(auth)?
        .remote_public_key(device)
        .map_err(auth)?
        .build_initiator()
        .map_err(auth)?;
    channel.write_noise(&mut noise)?;
    channel.read_noise(&mut noise)?;
    channel.secure(noise)
}

fn builder(pattern: &str) -> io::Result<Builder<'_>> {
    Builder::new(pattern.parse().map_err(auth)?)
        .prologue(PROLOGUE)
        .map_err(auth)
}

fn pairing_builder<'a>(identity: &'a Identity, key: &'a [u8; 32]) -> io::Result<Builder<'a>> {
    builder(PAIRING_PATTERN)?
        .local_private_key(identity.private.as_slice())
        .map_err(auth)?
        .psk(2, key)
        .map_err(auth)
}

fn peer_key(noise: &HandshakeState) -> io::Result<PublicKey> {
    noise
        .get_remote_static()
        .ok_or_else(|| auth(()))?
        .try_into()
        .map_err(auth)
}

fn session_psk(session_key: &[u8]) -> io::Result<Zeroizing<[u8; 32]>> {
    let hkdf = Hkdf::<Sha256>::new(Some(PROLOGUE), session_key);
    let mut key = Zeroizing::new([0; 32]);
    hkdf.expand(b"OPAQUE session to Noise pairing PSK", key.as_mut())
        .map_err(auth)?;
    Ok(key)
}

fn auth(_: impl Sized) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "megaLink Wi-Fi authentication failed",
    )
}

pub fn validate_name(name: &str) -> io::Result<()> {
    if name.is_empty()
        || name.len() > 32
        || name.trim() != name
        || !name.bytes().all(|b| (32..=126).contains(&b))
    {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "device name must be 1 to 32 printable ASCII characters",
        ))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn pairing_pins_both_peers_and_reconnects_with_encrypted_records() {
        let server = Identity::generate().unwrap();
        let server_key = server.public_key();
        let client = Identity::generate().unwrap();
        let client_key = client.public_key();
        let mut pairing = Pairing::default();
        let opened = pairing.begin(Role::View).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let thread = std::thread::spawn(move || {
            let socket = listener.accept().unwrap().0;
            let (channel, Greeting::Pair) = Handshake::accept(socket).unwrap() else {
                panic!("pair mode")
            };
            let pairing = std::cell::RefCell::new(pairing);
            channel
                .pair(
                    &server,
                    || pairing.borrow_mut().ticket(Instant::now()),
                    |id, peer| {
                        assert_eq!(
                            peer,
                            Peer {
                                key: client_key,
                                role: Role::View,
                                name: "Viewer".into()
                            }
                        );
                        assert!(pairing.borrow_mut().take(id, Instant::now()));
                        Ok(())
                    },
                )
                .unwrap();
            let socket = listener.accept().unwrap().0;
            let (channel, Greeting::Connect) = Handshake::accept(socket).unwrap() else {
                panic!("connect mode")
            };
            let (mut secure, key, role) = channel
                .connect(&server, |key| (*key == client_key).then_some(Role::View))
                .unwrap();
            assert_eq!((key, role), (client_key, Role::View));
            let mut body = vec![0; 32_999];
            secure.read_exact(&mut body).unwrap();
            assert!(body.iter().all(|&b| b == 0x67));
            secure.write_all(b"returned").unwrap();
            secure.flush().unwrap();
        });
        let mut pin = None;
        pair_client(
            TcpStream::connect(address).unwrap(),
            &client,
            &opened.code,
            "Viewer",
            |key| {
                pin = Some(key);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(pin, Some(server_key));
        let mut secure =
            connect_client(TcpStream::connect(address).unwrap(), &client, &pin.unwrap()).unwrap();
        secure.write_all(&vec![0x67; 32_999]).unwrap();
        secure.flush().unwrap();
        let mut reply = Vec::new();
        secure.read_to_end(&mut reply).unwrap();
        assert_eq!(&reply, b"returned");
        thread.join().unwrap();
    }

    #[test]
    fn guessing_or_expiry_never_enrolls_a_peer() {
        let server = Identity::generate().unwrap();
        let client = Identity::generate().unwrap();
        let mut pairing = Pairing::default();
        let opened = pairing.begin(Role::Control).unwrap();
        let wrong = if opened.code.as_str() == "00000000" {
            "00000001"
        } else {
            "00000000"
        };
        let ticket = pairing.ticket(Instant::now()).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let thread = std::thread::spawn(move || {
            let (channel, _) = Handshake::accept(listener.accept().unwrap().0).unwrap();
            assert!(
                channel
                    .pair(&server, || Some(ticket), |_, _| panic!("bad code admitted"))
                    .is_err()
            );
        });
        assert!(
            pair_client(
                TcpStream::connect(address).unwrap(),
                &client,
                wrong,
                "Viewer",
                |_| panic!("bad pin saved")
            )
            .is_err()
        );
        thread.join().unwrap();
        for _ in 0..4 {
            assert!(pairing.ticket(Instant::now()).is_some());
        }
        assert!(pairing.ticket(Instant::now()).is_none());
        assert!(!pairing.take(opened.id, opened.expires));
    }
}
