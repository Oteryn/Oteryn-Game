use super::fixture::{Harness, debug, id};
use super::loop_monster_fixtures::fixture::{cell, next_pass, run_case};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::native_gameplay::{PinnedGameplayBytes, test_support::try_activate_input};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use sha2::{Digest, Sha256};

const CRATE: &str = "oteryn:item.tibia.i2454";
const RAT: &str = "oteryn:creature.rat";
const RABBIT: &str = "oteryn:creature.rabbit";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    MoveItem,
    NoLanding,
    ContainerNoLanding,
    MoveCreature,
    StaleOwner,
    Rollback,
    Replay,
    MergeStack,
    LandingRead,
    Unique,
    Action,
    NoFlags,
}

#[test]
fn monster_with_push_items_moves_movable_items_off_its_path() -> TestResult {
    run_case(async |harness| scenario(harness, Case::MoveItem).await)
}

#[test]
fn monster_with_push_items_keeps_items_when_no_free_tile() -> TestResult {
    run_case(async |harness| scenario(harness, Case::NoLanding).await)
}

#[test]
fn monster_with_push_items_keeps_nonempty_container_when_no_free_tile() -> TestResult {
    run_case(async |harness| scenario(harness, Case::ContainerNoLanding).await)
}

#[test]
fn monster_with_push_creatures_pushes_weaker_monster() -> TestResult {
    run_case(async |harness| scenario(harness, Case::MoveCreature).await)
}

#[test]
fn monster_without_push_flags_is_blocked() -> TestResult {
    run_case(async |harness| scenario(harness, Case::NoFlags).await)
}

#[test]
fn monster_push_receipt_rejects_stale_ground_owner_without_rust_fence() -> TestResult {
    run_case(async |harness| scenario(harness, Case::StaleOwner).await)
}

#[test]
fn monster_push_rollback_keeps_original_position_and_timer() -> TestResult {
    run_case(async |harness| scenario(harness, Case::Rollback).await)
}

#[test]
fn monster_push_exact_replay_returns_committed_result() -> TestResult {
    run_case(async |harness| scenario(harness, Case::Replay).await)
}

#[test]
fn monster_push_merges_the_matching_landing_stack() -> TestResult {
    run_case(async |harness| scenario(harness, Case::MergeStack).await)
}

#[test]
fn monster_push_landing_read_failure_retains_blocker_and_timer() -> TestResult {
    run_case(async |harness| scenario(harness, Case::LandingRead).await)
}

#[test]
fn monster_push_refuses_unique_item() -> TestResult {
    run_case(async |harness| scenario(harness, Case::Unique).await)
}

#[test]
fn monster_push_refuses_action_100_item() -> TestResult {
    run_case(async |harness| scenario(harness, Case::Action).await)
}

fn pinned(bytes: Vec<u8>) -> PinnedGameplayBytes {
    PinnedGameplayBytes {
        sha256: Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
        bytes,
    }
}

async fn scenario(harness: &Harness, case: Case) -> TestResult {
    prepare_current_session(harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let source = include_bytes!(
        "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
    );
    let mut input = super::death_ml_loss_composed_fixtures::production_input_with_source(
        "content-1",
        Some(source),
    )?;
    // The pinned Thalom map has a movable blocking crate at (8,1,-6).
    // For a southward step, the west candidate is an authored wall and
    // the east candidate is clear unless the fixture player stands there.
    let (start, blocked) = if case == Case::MoveCreature {
        (cell(2), cell(3))
    } else {
        (
            MovementLocalPosition {
                x: 8,
                y: 0,
                floor: -6,
            },
            MovementLocalPosition {
                x: 8,
                y: 1,
                floor: -6,
            },
        )
    };
    let landing = MovementLocalPosition {
        x: blocked.x + 1,
        ..blocked
    };
    // The dispatch census admits a monster only when a player can see it.
    let entry = match case {
        Case::MoveCreature => (2, 11, -7),
        Case::NoLanding | Case::ContainerNoLanding => (landing.x, landing.y, landing.floor),
        _ => (landing.x, start.y, start.floor),
    };
    let mut profiles: serde_json::Value = serde_json::from_slice(&input.creature_profiles.bytes)?;
    let records = profiles["records"]
        .as_array_mut()
        .ok_or("creature records")?;
    for record in records {
        let is_rat = record["profile"]["target"]["key"] == RAT;
        let is_rabbit = record["profile"]["target"]["key"] == RABBIT;
        if !is_rat && !is_rabbit {
            continue;
        }
        let behavior = &mut record["behavior"];
        let movement = &mut behavior["data"]["profile"]["movement"];
        if is_rat {
            movement["push_items"] = (!matches!(case, Case::MoveCreature | Case::NoFlags)).into();
            movement["push_creatures"] = (case == Case::MoveCreature).into();
        } else {
            // Keep the rabbit's base speed and pushability. Its own Think
            // shouldn't move it before the rat's deadline fires.
            movement["can_walk"] = false.into();
        }
        let behavior = behavior.clone();
        if let Some(roots) = record["attack_definitions"]["profiles"].as_array_mut() {
            for root in roots {
                if root["target"] == behavior["target"] {
                    *root = behavior.clone();
                }
            }
        }
    }
    input.creature_profiles = pinned(serde_json::to_vec(&profiles)?);
    let (controller, pin) = try_activate_input(deps.admitted.world_id, &input).map_err(debug)?;
    let active = controller.active().ok_or("active")?;
    deps.room = pin.qualified_room().clone();
    deps.combat_room = Some(deps.room.clone());
    let channel_pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        pin.activation_sequence(),
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        deps.room.map_revision_digest(),
        entry,
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        8,
        channel_pin,
    )
    .map_err(debug)?;
    active
        .native_gameplay()
        .ok_or("native")?
        .install_companion_policies(&mut runtime)
        .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let spawn_point = |position: MovementLocalPosition, key: &str| -> TestResult<_> {
        let health = u64::try_from(runtime.companion_policy(key).map_err(debug)?.maximum_health)?;
        Ok((
            (position.x, position.y, position.floor),
            60_000,
            key.to_owned(),
            health,
            false,
        ))
    };
    let mut points = vec![spawn_point(blocked, RAT)?];
    if case == Case::MoveCreature {
        points.push(spawn_point(landing, RABBIT)?);
    }
    runtime
        .begin_activation_spawn_sources(vec![(points, 1_000)])
        .map_err(debug)?;
    runtime.realize_activation_spawn_window(0).map_err(debug)?;
    let census = runtime.spawn_point_creatures();
    let rat = census[0].2.ok_or("rat actor")?;
    let rabbit = census.get(1).and_then(|point| point.2);
    let before = runtime.read_actor_position(rat).map_err(debug)?;
    runtime
        .borrow_movement_position()
        .commit_creature_relocation(rat, before, start)
        .map_err(debug)?;
    if let Some(rabbit) = rabbit {
        let before = runtime.read_actor_position(rabbit).map_err(debug)?;
        runtime
            .borrow_movement_position()
            .commit_creature_relocation(rabbit, before, blocked)
            .map_err(debug)?;
    }
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let mut owner = deps.owner(harness, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = deps.room.movement_cells().into();
    owner.clock_origin -= std::time::Duration::from_secs(10);

    let item = if case != Case::MoveCreature {
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(pin.identity().server_artifact_digest().as_slice())
            .bind(pin.identity().client_artifact_digest().as_slice())
            .bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
        let permit = owner
            .spell_lane_permit()
            .await
            .ok_or("map initialization lane")?;
        let runtime = deps.runtime.lock().await;
        let proof =
            crate::spell::source_map_initialization::CurrentNativeMapInitialization::from_current_owner(
                &runtime, &deps.room, active.native_gameplay().ok_or("native")?,
            ).map_err(debug)?;
        harness
            .root
            .initialize_native_map_current_owner(&permit, &authority, &harness.node, &proof)
            .await
            .map_err(debug)?;
        Some(
            sqlx::query_scalar::<_, String>(
                "SELECT item_instance_id::text FROM game_native_map_item_receipts
             WHERE spatial_position=$1 AND definition_key=$2",
            )
            .bind(address(blocked))
            .bind(CRATE)
            .fetch_one(&harness.pool)
            .await?,
        )
    } else {
        None
    };
    if matches!(
        case,
        Case::StaleOwner
            | Case::Rollback
            | Case::LandingRead
            | Case::MergeStack
            | Case::Unique
            | Case::Action
    ) {
        let item = item.as_deref().ok_or("blocker fixture")?;
        qualify_adverse_push(harness, case, item, landing).await?;
        if case == Case::StaleOwner {
            return Ok(());
        }
    }
    if matches!(case, Case::Replay | Case::MergeStack) {
        let permit = owner.spell_lane_permit().await.ok_or("movement lane")?;
        let runtime = deps.runtime.lock().await;
        let binding = runtime.binding();
        let target =
            crate::durability::native_world_items::SpellGroundTarget::for_native_tile_read(
                &deps.room, &runtime, blocked,
            )
            .map_err(debug)?;
        use crate::durability::item_loop_move::{
            MonsterGroundPush, MonsterGroundStep, monster_ground_matching_stack,
            push_monster_ground_items_in_transaction,
        };
        use crate::durability::spell_item_transaction::{
            assert_spell_item_scope_in_transaction, read_creature_scope_tile_in_transaction,
        };
        let mut source = None;
        let step = MonsterGroundStep {
            actor: rat,
            position_revision: runtime.read_actor_position(rat).map_err(debug)?.revision(),
            due_us: 1_000,
        };
        for attempt in 0..if case == Case::Replay { 2 } else { 1 } {
            let mut tx = harness.pool.begin().await?;
            let scope = assert_spell_item_scope_in_transaction(
                &mut tx,
                &permit,
                owner.root,
                owner.character,
                owner.holder,
                binding.runtime_scope(),
                binding.scope_generation().get(),
            )
            .await
            .map_err(debug)?;
            if source.is_none() {
                source = Some(
                    read_creature_scope_tile_in_transaction(&mut tx, &scope, &target)
                        .await
                        .map_err(debug)?,
                );
            }
            let source = source.as_ref().ok_or("original source observation")?;
            let blocker = source.items.first().ok_or("blocker")?;
            let stack = if case == Case::MergeStack {
                let destination =
                    crate::durability::native_world_items::SpellGroundTarget::for_native_tile_read(
                        &deps.room, &runtime, landing,
                    )
                    .map_err(debug)?;
                let destination =
                    read_creature_scope_tile_in_transaction(&mut tx, &scope, &destination)
                        .await
                        .map_err(debug)?;
                let receiver = destination.items.first().ok_or("landing stack")?;
                let (stack, full) =
                    monster_ground_matching_stack(&mut tx, &scope, blocker, receiver, 100)
                        .await
                        .map_err(debug)?
                        .ok_or("compatible stack")?;
                assert!(full);
                Some(stack)
            } else {
                None
            };
            let push = MonsterGroundPush {
                item: blocker,
                destination: landing,
                stack,
            };
            let result = push_monster_ground_items_in_transaction(
                &mut tx,
                &scope,
                owner.holder,
                step,
                source,
                &[push],
            )
            .await;
            assert!(
                result.is_ok(),
                "push attempt {attempt} must return the committed outcome: {result:?}"
            );
            assert_eq!(result.map_err(debug)?, 1);
            tx.commit().await?;
            if case == Case::MergeStack {
                let destination: (i64, i64) = sqlx::query_as(
                    "SELECT count(*),MAX(i.quantity) FROM game_item_instances i JOIN game_item_ground_locations g USING(item_instance_id)
                     WHERE g.spatial_position=$1 AND i.definition_production_key=$2"
                ).bind(address(landing)).bind(CRATE).fetch_one(&harness.pool).await?;
                assert_eq!(
                    destination,
                    (1, 2),
                    "matching landing stack must absorb the moved quantity"
                );
                return Ok(());
            }
            let revision: String = sqlx::query_scalar("SELECT state_revision::text FROM game_item_instances WHERE item_instance_id=$1::uuid")
                .bind(item.as_deref().ok_or("blocker identity")?).fetch_one(&harness.pool).await?;
            let receipts: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_monster_item_push_receipts")
                    .fetch_one(&harness.pool)
                    .await?;
            assert_eq!(receipts, 1);
            assert_eq!(revision, "2");
        }
        return Ok(());
    }
    let contents = if case == Case::ContainerNoLanding {
        use crate::durability::item_fee_burn::test_support::{
            BACKPACK_KEY, GOLD, item as seed_item,
        };

        let container = item.as_deref().ok_or("container item")?;
        let mut tx = harness.pool.begin().await?;
        // Seed a backpack containing a coin inside the actual authored crate.
        // Only fixture setup bypasses the normal mint and custody proofs.
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *tx)
            .await?;
        let mut contents = Vec::new();
        for (seed, key) in [(72, BACKPACK_KEY), (73, GOLD)] {
            sqlx::raw_sql(sqlx::AssertSqlSafe(seed_item(
                seed,
                key,
                "definition-r1",
                1,
            )))
            .execute(&mut *tx)
            .await?;
            let child = sqlx::query_scalar::<_, String>(
                "INSERT INTO game_item_nested_entries
                    (item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id)
                 VALUES (encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::uuid,1,encode($1,'hex')::uuid)
                 RETURNING item_instance_id::text",
            )
            .bind(id(seed).as_slice())
            .bind(id(42).as_slice())
            .bind(contents.last().map_or(container, String::as_str))
            .fetch_one(&mut *tx)
            .await?;
            contents.push(child);
        }
        tx.commit().await?;
        contents
    } else {
        Vec::new()
    };
    crate::gameplay_transport::monster_profile_cycle::with_native_ai_seed([1; 32], async {
        owner.drain_monster_melee().await;
        assert!(
            owner
                .states
                .spell_states
                .lock()
                .await
                .monster_melee
                .creature_ai
                .state(rat)
                .is_some(),
            "dispatch must admit the rat into native AI before checking its movement",
        );
        let before = owner
            .states
            .spell_states
            .lock()
            .await
            .monster_melee
            .creature_ai
            .step_due_for_test(rat);
        next_pass(&mut owner).await?;
        if case == Case::MoveItem {
            let before_step = deps
                .runtime
                .lock()
                .await
                .read_actor_position(rat)
                .map_err(debug)?;
            assert_eq!(
                before_step.position(),
                start,
                "the Ground commit must precede position publication"
            );
            let count: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_monster_item_push_receipts")
                    .fetch_one(&harness.pool)
                    .await?;
            assert_eq!(
                count, 1,
                "the push must have committed before the timer resumes"
            );
            next_pass(&mut owner).await?;
        }
        if matches!(case, Case::Rollback | Case::LandingRead) {
            let after = owner
                .states
                .spell_states
                .lock()
                .await
                .monster_melee
                .creature_ai
                .step_due_for_test(rat);
            assert!(before.is_some(), "fixture must have an actual due step");
            assert_eq!(
                after, before,
                "failed push must retain the exact original movement timer"
            );
        }
        Ok::<_, Box<dyn std::error::Error>>(())
    })
    .await?;
    let runtime = deps.runtime.lock().await;
    let after = runtime.read_actor_position(rat).map_err(debug)?.position();
    if let Some(rabbit) = rabbit {
        let pushed = runtime
            .read_actor_position(rabbit)
            .map_err(debug)?
            .position();
        assert_eq!(
            pushed.x.abs_diff(blocked.x) + pushed.y.abs_diff(blocked.y),
            1,
            "creature must be pushed one tile"
        );
        assert_eq!(pushed.floor, blocked.floor);
    }
    drop(runtime);
    if let Some(item) = item {
        let row: (i16, Option<Vec<u8>>, String) = sqlx::query_as(
            "SELECT i.lifecycle,g.spatial_position,i.state_revision::text
               FROM game_item_instances i LEFT JOIN game_item_ground_locations g USING(item_instance_id)
              WHERE i.item_instance_id=$1::uuid",
        ).bind(&item).fetch_one(&harness.pool).await?;
        match case {
            Case::MoveItem => {
                assert_eq!(row.0, 1);
                let position = row.1.ok_or("relocated ground row")?;
                assert_eq!(position, address(landing), "durable blocker must move east");
                assert_eq!(row.2, "2");
            }
            Case::NoLanding => assert_eq!(
                row,
                (1, Some(address(blocked)), "1".into()),
                "blocked item must remain at its original position"
            ),
            Case::ContainerNoLanding => {
                assert_eq!(
                    row,
                    (1, Some(address(blocked)), "1".into()),
                    "nonempty blocker must remain at its original position"
                );
                for child in contents {
                    let successor: (i16, i64, String, bool, bool) = sqlx::query_as(
                        "SELECT i.lifecycle,i.quantity,i.state_revision::text,
                            EXISTS (SELECT 1 FROM game_item_nested_entries n WHERE n.item_instance_id=i.item_instance_id),
                            i.last_transaction_id IS NULL
                         FROM game_item_instances i WHERE i.item_instance_id=$1::uuid",
                    )
                    .bind(child)
                    .fetch_one(&harness.pool)
                    .await?;
                    assert_eq!(
                        successor,
                        (1, 1, "1".into(), true, true),
                        "contents must keep their quantity and custody"
                    );
                }
            }
            Case::NoFlags | Case::Rollback | Case::LandingRead | Case::Unique | Case::Action => {
                assert_eq!(row, (1, Some(address(blocked)), "1".into()));
            }
            Case::MoveCreature | Case::StaleOwner | Case::Replay | Case::MergeStack => {
                unreachable!()
            }
        }
    }
    if matches!(case, Case::MoveItem | Case::MoveCreature) {
        assert_eq!(after, blocked, "monster must step onto the cleared tile");
    } else {
        assert_eq!(after, start, "monster must stay behind the blocker");
    }
    Ok(())
}

async fn qualify_adverse_push(
    harness: &Harness,
    case: Case,
    item: &str,
    landing: MovementLocalPosition,
) -> TestResult {
    if case == Case::Rollback {
        sqlx::raw_sql("CREATE FUNCTION reject_monster_push_on_commit() RETURNS trigger LANGUAGE plpgsql AS $$
            BEGIN RAISE EXCEPTION 'test rollback of monster push'; END $$;
            CREATE CONSTRAINT TRIGGER test_monster_push_commit AFTER INSERT ON game_monster_item_push_receipts
                DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION reject_monster_push_on_commit()")
            .execute(&harness.pool).await?;
        return Ok(());
    }
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    match case {
        Case::StaleOwner => {
            sqlx::query("UPDATE game_item_ground_locations SET runtime_scope_ownership_generation=2 WHERE item_instance_id=$1::uuid")
                .bind(item).execute(&mut *tx).await?;
            sqlx::query("SET LOCAL session_replication_role = origin")
                .execute(&mut *tx)
                .await?;
            sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
                .execute(&mut *tx)
                .await?;
            let attempt = sqlx::query(
                "INSERT INTO game_monster_item_push_receipts
                (transaction_id,item_instance_id,actor_placement,before_item,before_ground,
                 destination,blocks_movement,blocks_projectile,immovable_block_solid)
                SELECT game_character_uuid_v7(),i.item_instance_id,decode(repeat('ab',16),'hex'),
                       to_jsonb(i),to_jsonb(g),$2,true,false,false
                FROM game_item_instances i JOIN game_item_ground_locations g USING(item_instance_id)
                WHERE i.item_instance_id=$1::uuid",
            )
            .bind(item)
            .bind(address(landing))
            .execute(&mut *tx)
            .await;
            tx.rollback().await?;
            assert!(
                attempt.is_err(),
                "runtime SQL must refuse a receipt without the current owner fence"
            );
            // A privileged connection can reach the trigger even though the
            // runtime can only insert via the authenticated definer.
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role = replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query("UPDATE game_item_ground_locations SET runtime_scope_ownership_generation=2 WHERE item_instance_id=$1::uuid")
                .bind(item).execute(&mut *tx).await?;
            sqlx::query("SET LOCAL session_replication_role = origin")
                .execute(&mut *tx)
                .await?;
            let attempt = sqlx::query("INSERT INTO game_monster_item_push_receipts
                (transaction_id,item_instance_id,actor_placement,position_revision,step_due_us,
                 holder_node_id,holder_registration_revision,before_item,before_ground,
                 destination,merge_quantity,blocks_movement,blocks_projectile,immovable_block_solid)
                SELECT game_character_uuid_v7(),i.item_instance_id,decode(repeat('ab',16),'hex'),1,1000,
                       a.holder_node_id,a.holder_registration_revision,to_jsonb(i),to_jsonb(g),$2,0,true,false,false
                FROM game_item_instances i JOIN game_item_ground_locations g USING(item_instance_id)
                JOIN game_runtime_scope_assignments a ON a.world_id=g.world_id AND a.channel_id=g.channel_id
                WHERE i.item_instance_id=$1::uuid")
                .bind(item).bind(address(landing)).execute(&mut *tx).await;
            tx.rollback().await?;
            assert!(
                matches!(attempt, Err(sqlx::Error::Database(ref error))
                if error.code().as_deref() == Some("23514")
                    && error.message() == "monster push requires current scope assignment and incarnation"),
                "admission trigger must reject stale Ground even when table insertion is allowed: {attempt:?}"
            );
            return Ok(());
        }
        Case::LandingRead | Case::MergeStack => {
            let key: sqlx::types::Uuid = sqlx::query_scalar("SELECT game_character_uuid_v7()")
                .fetch_one(&mut *tx)
                .await?;
            sqlx::query("INSERT INTO game_item_instances
                 (item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
                 SELECT $2,world_id,definition_family,definition_production_key,definition_revision_ref,1,1,$2
                 FROM game_item_instances WHERE item_instance_id=$1::uuid")
                .bind(item).bind(key).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_item_ground_locations
                 (item_instance_id,world_id,channel_id,scope_kind,runtime_scope_ownership_generation,spatial_position,
                  corpse_ref,map_revision,content_revision,native_room_placement_context,stack_ordinal)
                 SELECT $2,world_id,channel_id,scope_kind,runtime_scope_ownership_generation,$3,
                        corpse_ref,map_revision,COALESCE($4,content_revision),native_room_placement_context,
                        nextval('game_item_ground_stack_ordinal_seq')
                 FROM game_item_ground_locations WHERE item_instance_id=$1::uuid")
                .bind(item).bind(key).bind(address(landing))
                .bind((case == Case::LandingRead).then_some("unavailable-fixture-revision"))
                .execute(&mut *tx).await?;
            if case == Case::MergeStack {
                // Give the matching fixture stack the same qualified source
                // attributes and actual Ground custody that the source has.
                sqlx::query("INSERT INTO game_native_map_item_receipts
                    SELECT (jsonb_populate_record(NULL::game_native_map_item_receipts,
                              to_jsonb(n) || jsonb_build_object('item_instance_id',$2::uuid,'transaction_id',$2::uuid,
                                'event_id',$2::uuid,'spatial_position',$3::bytea,'placement_key','fixture:landing-stack'))).*
                    FROM game_native_map_item_receipts n WHERE n.item_instance_id=$1::uuid")
                    .bind(item).bind(key).bind(address(landing)).execute(&mut *tx).await?;
                sqlx::query("INSERT INTO game_native_map_item_audit
                    SELECT (jsonb_populate_record(NULL::game_native_map_item_audit,
                              to_jsonb(a) || jsonb_build_object('item_instance_id',$2::uuid,'transaction_id',$2::uuid,
                                'event_id',$2::uuid))).*
                    FROM game_native_map_item_audit a WHERE a.item_instance_id=$1::uuid")
                    .bind(item).bind(key).execute(&mut *tx).await?;
            }
        }
        Case::Unique | Case::Action => {
            let tags = if case == Case::Unique {
                serde_json::json!({"5": 2001})
            } else {
                serde_json::json!({"4": 100})
            };
            sqlx::query(
                "UPDATE game_native_map_item_receipts SET source_attributes=source_attributes || $2
                        WHERE item_instance_id=$1::uuid",
            )
            .bind(item)
            .bind(tags)
            .execute(&mut *tx)
            .await?;
        }
        _ => unreachable!(),
    }
    tx.commit().await?;
    Ok(())
}

fn address(at: MovementLocalPosition) -> Vec<u8> {
    [
        at.x.to_be_bytes().as_slice(),
        at.y.to_be_bytes().as_slice(),
        at.floor.to_be_bytes().as_slice(),
    ]
    .concat()
}
