//! Items of many kinds that are dropped before anything is saved. The player saw every drop, so
//! the database must take every one of them: a refusal throws the last seconds of play away.
use super::TestResult;
use super::fixture::{Harness, id};
use super::two_player_world_fixtures::run_two_players;
use super::unsaved_play_fixtures::assert_custody;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::channel_journal::RunEnd;
use crate::gameplay_transport::connection::{AdmittedSession, UseCommand};
use crate::gameplay_transport::item_move::{LoopMove, LoopMoveResult, LoopTarget};
use crate::gameplay_transport::item_view::ItemKey;
use crate::gameplay_transport::loop_move::loop_ground;
use oteryn_foundation::CancellationToken;
use oteryn_protocol_oteryn::item_view::WorldTilePosition;
use std::time::Duration;

/// The tile beside the player, with the floor as the map counts it.
const FIELD: WorldTilePosition = WorldTilePosition {
    x: 7,
    y: 0,
    floor: -7,
};
/// The backpack that the fixture gave the first player, and the first item id that is still free.
const BACKPACK: u8 = 70;
const FIRST: u8 = 120;
/// Plain things, runes with charges, worn things, and things that a timer changes.
const ITEMS: &[(u32, i64)] = &[
    (21301, 1),
    (21333, 1),
    (21334, 1),
    (21351, 4),
    (21352, 4),
    (21379, 1),
    (21383, 1),
    (21389, 1),
    (21401, 1),
    (21402, 1),
    (21435, 1),
    (21436, 1),
    (21439, 1),
    (21395, 1),
    (21397, 1),
    (3031, 1),
    (3035, 1),
];
/// Two of [`ITEMS`]: the first turns into another item soon, the second runs out at a deadline.
/// The database refuses to drop them, so memory must not show it.
const TIMED: [u32; 2] = [3031, 3035];

#[test]
fn items_of_every_kind_are_dropped_from_memory_and_saved_postgres() -> TestResult {
    run_two_players("drops_from_memory", exercise)
}

/// The items lie in the backpack of the first player, as the fixture stores its own stack.
async fn give(harness: &Harness) -> TestResult {
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for (offset, (item, quantity)) in ITEMS.iter().enumerate() {
        let item_id = id(FIRST + u8::try_from(offset)?);
        sqlx::query(
            "INSERT INTO game_item_instances(item_instance_id,world_id,definition_family, \
                    definition_production_key,definition_revision_ref,quantity,lifecycle, \
                    minted_transaction_id) \
             VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,'definition-r1',$4,1, \
                    encode($1,'hex')::uuid)",
        )
        .bind(item_id.as_slice())
        .bind(id(42).as_slice())
        .bind(format!("oteryn:item.tibia.i{item}"))
        .bind(quantity)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO game_item_container_entries(character_id,world_id, \
                    parent_item_instance_id,item_instance_id,placement_ordinal, \
                    placed_transaction_id) \
             SELECT s.character_id,s.world_id,s.item_instance_id,encode($2,'hex')::uuid,$3, \
                    encode($2,'hex')::uuid \
               FROM game_item_container_slots s WHERE s.item_instance_id=encode($1,'hex')::uuid",
        )
        .bind(id(BACKPACK).as_slice())
        .bind(item_id.as_slice())
        .bind(i64::try_from(offset)? + 10)
        .execute(&mut *tx)
        .await?;
        if *item == TIMED[0] {
            sqlx::query(
                "INSERT INTO game_spell_item_temporal_schedules(item_instance_id, \
                        source_transaction_id,source_ordinal,duration_millis,expires_at_unix_ms, \
                        definition_family,definition_production_key,definition_revision, \
                        content_digest,created_xact_id) \
                 VALUES(encode($1,'hex')::uuid,encode($1,'hex')::uuid,0,3600000,4102444800000, \
                        'Item',$2,'definition-r1',decode(repeat('01',32),'hex'), \
                        pg_current_xact_id())",
            )
            .bind(item_id.as_slice())
            .bind(format!("oteryn:item.tibia.i{item}"))
            .execute(&mut *tx)
            .await?;
        } else if *item == TIMED[1] {
            sqlx::query(
                "INSERT INTO game_item_timed_states(item_instance_id,remaining_ms, \
                        deadline_at,state_revision) \
                 VALUES(encode($1,'hex')::uuid,3600000,4102444800000,1)",
            )
            .bind(item_id.as_slice())
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    [admitted, _]: [AdmittedSession; 2],
) -> TestResult {
    let fence = admitted.item_fence.ok_or("item fence")?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    give(harness).await?;
    owner
        .open_list(true)
        .await
        .ok_or("one list for one Channel")?;
    // Memory knows a tile only after the Ground was read; a running Channel reads it for its
    // first view.
    let base = owner
        .bundle_map()
        .ok_or("bundle map")?
        .overlay
        .base()
        .clone();
    let index = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .and_then(|native| native.item_index());
    loop_ground(owner, &base, index.map(|index| &**index))
        .await
        .ok_or("the Ground")?;

    let mut dropped = 0;
    for (offset, (item, _)) in ITEMS.iter().enumerate() {
        let request = UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: u64::try_from(offset)? + 1,
            item_fence: Some(fence),
        };
        let drop_it = LoopMove {
            item: ItemKey::Instance(id(FIRST + u8::try_from(offset)?)),
            count: None,
            target: LoopTarget::Ground(FIELD),
            slot: None,
        };
        let answer = owner
            .move_carried_from_memory(actor, request, drop_it)
            .await;
        match answer {
            Some(LoopMoveResult::Committed) => {
                assert!(!TIMED.contains(item), "the clock of {item} runs");
                dropped += 1;
            }
            // Memory leaves it to the transaction of the move.
            None => {}
            other => return Err(format!("drop of {item}: {other:?}").into()),
        }
    }
    assert!(dropped >= 6, "plain things are dropped from memory");

    let stop = CancellationToken::new();
    let (end, released) = tokio::join!(owner.run_list_saver(&stop), async {
        let left = owner.leave_list([fence], Duration::from_secs(20)).await;
        let released = left.is_some();
        drop(left);
        stop.cancel();
        released
    });
    assert!(released, "every drop is saved");
    assert_eq!(end, RunEnd::Saved);
    let lying: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_ground_locations")
        .fetch_one(&harness.pool)
        .await?;
    assert_eq!(lying, dropped, "the database refused none of them");
    assert_custody(&harness.pool).await
}
