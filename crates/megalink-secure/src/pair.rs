use crate::{Handshake, Role, auth, session_psk};
use opaque_ke::{
    CipherSuite, ClientLogin, ClientLoginFinishParameters, ClientRegistration,
    ClientRegistrationFinishParameters, CredentialFinalization, CredentialRequest,
    CredentialResponse, Ristretto255, ServerLogin, ServerLoginParameters, ServerRegistration,
    ServerSetup, TripleDh,
};
use rand::{Rng, rngs::OsRng};
use sha2::Sha512;
use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const PAIR_TIME: Duration = Duration::from_secs(120);
const ATTEMPTS: u8 = 5;
const CREDENTIAL: &[u8] = b"pupin-megalink-wifi-v1/pairing-code";

pub(crate) struct Suite;

impl CipherSuite for Suite {
    type OprfCs = Ristretto255;
    type KeyExchange = TripleDh<Ristretto255, Sha512>;
    type Ksf = opaque_ke::argon2::Argon2<'static>;
}

struct Secret {
    setup: ServerSetup<Suite>,
    record: Zeroizing<Vec<u8>>,
}

pub struct OpenedPairing {
    pub code: Zeroizing<String>,
    pub expires: Instant,
    pub id: u64,
}

struct Window {
    secret: Arc<Secret>,
    id: u64,
    expires: Instant,
    attempts: u8,
    role: Role,
}

#[derive(Default)]
pub struct Pairing {
    window: Option<Window>,
    next: u64,
}

impl Pairing {
    pub fn begin(&mut self, role: Role) -> io::Result<OpenedPairing> {
        let mut random = OsRng;
        let code = Zeroizing::new(format!("{:08}", random.gen_range(0..100_000_000u32)));
        let setup = ServerSetup::<Suite>::new(&mut random);
        let client =
            ClientRegistration::<Suite>::start(&mut random, code.as_bytes()).map_err(auth)?;
        let server = ServerRegistration::start(&setup, client.message, CREDENTIAL).map_err(auth)?;
        let client = client
            .state
            .finish(
                &mut random,
                code.as_bytes(),
                server.message,
                ClientRegistrationFinishParameters::default(),
            )
            .map_err(auth)?;
        let record = Zeroizing::new(
            ServerRegistration::finish(client.message)
                .serialize()
                .to_vec(),
        );
        self.next = self.next.wrapping_add(1).max(1);
        let expires = Instant::now() + PAIR_TIME;
        let id = self.next;
        self.window = Some(Window {
            secret: Arc::new(Secret { setup, record }),
            id,
            expires,
            attempts: ATTEMPTS,
            role,
        });
        Ok(OpenedPairing { code, expires, id })
    }

    pub fn ticket(&mut self, now: Instant) -> Option<PairingTicket> {
        let window = self
            .window
            .as_mut()
            .filter(|window| now < window.expires && window.attempts > 0)?;
        window.attempts -= 1;
        Some(PairingTicket {
            secret: window.secret.clone(),
            id: window.id,
            role: window.role,
        })
    }

    pub fn active(&self, now: Instant) -> Option<u64> {
        self.window
            .as_ref()
            .filter(|w| now < w.expires)
            .map(|w| w.id)
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.window.as_ref().map(|window| window.expires)
    }

    pub fn exhausted(&self, id: u64, now: Instant) -> bool {
        self.active(now) == Some(id)
            && self
                .window
                .as_ref()
                .is_some_and(|w| w.attempts == 0 && Arc::strong_count(&w.secret) == 1)
    }

    pub fn take(&mut self, id: u64, now: Instant) -> bool {
        if self.active(now) != Some(id) {
            return false;
        }
        self.window = None;
        true
    }
}

pub struct PairingTicket {
    secret: Arc<Secret>,
    id: u64,
    role: Role,
}

impl PairingTicket {
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn role(&self) -> Role {
        self.role
    }

    pub(crate) fn authenticate(
        &self,
        channel: &mut Handshake,
        request: CredentialRequest<Suite>,
    ) -> io::Result<Zeroizing<[u8; 32]>> {
        let record = ServerRegistration::deserialize(&self.secret.record).map_err(auth)?;
        let params = ServerLoginParameters {
            context: Some(CREDENTIAL),
            ..ServerLoginParameters::default()
        };
        let server = ServerLogin::start(
            &mut OsRng,
            &self.secret.setup,
            Some(record),
            request,
            CREDENTIAL,
            params.clone(),
        )
        .map_err(auth)?;
        channel.write_frame(&server.message.serialize())?;
        let finish = CredentialFinalization::deserialize(&channel.read_frame()?).map_err(auth)?;
        let result = server.state.finish(finish, params).map_err(auth)?;
        session_psk(&result.session_key)
    }
}

pub(crate) fn authenticate_client(
    channel: &mut Handshake,
    code: &str,
) -> io::Result<Zeroizing<[u8; 32]>> {
    if code.len() != 8 || !code.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(auth(()));
    }
    let mut random = OsRng;
    let client = ClientLogin::<Suite>::start(&mut random, code.as_bytes()).map_err(auth)?;
    channel.write_frame(&client.message.serialize())?;
    let response = CredentialResponse::deserialize(&channel.read_frame()?).map_err(auth)?;
    let params = ClientLoginFinishParameters {
        context: Some(CREDENTIAL),
        ..ClientLoginFinishParameters::default()
    };
    let result = client
        .state
        .finish(&mut random, code.as_bytes(), response, params)
        .map_err(auth)?;
    channel.write_frame(&result.message.serialize())?;
    session_psk(&result.session_key)
}
