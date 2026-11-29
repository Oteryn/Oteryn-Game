//! Opt-in capture of the actual application bytes flowing over a qualification TLS session.

use std::{
    io,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

const MAX_TRANSCRIPT_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Default)]
struct Bytes {
    server: Vec<u8>,
    client: Vec<u8>,
}

/// The original framed server bytes and client bytes after the sensitive bootstrap.
#[derive(Debug)]
pub struct WireCapture {
    pub server: Vec<u8>,
    pub client: Vec<u8>,
}

#[derive(Clone, Default)]
pub(crate) struct Recorder(Arc<Mutex<Option<Bytes>>>);

impl std::fmt::Debug for Recorder {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Recorder([redacted])")
    }
}

impl Recorder {
    pub(crate) fn start() -> Self {
        Self(Arc::new(Mutex::new(Some(Bytes::default()))))
    }

    fn record(&self, bytes: &[u8], server: bool) -> io::Result<()> {
        let mut capture = self
            .0
            .lock()
            .map_err(|_| io::Error::other("capture lock poisoned"))?;
        if let Some(capture) = capture.as_mut() {
            let target = if server {
                &mut capture.server
            } else {
                &mut capture.client
            };
            if target.len().saturating_add(bytes.len()) > MAX_TRANSCRIPT_BYTES {
                return Err(io::Error::other(
                    "qualification transcript exceeds size limit",
                ));
            }
            target.extend_from_slice(bytes);
        }
        Ok(())
    }

    pub(crate) async fn finish(&self) -> Result<WireCapture, oteryn_session::SessionError> {
        let bytes = self
            .0
            .lock()
            .map_err(|_| io::Error::other("capture lock poisoned"))?
            .take()
            .ok_or_else(|| io::Error::other("capture not active"))?;
        let mut client = bytes.client.as_slice();
        // Discard the original ClientBootstrap, which includes the signed grant.
        oteryn_session::read_frame(&mut client).await?;
        Ok(WireCapture {
            server: bytes.server,
            client: client.to_vec(),
        })
    }
}

/// The dev client's TLS adapter with optional, one-shot application-byte recording.
#[derive(Debug)]
pub struct DevClientStream {
    stream: oteryn_session_tcp::TcpTlsStream,
    capture: Option<Recorder>,
}

impl DevClientStream {
    pub(crate) fn new(stream: oteryn_session_tcp::TcpTlsStream, capture: Option<Recorder>) -> Self {
        Self { stream, capture }
    }
}

impl AsyncRead for DevClientStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let start = buffer.filled().len();
        std::task::ready!(Pin::new(&mut self.stream).poll_read(cx, buffer))?;
        if let Some(capture) = self.capture.as_ref() {
            capture.record(&buffer.filled()[start..], true)?;
        }
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for DevClientStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &[u8],
    ) -> Poll<io::Result<usize>> {
        let written = std::task::ready!(Pin::new(&mut self.stream).poll_write(cx, buffer))?;
        if let Some(capture) = self.capture.as_ref() {
            capture.record(&buffer[..written], false)?;
        }
        Poll::Ready(Ok(written))
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}
