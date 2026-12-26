//! One root-supervisor connection dispatched by systemd socket activation.

use super::{HostExecutor, NodeStore, Refusal, RuntimeTarget, unix_now};
use crate::policy::{Signer, timestamp};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt, OpenOptionsSyncExt};
use cap_std::{
    ambient_authority,
    fs::{Dir, MetadataExt, OpenOptions},
};
use ed25519_dalek::{SigningKey, VerifyingKey};
use oteryn_admin_contracts::{
    HostAction, HostEnvelope, HostEnvironment, HostError, HostId, HostVerification, WireError,
    parse_json,
};
use serde::{Deserialize, de::DeserializeOwned};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use std::{
    collections::BTreeSet,
    io::Read,
    os::fd::AsFd,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::net::UnixStream;

use super::journal::Journal;
use super::machine::LocalMachine;
use super::socket::{RelayPeer, SocketError, read_request, serve_request};

const STATE_DIRECTORY: &str = "/var/lib/oteryn-host-supervisor";
const MAX_CONFIG: u64 = 32 * 1024;

#[derive(Deserialize)]
struct RelayConfig {
    relay_uid: u32,
    relay_gid: u32,
    relay_cgroup: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SupervisorConfig {
    environment: HostEnvironment,
    host_id: HostId,
    node_id: HostId,
    relay_uid: u32,
    relay_gid: u32,
    relay_cgroup: String,
    ops_signers: Vec<Signer>,
    release_signers: Vec<Signer>,
    revoked_keys: BTreeSet<String>,
    revocations_valid_until: String,
    receipt_key_id: HostId,
    runtime_target: RuntimeTarget,
    #[serde(default)]
    node_store: Option<NodeStore>,
    postgres_socket: PathBuf,
    postgres_user: String,
    postgres_database: String,
}

struct Pin {
    id: HostId,
    key: VerifyingKey,
    validity: Signer,
}

struct HostAuthority {
    environment: HostEnvironment,
    host_id: HostId,
    node_id: HostId,
    ops: Vec<Pin>,
    releases: Vec<Pin>,
    revoked: BTreeSet<String>,
    revocations_valid_until: i64,
}

impl HostAuthority {
    fn verification(&self, wire: &[u8]) -> Result<HostVerification<'_>, Refusal> {
        let value = parse_json(wire).map_err(|_| Refusal::Host(HostError::InvalidFrame))?;
        let envelope: HostEnvelope = serde_json::from_value(value.clone())
            .map_err(|_| Refusal::Host(HostError::InvalidParams))?;
        super::policy::check(self.environment, envelope.environment, &envelope.action)
            .map_err(Refusal::Policy)?;
        let now = unix_now()?;
        let now_signed = i64::try_from(now).map_err(WireError::from)?;
        if now_signed >= self.revocations_valid_until {
            return Err(Refusal::Host(HostError::SignerUntrusted));
        }
        let trusted = |pin: &Pin| {
            pin.validity.trusted_at(now_signed) && !self.revoked.contains(&pin.validity.key_id)
        };
        let ops = self
            .ops
            .iter()
            .find(|pin| pin.id == envelope.signer_key_id && trusted(pin))
            .ok_or(Refusal::Host(HostError::SignerUntrusted))?;
        // The v1 verification context carries release trust even for verbs
        // that do not inspect it.
        let release = match envelope.action {
            HostAction::Deploy(args) => self
                .releases
                .iter()
                .find(|pin| pin.id == args.release.signer_key_id && trusted(pin))
                .ok_or(Refusal::Host(HostError::ReleaseUntrusted))?,
            _ => &self.releases[0],
        };
        Ok(HostVerification {
            now,
            last_seq: 0, // The executor replaces this with its durable host sequence.
            host_id: &self.host_id,
            node_id: &self.node_id,
            environment: self.environment,
            ops_key_id: &ops.id,
            ops_key: &ops.key,
            release_key_id: &release.id,
            release_key: &release.key,
            preview_digest: None,
            delegation: None,
            assigned_world_id: None,
        })
    }
}

fn pins(
    signers: Vec<Signer>,
    ids: &mut BTreeSet<String>,
    keys: &mut BTreeSet<[u8; 32]>,
) -> Result<Vec<Pin>, WireError> {
    if !(1..=2).contains(&signers.len()) {
        return Err("a purpose requires one or two host signer pins".into());
    }
    signers
        .into_iter()
        .map(|signer| {
            let id = HostId::try_from(signer.key_id.clone())?;
            let key = signer.key().ok_or("invalid host signer public key")?;
            if key.is_weak()
                || !keys.insert(key.to_bytes())
                || !ids.insert(signer.key_id.clone())
                || timestamp(&signer.not_before)
                    .zip(timestamp(&signer.not_after))
                    .is_none_or(|(from, to)| from >= to)
            {
                return Err("invalid or cross-purpose host signer pin".into());
            }
            Ok(Pin {
                id,
                key,
                validity: signer,
            })
        })
        .collect()
}

fn load_config<T: DeserializeOwned>() -> Result<T, WireError> {
    let etc = Dir::open_ambient_dir("/etc", ambient_authority())?;
    let config = etc.open_dir_nofollow("oteryn")?;
    for metadata in [etc.dir_metadata()?, config.dir_metadata()?] {
        if metadata.uid() != 0 || metadata.mode() & 0o022 != 0 {
            return Err("unsafe host supervisor configuration directory".into());
        }
    }
    let config = config.open_with(
        "host-lifecycle.toml",
        OpenOptions::new()
            .read(true)
            .follow(FollowSymlinks::No)
            .nonblock(true),
    )?;
    let metadata = config.metadata()?;
    if !metadata.is_file()
        || metadata.nlink() != 1
        || metadata.uid() != 0
        || metadata.mode() & 0o022 != 0
    {
        return Err("unsafe host supervisor configuration file".into());
    }
    let mut text = String::new();
    config.take(MAX_CONFIG + 1).read_to_string(&mut text)?;
    if text.len() as u64 > MAX_CONFIG {
        return Err("host supervisor configuration exceeds bounds".into());
    }
    Ok(toml::from_str(&text)?)
}

fn receipt_key() -> Result<SigningKey, WireError> {
    let directory = std::env::var_os("CREDENTIALS_DIRECTORY")
        .ok_or("host receipt credential directory missing")?;
    let mut text = String::new();
    std::fs::File::open(PathBuf::from(directory).join("receipt-seed"))?
        .take(129)
        .read_to_string(&mut text)?;
    if text.len() > 128 {
        return Err("host receipt credential exceeds bounds".into());
    }
    let seed: [u8; 32] = URL_SAFE_NO_PAD
        .decode(text.trim())
        .map_err(|_| "invalid host receipt seed")?
        .try_into()
        .map_err(|_| "invalid host receipt seed length")?;
    Ok(SigningKey::from_bytes(&seed))
}

/// Handle exactly one connected AF_UNIX stream passed by the root-owned
/// systemd socket service. Bind solely to the local Unix PostgreSQL socket.
pub async fn run_systemd_connection() -> Result<(), WireError> {
    let config: RelayConfig = load_config()?;
    let peer = RelayPeer::new(config.relay_uid, config.relay_gid, config.relay_cgroup)
        .map_err(|_| "invalid installed relay identity")?;
    let connection =
        std::os::unix::net::UnixStream::from(std::io::stdin().as_fd().try_clone_to_owned()?);
    connection.set_nonblocking(true)?;
    let connection = UnixStream::from_std(connection)?;
    serve_connection(connection, &peer, Path::new(STATE_DIRECTORY), load_config).await
}

async fn serve_connection(
    mut connection: UnixStream,
    peer: &RelayPeer,
    state_directory: &Path,
    load_config: impl FnOnce() -> Result<SupervisorConfig, WireError>,
) -> Result<(), WireError> {
    peer.verify(&connection)
        .map_err(|_| "host socket peer denied")?;
    let bytes = read_request(&mut connection).await.map_err(socket_error)?;
    // Owner updates take the same lock before replacing the trust file.
    // Keep the lock through durable admission or sending the replay.
    let journal = Journal::open(state_directory)?;
    let config = load_config()?;
    RelayPeer::new(config.relay_uid, config.relay_gid, config.relay_cgroup)
        .and_then(|peer| peer.verify(&connection))
        .map_err(|_| "host socket peer denied")?;
    if !config.postgres_socket.is_absolute()
        || config.postgres_user.is_empty()
        || config.postgres_database.is_empty()
    {
        return Err("invalid local PostgreSQL route for host readiness".into());
    }
    let read_pool = PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(3))
        .after_connect(|conn, _| {
            Box::pin(async move {
                sqlx::query("SET ROLE oteryn_game_host_supervisor")
                    .execute(conn)
                    .await?;
                Ok(())
            })
        })
        .connect_lazy_with(
            PgConnectOptions::new()
                .socket(&config.postgres_socket)
                .username(&config.postgres_user)
                .database(&config.postgres_database)
                .options([("jit", "off")]),
        );
    let receipt = receipt_key()?;
    let receipt_id = serde_json::to_value(&config.receipt_key_id)?;
    let mut ids = BTreeSet::from([receipt_id
        .as_str()
        .ok_or("invalid receipt key ID")?
        .to_owned()]);
    let mut keys = BTreeSet::from([receipt.verifying_key().to_bytes()]);
    let authority = HostAuthority {
        environment: config.environment,
        host_id: config.host_id,
        node_id: config.node_id,
        ops: pins(config.ops_signers, &mut ids, &mut keys)?,
        releases: pins(config.release_signers, &mut ids, &mut keys)?,
        revoked: config.revoked_keys,
        revocations_valid_until: timestamp(&config.revocations_valid_until)
            .ok_or("invalid host revocation freshness")?,
    };
    config.runtime_target.validate()?;
    let mut executor = HostExecutor::from_journal(
        config.environment,
        state_directory.into(),
        config.receipt_key_id,
        receipt,
        LocalMachine {
            target: config.runtime_target,
            read_pool,
            // This process is the fixed root supervisor from the unit file. The
            // unprivileged relay has only access to the peer-checked socket.
            use_sudo: false,
            store: config.node_store,
        },
        journal,
    )?;
    serve_request(connection, &mut executor, &bytes, |wire| {
        authority.verification(wire)
    })
    .await
    .map_err(socket_error)
}

fn socket_error(error: SocketError) -> WireError {
    match error {
        SocketError::Refused(Refusal::Policy(code)) => {
            format!("host policy refused: {code:?}").into()
        }
        SocketError::Refused(Refusal::Host(code)) => {
            format!("host command refused: {code:?}").into()
        }
        SocketError::Refused(Refusal::Local(_)) => "local host executor unavailable".into(),
        _ => format!("host socket refused: {error:?}").into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, fs::TryLockError, future::Future, task::Poll};
    use tokio::io::AsyncWriteExt;

    #[test]
    fn host_trust_load_follows_complete_frame_under_journal_lock() -> Result<(), WireError> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?
                    .block_on(async {
                        let (mut client, connection) = UnixStream::pair()?;
                        let peer = RelayPeer::for_test(&connection)?;
                        let state = tempfile::tempdir()?;
                        let trust_lock_held = Cell::new(false);
                        let mut request =
                            std::pin::pin!(serve_connection(connection, &peer, state.path(), || {
                                trust_lock_held.set(matches!(
                                    Journal::open(state.path()),
                                    Err(error)
                                        if matches!(error.downcast_ref::<TryLockError>(), Some(TryLockError::WouldBlock))
                                ));
                                Err("test trust loader reached".into())
                            }));
                        client.write_u32(1).await?;
                        std::future::poll_fn(|cx| {
                            assert!(request.as_mut().poll(cx).is_pending(),
                                "trust load ran before the frame body arrived");
                            Poll::Ready(())
                        })
                        .await;
                        // The owner can acquire the update lock despite the pending frame.
                        drop(Journal::open(state.path())?);
                        client.write_all(b"x").await?;
                        assert!(matches!(request.await, Err(error) if error.to_string() == "test trust loader reached"));
                        assert!(trust_lock_held.get(), "trust loaded outside the journal lock");
                        assert!(!state.path().join("journal.json").exists());
                        Ok(())
                    })
            })?
            .join()
            .map_err(|_| "host supervisor test thread failed")?
    }
}
