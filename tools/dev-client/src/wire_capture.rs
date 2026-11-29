//! Opt-in recording of a qualification session's framed application bytes.
use std::{
    io,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

const LIMIT: usize = 32 * 1024 * 1024;

#[derive(Debug)]
pub struct Transport<S> {
    inner: S,
    capture: Option<Arc<Mutex<WireCapture>>>,
}

#[derive(Default)]
pub struct WireCapture {
    pub server: Vec<u8>,
    pub commands: Vec<u8>,
    recording_commands: bool,
}

impl std::fmt::Debug for WireCapture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WireCapture")
            .field("server_bytes", &self.server.len())
            .field("command_bytes", &self.commands.len())
            .finish()
    }
}

impl<S> Transport<S> {
    pub(super) fn new(inner: S, capture: Option<Arc<Mutex<WireCapture>>>) -> Self {
        Self { inner, capture }
    }
}

fn record(destination: &mut Vec<u8>, bytes: &[u8]) -> io::Result<()> {
    if bytes.len() > LIMIT - destination.len() {
        return Err(io::Error::other(
            "qualification transcript exceeded its byte limit",
        ));
    }
    destination.extend_from_slice(bytes);
    Ok(())
}

impl<S: AsyncRead + Unpin> AsyncRead for Transport<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let result = std::task::ready!(Pin::new(&mut self.inner).poll_read(cx, buf));
        if result.is_ok()
            && let Some(capture) = &self.capture
        {
            let mut capture = capture
                .lock()
                .map_err(|_| io::Error::other("capture lock poisoned"))?;
            let bytes = &buf.filled()[before..];
            record(&mut capture.server, bytes)?;
            // Admission's credential-bearing bootstrap was sent before the first read.
            capture.recording_commands |= !bytes.is_empty();
        }
        Poll::Ready(result)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Transport<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let written = std::task::ready!(Pin::new(&mut self.inner).poll_write(cx, buf))?;
        if let Some(capture) = &self.capture {
            let mut capture = capture
                .lock()
                .map_err(|_| io::Error::other("capture lock poisoned"))?;
            if capture.recording_commands {
                record(&mut capture.commands, &buf[..written])?;
            }
        }
        Poll::Ready(Ok(written))
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn captures_exact_bytes_without_the_bootstrap() -> io::Result<()> {
        tokio::runtime::Builder::new_current_thread()
            .build()?
            .block_on(async {
                let (inner, mut peer) = tokio::io::duplex(64);
                let capture = Arc::new(Mutex::new(WireCapture::default()));
                let mut session = Transport::new(inner, Some(capture.clone()));
                session.write_all(b"private bootstrap").await?;
                let mut bootstrap = [0; 17];
                peer.read_exact(&mut bootstrap).await?;
                peer.write_all(b"admission").await?;
                let mut server = [0; 9];
                session.read_exact(&mut server).await?;
                session.write_all(b"command").await?;
                peer.write_all(b"reply").await?;
                let mut reply = [0; 5];
                session.read_exact(&mut reply).await?;
                let capture = capture.lock().expect("capture lock");
                assert_eq!(capture.server, b"admissionreply");
                assert_eq!(capture.commands, b"command");
                Ok(())
            })
    }
}
