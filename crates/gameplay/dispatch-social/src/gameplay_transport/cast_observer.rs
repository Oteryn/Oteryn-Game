//! Account-only observer transport. No native bootstrap, actor, lease or gameplay
//! command decoder is called on this branch. Writes are immediate under the cast
//! worker's revocation barrier; a partial/pending write terminates the observer.

use oteryn_gameplay_social::cast::Error;
use oteryn_gameplay_social::cast::service::Reply;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
use tokio::io::AsyncWrite;

pub fn ingress(frame: &[u8]) -> bool {
    frame.starts_with(&[8, 16])
}

pub fn write_immediate_frame<S: AsyncWrite + Unpin>(writer: &mut S, bytes: &[u8]) -> bool {
    // Tokio may yield for its task budget even when the socket is writable.
    // Only this one synchronous attempt is unconstrained: real backpressure,
    // a partial write or a pending flush still terminates the observer while
    // the final writer remains inside the revocation barrier.
    let mut attempt = std::pin::pin!(tokio::task::unconstrained(std::future::poll_fn(|cx| {
        Poll::Ready(
            matches!(Pin::new(&mut *writer).poll_write(cx, bytes), Poll::Ready(Ok(n)) if n == bytes.len())
                && matches!(Pin::new(&mut *writer).poll_flush(cx), Poll::Ready(Ok(()))),
        )
    })));
    let mut context = Context::from_waker(Waker::noop());
    matches!(
        std::future::Future::poll(attempt.as_mut(), &mut context),
        Poll::Ready(true)
    )
}

pub fn observer_input_result(result: Result<Reply, Error>, chat: bool) -> Result<(), Error> {
    match result {
        Err(Error::Muted | Error::Full) if chat => Ok(()),
        result => result.map(|_| ()),
    }
}
