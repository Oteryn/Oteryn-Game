//! Optional capture at the plaintext transport boundary of the live qualification client.

use oteryn_session_tcp::TcpTlsStream;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

const MAX_CAPTURE_BYTES: usize = 32 * 1024 * 1024;

/// Original length-prefixed bytes read and written by the native session.
/// Server admission frames can contain recovery material. Keep this capture in memory.
#[derive(Default)]
pub struct WireCapture {
    pub server: Vec<u8>,
    pub client_commands: Vec<u8>,
    overflowed: bool,
}

impl WireCapture {
    fn record(&mut self, server: bool, bytes: &[u8]) {
        if self.overflowed {
            return;
        }
        if bytes.len() > MAX_CAPTURE_BYTES - self.server.len() - self.client_commands.len() {
            self.overflowed = true;
            return;
        }
        if server {
            self.server.extend_from_slice(bytes);
        } else {
            self.client_commands.extend_from_slice(bytes);
        }
    }
}

/// One live connection's capture handle. Consuming it finishes the capture.
#[derive(Default)]
pub struct WireCaptureHandle(Arc<Mutex<WireCapture>>);

impl WireCaptureHandle {
    pub fn finish(self) -> io::Result<WireCapture> {
        let capture = Arc::try_unwrap(self.0)
            .map_err(|_| io::Error::other("close the captured connection before taking its bytes"))?
            .into_inner()
            .map_err(|_| io::Error::other("capture lock poisoned"))?;
        if capture.overflowed {
            return Err(io::Error::other("wire capture exceeded its byte limit"));
        }
        Ok(capture)
    }
}

/// Live TLS transport used by the dev client.
pub struct DevTransport {
    stream: TcpTlsStream,
    capture: Option<Arc<Mutex<WireCapture>>>,
    admitted: bool,
}

impl std::fmt::Debug for DevTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DevTransport")
            .field("capturing", &self.capture.is_some())
            .finish_non_exhaustive()
    }
}

impl DevTransport {
    pub(crate) fn new(stream: TcpTlsStream, capture: Option<&WireCaptureHandle>) -> Self {
        Self {
            stream,
            capture: capture.map(|handle| Arc::clone(&handle.0)),
            admitted: false,
        }
    }

    fn record(&self, server: bool, bytes: &[u8]) -> io::Result<()> {
        if let Some(capture) = &self.capture {
            capture
                .lock()
                .map_err(|_| io::Error::other("capture lock poisoned"))?
                .record(server, bytes);
        }
        Ok(())
    }
}

impl AsyncRead for DevTransport {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buffer.filled().len();
        if let Poll::Ready(result) = Pin::new(&mut self.stream).poll_read(cx, buffer) {
            result?;
            if buffer.filled().len() > before {
                self.record(true, &buffer.filled()[before..])?;
            }
            return Poll::Ready(Ok(()));
        }
        Poll::Pending
    }
}

impl AsyncWrite for DevTransport {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        if let Poll::Ready(result) = Pin::new(&mut self.stream).poll_write(cx, bytes) {
            let written = result?;
            if self.admitted {
                self.record(false, &bytes[..written])?;
            }
            return Poll::Ready(Ok(written));
        }
        Poll::Pending
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let result = Pin::new(&mut self.stream).poll_flush(cx);
        if let Poll::Ready(Ok(())) = result {
            // Session flushes the complete ClientBootstrap before reading admission.
            self.admitted = true;
        }
        result
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}
