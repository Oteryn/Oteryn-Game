//! Records bytes at the plaintext edge of the existing dev-client TLS transport.
use super::TcpTlsStream;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

#[derive(Debug, Default)]
pub struct WireCapture {
    pub server: Vec<u8>,
    pub commands: Vec<u8>,
    pub(super) admitted: bool,
}

pub struct DevClientStream {
    stream: TcpTlsStream,
    capture: Option<Arc<Mutex<WireCapture>>>,
}

impl std::fmt::Debug for DevClientStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DevClientStream").finish_non_exhaustive()
    }
}

impl DevClientStream {
    pub(super) fn new(stream: TcpTlsStream, capture: Option<Arc<Mutex<WireCapture>>>) -> Self {
        Self { stream, capture }
    }
}

impl AsyncRead for DevClientStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let offset = buf.filled().len();
        let result = Pin::new(&mut self.stream).poll_read(cx, buf);
        if matches!(result, Poll::Ready(Ok(())))
            && let Some(capture) = &self.capture
        {
            let mut capture = capture
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            capture.server.extend_from_slice(&buf.filled()[offset..]);
        }
        result
    }
}

impl AsyncWrite for DevClientStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.stream).poll_write(cx, buf);
        // Admission material is never stored.
        if let Poll::Ready(Ok(written)) = result
            && let Some(capture) = &self.capture
        {
            let mut capture = capture
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if capture.admitted {
                capture.commands.extend_from_slice(&buf[..written]);
            }
        }
        result
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}
