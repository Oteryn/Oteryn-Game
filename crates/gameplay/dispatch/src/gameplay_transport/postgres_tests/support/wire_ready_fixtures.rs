use std::future::Future;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, ready};

use tokio::io::{AsyncRead, AsyncWrite, DuplexStream, ReadBuf};

use crate::durability::{DurabilityError, DurabilityRoot};

/// The fixture has no node readiness pump. Wait at the first input read,
/// after the initial snapshot and connection setup have used the holder.
pub(super) fn ready_input(
    stream: DuplexStream,
    root: &DurabilityRoot,
) -> impl AsyncRead + AsyncWrite + Unpin + '_ {
    let (input, output) = tokio::io::split(stream);
    tokio::io::join(
        ReadyInput {
            input,
            readiness: Some(Box::pin(root.await_ready())),
        },
        output,
    )
}

type Readiness<'a> = Pin<Box<dyn Future<Output = Result<(), DurabilityError>> + 'a>>;

struct ReadyInput<'a, R> {
    input: R,
    readiness: Option<Readiness<'a>>,
}

impl<R: AsyncRead + Unpin> AsyncRead for ReadyInput<'_, R> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if let Some(readiness) = &mut self.readiness {
            let result = ready!(readiness.as_mut().poll(cx));
            self.readiness = None;
            result.map_err(io::Error::other)?;
        }
        Pin::new(&mut self.input).poll_read(cx, buf)
    }
}
