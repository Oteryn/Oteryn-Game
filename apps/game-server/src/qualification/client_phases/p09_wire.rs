//! Record the exact plaintext bytes consumed by the TLS client and its writes.
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

#[derive(Clone, Default)]
pub(super) struct Transcript(Arc<Mutex<Recording>>);

#[derive(Default)]
struct Recording {
    bytes: usize,
    bursts: Vec<(bool, Vec<u8>)>,
}

impl Transcript {
    fn append(&self, outgoing: bool, bytes: &[u8]) -> std::io::Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        let mut trace = self
            .0
            .lock()
            .map_err(|_| std::io::Error::other("qualification transcript poisoned"))?;
        trace.bytes += bytes.len();
        if trace.bytes > 16 * 1024 * 1024 {
            return Err(std::io::Error::other(
                "qualification transcript exceeds 16 MiB",
            ));
        }
        if let Some((direction, previous)) = trace.bursts.last_mut()
            && *direction == outgoing
        {
            previous.extend_from_slice(bytes);
        } else {
            trace.bursts.push((outgoing, bytes.to_vec()));
        }
        Ok(())
    }

    pub(super) fn take(&self) -> std::io::Result<Vec<(bool, Vec<u8>)>> {
        let mut trace = self
            .0
            .lock()
            .map_err(|_| std::io::Error::other("qualification transcript poisoned"))?;
        Ok(std::mem::take(&mut *trace).bursts)
    }
}

pub(super) struct Tap<S>(pub(super) S, pub(super) Transcript);

impl<S: AsyncRead + Unpin> AsyncRead for Tap<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let start = buf.filled().len();
        std::task::ready!(Pin::new(&mut self.0).poll_read(cx, buf))?;
        Poll::Ready(self.1.append(false, &buf.filled()[start..]))
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Tap<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let size = std::task::ready!(Pin::new(&mut self.0).poll_write(cx, bytes))?;
        self.1.append(true, &bytes[..size])?;
        Poll::Ready(Ok(size))
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx)
    }
}
