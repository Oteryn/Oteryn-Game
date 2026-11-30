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

impl WireCapture {
    /// Snapshot the inbound stream at the command boundary without closing the transport.
    pub fn received_len(&self) -> io::Result<usize> {
        Ok(self
            .0
            .lock()
            .map_err(|_| io::Error::other("capture lock poisoned"))?
            .server
            .len())
    }

    pub fn server_snapshot(&self) -> io::Result<Vec<u8>> {
        let bytes = self
            .0
            .lock()
            .map_err(|_| io::Error::other("capture lock poisoned"))?;
        if bytes.server.is_empty() {
            return Err(io::Error::other("empty server capture"));
        }
        Ok(bytes.server.clone())
    }

    pub async fn command_snapshot(&self) -> Result<Vec<u8>, oteryn_session::SessionError> {
        let client = self
            .0
            .lock()
            .map_err(|_| io::Error::other("capture lock poisoned"))?
            .client
            .clone();
        let mut commands = client.as_slice();
        oteryn_session::read_frame(&mut commands).await?;
        Ok(commands.to_vec())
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
                .map_err(|_| io::Error::other("capture lock poisoned"))?
                .server
                .extend_from_slice(&buf.filled()[before..]);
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
                .map_err(|_| io::Error::other("capture lock poisoned"))?
                .client
                .extend_from_slice(&buf[..size]);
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
