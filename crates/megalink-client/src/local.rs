//! Same-user admission for local simulator TCP connections.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::net::SocketAddr;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::PathBuf;

fn path(address: SocketAddr) -> io::Result<PathBuf> {
    let uid = unsafe { libc::getuid() };
    let root = PathBuf::from(format!("/tmp/megalink-sockets-{uid}"));
    match fs::DirBuilder::new().mode(0o700).create(&root) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let m = fs::symlink_metadata(&root)?;
    if !m.is_dir() || m.uid() != uid || m.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "simulator token directory is not private",
        ));
    }
    Ok(root.join(address.port().to_string()))
}

pub struct TokenFile {
    path: PathBuf,
    bytes: [u8; 32],
}

impl TokenFile {
    pub fn create(address: SocketAddr) -> io::Result<Self> {
        let path = path(address)?;
        let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
        let mut bytes = [0; 32];
        File::open("/dev/urandom")?.read_exact(&mut bytes)?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)?;
        let result = file
            .write_all(&bytes)
            .and_then(|()| fs::rename(&temporary, &path));
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result?;
        Ok(Self { path, bytes })
    }

    pub fn bytes(&self) -> [u8; 32] {
        self.bytes
    }
}

impl Drop for TokenFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub fn read_token(address: SocketAddr) -> io::Result<Option<[u8; 32]>> {
    if !address.ip().is_loopback() {
        return Ok(None);
    }
    let mut file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path(address)?)
    {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let m = file.metadata()?;
    if !m.is_file()
        || m.uid() != unsafe { libc::getuid() }
        || m.mode() & 0o077 != 0
        || m.len() != 32
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "invalid simulator token file",
        ));
    }
    let mut token = [0; 32];
    file.read_exact(&mut token)?;
    Ok(Some(token))
}
