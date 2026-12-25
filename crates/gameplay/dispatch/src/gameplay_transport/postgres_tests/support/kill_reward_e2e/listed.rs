//! What a settled kill leaves behind while the background save is on.
use super::super::{TestResult, fixture::Harness};
use super::corpse_receipts;
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::channel_journal::RunEnd;
use crate::gameplay_transport::world_spatial::{ChannelEntity, VisibleKind};
use oteryn_foundation::CancellationToken;
use std::time::Duration;

fn hex(id: [u8; 16]) -> String {
    id.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The bodies in the frame of `actor`.
pub(super) async fn bodies(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
) -> TestResult<Vec<ChannelEntity>> {
    let frame = owner
        .observe_channel_entities(actor)
        .await
        .ok_or("the frame of the killer")?;
    Ok(frame
        .entities
        .into_iter()
        .filter(|entity| matches!(entity.kind, VisibleKind::Corpse { .. }))
        .collect())
}

/// `dead` is what `actor` saw between the death and its settle: the body, and after the settle
/// the same one. The kill is settled and its corpse lies there, and nothing of it is stored. A
/// decay pass, which finds no row for it, leaves it. Then the saver stores exactly the corpse that
/// was shown.
pub(super) async fn qualify(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    (actor, dead): (ExactActorRef, Vec<ChannelEntity>),
) -> TestResult {
    assert_eq!(dead.len(), 1, "the body lies there at once");
    assert_eq!(bodies(owner, actor).await?, dead, "it can be opened now");
    let journal = owner.states.journal.get().ok_or("the list is on")?;
    let made = journal.unsaved_corpses();
    assert_eq!(made.len(), 1, "one kill, one corpse");
    let made = made.first().ok_or("the corpse")?;
    let corpse = made.copy.corpse;
    assert!(!made.copy.entries.is_empty(), "the Rat has loot");
    assert_eq!(corpse_receipts(harness).await?, 0);
    let reserved: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_mint_reservations")
        .fetch_one(&harness.pool)
        .await?;
    assert_eq!(reserved, 0);
    let shown = async || {
        let runtime = owner.runtime.lock().await;
        runtime.has_corpse_item_binding(corpse) && runtime.visible_corpses().len() == 1
    };
    assert!(shown().await, "everybody sees it");
    owner.drain_due_corpses().await;
    assert!(shown().await, "it is only not saved yet");

    let stop = CancellationToken::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    let (end, saved) = tokio::join!(owner.run_list_saver(&stop), async {
        let saved = journal
            .drops_saved(|cell| cell == made.cell, deadline)
            .await;
        stop.cancel();
        saved
    });
    assert!(saved, "the corpse is saved");
    assert_eq!(end, RunEnd::Saved);
    assert!(journal.unsaved_corpses().is_empty());
    assert_eq!(corpse_receipts(harness).await?, 1);
    let stored: Vec<(String, String, String, i64)> = sqlx::query_as(
        "SELECT replace(e.parent_item_instance_id::text,'-',''), \
                replace(e.item_instance_id::text,'-',''), i.definition_production_key, i.quantity \
           FROM game_item_corpse_container_entries e JOIN game_item_instances i \
             USING (item_instance_id) ORDER BY e.placement_ordinal",
    )
    .fetch_all(&harness.pool)
    .await?;
    let copy: Vec<_> = made
        .copy
        .entries
        .iter()
        .map(|entry| {
            let item = &entry.item;
            (
                hex(corpse),
                hex(item.item_instance_id),
                item.definition.production_key.clone(),
                i64::from(item.quantity),
            )
        })
        .collect();
    assert_eq!(stored, copy);
    owner.drain_due_corpses().await;
    assert!(shown().await, "now by its row");
    Ok(())
}
