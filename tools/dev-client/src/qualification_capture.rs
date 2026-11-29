//! Opt-in capture of the server's plaintext game frames at the TLS read boundary.
use oteryn_session_tcp::TcpTlsStream;
use std::{
    io,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// Plaintext frames from a single qualification connection. The bootstrap
/// writes are excluded because they carry admission material.
#[derive(Debug, Default)]
pub struct QualificationCapture {
    pub server: Vec<u8>,
    pub client: Vec<u8>,
    pub(crate) record_client: bool,
}

#[derive(Debug)]
pub struct QualificationStream {
    pub(crate) stream: TcpTlsStream,
    pub(crate) capture: Option<Arc<Mutex<QualificationCapture>>>,
}

impl AsyncRead for QualificationStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let start = buf.filled().len();
        let result = Pin::new(&mut self.stream).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = result
            && let Some(capture) = &self.capture
        {
            let mut capture = capture
                .lock()
                .map_err(|_| io::Error::other("qualification capture lock"))?;
            let read = &buf.filled()[start..];
            if capture.server.len() + read.len() > 15 * 1024 * 1024 {
                return Poll::Ready(Err(io::Error::other("qualification capture limit")));
            }
            capture.server.extend_from_slice(read);
        }
        result
    }
}

impl AsyncWrite for QualificationStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.stream).poll_write(cx, buf);
        if let Poll::Ready(Ok(written)) = result
            && let Some(capture) = &self.capture
        {
            let mut capture = capture
                .lock()
                .map_err(|_| io::Error::other("qualification capture lock"))?;
            if capture.record_client {
                if capture.client.len() + written > 64 * 1024 {
                    return Poll::Ready(Err(io::Error::other(
                        "qualification client capture limit",
                    )));
                }
                capture.client.extend_from_slice(&buf[..written]);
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
