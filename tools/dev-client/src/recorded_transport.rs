//! Optional plaintext wire capture for qualification. Only server bytes are retained during admission.
use super::TcpTlsStream;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

#[derive(Default)]
pub struct WireCapture {
    pub server: Vec<u8>,
    pub client: Vec<u8>,
    pub overflowed: bool,
    pub(crate) admitted: bool,
}

// Do not print admission or gameplay bytes through DevClientSession's Debug implementation.
#[derive(Debug)]
pub struct RecordedTransport {
    stream: TcpTlsStream,
    capture: Option<Arc<Mutex<WireCapture>>>,
}

impl std::fmt::Debug for WireCapture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WireCapture")
            .field("server_bytes", &self.server.len())
            .field("client_bytes", &self.client.len())
            .field("overflowed", &self.overflowed)
            .finish()
    }
}

impl RecordedTransport {
    pub(crate) fn new(stream: TcpTlsStream, capture: Option<Arc<Mutex<WireCapture>>>) -> Self {
        Self { stream, capture }
    }

    fn record(&self, server: bool, bytes: &[u8]) {
        const LIMIT: usize = 64 * 1024 * 1024;
        let Some(capture) = &self.capture else { return };
        let mut capture = capture
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !server && !capture.admitted {
            return;
        }
        let buffer = if server {
            &mut capture.server
        } else {
            &mut capture.client
        };
        if bytes.len() <= LIMIT - buffer.len() {
            buffer.extend_from_slice(bytes);
        } else {
            capture.overflowed = true;
        }
    }
}

impl AsyncRead for RecordedTransport {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let start = buf.filled().len();
        let result = Pin::new(&mut self.stream).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = result {
            self.record(true, &buf.filled()[start..]);
        }
        result
    }
}

impl AsyncWrite for RecordedTransport {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.stream).poll_write(cx, buf);
        if let Poll::Ready(Ok(written)) = result {
            self.record(false, &buf[..written]);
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
