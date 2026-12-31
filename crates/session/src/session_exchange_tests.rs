use super::*;
use crate::tests::{BoxError, block_on};
use std::{future::Future, pin::pin};

#[test]
fn activation_orders_zero_and_partial_writes() -> Result<(), BoxError> {
    block_on(async {
        for blocked in [true, false] {
            let (mut stream, mut peer) = tokio::io::duplex(1);
            if blocked {
                stream.write_all(&[9]).await?;
            }
            let owner = LogoutGateOwner::default();
            let progress = owner.new_exchange();
            let mut write = pin!(write_guarded_frame(
                &mut stream,
                &[1, 2],
                || owner.fence().permit(1).ok_or(FirstWriteDenied::Exchange),
                || progress.sent(7),
            ));
            assert!(
                poll_fn(|cx| Poll::Ready(write.as_mut().poll(cx)))
                    .await
                    .is_pending()
            );

            // Both polls returned Pending. Acquiring the same lock here would deadlock
            // if either the zero-byte poll or the partial-frame write retained it.
            owner.activate_logout_fence(std::time::Instant::now());
            if blocked {
                assert_eq!(progress.command_id(), None);
                assert!(matches!(write.await?, Err(FirstWriteDenied::Exchange)));
                assert_eq!(peer.read_u8().await?, 9);
            } else {
                assert_eq!(progress.command_id(), Some(7));
                let reader = tokio::spawn(async move { read_frame(&mut peer).await });
                assert!(write.await?.is_ok());
                assert_eq!(reader.await??, [1, 2]);
            }
        }
        Ok::<(), BoxError>(())
    })?
}

/// Counts what each write hands to the transport.
struct Writes(Vec<Vec<u8>>);

impl tokio::io::AsyncWrite for Writes {
    fn poll_write(
        mut self: Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.0.push(bytes.to_vec());
        Poll::Ready(Ok(bytes.len()))
    }
    fn poll_flush(self: Pin<&mut Self>, _: &mut std::task::Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _: &mut std::task::Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

impl tokio::io::AsyncRead for Writes {
    fn poll_read(
        self: Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
        _: &mut tokio::io::ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

/// A second small write waits on the wire for the acknowledgement of the first, so a message in
/// two writes costs the player one more round trip.
#[test]
fn a_message_leaves_in_one_write() -> Result<(), BoxError> {
    block_on(async {
        let whole = vec![vec![0, 0, 0, 2, 1, 2]];
        let mut command = Writes(Vec::new());
        let sent = write_guarded_frame(&mut command, &[1, 2], || Ok(()), || ()).await?;
        assert!(sent.is_ok());
        assert_eq!(command.0, whole);
        let mut plain = Writes(Vec::new());
        crate::framing::write_frame(&mut plain, &[1, 2]).await?;
        assert_eq!(plain.0, whole);
        Ok::<(), BoxError>(())
    })?
}
