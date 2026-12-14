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
