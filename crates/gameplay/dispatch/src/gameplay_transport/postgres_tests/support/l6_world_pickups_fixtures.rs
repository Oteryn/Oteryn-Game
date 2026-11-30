use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use super::fixture::{Harness, debug};

use super::{AdmittedSession, ComposedFreshAdmission, TestResult};

use oteryn_gameplay_quests::quest::world_callbacks::Position;

#[path = "l6_world_pickups/wire.rs"]
mod wire;

#[path = "l6_world_pickups/world.rs"]
mod world;

pub(super) use world::{
    ExpectedTeleport, ExpectedTile, NativeCrop, native_crop, native_scene,
    native_scene_with_appearances, native_scene_with_tile_edit, small_ruby,
};

#[path = "l6_world_pickups/reset.rs"]
mod reset;

pub(super) use reset::cycle;

pub(super) const RUBY: Position = Position {
    x: 32437,
    y: 32174,
    floor: -15,
};

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    harness: &Harness,
    prior_pickups: i64,
    scenario: &str,
) -> TestResult {
    let version: String = sqlx::query_scalar("SELECT current_setting('server_version')")
        .fetch_one(&harness.pool)
        .await?;
    eprintln!("POSTGRES_DATABASE_READY l6_small_ruby_native_pickup version={version}");
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 11, 18],
        )
        .ok_or("physical pickup capabilities")?;
    let verify_credit = scenario.contains("-credit-");
    assert_eq!(ledger(harness).await?, (prior_pickups, 0));
    if verify_credit {
        owner.refresh_quest_session(admitted.game_session_id, true).await;
        assert_pickup_credit(owner, harness, prior_pickups).await?;
    }
    if scenario.ends_with("-recovery") {
        pickup_after_interrupted_move(owner, admitted, harness).await?;
    } else {
        wire::pickup(owner, admitted).await?;
    }
    if verify_credit {
        assert_pickup_credit(owner, harness, prior_pickups + 1).await?;
    }
    assert_eq!(ledger(harness).await?, (prior_pickups + 1, 0));
    let ruby: (i64, i64) = sqlx::query_as("SELECT count(*),coalesce(sum(i.quantity),0)::bigint FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id) WHERE i.lifecycle=1 AND i.definition_production_key='oteryn:item.tibia.i3030' AND e.character_id=encode($1,'hex')::uuid")
        .bind(super::fixture::id(41).as_slice()).fetch_one(&harness.pool).await?;
    assert_eq!(
        ruby,
        (1, prior_pickups + 1),
        "one shared physical source earns one carried ruby"
    );
    Ok(())
}

async fn pickup_after_interrupted_move(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    harness: &Harness,
) -> TestResult {
    use crate::gameplay_transport::{
        connection::UseCommand,
        item_move::{LoopMove, LoopMoveResult, LoopTarget},
        item_view::ItemKey,
    };

    let actor = admitted.runtime_actor.ok_or("ruby actor")?;
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: admitted.continuity.next_command_id,
        item_fence: admitted.item_fence,
    };
    let map = owner.bundle_map().ok_or("ruby map")?;
    let request = LoopMove {
        item: ItemKey::MapBase {
            bundle_digest: map.overlay.base().digest(),
            placement_key: ruby_source()?,
            reset_epoch: owner.reset_epoch,
        },
        count: None,
        target: LoopTarget::MainBackpack,
        slot: None,
    };
    sqlx::raw_sql(
        "CREATE FUNCTION test_ruby_pickup_abort() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN RAISE EXCEPTION 'interrupt ruby pickup after map materialization'; END $$;
         CREATE TRIGGER test_ruby_pickup_abort BEFORE INSERT ON game_item_loop_move_receipts
         FOR EACH ROW EXECUTE FUNCTION test_ruby_pickup_abort()",
    )
    .execute(&harness.pool)
    .await?;
    assert_eq!(
        owner.move_loop_item(actor, command, request).await,
        LoopMoveResult::Unknown
    );
    assert_eq!(ledger(harness).await?, (1, 0));
    assert_pickup_credit(owner, harness, 0).await?;
    sqlx::raw_sql(
        "DROP TRIGGER test_ruby_pickup_abort ON game_item_loop_move_receipts;
         DROP FUNCTION test_ruby_pickup_abort()",
    )
    .execute(&harness.pool)
    .await?;
    let instance: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(item_instance_id) FROM game_map_item_mint_receipts LIMIT 1",
    )
    .fetch_one(&harness.pool)
    .await?;
    let item = ItemKey::Instance(instance.try_into().map_err(|_| "ruby item instance")?);
    assert_eq!(
        owner
            .move_loop_item(
                actor,
                UseCommand {
                    command_id: command.command_id + 1,
                    ..command
                },
                LoopMove { item, ..request },
            )
            .await,
        LoopMoveResult::Committed
    );
    Ok(())
}

fn ruby_source() -> TestResult<u64> {
    oteryn_world_bundle::bundle::placement_key(RUBY.floor, RUBY.x, RUBY.y, 1)
        .ok_or_else(|| "ruby placement key".into())
}

async fn assert_pickup_credit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    expected: i64,
) -> TestResult {
    use crate::durability::quest_state::credited_map_pickup_quantity;

    const ITEM: &str = "oteryn:item.tibia.i3030";
    let source = ruby_source()?;
    let field = oteryn_world_bundle::bundle::placement_key(RUBY.floor, RUBY.x, RUBY.y, 2)
        .ok_or("fire field placement key")?;
    let mut db = harness.pool.acquire().await?;
    let world = owner.world_id.as_bytes();
    let winner = super::fixture::id(41);
    let other = super::fixture::id(42);
    for (character, placement, item, quantity) in [
        (&winner, source, ITEM, expected),
        (&other, source, ITEM, 0),
        (&winner, field, ITEM, 0),
        (&winner, source, "oteryn:item.tibia.i2123", 0),
    ] {
        assert_eq!(
            credited_map_pickup_quantity(&mut db, character, world, placement, item, None).await?,
            quantity
        );
    }
    let projected: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_states
          WHERE character_id = encode($1,'hex')::uuid
            AND quest_key = 'oteryn:quest.authored.small_ruby_quest'
            AND completed_character_revision IS NOT NULL",
    )
    .bind(winner.as_slice())
    .fetch_one(&mut *db)
    .await?;
    assert_eq!(projected, i64::from(expected > 0));
    Ok(())
}

async fn ledger(harness: &Harness) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as("SELECT (SELECT count(*) FROM game_map_item_mint_receipts),(SELECT count(*) FROM game_quest_callback_consumptions)")
        .fetch_one(&harness.pool).await?)
}

pub(super) async fn refuse_old_epoch(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    h: &Harness,
) -> TestResult {
    use crate::gameplay_transport::item_move::{
        LoopMove, LoopMoveRefusal, LoopMoveResult, LoopTarget,
    };
    use crate::gameplay_transport::item_view::ItemKey;
    let map = owner.bundle_map().ok_or("reset map")?;
    let key = ruby_source()?;
    let before = ledger(h).await?;
    let result = owner
        .move_loop_item(
            admitted.runtime_actor.ok_or("new reset actor")?,
            crate::gameplay_transport::connection::UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: admitted.continuity.next_command_id,
                item_fence: admitted.item_fence,
            },
            LoopMove {
                item: ItemKey::MapBase {
                    bundle_digest: map.overlay.base().digest(),
                    placement_key: key,
                    reset_epoch: 0,
                },
                count: None,
                target: LoopTarget::MainBackpack,
                slot: None,
            },
        )
        .await;
    assert_eq!(result, LoopMoveResult::Refused(LoopMoveRefusal::Stale));
    assert_eq!(ledger(h).await?, before);
    let rows: Vec<(String, Vec<u8>, String, String, i64)> = sqlx::query_as("SELECT reset_epoch::text,base_bundle_digest,placement_key::text,definition_production_key,quantity::bigint FROM game_map_item_mint_receipts ORDER BY reset_epoch")
        .fetch_all(&h.pool).await?;
    assert_eq!(rows.len(), 2);
    assert_eq!((&rows[0].0, &rows[1].0), (&"0".to_owned(), &"1".to_owned()));
    assert_eq!((&rows[0].1, &rows[0].2), (&rows[1].1, &rows[1].2));
    assert!(
        rows.iter()
            .all(|row| row.3 == "oteryn:item.tibia.i3030" && row.4 == 1)
    );
    Ok(())
}
