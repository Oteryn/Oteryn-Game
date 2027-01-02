//! A quest turns the helmet on the head into another one. It waits for the unsaved change of gear,
//! happens once for each command, and a lost answer to COMMIT is found again.
use super::full_world_support::*;
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::memory_cast_fixtures::Owner;
use super::unsaved_play_fixtures::assert_custody;
use super::worn_gear_fixtures::*;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::with_single_stalled_commit_response;
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::item_move::{EquipmentMove, LoopMoveResult};
use oteryn_protocol_oteryn::item_view::EquipmentSlot;

#[test]
fn a_worn_item_is_exchanged_once_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_with_stack(
        "worn-item-exchange",
        scenario_thread::LARGE_STACK_BYTES,
        scenario,
    )
}

fn scenario() -> TestResult {
    world_scenario!(
        "worn_item_exchange",
        |h,
         _request,
         seal,
         authority,
         world_id,
         native,
         world,
         cells,
         room,
         pin,
         deps,
         actor,
         session,
         owner,
         fence,
         admitted| {
            seed_helmets(&h).await?;
            let outcome = exchange_helmets(&h, &owner, (actor, session), fence).await;
            drop(owner);
            drop(authority);
            drop(seal);
            // A failed check still removes its database.
            let cleanup = h.cleanup().await;
            outcome?;
            cleanup
        }
    )
}

/// The key of this item in the store.
async fn kind(h: &Harness, seed: u8) -> TestResult<String> {
    Ok(sqlx::query_scalar(
        "SELECT definition_production_key FROM game_item_instances \
          WHERE item_instance_id=encode($1,'hex')::uuid AND lifecycle=1",
    )
    .bind(id(seed).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

/// The receipts, and the audit events of their transactions.
async fn receipts(h: &Harness) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_worn_item_exchanges), \
                (SELECT count(*) FROM game_item_audit_outbox o \
                   JOIN game_worn_item_exchanges r USING (transaction_id) \
                  WHERE o.item_instance_id=r.item_instance_id)",
    )
    .fetch_one(&h.pool)
    .await?)
}

async fn exchange_helmets(
    h: &Harness,
    owner: &Owner<'_, '_, '_>,
    player: (ExactActorRef, GameSessionId),
    fence: CurrentCharacterItemFence,
) -> TestResult {
    let (actor, session) = player;
    remember(owner, session).await?;
    let equip = EquipmentMove::Equip {
        item: ItemKey::Instance(id(STEEL.0)),
        to: EquipmentSlot::Head,
    };
    let command = UseCommand {
        game_session_id: session,
        command_id: 1,
        item_fence: Some(fence),
    };
    assert_eq!(
        owner.equip_carried_from_memory(actor, command, equip).await,
        Some(LoopMoveResult::Committed)
    );
    let brass = stored(h, BRASS.0).await?;
    let exchange = |number| -> TestResult<_> {
        let command = CommandRef::new(session, CommandId::new(number)?);
        Ok(owner.exchange_worn(player, command, (STEEL.1, BRASS.1)))
    };

    // The rows do not have the helmet on the head yet, so nothing is written.
    assert!(!exchange(700)?.await, "it comes again after the save");
    assert_eq!(receipts(h).await?, (0, 0));
    save_in_play(owner).await?;
    let before = stored(h, STEEL.0).await?;
    let (_, revision) = saved(h).await?;
    assert_eq!(before.slot, Some(HEAD));

    // The process loses the answer after the COMMIT, and the same command comes again. The read
    // of the fence is the first commit.
    let (_, lost) = with_single_stalled_commit_response(1, exchange(700)?).await;
    assert!(lost, "the exchange reached COMMIT");
    let after = Stored {
        state_revision: before.state_revision + 1,
        ..before
    };
    for _ in 0..3 {
        assert_eq!(kind(h, STEEL.0).await?, BRASS.1);
        assert_eq!(stored(h, STEEL.0).await?, after);
        assert_eq!(saved(h).await?.1, revision + 1);
        assert_eq!(receipts(h).await?, (1, 1));
        // The lost answer retires the connection, and until the next one is ready the command
        // comes again. It must be done once the connection is back.
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        while !exchange(700)?.await {
            assert!(
                tokio::time::Instant::now() < deadline,
                "the exchange stays open after the connection is back"
            );
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }

    // Another command finds no helmet of the old kind, and the spare one is as it was.
    assert!(exchange(701)?.await);
    assert_eq!(receipts(h).await?, (1, 1));
    assert_eq!(stored(h, BRASS.0).await?, brass);
    let worn = owner
        .worn_equipment(actor, session)
        .await
        .ok_or("worn equipment")?;
    let head: Vec<_> = worn
        .items
        .iter()
        .filter(|item| item.slot == 1)
        .map(|item| {
            (
                item.item_instance_id,
                item.definition.production_key.as_str(),
            )
        })
        .collect();
    assert_eq!(head, [(id(STEEL.0), BRASS.1)]);
    assert_custody(&h.pool).await
}
