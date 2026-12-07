//! Local ADM-03 supervisor framing. The installed supervisor supplies a
//! root-owned listener and the current trusted inventory and ops pin.

use super::{HostExecutor, Refusal};
use oteryn_admin_contracts::{HOST_MAX_FRAME, HostVerification};
use std::{fs::File, io::Read, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
    time::timeout,
};

const FRAME_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_CGROUP_BYTES: u64 = 8192;

#[derive(Debug)]
pub enum SocketError {
    PeerDenied,
    InvalidFrame,
    ReadFailed,
    WriteFailed,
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
    let bytes = timeout(FRAME_TIMEOUT, read_frame(&mut connection))
        .await
        .map_err(|_| SocketError::ReadFailed)??;
    let authority = authority(&bytes).map_err(SocketError::Refused)?;
    let receipt = executor
        .execute(&bytes, authority)
        .await
        .map_err(SocketError::Refused)?;
    let response = serde_json::to_vec(&receipt).map_err(|_| SocketError::WriteFailed)?;
    timeout(FRAME_TIMEOUT, write_frame(&mut connection, &response))
        .await
        .map_err(|_| SocketError::WriteFailed)?
}

async fn read_frame(stream: &mut UnixStream) -> Result<Vec<u8>, SocketError> {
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

async fn write_frame(stream: &mut UnixStream, bytes: &[u8]) -> Result<(), SocketError> {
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
