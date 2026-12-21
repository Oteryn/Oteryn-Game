//! Node configuration and transport certificate installation in the node root.
//! Neither one touches the unit, the launch or any trust pin.

use super::{
    pointer::{self, CERTIFICATE, NODESPEC, Selection},
    staged::{self, StagedError, SwitchError},
    store::{NodeStore, digest, directory, read},
};
use cap_std::fs::{Dir, MetadataExt};
use oteryn_admin_contracts::HostHash;
use rustls::{
    RootCertStore,
    client::verify_server_cert_signed_by_trust_anchor,
    crypto::aws_lc_rs,
    pki_types::{CertificateDer, PrivateKeyDer, UnixTime, pem::PemObject},
    server::ParsedCertificate,
    sign::CertifiedKey,
};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, time::Instant};

pub(super) const NODE_FILE: &str = "node.toml";
const CHAIN_FILE: &str = "chain.pem";
const KEY_FILE: &str = "key.pem";
const MAX_NODESPEC_BYTES: usize = 64 * 1024;
const MAX_PEM_BYTES: usize = 64 * 1024;
const MAX_CHAIN: usize = 8;

/// One staged replacement of the node's configuration or transport material.
#[derive(Clone)]
pub(super) enum Installation {
    Nodespec {
        expected: HostHash,
        target: HostHash,
    },
    Certificate {
        expected: Option<HostHash>,
        target: HostHash,
        spki: HostHash,
    },
}

impl Installation {
    pub fn target(&self) -> &HostHash {
        match self {
            Self::Nodespec { target, .. } | Self::Certificate { target, .. } => target,
        }
    }

    fn expected(&self) -> Option<&HostHash> {
        match self {
            Self::Nodespec { expected, .. } => Some(expected),
            Self::Certificate { expected, .. } => expected.as_ref(),
        }
    }

    fn slot(&self) -> pointer::Slot {
        match self {
            Self::Nodespec { .. } => NODESPEC,
            Self::Certificate { .. } => CERTIFICATE,
        }
    }

    /// Check the expected selection and the staged material without a change.
    pub fn verify(&self, store: &NodeStore) -> Result<(), StagedError> {
        let (root, activation, owner) = store.activation()?;
        if digest(&activation, self.slot())?.as_ref() != self.expected() {
            return Err(StagedError::DigestMismatch);
        }
        self.staged(store, &root, owner)
    }

    /// Compare, verify again and select under the node root's switch lock.
    pub fn install(&self, store: &NodeStore, deadline: Instant) -> Result<Selection, SwitchError> {
        let (root, activation, owner) = store.activation()?;
        pointer::select(
            &activation,
            self.slot(),
            self.expected().map(HostHash::as_str),
            self.target().as_str(),
            deadline,
            || self.staged(store, &root, owner),
        )
    }

    fn staged(&self, store: &NodeStore, root: &Dir, owner: u32) -> Result<(), StagedError> {
        match self {
            Self::Nodespec { expected, target } => {
                let staging = directory(root, NODESPEC.staging, owner)?;
                let current = nodespec(&staging, expected, owner)?;
                let next = nodespec(&staging, target, owner)?;
                let allowed = |key: &String| store.nodespec_allowed_keys.contains(key);
                let changed = current
                    .keys()
                    .chain(next.keys())
                    .filter(|key| current.get(*key) != next.get(*key));
                if !changed.into_iter().all(allowed) {
                    return Err(StagedError::UnsafeLayout);
                }
                Ok(())
            }
            Self::Certificate { target, spki, .. } => certificate(root, target, spki, owner),
        }
    }
}

type Leaves = BTreeMap<String, toml::Value>;

fn nodespec(staging: &Dir, target: &HostHash, owner: u32) -> Result<Leaves, StagedError> {
    let directory = directory(staging, target.as_str(), owner)?;
    parse_nodespec(&read_nodespec(&directory, target, owner)?)
}

/// Read a node configuration whose bytes match `target`.
pub(super) fn read_nodespec(
    directory: &Dir,
    target: &HostHash,
    owner: u32,
) -> Result<Vec<u8>, StagedError> {
    let (bytes, _) = read(directory, NODE_FILE, MAX_NODESPEC_BYTES, owner)?;
    matches(&bytes, target)?;
    Ok(bytes)
}

/// Every value by its dotted path. A key that itself contains a dot could
/// pose as another path, so it is refused.
pub(super) fn parse_nodespec(bytes: &[u8]) -> Result<Leaves, StagedError> {
    let text = std::str::from_utf8(bytes).map_err(|_| StagedError::UnsafeLayout)?;
    let table: toml::Table = toml::from_str(text).map_err(|_| StagedError::UnsafeLayout)?;
    let mut leaves = Leaves::new();
    flatten("", table, &mut leaves)?;
    Ok(leaves)
}

fn flatten(prefix: &str, table: toml::Table, leaves: &mut Leaves) -> Result<(), StagedError> {
    for (key, value) in table {
        if key.contains('.') {
            return Err(StagedError::UnsafeLayout);
        }
        let path = format!("{prefix}{key}");
        match value {
            toml::Value::Table(table) if !table.is_empty() => {
                flatten(&format!("{path}."), table, leaves)?;
            }
            value => {
                leaves.insert(path, value);
            }
        }
    }
    Ok(())
}

fn matches(bytes: &[u8], target: &HostHash) -> Result<(), StagedError> {
    if staged::digest(Sha256::digest(bytes).as_slice())? != *target {
        return Err(StagedError::DigestMismatch);
    }
    Ok(())
}

/// `chain.pem` runs from the leaf to its trust anchor. The leaf must be valid
/// now, chain to that anchor, carry the approved public key and match the key.
fn certificate(
    root: &Dir,
    target: &HostHash,
    spki: &HostHash,
    owner: u32,
) -> Result<(), StagedError> {
    let staging = directory(root, CERTIFICATE.staging, owner)?;
    let staged = directory(&staging, target.as_str(), owner)?;
    let (chain, _) = read(&staged, CHAIN_FILE, MAX_PEM_BYTES, owner)?;
    matches(&chain, target)?;
    let (key, metadata) = read(&staged, KEY_FILE, MAX_PEM_BYTES, owner)?;
    if metadata.mode() & 0o007 != 0 {
        return Err(StagedError::UnsafeLayout);
    }
    let invalid = |_| StagedError::UnsafeLayout;
    let chain = CertificateDer::pem_slice_iter(&chain)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| StagedError::UnsafeLayout)?;
    let ([leaf, intermediates @ .., anchor], ..=MAX_CHAIN) = (chain.as_slice(), chain.len()) else {
        return Err(StagedError::UnsafeLayout);
    };
    let provider = aws_lc_rs::default_provider();
    let parsed = ParsedCertificate::try_from(leaf).map_err(invalid)?;
    matches(&parsed.subject_public_key_info(), spki)?;
    let mut anchors = RootCertStore::empty();
    anchors.add(anchor.clone()).map_err(invalid)?;
    verify_server_cert_signed_by_trust_anchor(
        &parsed,
        &anchors,
        intermediates,
        UnixTime::now(),
        provider.signature_verification_algorithms.all,
    )
    .map_err(invalid)?;
    let key = PrivateKeyDer::from_pem_slice(&key).map_err(|_| StagedError::UnsafeLayout)?;
    CertifiedKey::from_der(chain.clone(), key, &provider)
        .map(drop)
        .map_err(invalid)
}
