//! Rings that run out by time, worn while nothing is saved. The clock in memory is right at any
//! moment, and each round of the saver takes what ran, so a crash gives back one round and no more.
use super::full_world_support::*;
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::memory_cast_fixtures::Owner;
use super::worn_gear_fixtures::*;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::with_single_stalled_commit_response;
use crate::gameplay_transport::channel_journal::RunEnd;
use crate::gameplay_transport::equipment_move::move_equipment;
use crate::gameplay_transport::item_move::{EquipmentMove, EquipmentMoveResult};
use oteryn_foundation::CancellationToken;
use oteryn_protocol_oteryn::item_view::EquipmentSlot;

const LIFE_RING: (u8, &str, i64) = (90, "oteryn:item.tibia.i3052", 20);
const FULL_MS: i64 = 1_200_000;

type Player = (ExactActorRef, CurrentCharacterItemFence);

#[test]
fn worn_time_is_saved_with_the_round_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let stack = scenario_thread::LARGE_STACK_BYTES;
    scenario_thread::run_with_stack("timed-wear-from-memory", stack, scenario)
}

fn scenario() -> TestResult {
    world_scenario!(
        "timed_wear_from_memory",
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
            seed_in_the_backpack(&h, &[LIFE_RING]).await?;
            let outcome = wear(&h, &mut owner, (actor, fence)).await;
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

/// The stored time of the ring and how often it was written.
async fn stored_time(h: &Harness) -> TestResult<(i64, i64)> {
    let row: Option<(i64, i64)> = sqlx::query_as(
        "SELECT remaining_ms, state_revision::bigint FROM game_item_timed_states \
          WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(LIFE_RING.0).as_slice())
    .fetch_optional(&h.pool)
    .await?;
    Ok(row.unwrap_or((FULL_MS, 0)))
}

/// One round of the saver, as a planned stop makes it.
async fn save(owner: &Owner<'_, '_, '_>) -> RunEnd {
    let stop = CancellationToken::new();
    stop.cancel();
    owner.run_list_saver(&stop).await
}

async fn wear(h: &Harness, owner: &mut Owner<'_, '_, '_>, player: Player) -> TestResult {
    let (actor, fence) = player;
    let session = fence.game_session_id;
    let command = UseCommand {
        game_session_id: session,
        command_id: 1,
        item_fence: Some(fence),
    };
    let equip = EquipmentMove::Equip {
        item: ItemKey::Instance(id(LIFE_RING.0)),
        to: EquipmentSlot::Ring,
    };
    assert_eq!(
        move_equipment(owner, actor, command, equip).await,
        EquipmentMoveResult::Committed
    );
    remember(owner, session).await?;
    assert!(
        owner
            .checkpoint_timed_equipment(actor, session, false)
            .await
    );

    let before = stored_time(h).await?;

    // Six seconds of wear are one entry. The answer to its COMMIT is lost, and the repeat finds
    // the write.
    owner.clock_origin -= Duration::from_secs(6);
    let (end, lost) = with_single_stalled_commit_response(0, save(owner)).await;
    assert_eq!(end, RunEnd::Saved);
    assert!(lost, "a save reached COMMIT");
    let (left, writes) = stored_time(h).await?;
    assert_eq!(writes, before.1 + 1, "one write for one round");
    let ran = before.0 - left;
    assert!((6_000..60_000).contains(&ran), "{ran} ms");
    Ok(())
}
