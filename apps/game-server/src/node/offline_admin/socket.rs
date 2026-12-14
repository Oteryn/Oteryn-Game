use super::{Committed, Refusal, WorldRequest};
use serde::{Deserialize, Serialize};
use std::{io, path::Path, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::UnixStream,
    time::timeout,
};

pub const REQUEST_BYTES: usize = 8192;
pub const REPLY_BYTES: usize = 64 * 1024;
pub const FRAME_TIMEOUT: Duration = Duration::from_secs(5);
const PREPARATION_TIMEOUT: Duration = Duration::from_secs(30);
const ACCEPTED: &[u8] = br#""Accepted""#;

#[derive(Debug, Serialize, Deserialize)]
pub enum Reply {
    Committed(Committed),
    NotIssued(Refusal),
    ReadFailed,
    IssuedUnknown,
}

#[derive(Debug)]
pub enum RequestError {
    Unavailable,
    Identity,
    InvalidRequest(String),
    IssuedUnknown,
}

pub async fn request(
    path: &Path,
    invoking: u32,
    request: &WorldRequest,
) -> Result<Reply, RequestError> {
    let mut stream = timeout(FRAME_TIMEOUT, UnixStream::connect(path))
        .await
        .map_err(|_| RequestError::Unavailable)?
        .map_err(|_| RequestError::Unavailable)?;
    verify_peer(&stream, invoking).map_err(|_| RequestError::Identity)?;
    let bytes = serde_json::to_vec(request)
        .map_err(|error| RequestError::InvalidRequest(error.to_string()))?;
    if bytes.len() > REQUEST_BYTES {
        return Err(RequestError::InvalidRequest(
            "offline request exceeds frame limit".into(),
        ));
    }
    timeout(FRAME_TIMEOUT, write_frame(&mut stream, &bytes))
        .await
        .map_err(|_| RequestError::IssuedUnknown)?
        .map_err(|_| RequestError::IssuedUnknown)?;
    // Checkout and relocation file reads happen before the worker accepts
    // the deciding transaction. Early refusals and retained receipts can be
    // returned directly while the client is still waiting for acceptance.
    let initial = read_frame_with_timeout(&mut stream, REPLY_BYTES, PREPARATION_TIMEOUT)
        .await
        .map_err(|_| RequestError::IssuedUnknown)?;
    let reply = if initial == ACCEPTED {
        read_frame(&mut stream, REPLY_BYTES)
            .await
            .map_err(|_| RequestError::IssuedUnknown)?
    } else {
        initial
    };
    serde_json::from_slice(&reply).map_err(|_| RequestError::IssuedUnknown)
}

pub async fn accept(output: &mut (impl AsyncWrite + Unpin)) -> io::Result<()> {
    timeout(FRAME_TIMEOUT, write_frame(output, ACCEPTED))
        .await
        .map_err(|_| {
            io::Error::new(
                io::ErrorKind::TimedOut,
                "offline acceptance deadline exceeded",
            )
        })?
}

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
    read_frame_with_timeout(input, max, FRAME_TIMEOUT).await
}

async fn read_frame_with_timeout(
    input: &mut (impl AsyncRead + Unpin),
    max: usize,
    budget: Duration,
) -> io::Result<Vec<u8>> {
    timeout(budget, async {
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
