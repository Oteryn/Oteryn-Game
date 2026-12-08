use super::{Refusal, WorldRequest};
use std::{io, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::UnixStream,
    time::timeout,
};

pub const REQUEST_BYTES: usize = 8192;
pub const REPLY_BYTES: usize = 64 * 1024;
pub const FRAME_TIMEOUT: Duration = Duration::from_secs(5);

pub enum Incoming {
    Idle,
    Refused(Refusal),
    Request(Box<WorldRequest>),
}

/// Read exactly one typed request after authenticating the Unix peer. An
/// incomplete request never reaches the database.
pub async fn receive(
    stream: &mut UnixStream,
    operator_uid: u32,
    deployment: Option<&str>,
) -> io::Result<Incoming> {
    verify_peer(stream, operator_uid)?;
    let Ok(bytes) = read_frame(stream, REQUEST_BYTES).await else {
        return Ok(Incoming::Idle);
    };
    let Ok(request) = serde_json::from_slice::<WorldRequest>(&bytes) else {
        return Ok(Incoming::Refused(Refusal::InvalidRequest));
    };
    if !request.is_valid() {
        return Ok(Incoming::Refused(Refusal::InvalidRequest));
    }
    if deployment != Some(request.deployment.as_str())
        || request.deployment.starts_with("production:")
    {
        return Ok(Incoming::Refused(Refusal::Forbidden));
    }
    Ok(Incoming::Request(Box::new(request)))
}

pub fn verify_peer(stream: &UnixStream, operator_uid: u32) -> io::Result<()> {
    if stream.peer_cred()?.uid() != operator_uid {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "offline executor socket peer is not trusted",
        ));
    }
    Ok(())
}

pub async fn read_frame(input: &mut (impl AsyncRead + Unpin), max: usize) -> io::Result<Vec<u8>> {
    timeout(FRAME_TIMEOUT, async {
        let len = usize::try_from(input.read_u32().await?)
            .ok()
            .filter(|len| *len > 0 && *len <= max)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "offline frame length"))?;
        let mut bytes = vec![0; len];
        input.read_exact(&mut bytes).await?;
        Ok(bytes)
    })
    .await
    .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "offline frame deadline exceeded"))?
}

pub async fn write_frame(output: &mut (impl AsyncWrite + Unpin), bytes: &[u8]) -> io::Result<()> {
    let len = u32::try_from(bytes.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "offline frame length"))?;
    output.write_u32(len).await?;
    output.write_all(bytes).await
}
