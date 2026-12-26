//! Deletes the expired audit events of finished items in small batches, while
//! `[database] item_audit_cleanup` is on.
use super::*;
use crate::durability::item_audit_expiry::{
    ITEM_AUDIT_BATCH_MAX, ItemAuditCursor, ItemAuditWaiting,
};

/// The most batches of one interval: about 120,000 events in an hour.
const RUN_BATCHES: u32 = 480;

/// After each batch, so the saves of the players have the connection in between.
const PAUSE: Duration = Duration::from_millis(250);

pub(super) async fn run(
    on: bool,
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    stop: &CancellationToken,
) {
    event(&format!(
        "event=item_audit_cleanup_boot state={}",
        if on { "on" } else { "off" }
    ));
    if !on {
        return;
    }
    // An event that has to stay is not read again before the pass has reached the end.
    let mut after: Option<ItemAuditCursor> = None;
    loop {
        let (mut deleted, mut kept, mut busy) = (0_u64, 0_u64, 0_u32);
        let (mut finished, mut failed) = (false, false);
        for _ in 0..RUN_BATCHES {
            match root
                .expire_item_audit(authority, after.clone(), ITEM_AUDIT_BATCH_MAX)
                .await
            {
                Ok(batch) => {
                    deleted = deleted.saturating_add(batch.deleted);
                    kept = kept.saturating_add(batch.looked_at.saturating_sub(batch.deleted));
                    finished = batch.next.is_none();
                    after = batch.next;
                }
                // A player has the connection: this attempt is over, the next one follows.
                Err(error) if error.is_holder_unavailable() => busy = busy.saturating_add(1),
                Err(_) => failed = true,
            }
            if finished || failed {
                break;
            }
            if first(tokio::time::sleep(PAUSE), stop.cancelled())
                .await
                .is_none()
            {
                return;
            }
        }
        let waiting = if finished {
            Ok(ItemAuditWaiting {
                events: 0,
                oldest_ms: 0,
            })
        } else {
            root.item_audit_waiting(authority, after.clone()).await
        };
        let waiting = waiting.map_or_else(
            |_| "waiting=unknown oldest_waiting_s=unknown".to_owned(),
            |waiting| {
                format!(
                    "waiting={} oldest_waiting_s={}",
                    waiting.events,
                    waiting.oldest_ms / 1_000
                )
            },
        );
        event(&format!(
            "event=item_audit_cleanup deleted={deleted} kept={kept} busy={busy} {waiting} result={}",
            if failed { "failed" } else { "ok" }
        ));
        if first(tokio::time::sleep(AUDIT_INTERVAL), stop.cancelled())
            .await
            .is_none()
        {
            return;
        }
    }
}
