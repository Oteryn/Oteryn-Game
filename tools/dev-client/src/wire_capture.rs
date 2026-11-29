//! Opt-in recording at the TLS plaintext boundary for qualification replay.
use super::TcpTlsStream;
use std::{
    io,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

#[derive(Clone, Debug, Default)]
pub struct WireCapture(Arc<Mutex<Transcript>>);

#[derive(Debug, Default)]
struct Transcript {
    client: Vec<u8>,
    server: Vec<u8>,
    write_barriers: Vec<(usize, usize)>,
}

impl WireCapture {
    /// Returns the captured length-prefixed bytes, omitting the credential-bearing bootstrap.
    pub fn bytes(&self) -> (Vec<u8>, Vec<u8>, Vec<(usize, usize)>) {
        let transcript = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (
            transcript.client.clone(),
            transcript.server.clone(),
            transcript.write_barriers.clone(),
        )
    }
}

#[derive(Debug)]
pub struct QualificationStream {
    pub(super) stream: TcpTlsStream,
    pub(super) capture: Option<WireCapture>,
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
            capture
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .server
                .extend_from_slice(&buf.filled()[start..]);
        }
        result
    }
}

impl AsyncWrite for QualificationStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.stream).poll_write(cx, bytes);
        if let Poll::Ready(Ok(count)) = result
            && let Some(capture) = &self.capture
        {
            let mut transcript = capture
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // Admission sends its complete bootstrap before reading the first server byte.
            if !transcript.server.is_empty() {
                let boundary = (transcript.client.len(), transcript.server.len());
                if count != 0
                    && transcript
                        .write_barriers
                        .last()
                        .is_none_or(|last| last.1 != boundary.1)
                {
                    transcript.write_barriers.push(boundary);
                }
                transcript.client.extend_from_slice(&bytes[..count]);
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
