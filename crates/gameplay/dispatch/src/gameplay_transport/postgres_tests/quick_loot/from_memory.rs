//! Loot All from the Channel's copy of a corpse. The rows change only with the save, once, and
//! the save writes what the player was shown.
use super::*;
use crate::durability::channel_batch::SaveSession;
use crate::durability::{observe_passes, with_single_stalled_commit_response};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::channel_journal::RunEnd;
use crate::gameplay_transport::connection::AdmittedSession;
use oteryn_foundation::CancellationToken;
use std::time::Duration;

const CORPSE_CELL: MovementLocalPosition = MovementLocalPosition {
    x: 7,
    y: 0,
    floor: 7,
};

/// Where every stack of `items` lies, and what it holds.
async fn stored(harness: &Harness, items: &[[u8; 16]]) -> TestResult<Vec<(Vec<u8>, i64, bool)>> {
    let items: Vec<_> = items.iter().map(|item| item.to_vec()).collect();
    Ok(sqlx::query_as(
        "SELECT uuid_send(i.item_instance_id), i.quantity::bigint, \
                c.item_instance_id IS NOT NULL \
           FROM game_item_instances i \
           LEFT JOIN game_item_corpse_container_entries c USING (item_instance_id) \
          WHERE uuid_send(i.item_instance_id) = ANY($1) AND i.lifecycle = 1 \
          ORDER BY i.quantity DESC, i.item_instance_id",
    )
    .bind(items)
    .fetch_all(&harness.pool)
    .await?)
}

pub(super) async fn loot_all(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    harness: &Harness,
    (corpse, key): ([u8; 16], &str),
    items: &[[u8; 16]],
    (assign, all): (QuickLootRequest, QuickLootRequest),
) -> TestResult {
    let fence = admitted.item_fence.ok_or("item fence")?;
    let command = |command_id| UseCommand {
        game_session_id: admitted.game_session_id,
        command_id,
        item_fence: Some(fence),
    };
    let cell = crate::durability::map_item_mint_audit::map_item_spatial_position(7, 0, 7)
        .try_into()
        .map_err(|_| "corpse cell")?;
    fixture_corpse(&harness.pool, corpse, cell, id(41), 0).await?;
    {
        let mut runtime = owner.runtime.lock().await;
        let creature = runtime
            .admit_pinned_test_creature(CORPSE_CELL)
            .map_err(debug)?;
        runtime
            .commit_monster_lab_damage(creature, b"loot-from-memory", 20)
            .map_err(debug)?;
        let mut death = runtime.borrow_combat_death();
        let receipt = death.committed_lethal_receipt(creature).map_err(debug)?;
        death.project_committed_lethal(receipt).map_err(debug)?;
        runtime
            .bind_corpse_item(creature, corpse, "Item", key, "definition-r1")
            .map_err(debug)?;
    }
    let assigned = owner
        .quick_loot(admitted, command(1), assign)
        .await
        .ok_or("assign")?;
    assert_eq!(assigned.0, CommandStatus::Accepted);
    let before = stored(harness, items).await?;
    assert_eq!(before.len(), 2);
    assert!(
        before
            .iter()
            .all(|(_, quantity, lies)| *quantity == 60 && *lies)
    );

    owner
        .open_list(true)
        .await
        .ok_or("one list for one Channel")?;
    let journal = owner.states.journal.get().ok_or("the list is on")?;
    let looted = owner
        .quick_loot(admitted, command(2), all)
        .await
        .ok_or("loot all")?;
    assert_eq!(
        looted,
        (
            CommandStatus::Accepted,
            QuickLootResult {
                items: items
                    .iter()
                    .map(|item| QuickLootItemResult {
                        item: *item,
                        accepted: true,
                    })
                    .collect(),
                committed_corpse_count: None,
            }
        )
    );
    // The answer was lost and the command comes again.
    let (repeated, passes) = observe_passes(owner.quick_loot(admitted, command(2), all)).await;
    assert_eq!(repeated.as_ref(), Some(&looted));
    assert_eq!(passes, 0, "a repeat asks the database nothing");
    let held = journal.corpse(corpse).ok_or("memory knows the corpse")?;
    assert!(held.entries.is_empty(), "nobody else finds the loot");
    let carried = journal
        .carried(SaveSession::of(&fence))
        .ok_or("memory knows the items")?;
    let mut shown: Vec<_> = carried
        .nested
        .iter()
        .filter(|(parent, _)| *parent == id(71))
        .map(|(_, entry)| entry.item.quantity)
        .collect();
    shown.sort_unstable();
    assert_eq!(shown, [20, 100]);
    assert_eq!(
        stored(harness, items).await?,
        before,
        "a process that ends now loses the loot and leaves the corpse"
    );
    assert_eq!(receipts(harness).await?, 1);

    // The answer to the COMMIT is lost, and the save runs again.
    let stop = CancellationToken::new();
    let ((end, released), lost) = with_single_stalled_commit_response(0, async {
        tokio::join!(owner.run_list_saver(&stop), async {
            let left = owner.leave_list([fence], Duration::from_secs(20)).await;
            let released = left.is_some();
            drop(left);
            stop.cancel();
            released
        })
    })
    .await;
    assert!(lost, "a save reached COMMIT");
    assert!(released, "the loot is saved");
    assert_eq!(end, RunEnd::Saved);
    assert_eq!(receipts(harness).await?, 2);
    let after = stored(harness, items).await?;
    assert_eq!(
        after
            .iter()
            .map(|(_, quantity, lies)| (*quantity, *lies))
            .collect::<Vec<_>>(),
        [(100, false), (20, false)],
        "both stacks once, in the assigned bag"
    );
    Ok(())
}

/// The stored Quick Loot commands.
async fn receipts(harness: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM game_quick_loot_receipts")
            .fetch_one(&harness.pool)
            .await?,
    )
}
