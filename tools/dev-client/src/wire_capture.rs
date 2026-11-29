//! Collect application bytes from a disposable qualification TLS connection.
use oteryn_session_tcp::TcpTlsStream;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

#[derive(Debug, Default)]
pub struct WireCapture {
    pub server: Vec<u8>,
    pub commands: Vec<u8>,
    pub record_commands: bool,
}

#[derive(Debug)]
pub struct CaptureStream {
    inner: TcpTlsStream,
    capture: Option<Arc<Mutex<WireCapture>>>,
}

impl CaptureStream {
    pub(crate) fn new(inner: TcpTlsStream, capture: Option<Arc<Mutex<WireCapture>>>) -> Self {
        Self { inner, capture }
    }
}

impl AsyncRead for CaptureStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let offset = buffer.filled().len();
        let result = Pin::new(&mut this.inner).poll_read(cx, buffer);
        if matches!(result, Poll::Ready(Ok(())))
            && let Some(capture) = &this.capture
        {
            capture
                .lock()
                .map_err(|_| io::Error::other("wire capture lock poisoned"))?
                .server
                .extend_from_slice(&buffer.filled()[offset..]);
        }
        result
    }
}

impl AsyncWrite for CaptureStream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        let result = Pin::new(&mut this.inner).poll_write(cx, bytes);
        if let Poll::Ready(Ok(count)) = result
            && let Some(capture) = &this.capture
        {
            let mut capture = capture
                .lock()
                .map_err(|_| io::Error::other("wire capture lock poisoned"))?;
            if capture.record_commands {
                capture.commands.extend_from_slice(&bytes[..count]);
            }
        }
        result
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}
