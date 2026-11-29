//! Opt-in recording of the exact TLS application bytes used by qualification.
use oteryn_session_tcp::TcpTlsStream;
use std::{
    io,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

#[derive(Clone, Debug, Default)]
pub struct WireCapture(Arc<Mutex<CapturedWire>>);

#[derive(Debug, Default)]
pub struct CapturedWire {
    pub server: Vec<u8>,
    pub commands: Vec<u8>,
}

impl WireCapture {
    pub fn take(&self) -> CapturedWire {
        std::mem::take(&mut *self.0.lock().expect("capture lock"))
    }
}

#[derive(Debug)]
pub struct DevTransport {
    stream: TcpTlsStream,
    capture: Option<WireCapture>,
    bootstrap_written: bool,
}

impl DevTransport {
    pub(crate) fn new(stream: TcpTlsStream, capture: Option<WireCapture>) -> Self {
        Self {
            stream,
            capture,
            bootstrap_written: false,
        }
    }
}

impl AsyncRead for DevTransport {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let start = buffer.filled().len();
        let result = Pin::new(&mut self.stream).poll_read(cx, buffer);
        if matches!(result, Poll::Ready(Ok(())))
            && let Some(capture) = &self.capture
        {
            capture
                .0
                .lock()
                .expect("capture lock")
                .server
                .extend_from_slice(&buffer.filled()[start..]);
        }
        result
    }
}

impl AsyncWrite for DevTransport {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.stream).poll_write(cx, bytes);
        // The first flush completes ClientBootstrap. Its admission material must stay private.
        if self.bootstrap_written
            && let (Poll::Ready(Ok(written)), Some(capture)) = (&result, &self.capture)
        {
            capture
                .0
                .lock()
                .expect("capture lock")
                .commands
                .extend_from_slice(&bytes[..*written]);
        }
        result
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let result = Pin::new(&mut self.stream).poll_flush(cx);
        if matches!(result, Poll::Ready(Ok(()))) {
            self.bootstrap_written = true;
        }
        result
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}
