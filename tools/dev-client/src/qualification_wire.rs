//! Opt-in byte capture for qualification clients. Never record the outgoing admission grant.
use oteryn_session_tcp::TcpTlsStream;
use std::{
    fmt, io,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

const MAX_CAPTURE_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Default)]
pub struct QualificationWire(Arc<Mutex<WireBytes>>);

#[derive(Default)]
struct WireBytes {
    incoming: Vec<u8>,
    outgoing: Vec<u8>,
    admitted: bool,
    overflow: bool,
}

impl QualificationWire {
    fn update(&self, action: impl FnOnce(&mut WireBytes)) {
        action(&mut self.0.lock().unwrap_or_else(|error| error.into_inner()));
    }

    pub(super) fn admitted(&self) {
        self.update(|bytes| bytes.admitted = true);
    }

    pub fn incoming_len(&self) -> usize {
        self.0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .incoming
            .len()
    }

    pub fn finish(&self) -> io::Result<(Vec<u8>, Vec<u8>)> {
        let mut bytes = self.0.lock().unwrap_or_else(|error| error.into_inner());
        if bytes.overflow || bytes.incoming.is_empty() || bytes.outgoing.is_empty() {
            return Err(io::Error::other("empty or oversized qualification capture"));
        }
        Ok((
            std::mem::take(&mut bytes.incoming),
            std::mem::take(&mut bytes.outgoing),
        ))
    }

    fn record(&self, incoming: bool, data: &[u8]) {
        self.update(|bytes| {
            if bytes.overflow || (!incoming && !bytes.admitted) {
                return;
            }
            if bytes.incoming.len() + bytes.outgoing.len() + data.len() > MAX_CAPTURE_BYTES {
                bytes.overflow = true;
                return;
            }
            if incoming {
                bytes.incoming.extend_from_slice(data);
            } else {
                bytes.outgoing.extend_from_slice(data);
            }
        });
    }
}

pub struct QualificationStream(
    pub(super) TcpTlsStream,
    pub(super) Option<QualificationWire>,
);

impl fmt::Debug for QualificationStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("QualificationStream")
            .finish_non_exhaustive()
    }
}

impl AsyncRead for QualificationStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let start = buf.filled().len();
        let result = Pin::new(&mut self.0).poll_read(cx, buf);
        if matches!(result, Poll::Ready(Ok(())))
            && let Some(wire) = &self.1
        {
            wire.record(true, &buf.filled()[start..]);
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
        let result = Pin::new(&mut self.0).poll_write(cx, buf);
        if let Poll::Ready(Ok(size)) = result
            && let Some(wire) = &self.1
        {
            wire.record(false, &buf[..size]);
        }
        result
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx)
    }
}
