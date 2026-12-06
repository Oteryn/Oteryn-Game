//! The native Moonstone Miner corpse is the first-move crystal's source of custody.
use super::fixture::{Harness, debug, run};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult, reset};
use crate::durability::item_loop_move::QuickLootInput;
use crate::foundation::{CommandStatus, MovementLocalPosition};
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::quick_loot::{
    QuickLootAction, QuickLootItemResult, QuickLootRequest, decode_quick_loot_result,
};

const CRYSTAL: &str = "oteryn:item.tibia.i54267";
const MINER: &str = "oteryn:creature.moonstone_miner";
const PICKUP: u64 = 60_002;

#[test]
fn mimar_crystal_corpse_pickup_arms_one_deadline_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("mimar-crystal-first-move", || run(case))
}

async fn case(admin: String) -> TestResult {
    reset();
    let scene = super::srx3_soul_war_world_fixture_fixtures::source_world(MovementLocalPosition {
        x: 33615,
        y: 31421,
        floor: 10,
    })?;
    let deps = scene.dependencies()?;
    let h = Harness::create_with_admission_seed(admin, "mimar_crystal_first_move", false, false)
        .await?;
    let evidence = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
    super::house_transfer_fixtures::prepare_owned_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut owner = deps.owner(&h, &authority);
    owner.evidence = &evidence.evidence;
    super::srx3_activity_source_fixture::install_scene_rooms(&mut owner, &scene);
    super::boss_activity_fixtures::issue_content_and_reset(&h, &scene.pin).await?;
    let mut admitted = deps.admitted;
    super::srx3_activity_source_fixture::prepare_player(&h, &owner, &mut admitted, 250).await?;
    owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native Moonstone Miner policies")?
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    super::qengine_kill_stories_fixtures::death(&owner, &admitted, MINER, 60_000).await?;

    let (crystal, corpse): (sqlx::types::Uuid, sqlx::types::Uuid) = sqlx::query_as(
        "SELECT item.item_instance_id, entry.parent_item_instance_id
         FROM game_item_corpse_container_entries entry
         JOIN game_item_instances item USING(item_instance_id)
         JOIN game_item_mint_receipts loot USING(item_instance_id)
         JOIN game_item_mint_receipts body ON body.item_instance_id=entry.parent_item_instance_id
         WHERE item.definition_production_key=$1 AND item.quantity=1 AND item.lifecycle=1
           AND item.minted_transaction_id=loot.transaction_id
           AND body.loot_purpose_key='CORPSE_MATERIALIZATION'",
    )
    .bind(CRYSTAL)
    .fetch_one(&h.pool)
    .await?;
    let crystal_id = *crystal.as_bytes();
    assert!(
        schedules(&h, crystal).await?.is_empty(),
        "minting is not a pickup"
    );

    // Without a backpack, the owner sees the crystal but cannot move it.
    let failed = quick_loot(&owner, admitted, *corpse.as_bytes(), PICKUP - 1).await?;
    assert_eq!(
        decode_quick_loot_result(&failed).map_err(debug)?.items,
        vec![QuickLootItemResult {
            item: crystal_id,
            accepted: false
        }]
    );
    assert!(schedules(&h, crystal).await?.is_empty());

    super::item_look_fixtures::seed_main_backpack(&h, &[]).await?;
    let before = database_millis(&h).await?;
    let result = quick_loot(&owner, admitted, *corpse.as_bytes(), PICKUP).await?;
    let after = database_millis(&h).await?;
    assert_eq!(
        decode_quick_loot_result(&result).map_err(debug)?.items,
        vec![QuickLootItemResult {
            item: crystal_id,
            accepted: true
        }]
    );
    let armed = schedules(&h, crystal).await?;
    let [(source, ordinal, duration, expires, no_target)] = armed.as_slice() else {
        return Err(format!("expected one first-move schedule, got {armed:?}").into());
    };
    assert_eq!((*duration, *no_target), (30_000, true));
    assert!((before..=after).contains(&(expires - 30_000)));
    let owner_line: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_item_loop_move_lines line
         JOIN game_item_loop_move_receipts move USING(transaction_id)
         JOIN game_item_container_entries carried
           ON carried.item_instance_id=line.item_instance_id
          AND carried.placed_transaction_id=line.transaction_id
         JOIN game_mimar_pickup_origins pickup ON pickup.item_instance_id=line.item_instance_id
         WHERE line.item_instance_id=$1 AND line.transaction_id=$2
           AND line.line_ordinal=$3 AND move.command_id=$4
           AND pickup.observed_at_ms+30000=$5)",
    )
    .bind(crystal)
    .bind(source)
    .bind(i16::try_from(*ordinal)?)
    .bind(i64::try_from(PICKUP)?)
    .bind(expires)
    .fetch_one(&h.pool)
    .await?;
    assert!(owner_line, "the first committed pickup owns the schedule");

    let replay = quick_loot(&owner, admitted, *corpse.as_bytes(), PICKUP).await?;
    assert_eq!(replay, result);
    assert_eq!(schedules(&h, crystal).await?, armed, "replay cannot rearm");
    eprintln!("MIMAR_FIRST_MOVE POSTGRES_CASE_COMPLETED native_pickup_and_replay");

    drop_crystal(&owner, admitted, crystal_id).await?;
    let (world, channel, generation, stack): (sqlx::types::Uuid, sqlx::types::Uuid, String, i64) =
        sqlx::query_as(
            "SELECT world_id, channel_id, runtime_scope_ownership_generation::text, stack_ordinal
             FROM game_item_ground_locations WHERE item_instance_id=$1",
        )
        .bind(crystal)
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(
        schedules(&h, crystal).await?,
        armed,
        "dropping cannot rearm"
    );

    depot_expiry(&h, &owner, admitted).await?;

    let successor = super::corpse_decay_fixtures::restart_channel_owner(&mut owner, &h).await?;
    let successor_generation = successor.scope_generation().get();
    assert_eq!(successor_generation, generation.parse::<u64>()? + 1);
    let accepted: (bool, bool, bool) = sqlx::query_as(
        "SELECT game_event_item_timer_ground_current($1,$2,$3,$4::text::numeric,$6),
                game_event_item_timer_ground_current($1,$2,$3,$4::text::numeric,$6+1),
                game_event_item_timer_ground_current($1,$2,$3,$5::text::numeric,$6)",
    )
    .bind(crystal)
    .bind(world)
    .bind(channel)
    .bind(successor_generation.to_string())
    .bind(generation)
    .bind(stack)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        accepted,
        (true, false, false),
        "exact successor Ground custody"
    );
    assert_eq!(schedules(&h, crystal).await?, armed, "handoff cannot rearm");
    eprintln!("MIMAR_FIRST_MOVE POSTGRES_CASE_COMPLETED ground_owner_handoff");
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

async fn depot_expiry(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    use crate::durability::item_loop_move::DepotMove;
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::item_ref_admission::NativeItemWeights;

    let crystal = pickup_next(h, owner, admitted, PICKUP + 2).await?;
    let armed = schedules(h, crystal).await?;
    assert_eq!(armed.len(), 1);

    let session = admitted.game_session_id;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("crystal depot fence")?
        .item_fence();
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native item policies")?;
    let access = DepotMove {
        town: 1,
        box_number: 1,
        deposit: true,
        request_digest: [1; 32],
        premium: owner.session_premium_gate(session).await,
    };
    let permit = owner.optional_spell_lane_permit().await.ok_or("Item writer lane")?;
    owner
        .root
        .commit_depot_move_at(
            &permit,
            owner.character,
            owner.holder,
            &fence,
            CommandRef::new(session, CommandId::new(PICKUP + 4).map_err(debug)?),
            &NativeItemWeights(native),
            access,
            *crystal.as_bytes(),
            None,
        )
        .await
        .map_err(debug)?
        .map_err(debug)?;
    drop(permit);
    assert_eq!(
        schedules(h, crystal).await?,
        armed,
        "depot placement preserves the original schedule"
    );

    let browse = || {
        owner.root.read_depot_page(
            owner.character,
            fence.character_id,
            access.town,
            access.box_number,
            0,
        )
    };
    owner
        .states
        .spell_states
        .lock()
        .await
        .next_item_deadline_pass_us = 0;
    owner.drain_source_item_deadlines().await;
    let fresh = browse().await?;
    assert_eq!(fresh.total, 1, "fresh crystal survives a deadline pass");
    assert_eq!(fresh.entries[0].item.item_instance_id, *crystal.as_bytes());

    let detached = pickup_next(h, owner, admitted, PICKUP + 5).await?;
    let instance = super::activity_runtime_fixtures::allocate_ready_instance(h, 198).await?;
    let bag = detach_backpack(h, instance, detached).await?;
    let carried = pickup_next(h, owner, admitted, PICKUP + 7).await?;
    age_deadlines(h, &[crystal, detached, carried]).await?;

    owner
        .states
        .spell_states
        .lock()
        .await
        .next_item_deadline_pass_us = 0;
    owner.drain_source_item_deadlines().await;
    assert_eq!(
        browse().await?.total,
        0,
        "overdue crystal leaves depot custody"
    );
    let retired: (i16, i64, i16) = sqlx::query_as(
        "SELECT item.lifecycle, item.quantity, receipt.custody_kind
         FROM game_item_instances item JOIN game_spell_item_temporal_receipts receipt USING(item_instance_id)
         WHERE item_instance_id=$1",
    ).bind(crystal).fetch_one(&h.pool).await?;
    assert_eq!(retired, (2, 0, 5));
    let detached_state: (i16, i64, bool, bool) = sqlx::query_as(
        "SELECT i.lifecycle,i.quantity,
                EXISTS(SELECT 1 FROM game_item_container_entries e JOIN game_item_ground_locations g
                       ON g.item_instance_id=e.parent_item_instance_id
                       WHERE e.item_instance_id=i.item_instance_id AND g.item_instance_id=$2
                         AND g.scope_kind=2 AND g.instance_id=$3),
                EXISTS(SELECT 1 FROM game_spell_item_temporal_receipts r WHERE r.item_instance_id=i.item_instance_id)
         FROM game_item_instances i WHERE i.item_instance_id=$1",
    )
    .bind(detached)
    .bind(bag)
    .bind(sqlx::types::Uuid::from_bytes(instance.instance_id().ok_or("Instance id")?))
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        detached_state,
        (1, 1, true, false),
        "Channel cannot retire Instance backpack contents"
    );
    let carried_state: (i16, i64, i16) = sqlx::query_as(
        "SELECT i.lifecycle,i.quantity,r.custody_kind FROM game_item_instances i
         JOIN game_spell_item_temporal_receipts r USING(item_instance_id)
         WHERE i.item_instance_id=$1",
    )
    .bind(carried)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        carried_state,
        (2, 0, 2),
        "same pass retires the current backpack's crystal"
    );
    eprintln!("MIMAR_FIRST_MOVE POSTGRES_CASE_COMPLETED instance_backpack_scope");
    eprintln!("MIMAR_FIRST_MOVE POSTGRES_CASE_COMPLETED depot_expiry");
    Ok(())
}

async fn pickup_next(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command: u64,
) -> TestResult<sqlx::types::Uuid> {
    super::qengine_kill_stories_fixtures::death(owner, &admitted, MINER, command).await?;
    let (crystal, corpse): (sqlx::types::Uuid, sqlx::types::Uuid) = sqlx::query_as(
        "SELECT item_instance_id, parent_item_instance_id
         FROM game_item_corpse_container_entries
         JOIN game_item_instances USING(item_instance_id)
         WHERE definition_production_key=$1 AND quantity=1 AND lifecycle=1",
    )
    .bind(CRYSTAL)
    .fetch_one(&h.pool)
    .await?;
    let picked_up = quick_loot(owner, admitted, *corpse.as_bytes(), command + 1).await?;
    assert_eq!(
        decode_quick_loot_result(&picked_up).map_err(debug)?.items,
        vec![QuickLootItemResult {
            item: *crystal.as_bytes(),
            accepted: true
        }],
    );
    Ok(crystal)
}

async fn detach_backpack(
    h: &Harness,
    instance: crate::foundation::RuntimeScopeRefV1,
    crystal: sqlx::types::Uuid,
) -> TestResult<sqlx::types::Uuid> {
    let (parent, world): (sqlx::types::Uuid, sqlx::types::Uuid) = sqlx::query_as(
        "SELECT parent_item_instance_id,world_id FROM game_item_container_entries WHERE item_instance_id=$1",
    )
    .bind(crystal)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(world.as_bytes(), instance.world_id().as_bytes());
    // Reproduce the persisted death shape while leaving the Channel session live.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let replacement: sqlx::types::Uuid = sqlx::query_scalar(
        "INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,
                                          definition_revision_ref,quantity,lifecycle,minted_transaction_id)
         SELECT game_character_uuid_v7(),world_id,definition_family,definition_production_key,
                definition_revision_ref,1,1,game_character_uuid_v7()
         FROM game_item_instances WHERE item_instance_id=$1 RETURNING item_instance_id",
    ).bind(parent).fetch_one(&mut *tx).await?;
    let equipped = sqlx::query(
        "UPDATE game_item_container_slots SET item_instance_id=$2,placed_transaction_id=game_character_uuid_v7()
         WHERE item_instance_id=$1 AND world_id=$3",
    ).bind(parent).bind(replacement).bind(world).execute(&mut *tx).await?;
    assert_eq!(equipped.rows_affected(), 1);
    sqlx::query(
        "INSERT INTO game_item_ground_locations(item_instance_id,world_id,scope_kind,instance_id,
            runtime_scope_ownership_generation,spatial_position,corpse_ref,map_revision,
            content_revision,native_room_placement_context,stack_ordinal)
         VALUES($1,$2,2,$3,1,'\\x010007'::bytea,'\\x01'::bytea,'map-r1','content-1','\\x01'::bytea,9170201)",
    )
    .bind(parent)
    .bind(world)
    .bind(sqlx::types::Uuid::from_bytes(instance.instance_id().ok_or("Instance id")?))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(parent)
}

async fn age_deadlines(h: &Harness, crystals: &[sqlx::types::Uuid]) -> TestResult {
    // Age only the case's clocks, maintaining the original origin-to-deadline relation.
    let due = database_millis(h).await? - 1;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_mimar_pickup_origins SET observed_at_ms=$2::bigint-30000 WHERE item_instance_id=ANY($1)")
        .bind(crystals).bind(due).execute(&mut *tx).await?;
    sqlx::query("UPDATE game_spell_item_temporal_schedules SET expires_at_unix_ms=$2 WHERE item_instance_id=ANY($1)")
        .bind(crystals).bind(due).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn drop_crystal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    crystal: [u8; 16],
) -> TestResult {
    use crate::gameplay_transport::item_move::{ItemMoveStep, item_move};
    use crate::gameplay_transport::item_view::{ItemKey, SessionItemView};
    use oteryn_protocol_oteryn::item_view::{
        ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome, ItemMoveSelection, WorldTilePosition,
        encode_item_move_intent_for,
    };

    let actor = admitted.runtime_actor.ok_or("crystal holder")?;
    let session = admitted.game_session_id;
    let mut view = SessionItemView::resume(Default::default())
        .with_map_view()
        .with_equip_drop();
    let snapshot = owner
        .observe_character_inventory(actor, session)
        .await
        .ok_or("inventory")?;
    view.snapshot(snapshot, None).map_err(debug)?;
    let source = view
        .table()
        .handle(&ItemKey::Instance(crystal))
        .ok_or("carried crystal")?;
    let at = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?
        .position();
    let selection = ItemMoveSelection {
        equip_drop: true,
        world_interaction: true,
        ..Default::default()
    };
    let payload = encode_item_move_intent_for(
        &ItemMoveIntent {
            source,
            destination: ItemMoveDestination::Ground(WorldTilePosition {
                x: at.x,
                y: at.y,
                floor: at.floor,
            }),
        },
        selection,
    )
    .map_err(debug)?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("drop item fence")?;
    let command = UseCommand {
        game_session_id: session,
        command_id: PICKUP + 1,
        item_fence: Some(fence.item_fence()),
    };
    let result = item_move(owner, actor, command, &payload, selection, false, &mut view).await;
    assert!(
        matches!(result, ItemMoveStep::Result(ItemMoveOutcome::Moved, _)),
        "crystal drop: {result:?}"
    );
    Ok(())
}

async fn quick_loot(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    corpse: [u8; 16],
    command_id: u64,
) -> TestResult<Vec<u8>> {
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("loot item fence")?;
    let (status, result) = owner
        .execute_quick_loot(
            admitted,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id,
                item_fence: Some(fence.item_fence()),
            },
            QuickLootInput::Legacy(QuickLootRequest {
                action: QuickLootAction::Click,
                corpse: Some(corpse),
                category: None,
                recipient: None,
                recipient_id: None,
                fallback_to_main: false,
                filter_mode: None,
                filter_definition_ref: None,
            }),
        )
        .await
        .ok_or("Quick Loot response")?;
    assert_eq!(status, CommandStatus::Accepted);
    Ok(result)
}

async fn schedules(
    h: &Harness,
    item: sqlx::types::Uuid,
) -> TestResult<Vec<(sqlx::types::Uuid, i32, i64, i64, bool)>> {
    Ok(sqlx::query_as(
        "SELECT source_transaction_id, source_ordinal, duration_millis, expires_at_unix_ms,
                target_production_key IS NULL
         FROM game_spell_item_temporal_schedules WHERE item_instance_id=$1",
    )
    .bind(item)
    .fetch_all(&h.pool)
    .await?)
}

async fn database_millis(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint")
            .fetch_one(&h.pool)
            .await?,
    )
}
