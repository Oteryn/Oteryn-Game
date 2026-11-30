//! Optional byte capture for qualification sessions.

use std::{
    io,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

#[derive(Clone, Default, Debug)]
pub struct WireCapture(Arc<Mutex<Bytes>>);

#[derive(Default)]
struct Bytes {
    server: Vec<u8>,
    client: Vec<u8>,
    transcript: Option<Vec<(bool, Vec<u8>)>>,
    transcript_bytes: usize,
}

// A capture may retain the bootstrap in memory. Never print its bytes.
impl std::fmt::Debug for Bytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bytes")
            .field("server_len", &self.server.len())
            .field("client_len", &self.client.len())
            .finish()
    }
}

impl Bytes {
    fn record(&mut self, outgoing: bool, bytes: &[u8]) -> io::Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        if let Some(trace) = &mut self.transcript {
            self.transcript_bytes += bytes.len();
            if self.transcript_bytes > 16 * 1024 * 1024 {
                return Err(io::Error::other("qualification transcript exceeds 16 MiB"));
            }
            if let Some((direction, previous)) = trace.last_mut()
                && *direction == outgoing
            {
                previous.extend_from_slice(bytes);
            } else {
                trace.push((outgoing, bytes.to_vec()));
            }
        } else if outgoing {
            self.client.extend_from_slice(bytes);
        } else {
            self.server.extend_from_slice(bytes);
        }
        Ok(())
    }
}

impl WireCapture {
    pub fn with_transcript() -> Self {
        Self(Arc::new(Mutex::new(Bytes {
            transcript: Some(Vec::new()),
            ..Bytes::default()
        })))
    }

    pub async fn finish_transcript(
        self,
    ) -> Result<Vec<(bool, Vec<u8>)>, oteryn_session::SessionError> {
        let mut transcript = Arc::try_unwrap(self.0)
            .map_err(|_| io::Error::other("capture transport still open"))?
            .into_inner()
            .map_err(|_| io::Error::other("capture lock poisoned"))?
            .transcript
            .ok_or_else(|| io::Error::other("missing ordered capture"))?;
        let Some((true, bootstrap)) = transcript.first() else {
            return Err(io::Error::other("missing captured bootstrap").into());
        };
        let mut remaining = bootstrap.as_slice();
        oteryn_session::read_frame(&mut remaining).await?;
        if !remaining.is_empty() {
            return Err(io::Error::other("unexpected writes before admission").into());
        }
        transcript.remove(0);
        Ok(transcript)
    }

    /// Return the unmodified server stream and post-bootstrap client stream.
    pub async fn finish(self) -> Result<(Vec<u8>, Vec<u8>), oteryn_session::SessionError> {
        let bytes = Arc::try_unwrap(self.0)
            .map_err(|_| io::Error::other("capture transport still open"))?
            .into_inner()
            .map_err(|_| io::Error::other("capture lock poisoned"))?;
        let mut commands = bytes.client.as_slice();
        oteryn_session::read_frame(&mut commands).await?;
        if bytes.server.is_empty() || commands.is_empty() {
            return Err(io::Error::other("empty capture").into());
        }
        Ok((bytes.server, commands.to_vec()))
    }
}

#[derive(Debug)]
pub struct RecordingStream {
    pub(super) inner: oteryn_session_tcp::TcpTlsStream,
    pub(super) capture: Option<WireCapture>,
}

impl AsyncRead for RecordingStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let result = Pin::new(&mut self.inner).poll_read(cx, buf);
        if matches!(result, Poll::Ready(Ok(())))
            && let Some(capture) = &self.capture
        {
            capture
                .0
                .lock()
                .map_err(|_| io::Error::other("qualification capture lock poisoned"))?
                .record(false, &buf.filled()[before..])?;
        }
        result
    }
}

impl AsyncWrite for RecordingStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.inner).poll_write(cx, buf);
        if let Poll::Ready(Ok(size)) = result
            && let Some(capture) = &self.capture
        {
            capture
                .0
                .lock()
                .map_err(|_| io::Error::other("qualification capture lock poisoned"))?
                .record(true, &buf[..size])?;
        }
        result
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}
