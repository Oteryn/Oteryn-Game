use super::fixture::{Harness, debug, id, run};
use super::item_craft_fixtures::exchange;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};

use super::questpc7_ferumbras_fixtures::value;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use std::time::{Duration, Instant};

#[test]
fn sentry_to_mad_mage_eligibility() -> TestResult {
    if std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL").is_err() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "voice",
        256 << 20,
        scenario,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED sentry_to_mad_mage_eligibility duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn quantity(h: &Harness, tool: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT coalesce(sum(i.quantity),0)::bigint FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id) WHERE e.character_id=encode($1,'hex')::uuid AND i.lifecycle=1 AND i.definition_production_key=$2")
        .bind(id(41).as_slice()).bind(tool).fetch_one(&h.pool).await?)
}

fn scenario() -> TestResult {
    run(async |admin| {
        let harness = Harness::create_with_admission_seed(admin, "voice", false, false).await?;
        harness.run_clean(exercise).await
    })
}

async fn exercise(harness: &Harness) -> TestResult {
    let contacts: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/npc-callbacks/quest-contacts.json"
    )))?;
    let grant = contacts["callbacks"]
        .as_array()
        .ok_or("callbacks")?
        .iter()
        .find(|row| row["quest"] == "oteryn:quest.their_masters_voice")
        .ok_or("Sentry grant")?;
    let tool = grant["give"]["item"].as_str().ok_or("gobbler")?;
    let npc = grant["npc"].as_str().ok_or("Sentry")?;
    let track = grant["storage"][0]["track"].as_str().ok_or("track")?;
    let daily: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/movement/daily-map.json"
    )))?;
    let before = daily["fungus"][0][0].as_u64().ok_or("fungus")?;
    let after = daily["cleared"].as_i64().ok_or("clean")?;
    // A walkable strip beside distinct fungus placements in the active dungeon.
    let dx = u16::try_from(daily["fungus_x"][0].as_u64().ok_or("west")?)?.next_multiple_of(32);
    let dy = u16::try_from(daily["fungus_y"][0].as_u64().ok_or("north")?)?.next_multiple_of(32);
    let floor = -i8::try_from(daily["fungus_floor"].as_i64().ok_or("floor")?)?;
    super::reset();
    prepare_current_session(harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;

    let world = deps.admitted.world_id;
    let epoch = (1..1000)
        .find(|e| {
            crate::durability::world_event::changes::roll(world, *e, 0)
                .is_ok_and(|day| day.their_masters_voice)
        })
        .ok_or("active day")?;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(
            deps.admitted.world_id,
            None,
        );
    let active = controller.active().ok_or("active")?;
    let native = active.native_gameplay().ok_or("native")?;
    let index = native.item_index().ok_or("index")?;
    let target_key = format!("oteryn:item.tibia.i{before}");
    let fungus = target_key.as_str();
    let bag = "oteryn:item.tibia.i2854";

    for key in [tool, fungus, &format!("oteryn:item.tibia.i{after}")] {
        assert!(
            native.item_policy(key, "definition-r1").is_some(),
            "native terrain profile {key}"
        );
    }
    let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
    let (mut bytes, mut pins) = crate::map::boot::tests::bundle_with_item_ids(
        (bag, reference(bag).ok_or("bag")?.get() - 1),
        (fungus, reference(fungus).ok_or("fungus")?.get() - 1),
    );

    let mut data = oteryn_world_bundle::bundle::read(&bytes)?;
    data.manifest.world.min_x += dx;
    data.manifest.world.max_x += dx;
    data.manifest.world.min_y += dy;
    data.manifest.world.max_y += dy;
    data.manifest.world.floors = vec![-floor];
    data.manifest.palette[4].terrain = data.manifest.palette[0].terrain;
    let sector = &mut data.sectors[0];
    sector.floor = -floor;
    sector.sx += dx / 32;
    sector.sy += dy / 32;
    let mut fungus_tile = sector
        .tiles
        .iter()
        .find(|t| t.x == 7)
        .ok_or("fungus tile")?
        .clone();
    fungus_tile.items.remove(0);
    let mut path = sector
        .tiles
        .iter()
        .find(|t| t.x == 6)
        .ok_or("path")?
        .clone();
    path.items.truncate(1);
    sector.tiles.clear();
    let mut sentry_tile = path.clone();
    sentry_tile.x += dx - 1;
    sentry_tile.y = dy;
    sector.tiles.push(sentry_tile);
    for y in dy..dy + 25 {
        for tile in [&path, &fungus_tile] {
            let mut t = tile.clone();
            t.x += dx;
            t.y = y;
            sector.tiles.push(t);
        }
    }
    bytes = oteryn_world_bundle_compiler::bundle::write_with_npcs(
        &data.manifest,
        &data.sectors,
        &data.spawns,
        &data.npcs,
    )?;
    pins.digest = oteryn_world_bundle::bundle::read(&bytes)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    let boot_pins = crate::map::boot::BootPins {
        map_revision: crate::map::overlay::map_revision(&base),
        bundle: pins,
        start: crate::map::overlay::TilePos {
            x: 6 + dx,
            y: dy,
            floor: -floor,
        },
    };
    // The production boot policy: an unknown fact blocks and is not pickupable.
    let definitions = |key: &str| {
        let policy = native.item_policy(key, "definition-r1").map(|p| p.record());
        Some(crate::map::facts::ItemDefinition {
                reference: reference(key)?,
                solid: policy.and_then(|p| p.attributes.blocks_movement),
                blocks_projectile: policy.and_then(|p| p.attributes.blocks_projectile).unwrap_or(true),
                pickupable: policy.is_some_and(|p| matches!(&p.semantics.physical, crate::content::ReferenceItemField::Known(physical) if physical.pickupable == crate::content::ReferenceItemField::Known(true))),
                door: false,
            })
    };
    let map = crate::map::boot::boot(
        &bytes,
        &boot_pins,
        deps.admitted.world_id,
        deps.admitted.channel_id,
        definitions,
    )
    .map_err(debug)?;
    let cells = map
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let content_pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        pin.qualified_room().map_revision_digest(),
        (i32::from(6 + dx), i32::from(dy), i16::from(floor)),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        content_pin,
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(
            deps.actor,
            MovementLocalPosition {
                x: i32::from(6 + dx),
                y: i32::from(dy),
                floor: i16::from(floor),
            },
        )
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let mut owner = deps.owner(harness, &authority);
    owner.active_generation = Some(active);
    owner.reset_epoch = epoch;
    owner.movement_cells = (&cells).into();

    deps.initialize(&owner).await;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(harness.root.clone())
            .current_session_at(deps.admitted.game_session_id)
            .await?
            .0;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
    // Initial native content activation precedes the first committed World epoch.
    // Once reset owns this World, subsequent cutovers must use its real protocol.
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,$2::text::numeric,$3,'map-1',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp(0),'1970-01')")
                .bind(deps.admitted.world_id.as_bytes().as_slice()).bind(epoch.to_string()).bind([7u8;32].as_slice()).execute(&harness.pool).await?;
    sqlx::query(
        "INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,$2::text::numeric)",
    )
    .bind(deps.admitted.world_id.as_bytes().as_slice())
    .bind(epoch.to_string())
    .execute(&harness.pool)
    .await?;
    let day = harness
        .root
        .world_changes(deps.admitted.world_id, epoch)
        .await?
        .ok_or("committed voice day")?;

    assert!(day.their_masters_voice);
    super::item_look_fixtures::seed_main_backpack(harness, &[]).await?;
    let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    owner.quest_catalogue = Some(std::sync::Arc::new(lowered.catalogue().clone()));
    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);
    deps.bind_lease(fence).await?;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18])
            .ok_or("craft offer selectable")?;

    owner.admit_premium(id(40), admitted.game_session_id);
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    let [sentry] = super::classic_quests_fixtures::install_with_offsets(
        &owner,
        &admitted,
        [npc],
        Some([(-1, 0)]),
    )
    .await?;
    for (command, word, expected) in [
        (1, "hi", 0),
        (2, "yes", 0),
        (3, "help", 0),
        (4, "yes", 1),
        (5, "slime", 1),
        (6, "yes", 1),
        (7, "bye", 1),
    ] {
        let reply = super::qengine_rewards_fixtures::talk_outcome(
            &mut owner,
            &mut admitted,
            sentry,
            command,
            word,
        )
        .await?;
        assert_eq!(reply.disposition, NpcIntentDisposition::Ok, "{word}");
        assert_eq!(reply.inventory_changed, command == 4, "{command} {word}");
        if command == 3 {
            assert_eq!(
                reply.conversation.ok_or("Sentry offer")?.lines,
                [
                    "Defeat. Slime. We. Will. Why. Did. You. Kill. Us? Do. You. Want. To. Rectify. And. Help?"
                ]
            );
        } else if command == 4 {
            assert_eq!(
                reply.conversation.ok_or("Sentry grant")?.lines,
                ["Then. Take. This. Gobbler. Always. Hungry. Eats. Slime. Fungus. Go."]
            );
        }
        assert_eq!(quantity(harness, tool).await?, expected, "{command} {word}");
        assert_eq!(
            value(&owner, &admitted, track).await?,
            if expected == 0 { -1 } else { 1 }
        );
    }
    // Use the issued tool. PostgreSQL owns exhaustion, so wait on its receipt clock.
    for i in 0..25u16 {
        let y = dy + i;
        super::l6_native_signs_fixtures::relocate(
            &owner,
            deps.actor,
            admitted.game_session_id,
            oteryn_gameplay_quests::quest::world_callbacks::Position {
                x: 6 + dx,
                y,
                floor: -floor,
            },
        )
        .await?;
        let pos = crate::map::overlay::TilePos {
            x: 7 + dx,
            y,
            floor: -floor,
        };
        let mut placement = map.base().digest().to_vec();
        placement.extend_from_slice(
            &crate::map::view::placement_key(pos, 0)
                .ok_or("placement")?
                .to_be_bytes(),
        );
        let intent = UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::MIN),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
                placement,
                expected_revision: 0,
            })),
            use_with_position: None,
        };
        let payload = encode_item_use_intent(&intent).map_err(debug)?;
        if i == 1 {
            let (next, result, _) = exchange(
                &owner,
                admitted,
                admitted.continuity.next_command_id,
                &payload,
                reference(tool),
            )
            .await?;
            assert_eq!(
                result,
                UseDisposition::Exhausted,
                "exhaustion on a fresh tile"
            );
            admitted = next;
        }
        if i > 0 {
            tokio::time::timeout(Duration::from_secs(10), async {
                    loop {
                        let ready: bool = sqlx::query_scalar(
                            "SELECT max(committed_at) < to_timestamp(floor(extract(epoch FROM clock_timestamp())) - 5)
                             FROM game_terrain_tool_receipts WHERE character_id=encode($1,'hex')::uuid",
                        )
                        .bind(id(41).as_slice())
                        .fetch_one(&harness.pool)
                        .await?;
                        if ready {
                            return Ok::<(), sqlx::Error>(());
                        }
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                }).await??;
        }
        let command_id = admitted.continuity.next_command_id;
        let (next, result, _) =
            exchange(&owner, admitted, command_id, &payload, reference(tool)).await?;
        admitted = next;
        assert_eq!(result, UseDisposition::Committed, "tile {i}");
        let count = i64::from(i) + 1;
        let state: (i64, i64, i64, i64) = sqlx::query_as(
                "SELECT count(*), (c.state->>'stage')::bigint, (c.state->'counts'->>0)::bigint, p.counter::bigint
                 FROM game_terrain_tool_transforms t
                 JOIN game_world_change_counters c USING(world_id)
                 JOIN game_world_change_personal_counters p ON p.world_id=c.world_id AND p.change_key=c.change_key
                 WHERE c.change_key='their_masters_voice' AND p.character_id=encode($1,'hex')::uuid
                   AND t.decay_at_unix_ms=(c.state->>'deadline_ms')::bigint
                   AND t.decay_at_unix_ms=p.period_deadline_ms AND t.state_item_id=$2 AND t.object_revision=1
                 GROUP BY c.state,p.counter"
            ).bind(id(41).as_slice()).bind(after).fetch_one(&harness.pool).await?;
        assert_eq!(state, (count, 1, count, count));
        let xp: (i64, i64) = sqlx::query_as(
            "SELECT count(*),sum(experience_awarded)::bigint FROM game_character_xp_receipts
                 WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(xp, (count, 20 * count));
        let mut tx = harness.pool.begin().await?;
        let eligible = crate::durability::world_event::changes::counters::voice_eligible(
            &mut tx,
            world,
            epoch,
            crate::foundation::CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
        )
        .await?;
        tx.commit().await?;
        assert_eq!(eligible, count == 25);
    }
    assert_eq!(quantity(harness, tool).await?, 1);
    Ok(())
}
