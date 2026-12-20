//! Atomic private identity, pin, and grant files.

use crate::{Identity, Peer, PublicKey, Role, validate_name};
use rand::{RngCore, rngs::OsRng};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

pub struct Store(PathBuf);

impl Store {
    pub fn client() -> io::Result<Self> {
        Self::client_store("megalink")
    }

    pub fn browser() -> io::Result<Self> {
        Self::client_store("megalink-web")
    }

    fn client_store(name: &str) -> io::Result<Self> {
        let home = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .map(|home| home.join(".config"))
            })
            .ok_or_else(|| io::Error::other("no user configuration directory"))?;
        Self::open(home.join(name))
    }

    pub fn open(path: PathBuf) -> io::Result<Self> {
        fs::DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(&path)?;
        let m = fs::symlink_metadata(&path)?;
        if !m.is_dir() || m.uid() != unsafe { libc::geteuid() } || m.mode() & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "megaLink configuration directory must be private",
            ));
        }
        Ok(Self(path))
    }

    pub fn identity(&self) -> io::Result<Identity> {
        let path = self.0.join("identity");
        if let Some(key) = read_private(&path, 64)? {
            return decode_identity(&key);
        }
        let key = Identity::generate()?;
        let bytes = key.to_bytes();
        let temporary = temporary(&self.0, &bytes[..])?;
        let result = fs::hard_link(&temporary, &path);
        let _ = fs::remove_file(temporary);
        match result {
            Ok(()) => {
                File::open(&self.0)?.sync_all()?;
                Ok(key)
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => decode_identity(
                &read_private(&path, 64)?
                    .ok_or_else(|| io::Error::other("identity disappeared"))?,
            ),
            Err(e) => Err(e),
        }
    }

    fn pin_path(&self, address: &str) -> PathBuf {
        self.0
            .join(format!("pin-{:x}", Sha256::digest(address.as_bytes())))
    }

    pub fn pin(&self, address: &str) -> io::Result<Option<PublicKey>> {
        read_private(&self.pin_path(address), 32)?
            .map(|bytes| {
                bytes
                    .as_slice()
                    .try_into()
                    .map_err(|_| io::Error::other("invalid device pin"))
            })
            .transpose()
    }

    pub fn save_pin(&self, address: &str, pin: &PublicKey) -> io::Result<()> {
        if self.pin(address)?.is_some_and(|current| current != *pin) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "a different device is pinned at this address",
            ));
        }
        let path = self.pin_path(address);
        let temp = temporary(&self.0, pin)?;
        let result = fs::hard_link(&temp, &path);
        let _ = fs::remove_file(temp);
        match result {
            Ok(()) => File::open(&self.0)?.sync_all(),
            Err(e)
                if e.kind() == io::ErrorKind::AlreadyExists && self.pin(address)? == Some(*pin) =>
            {
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    pub fn save_target(&self, address: &str, ble: &str) -> io::Result<()> {
        if [address, ble]
            .iter()
            .any(|s| s.is_empty() || s.len() > 512 || s.contains(char::is_whitespace))
        {
            return Err(io::Error::other("invalid wireless address"));
        }
        let pin = self
            .pin(address)?
            .ok_or_else(|| io::Error::other("pair Wi-Fi first"))?;
        let record = format!("{} {address} {ble}\n", key_text(&pin));
        self.replace("target", record.as_bytes())
    }

    pub fn target(&self) -> io::Result<(String, String)> {
        let bytes = read_private(&self.0.join("target"), 1100)?.ok_or_else(|| {
            io::Error::other("no saved device, use megalink --remember --wifi HOST:PORT --ble MAC")
        })?;
        let text = std::str::from_utf8(&bytes).map_err(io::Error::other)?;
        let fields: Vec<_> = text.split_whitespace().collect();
        let [key, address, ble] = fields.as_slice() else {
            return Err(io::Error::other("invalid saved device"));
        };
        if !self.pin(address)?.is_some_and(|pin| key_text(&pin) == *key) {
            return Err(io::Error::other(
                "saved Wi-Fi pairing changed, verify both addresses before using --remember",
            ));
        }
        Ok((address.to_string(), ble.to_string()))
    }

    pub fn peers(&self) -> io::Result<Vec<Peer>> {
        let Some(bytes) = read_private(&self.0.join("peers"), 4096)? else {
            return Ok(Vec::new());
        };
        let text = std::str::from_utf8(&bytes).map_err(io::Error::other)?;
        text.lines().map(parse_peer).collect()
    }

    pub fn save_peers(&self, peers: &[Peer]) -> io::Result<()> {
        if peers.len() > 32 {
            return Err(io::Error::other("too many paired devices"));
        }
        let mut list = String::new();
        for peer in peers {
            validate_name(&peer.name)?;
            list.push_str(&format!(
                "{} {} {}\n",
                key_text(&peer.key),
                peer.role.name(),
                peer.name
            ));
        }
        self.replace("peers", list.as_bytes())
    }

    fn replace(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let temporary = temporary(&self.0, bytes)?;
        let result = fs::rename(&temporary, self.0.join(name));
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
        result?;
        File::open(&self.0)?.sync_all()
    }
}

fn decode_identity(bytes: &[u8]) -> io::Result<Identity> {
    let bytes = bytes
        .try_into()
        .map_err(|_| io::Error::other("invalid stored identity"))?;
    Ok(Identity::from_bytes(bytes))
}

fn temporary(dir: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let tmp = dir.join(format!(".new-{:016x}", OsRng.next_u64()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    let result = file.write_all(bytes).and_then(|()| file.sync_all());
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.map(|()| tmp)
}

fn read_private(path: &Path, max: usize) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let m = file.metadata()?;
    if !m.is_file() || m.uid() != unsafe { libc::geteuid() } || m.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "megaLink configuration file must be private",
        ));
    }
    let mut data = Zeroizing::new(Vec::new());
    file.take(max as u64 + 1).read_to_end(&mut data)?;
    if data.len() > max {
        return Err(io::Error::other("megaLink configuration file too large"));
    }
    Ok(Some(data))
}

pub fn key_text(key: &PublicKey) -> String {
    use std::fmt::Write;
    let mut text = String::with_capacity(64);
    for byte in key {
        write!(&mut text, "{byte:02x}").unwrap();
    }
    text
}

pub fn parse_key(text: &str) -> Option<PublicKey> {
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut key = [0; 32];
    for (i, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(key)
}

pub fn parse_peer(text: &str) -> io::Result<Peer> {
    let mut pieces = text.splitn(3, ' ');
    let key = pieces
        .next()
        .and_then(parse_key)
        .ok_or_else(|| io::Error::other("invalid peer key"))?;
    let role = pieces
        .next()
        .and_then(Role::parse)
        .ok_or_else(|| io::Error::other("invalid peer grant"))?;
    let name = pieces
        .next()
        .ok_or_else(|| io::Error::other("missing peer name"))?;
    validate_name(name)?;
    Ok(Peer {
        key,
        name: name.into(),
        role,
    })
}

#[test]
fn saved_target_requires_the_original_pin() {
    let dir = std::env::temp_dir().join(format!("ml-target-{:016x}", OsRng.next_u64()));
    let store = Store::open(dir.clone()).unwrap();
    let address = "board.local:7878";
    let ble = "00:11:22:33:44:55";
    assert!(store.target().is_err());
    assert!(store.save_target(address, ble).is_err());
    store.save_pin(address, &[1; 32]).unwrap();
    store.save_target(address, ble).unwrap();
    assert_eq!(store.target().unwrap(), (address.into(), ble.into()));
    fs::write(store.pin_path(address), [2; 32]).unwrap();
    assert!(store.target().is_err());
    fs::remove_dir_all(dir).unwrap();
}
