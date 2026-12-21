//! Node configuration and transport certificate installation in the node root.
//! Neither one touches the unit, the launch or any trust pin.

use super::{
    pointer::{self, CERTIFICATE, NODESPEC, Selection},
    staged::{self, StagedError, SwitchError, serviceable},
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
pub(super) const MAX_NODESPEC_BYTES: usize = 64 * 1024;
/// Directory and file in a release with the content it was built for.
pub(super) const PINS_DIRECTORY: &str = "nodespec";
pub(super) const PINS_FILE: &str = "content.toml";
/// The only configuration keys a release may set.
const CONTENT_PINS: [&str; 9] = [
    "readiness.content_revision",
    "readiness.map_revision",
    "world_bundle.content_revision",
    "world_bundle.digest",
    "world_bundle.project_format_version",
    "world_bundle.start_floor",
    "world_bundle.start_x",
    "world_bundle.start_y",
    "world_bundle.world_schema_version",
];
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
                let next = parse_nodespec(&service_nodespec(&staging, target, owner)?)?;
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

/// Read the configuration staged as `target` that the game unit will open.
pub(super) fn service_nodespec(
    staging: &Dir,
    target: &HostHash,
    owner: u32,
) -> Result<Vec<u8>, StagedError> {
    let directory = directory(staging, target.as_str(), owner)?;
    serviceable(&directory.dir_metadata()?)?;
    let (bytes, metadata) = read(&directory, NODE_FILE, MAX_NODESPEC_BYTES, owner)?;
    serviceable(&metadata)?;
    matches(&bytes, target)?;
    Ok(bytes)
}

/// Every value by its dotted path. A key that itself contains a dot could
/// pose as another path, so it is refused.
pub(super) fn parse_nodespec(bytes: &[u8]) -> Result<Leaves, StagedError> {
    let mut leaves = Leaves::new();
    flatten("", table(bytes)?, &mut leaves)?;
    Ok(leaves)
}

fn table(bytes: &[u8]) -> Result<toml::Table, StagedError> {
    let text = std::str::from_utf8(bytes).map_err(|_| StagedError::UnsafeLayout)?;
    toml::from_str(text).map_err(|_| StagedError::UnsafeLayout)
}

/// The node configuration `current` with the content pins of a release. The
/// release must set exactly the pins that the configuration already has, so
/// no old pin stays beside new ones and nothing else can change.
pub(super) fn with_pins(current: &[u8], pins: &[u8]) -> Result<Vec<u8>, StagedError> {
    let mut leaves = parse_nodespec(current)?;
    leaves.retain(|key, _| CONTENT_PINS.contains(&key.as_str()));
    let pins = parse_nodespec(pins)?;
    if !pins.keys().eq(leaves.keys())
        || !pins
            .values()
            .zip(leaves.values())
            .all(|(pin, value)| pin.same_type(value))
        || !pins.iter().all(|(key, pin)| accepted(key, pin))
    {
        return Err(StagedError::UnsafeLayout);
    }
    if pins == leaves {
        return Ok(current.to_vec());
    }
    let mut spec = table(current)?;
    for (key, value) in pins {
        let slot = key
            .split_once('.')
            .and_then(|(section, key)| spec.get_mut(section)?.get_mut(key))
            .ok_or(StagedError::UnsafeLayout)?;
        *slot = value;
    }
    let text = toml::to_string(&spec).map_err(|_| StagedError::UnsafeLayout)?;
    if text.len() > MAX_NODESPEC_BYTES {
        return Err(StagedError::LimitExceeded);
    }
    Ok(text.into_bytes())
}

/// The value rules of `NodeConfig::validate` and `check_world_bundle` in the
/// Game server's `node/config.rs`. A value that the node refuses at boot must
/// be refused before the running node stops.
fn accepted(key: &str, pin: &toml::Value) -> bool {
    let token = |extra: &[u8]| {
        pin.as_str().is_some_and(|value| {
            (1..=128).contains(&value.len())
                && value.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || b"._:-".contains(&byte) || extra.contains(&byte)
                })
        })
    };
    match key {
        "readiness.content_revision" | "readiness.map_revision" => token(b""),
        "world_bundle.content_revision"
        | "world_bundle.project_format_version"
        | "world_bundle.world_schema_version" => token(b"/"),
        "world_bundle.digest" => pin
            .as_str()
            .is_some_and(|digest| HostHash::try_from(digest.to_owned()).is_ok()),
        "world_bundle.start_floor" => pin.as_integer().is_some_and(|z| (-15..=15).contains(&z)),
        "world_bundle.start_x" | "world_bundle.start_y" => pin
            .as_integer()
            .is_some_and(|position| u16::try_from(position).is_ok()),
        _ => false,
    }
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
