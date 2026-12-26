//! Shared private fixture mechanics for the real PARTY-XP PostgreSQL dispatch cases.

use super::*;

pub(super) async fn join_two<A: std::future::Future, B: std::future::Future>(
    a: A,
    b: B,
) -> (A::Output, B::Output) {
    let mut a = std::pin::pin!(a);
    let mut b = std::pin::pin!(b);
    let mut x = None;
    let mut y = None;
    std::future::poll_fn(move |cx| {
        if x.is_none()
            && let std::task::Poll::Ready(v) = a.as_mut().poll(cx)
        {
            x = Some(v);
        }
        if y.is_none()
            && let std::task::Poll::Ready(v) = b.as_mut().poll(cx)
        {
            y = Some(v);
        }
        if x.is_some() && y.is_some() {
            std::task::Poll::Ready((x.take().expect("first"), y.take().expect("second")))
        } else {
            std::task::Poll::Pending
        }
    })
    .await
}
