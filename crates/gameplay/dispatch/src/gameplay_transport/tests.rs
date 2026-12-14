use super::connection::{ConnectionEnd, ConnectionIdentifiers};
use super::*;
use crate::foundation::{CharacterId, MessageType, decode_wire_envelope};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName};
use std::error::Error;
use std::net::SocketAddr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Notify;
use tokio_rustls::TlsConnector;

const CHARACTER: [u8; 16] = [
    0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x71, 0x11, 0x91, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11,
];

pub(super) struct BulletinFixture(std::path::PathBuf);

impl BulletinFixture {
    pub(super) fn new() -> std::io::Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let path = std::env::temp_dir().join(format!(
                "oteryn-bulletin-fixture-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match Self::create_directory(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
    }

    pub(super) fn path(&self) -> &std::path::Path {
        &self.0
    }

    pub(super) fn create_directory(path: &std::path::Path) -> std::io::Result<()> {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

        std::fs::DirBuilder::new().mode(0o700).create(path)?;
        if let Err(error) = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)) {
            let _ = std::fs::remove_dir(path);
            return Err(error);
        }
        Ok(())
    }

    pub(super) fn write(path: &std::path::Path, document: impl AsRef<[u8]>) -> std::io::Result<()> {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

        let mut file = std::fs::OpenOptions::new()
            .mode(0o600)
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)?;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        file.write_all(document.as_ref())
    }
}

impl Drop for BulletinFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[path = "tests/cleanup_saturation.rs"]
mod cleanup_saturation;

// Textual includes keep the original gameplay_transport::tests paths and shared fixtures.
include!("tests/admission_results.rs");
include!("tests/objects.rs");
include!("tests/listener.rs");
include!("tests/session_authority.rs");
include!("tests/lifecycle.rs");
include!("tests/death.rs");
