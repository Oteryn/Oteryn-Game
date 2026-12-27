//! Local ADM-03 supervisor framing. The installed supervisor supplies a
//! root-owned listener and the current trusted inventory and ops pin.

use super::{HostExecutor, Refusal};
use ed25519_dalek::VerifyingKey;
use oteryn_admin_contracts::{
    HOST_MAX_FRAME, HostEnvelope, HostError, HostId, HostReceipt, HostReceiptStatus,
    HostVerification, canonical, parse_json, signed_bytes, verify_signature,
};
use std::{fs::File, io::Read, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
    time::timeout,
};

const FRAME_TIMEOUT: Duration = Duration::from_secs(10);
/// Acceptance, every ADM-03 safe point and the terminal receipt.
const MAX_RECEIPTS: usize = 8;
/// Longer than the supervisor unit's `RuntimeMaxSec`.
pub(super) const COMMAND_TIMEOUT: Duration = Duration::from_secs(330);
const MAX_CGROUP_BYTES: u64 = 8192;

#[derive(Debug)]
pub enum SocketError {
    PeerDenied,
    InvalidFrame,
    ReadFailed,
    WriteFailed,
    InvalidReceipt(HostError),
    Refused(Refusal),
}

/// The dedicated relay principal and its exact cgroup v2 service path from
/// local inventory. The relay's uid, gid and service identity all match.
pub struct RelayPeer {
    uid: u32,
    gid: u32,
    service_cgroup: String,
}

impl RelayPeer {
    #[cfg(test)]
    pub(super) fn for_test(stream: &UnixStream) -> Result<Self, oteryn_admin_contracts::WireError> {
        let credentials = stream.peer_cred()?;
        let cgroup = std::fs::read_to_string("/proc/self/cgroup")?;
        let service = cgroup
            .lines()
            .find_map(|line| line.strip_prefix("0::"))
            .ok_or("cgroup v2 unavailable")?;
        Ok(Self {
            uid: credentials.uid(),
            gid: credentials.gid(),
            service_cgroup: service.into(),
        })
    }

    pub fn new(uid: u32, gid: u32, service_cgroup: String) -> Result<Self, SocketError> {
        let Some(path) = service_cgroup.strip_prefix('/') else {
            return Err(SocketError::PeerDenied);
        };
        if uid == 0
            || gid == 0
            || !path.ends_with(".service")
            || path.bytes().any(|byte| byte.is_ascii_control())
            || path.split('/').any(|part| matches!(part, "" | "." | ".."))
        {
            return Err(SocketError::PeerDenied);
        }
        Ok(Self {
            uid,
            gid,
            service_cgroup,
        })
    }

    pub(super) fn verify(&self, stream: &UnixStream) -> Result<(), SocketError> {
        let credentials = stream.peer_cred().map_err(|_| SocketError::PeerDenied)?;
        if credentials.uid() != self.uid || credentials.gid() != self.gid {
            return Err(SocketError::PeerDenied);
        }
        let pid = credentials
            .pid()
            .filter(|pid| *pid > 0)
            .ok_or(SocketError::PeerDenied)?;
        let cgroup_path = format!("/proc/{pid}/cgroup");
        let mut cgroup = String::new();
        File::open(cgroup_path)
            .and_then(|file| file.take(MAX_CGROUP_BYTES + 1).read_to_string(&mut cgroup))
            .map_err(|_| SocketError::PeerDenied)?;
        if cgroup.len() as u64 > MAX_CGROUP_BYTES
            || cgroup.lines().find_map(|line| line.strip_prefix("0::"))
                != Some(&self.service_cgroup)
        {
            return Err(SocketError::PeerDenied);
        }
        Ok(())
    }
}

/// Handle one already accepted local connection. Journal serialization is
/// owned by `HostExecutor`. Disconnects after durable admission do not
/// cancel execution or discard the original receipt.
pub async fn serve_once<'a>(
    mut connection: UnixStream,
    peer: &RelayPeer,
    executor: &mut HostExecutor,
    authority: impl FnOnce(&[u8]) -> Result<HostVerification<'a>, Refusal>,
) -> Result<(), SocketError> {
    peer.verify(&connection)?;
    let bytes = read_request(&mut connection).await?;
    serve_request(connection, executor, &bytes, authority).await
}

pub(super) async fn read_request(connection: &mut UnixStream) -> Result<Vec<u8>, SocketError> {
    timeout(FRAME_TIMEOUT, read_frame(connection))
        .await
        .map_err(|_| SocketError::ReadFailed)?
}

pub(super) async fn serve_request<'a>(
    connection: UnixStream,
    executor: &mut HostExecutor,
    bytes: &[u8],
    authority: impl FnOnce(&[u8]) -> Result<HostVerification<'a>, Refusal>,
) -> Result<(), SocketError> {
    let authority = authority(bytes).map_err(SocketError::Refused)?;
    publish_receipts(connection, async |sender| {
        executor
            .execute_emitting(bytes, authority, |receipt| {
                // A command has at most MAX_RECEIPTS durable receipts. A closed receiver
                // means the relay disconnected, so execution continues.
                let _ = sender.try_send(receipt.clone());
            })
            .await
            .map(|_| ())
    })
    .await
}

pub(super) async fn publish_receipts(
    mut connection: UnixStream,
    execute: impl AsyncFnOnce(tokio::sync::mpsc::Sender<HostReceipt>) -> Result<(), Refusal>,
) -> Result<(), SocketError> {
    let (sender, mut receiver) = tokio::sync::mpsc::channel(MAX_RECEIPTS);
    let publish = async {
        while let Some(receipt) = receiver.recv().await {
            let response = serde_json::to_vec(&receipt).map_err(|_| SocketError::WriteFailed)?;
            timeout(FRAME_TIMEOUT, write_frame(&mut connection, &response))
                .await
                .map_err(|_| SocketError::WriteFailed)??;
        }
        Ok(())
    };
    let (outcome, written) = tokio::join!(execute(sender), publish);
    outcome.map_err(SocketError::Refused)?;
    written
}

/// Relay one command over an already connected, root-owned supervisor
/// socket. A lost reply is returned to the caller as uncertain; this path
/// never issues the command a second time.
pub async fn relay_once(
    connection: UnixStream,
    command: &HostEnvelope,
    supervisor_key_id: &HostId,
    supervisor_key: &VerifyingKey,
) -> Result<HostReceipt, SocketError> {
    if !connection.peer_cred().is_ok_and(|peer| peer.uid() == 0) {
        return Err(SocketError::PeerDenied);
    }
    let bytes = serde_json::to_vec(command).map_err(|_| SocketError::WriteFailed)?;
    exchange(
        connection,
        &bytes,
        command,
        supervisor_key_id,
        supervisor_key,
    )
    .await
    .map(|(receipt, _)| receipt)
}

/// Send the exact command bytes and return the terminal receipt with the bytes
/// the supervisor signed it in. The caller has checked the socket peer.
pub(super) async fn exchange(
    mut connection: UnixStream,
    wire: &[u8],
    command: &HostEnvelope,
    supervisor_key_id: &HostId,
    supervisor_key: &VerifyingKey,
) -> Result<(HostReceipt, Vec<u8>), SocketError> {
    timeout(FRAME_TIMEOUT, write_frame(&mut connection, wire))
        .await
        .map_err(|_| SocketError::WriteFailed)??;
    timeout(COMMAND_TIMEOUT, async {
        // ADM-03 may emit acceptance and each safe point before its terminal receipt.
        for _ in 0..MAX_RECEIPTS {
            let reply = read_frame(&mut connection).await?;
            let receipt = verify_receipt(&reply, command, supervisor_key_id, supervisor_key)
                .map_err(SocketError::InvalidReceipt)?;
            if !matches!(
                receipt.status,
                HostReceiptStatus::Accepted | HostReceiptStatus::InProgress
            ) {
                return Ok((receipt, reply));
            }
        }
        Err(SocketError::InvalidReceipt(HostError::InvalidFrame))
    })
    .await
    .map_err(|_| SocketError::ReadFailed)?
}

/// Validate the supervisor receipt before a parent flow consumes it. The
/// caller still checks terminal status and the effect's required safe point.
pub fn verify_receipt(
    reply: &[u8],
    command: &HostEnvelope,
    supervisor_key_id: &HostId,
    supervisor_key: &VerifyingKey,
) -> Result<HostReceipt, HostError> {
    if !(1..=HOST_MAX_FRAME).contains(&reply.len()) {
        return Err(HostError::InvalidFrame);
    }
    let value = parse_json(reply).map_err(|_| HostError::InvalidFrame)?;
    let receipt: HostReceipt =
        serde_json::from_value(value.clone()).map_err(|_| HostError::InvalidParams)?;
    if serde_json::to_value(&receipt).map_err(|_| HostError::InvalidParams)? != value {
        return Err(HostError::InvalidParams);
    }
    if receipt.signer_key_id != *supervisor_key_id {
        return Err(HostError::SignerUntrusted);
    }
    let signature = value["signature"].as_str().ok_or(HostError::BadSignature)?;
    verify_signature(&value, signature, supervisor_key).map_err(|_| HostError::BadSignature)?;
    let binding = signed_bytes(command).map_err(|_| HostError::InvalidParams)?;
    let binding = super::journal::hash(&binding).map_err(|_| HostError::Internal)?;
    if receipt.command_id != command.command_id
        || receipt.seq != command.seq
        || receipt.host_id != command.host_id
        || receipt.node_id != command.node_id
        || receipt.request_digest != binding
    {
        return Err(HostError::WrongTarget);
    }
    receipt.check_rejection()?;
    match &receipt.impact {
        None if command.dry_run && receipt.status == HostReceiptStatus::Succeeded => {
            return Err(HostError::InvalidParams);
        }
        Some(impact) if command.dry_run && receipt.status == HostReceiptStatus::Succeeded => {
            let mut impact_value = value["impact"].clone();
            let impact_object = impact_value
                .as_object_mut()
                .ok_or(HostError::InvalidParams)?;
            impact_object.remove("digest");
            let calculated = super::journal::hash(
                &canonical(&impact_value).map_err(|_| HostError::InvalidParams)?,
            )
            .map_err(|_| HostError::Internal)?;
            if impact.command_id != command.command_id
                || impact.host_id != command.host_id
                || impact.node_id != command.node_id
                || impact.environment != command.environment
                || impact.delegation != command.delegation
                || impact.digest != calculated
                || impact_value["action"]
                    != serde_json::to_value(&command.action)
                        .map_err(|_| HostError::InvalidParams)?
            {
                return Err(HostError::PreviewStale);
            }
        }
        Some(_) => return Err(HostError::InvalidParams),
        None => {}
    }
    Ok(receipt)
}

pub(super) async fn read_frame(stream: &mut UnixStream) -> Result<Vec<u8>, SocketError> {
    let size = stream
        .read_u32()
        .await
        .map_err(|_| SocketError::ReadFailed)? as usize;
    if !(1..=HOST_MAX_FRAME).contains(&size) {
        return Err(SocketError::InvalidFrame);
    }
    let mut bytes = vec![0; size];
    stream
        .read_exact(&mut bytes)
        .await
        .map_err(|_| SocketError::ReadFailed)?;
    Ok(bytes)
}

pub(super) async fn write_frame(stream: &mut UnixStream, bytes: &[u8]) -> Result<(), SocketError> {
    if !(1..=HOST_MAX_FRAME).contains(&bytes.len()) {
        return Err(SocketError::WriteFailed);
    }
    let size = u32::try_from(bytes.len()).map_err(|_| SocketError::WriteFailed)?;
    stream
        .write_u32(size)
        .await
        .map_err(|_| SocketError::WriteFailed)?;
    stream
        .write_all(bytes)
        .await
        .map_err(|_| SocketError::WriteFailed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_admin_contracts::WireError;

    #[test]
    fn socket_checks_exact_peer_credentials_and_bounded_frames() -> Result<(), WireError> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?
                    .block_on(async {
                        let (mut client, mut supervisor) = UnixStream::pair()?;
                        let credentials = supervisor.peer_cred()?;
                        let cgroup = std::fs::read_to_string("/proc/self/cgroup")?;
                        let service = cgroup
                            .lines()
                            .find_map(|line| line.strip_prefix("0::"))
                            .ok_or("cgroup v2 unavailable")?;
                        let peer = RelayPeer {
                            uid: credentials.uid(),
                            gid: credentials.gid(),
                            service_cgroup: service.into(),
                        };
                        assert!(peer.verify(&supervisor).is_ok());
                        let wrong_group = RelayPeer {
                            gid: peer.gid ^ 1,
                            service_cgroup: service.into(),
                            uid: peer.uid,
                        };
                        assert!(matches!(
                            wrong_group.verify(&supervisor),
                            Err(SocketError::PeerDenied)
                        ));
                        let wrong_service = RelayPeer {
                            service_cgroup: format!("{service}/wrong.service"),
                            ..peer
                        };
                        assert!(matches!(
                            wrong_service.verify(&supervisor),
                            Err(SocketError::PeerDenied)
                        ));

                        let request = b"test frame";
                        write_frame(&mut client, request)
                            .await
                            .map_err(|error| format!("{error:?}"))?;
                        assert_eq!(
                            read_frame(&mut supervisor)
                                .await
                                .map_err(|error| format!("{error:?}"))?,
                            request
                        );
                        client.write_u32((HOST_MAX_FRAME + 1) as u32).await?;
                        assert!(matches!(
                            read_frame(&mut supervisor).await,
                            Err(SocketError::InvalidFrame)
                        ));
                        client.write_u32(12).await?;
                        client.write_all(b"truncated").await?;
                        client.shutdown().await?;
                        assert!(matches!(
                            read_frame(&mut supervisor).await,
                            Err(SocketError::ReadFailed)
                        ));
                        Ok(())
                    })
            })?
            .join()
            .map_err(|_| "host socket test thread failed")?
    }
}
