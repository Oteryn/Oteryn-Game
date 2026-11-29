//! Retain exact bytes read from the disposable node’s TLS stream.
use std::pin::Pin;
use std::task::{Context, Poll};
use std::{io, sync::Arc};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;

pub(in crate::qualification) type ObservedWire = Arc<std::sync::Mutex<Vec<u8>>>;

pub(in crate::qualification) struct RecordingWire {
    pub(in crate::qualification) tls: tokio_rustls::client::TlsStream<TcpStream>,
    pub(in crate::qualification) received: ObservedWire,
}

impl AsyncRead for RecordingWire {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let before = buf.filled().len();
        let result = Pin::new(&mut this.tls).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = result {
            let mut received = this
                .received
                .lock()
                .map_err(|_| io::Error::other("qualification wire capture lock"))?;
            let bytes = &buf.filled()[before..];
            if received.len() + bytes.len() > 16 * 1024 * 1024 {
                return Poll::Ready(Err(io::Error::other(
                    "qualification wire capture exceeded its limit",
                )));
            }
            received.extend_from_slice(bytes);
        }
        result
    }
}

impl AsyncWrite for RecordingWire {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().tls).poll_write(cx, buf)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().tls).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().tls).poll_shutdown(cx)
    }
}
