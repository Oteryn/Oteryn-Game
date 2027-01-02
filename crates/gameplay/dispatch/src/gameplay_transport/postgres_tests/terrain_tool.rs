//! TOOLS-2: ordinary USE → durable terrain transform → replay/reload → database deadline.
use super::fixture::{Harness, debug, id, run};
use super::item_craft_fixtures::exchange;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::map::view::MapFacts;
use oteryn_gameplay_progression::achievement_granters::{SLIMER, TERRAIN_TOOL_SOURCE_KIND};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};

#[test]
fn terrain_tool_wire_durable_replay_and_deadline_revert() -> TestResult {
    run_case("oteryn:item.tibia.i3457", 867, 868)
}

#[test]
fn dead_archer_terrain_receipt_recovery_advances_quest_once() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("dead-archer-terrain-recovery", || {
        scenario_with_voice(
            "oteryn:item.tibia.i3457",
            867,
            868,
            &[],
            None,
            Some(false),
            false,
            None,
        )
    })
}

#[test]
fn active_terrain_use_retries_quest_observation_after_copy_is_unavailable() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(
        "active-terrain-quest-observation",
        || {
            scenario_with_voice(
                "oteryn:item.tibia.i3457",
                867,
                868,
                &[],
                None,
                Some(true),
                false,
                None,
            )
        },
    )
}

#[test]
fn m08_machete_cuts_jungle_grass_through_wire_and_recovers_regrowth() -> TestResult {
    run_case("oteryn:item.tibia.i3308", 3696, 3695)
}

#[test]
fn review_machete_counts_the_third_jungle_grass() -> TestResult {
    use oteryn_gameplay_world::terrain_tools::{TerrainTool, crystal_core_bindings};
    let grass = crystal_core_bindings()
        .into_iter()
        .find(|row| row.tool == TerrainTool::Machete && row.target == 17153)
        .ok_or("third jungle grass binding")?;
    run_case_with_decay(
        "oteryn:item.tibia.i3308",
        u16::try_from(grass.target)?,
        u16::try_from(grass.transformed)?,
        grass.decay.into_iter().map(|step| u16::try_from(step.state)).collect::<Result<Vec<_>, _>>()?,
    )
}

#[test]
fn m08_machete_cuts_grass_through_wire_and_recovers_regrowth() -> TestResult {
    run_case("oteryn:item.tibia.i3308", 3702, 3701)
}

#[test]
fn m08_scythe_harvests_wheat_through_the_wire() -> TestResult {
    run_case_with_decay("oteryn:item.tibia.i3453", 3653, 3651, vec![3652, 3653])
}

#[test]
fn m08_multi_scythe_harvests_wheat_through_the_wire() -> TestResult {
    run_case_with_decay("oteryn:item.tibia.i9596", 3653, 3651, vec![3652, 3653])
}

#[test]
fn m08_scythe_harvests_burning_cane_through_the_wire() -> TestResult {
    run_case_with_decay("oteryn:item.tibia.i3453", 5464, 5463, Vec::new())
}

#[test]
fn m08_multi_scythe_harvests_burning_cane_through_the_wire() -> TestResult {
    run_case_with_decay("oteryn:item.tibia.i9596", 5464, 5463, Vec::new())
}

#[test]
fn m08_sickle_harvests_cane_through_the_wire() -> TestResult {
    run_case_with_decay("oteryn:item.tibia.i3293", 5463, 5462, vec![5470, 5465])
}

#[test]
fn m08_multi_crowbar_opens_ape_city_cask_through_the_wire() -> TestResult {
    run_case("oteryn:item.tibia.i9598", 4848, 3134)
}

#[test]
fn m08_crowbar_opens_ape_city_cask_through_the_wire() -> TestResult {
    run_case("oteryn:item.tibia.i3304", 4848, 3134)
}

#[test]
fn m08b_pick_opens_a_stone_pile_through_the_wire_and_it_decays_back() -> TestResult {
    run_case("oteryn:item.tibia.i3456", 593, 594)
}

#[test]
fn m08b_pick_opens_a_loose_stone_pile_through_the_wire_and_it_decays_back() -> TestResult {
    run_case("oteryn:item.tibia.i3456", 606, 615)
}

#[test]
fn m08b_pick_opens_a_loose_ice_pile_through_the_wire_and_it_decays_back() -> TestResult {
    run_case("oteryn:item.tibia.i3456", 608, 609)
}

#[test]
fn m08b_pick_opens_the_pits_of_inferno_hole_through_the_wire() -> TestResult {
    run_case_with_decay("oteryn:item.tibia.i3456", 7200, 7236, Vec::new())
}

#[test]
fn m08b_pick_opens_the_spike_hole_through_the_wire() -> TestResult {
    run_case_with_decay("oteryn:item.tibia.i3456", 21341, 21342, Vec::new())
}

fn run_case(tool: &'static str, before: u16, after: u16) -> TestResult {
    run_case_with_decay(tool, before, after, vec![before])
}

fn run_case_with_decay(tool: &'static str, before: u16, after: u16, decay: Vec<u16>) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || scenario(tool, before, after, &decay).map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "terrain tool e2e panic")??;
    eprintln!(
        "M08B_PG_CASE_EXECUTED tool={tool} target={before} elapsed_ms={}",
        started.elapsed().as_millis()
    );
    Ok(())
}

fn scenario(tool: &str, before: u16, after: u16, decay: &[u16]) -> TestResult {
    scenario_with_voice(tool, before, after, decay, None, None, false, None)
}

#[test]
fn worldchg_voice_active_gobbler_wire_and_replay() -> TestResult {
    worldchg_voice_case(true, false, None)
}

#[test]
fn worldchg_voice_inactive_gobbler_refuses_without_writes() -> TestResult {
    worldchg_voice_case(false, false, None)
}

#[test]
fn worldchg_voice_holder_fifo_at_inventory_and_cold_cursor() -> TestResult {
    worldchg_voice_case(true, false, Some(false))?;
    worldchg_voice_case(true, false, Some(true))
}

#[test]
fn slimer_grants_at_lifetime_threshold_once_through_gobbler_use() -> TestResult {
    worldchg_voice_case(true, true, None)
}

fn worldchg_voice_case(
    active: bool,
    near_slimer: bool,
    busy_at_cursor: Option<bool>,
) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            scenario_with_voice(
                "oteryn:item.tibia.i12077",
                12059,
                12065,
                &[],
                Some(active),
                None,
                near_slimer,
                busy_at_cursor,
            )
            .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "voice wire panic")??;
    assert!(started.elapsed() > std::time::Duration::from_secs(1));
    eprintln!(
        "WORLDCHG-Q PG EXECUTED voice active={active} elapsed={:?}",
        started.elapsed()
    );
    Ok(())
}

// One scenario driver shared by the tool, voice, Slimer and cursor cases; each flag is a case axis.
#[allow(clippy::too_many_arguments)]
fn scenario_with_voice(
    tool: &str,
    before: u16,
    after: u16,
    decay: &[u16],
    voice: Option<bool>,
    recover_quest: Option<bool>,
    near_slimer: bool,
    busy_at_cursor: Option<bool>,
) -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "terrain_tool", voice.is_none(), false)
                .await?;
        super::reset();
        prepare_current_session(&harness).await?;
        let recovery = if recover_quest.is_some() {
            Some(super::house_transfer_fixtures::RecoverySource::start(&harness).await?)
        } else {
            None
        };
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (dx, dy, floor, ordinal) = if voice.is_some() {
            (33312, 31872, 9, 0)
        } else {
            (0, 0, 7, 1)
        };
        let epoch = if let Some(wanted) = voice {
            let world = deps.admitted.world_id;
            (1..1000)
                .find(|e| {
                    crate::durability::world_event::changes::roll(world, *e, 0)
                        .is_ok_and(|day| day.their_masters_voice == wanted)
                })
                .ok_or("voice day")?
        } else {
            0
        };
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                deps.admitted.world_id,
                None,
            );
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("index")?;
        let target_key = format!("oteryn:item.tibia.i{before}");
        let closed_hole = target_key.as_str();
        let bag = "oteryn:item.tibia.i2854";
        let shovel = tool;
        for key in [shovel, closed_hole, &format!("oteryn:item.tibia.i{after}")] {
            assert!(
                native.item_policy(key, "definition-r1").is_some(),
                "native terrain profile {key}"
            );
        }
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let (mut bytes, mut pins) = crate::map::boot::tests::bundle_with_item_ids(
            (bag, reference(bag).ok_or("bag")?.get() - 1),
            (
                closed_hole,
                reference(closed_hole).ok_or("closed_hole")?.get() - 1,
            ),
        );
        if voice.is_some() {
            let mut data = oteryn_world_bundle::bundle::read(&bytes)?;
            data.manifest.world.min_x += dx;
            data.manifest.world.max_x += dx;
            data.manifest.world.min_y += dy;
            data.manifest.world.max_y += dy;
            data.manifest.world.floors = vec![-floor];
            data.manifest.palette[4].terrain = data.manifest.palette[0].terrain;
            let mut second = data.sectors[0]
                .tiles
                .iter()
                .find(|t| t.x == 7)
                .ok_or("fungus tile")?
                .clone();
            second.y = 1;
            data.sectors[0].tiles.push(second);
            for sector in &mut data.sectors {
                sector.floor = -floor;
                sector.sx += dx / 32;
                sector.sy += dy / 32;
                for tile in &mut sector.tiles {
                    if tile.x == 7 {
                        tile.items.remove(0);
                    }
                    tile.x += dx;
                    tile.y += dy;
                }
            }
            bytes = oteryn_world_bundle_compiler::bundle::write_with_npcs(
                &data.manifest,
                &data.sectors,
                &data.spawns,
                &data.npcs,
            )?;
            pins.digest = oteryn_world_bundle::bundle::read(&bytes)?.digest;
        }
        if before == 4848 {
            // The Ape City cask is explicitly bound to source action 40041.
            let mut data = oteryn_world_bundle::bundle::read(&bytes)?;
            let entry = data
                .sectors
                .iter_mut()
                .flat_map(|s| &mut s.tiles)
                .find(|tile| tile.x == 7)
                .ok_or("cask tile")?
                .items
                .last_mut()
                .ok_or("cask entry")?;
            entry.attrs.action = Some(40041);
            bytes = oteryn_world_bundle_compiler::bundle::write_with_npcs(
                &data.manifest,
                &data.sectors,
                &data.spawns,
                &data.npcs,
            )?;
            pins.digest = oteryn_world_bundle::bundle::read(&bytes)?.digest;
        }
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
            .movement_cells(deps.room.movement_cells())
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
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(active);
        owner.reset_epoch = epoch;
        owner.movement_cells = (&cells).into();

        deps.initialize(&owner).await;
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
        // Initial native content activation precedes the first committed World epoch.
        // Once reset owns this World, subsequent cutovers must use its real protocol.
        if voice.is_some() {
            sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,$2::text::numeric,$3,'map-1',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp(0),'1970-01')")
                .bind(deps.admitted.world_id.as_bytes().as_slice()).bind(epoch.to_string()).bind([7u8;32].as_slice()).execute(&harness.pool).await?;
            sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,$2::text::numeric)")
                .bind(deps.admitted.world_id.as_bytes().as_slice()).bind(epoch.to_string()).execute(&harness.pool).await?;
            let day = harness
                .root
                .world_changes(deps.admitted.world_id, epoch)
                .await?
                .ok_or("committed voice day")?;
            assert_eq!(
                Some(day.their_masters_voice),
                voice,
                "real current World selection"
            );
        }
        super::item_look_fixtures::seed_main_backpack(
            &harness,
            &[(shovel, 1), ("oteryn:item.tibia.i3577", 1)],
        )
        .await?;
        let award = match before {
            3696 | 3702 | 17153 => Some(("oteryn:achievement/nothing_can_stop_me", 100, "oteryn:terrain-tool")),
            3653 => Some(("oteryn:achievement/happy_farmer", 200, "oteryn:item-craft")),
            5463 | 5464 => Some((
                "oteryn:achievement/natural_sweetener",
                50,
                "oteryn:item-craft",
            )),
            _ => None,
        };
        if let Some((key, total, _)) = award {
            super::achievement_granters::seed_progress(&harness, key, total - 1).await?;
        }
        if near_slimer {
            super::achievement_granters::seed_progress(
                &harness, SLIMER.key, i64::from(SLIMER.total - 1),
            ).await?;
        }
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        deps.bind_lease(fence).await?;
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18])
                .ok_or("craft offer selectable")?;
        if voice.is_some() {
            owner.admit_progression_session(&mut admitted).await;
            assert!(
                owner
                    .progression_binding(admitted.game_session_id)
                    .is_some(),
                "native XP binding"
            );
        }
        let mut placement = map.base().digest().to_vec();
        let target_pos = crate::map::overlay::TilePos {
            x: 7 + dx,
            y: dy,
            floor: -floor,
        };
        placement.extend_from_slice(
            &crate::map::view::placement_key(target_pos, ordinal)
                .ok_or("target placement")?
                .to_be_bytes(),
        );
        let target = WorldObjectTarget {
            placement,
            expected_revision: 0,
        };
        // The wire helper resolves the current shovel handle from the inventory snapshot.
        let intent = UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::new(3).ok_or("source")?),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Object(target.clone())),
            use_with_position: None,
        };
        let payload = encode_item_use_intent(&intent).map_err(debug)?;
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
            let result = Box::pin(recover_dead_archer(
                &mut owner,
                &harness,
                admitted,
                &intent,
                before,
                after,
                recover_quest == Some(true),
            ))
            .await;
            drop(owner);
            drop(authority);
            drop(seal);
            let cleanup = harness.cleanup().await;
            result?;
            return cleanup;
        }
        let operation = exchange(&owner, admitted, 1, &payload, reference(shovel));
        let (mut next, result, payload) = if let Some(at_cursor) = busy_at_cursor {
            let barrier =
                std::sync::Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
            let operation =
                crate::gameplay_transport::item_craft::terrain::TERRAIN_CHECKOUT_BARRIER
                    .scope((at_cursor, std::sync::Arc::clone(&barrier)), async {
                        Some(operation.await)
                    });
            super::vertical_move_fixtures::queue_behind_busy_holder_then(
                &owner,
                &barrier,
                operation,
                0,
                async || {
                    drop(owner.spell_lane.try_acquire().ok_or(
                        "terrain waited for the holder while holding the Channel lane",
                    )?);
                    let count: i64 =
                        sqlx::query_scalar("SELECT count(*) FROM game_terrain_tool_receipts")
                            .fetch_one(&harness.pool)
                            .await?;
                    assert_eq!(count, 0);
                    Ok(())
                },
            )
            .await?
            .ok_or("terrain dispatch did not answer")?
        } else {
            operation.await
        }
        .map_err(|e| format!("initial use: {e}"))?;
        if voice == Some(false) {
            assert_eq!(result, UseDisposition::Rejected);
            for query in [
                "SELECT count(*) FROM game_terrain_tool_receipts",
                "SELECT count(*) FROM game_terrain_tool_transforms",
                "SELECT count(*) FROM game_world_change_credit_receipts",
                "SELECT count(*) FROM game_world_change_personal_counters",
                "SELECT count(*) FROM game_character_xp_receipts",
                "SELECT count(*) FROM game_character_achievement_progress",
            ] {
                let count: i64 = sqlx::query_scalar(query).fetch_one(&harness.pool).await?;
                assert_eq!(count, 0);
            }
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        assert_eq!(result, UseDisposition::Committed);
        let state: (i64,i64,Option<bool>) = sqlx::query_as("SELECT state_item_id,object_revision,decay_at_unix_ms > floor(extract(epoch FROM clock_timestamp())*1000)::bigint FROM game_terrain_tool_transforms").fetch_one(&harness.pool).await?;
        assert_eq!(
            state,
            (
                i64::from(after),
                1,
                (!decay.is_empty() || voice.is_some()).then_some(true)
            )
        );
        let key = crate::map::view::placement_key(target_pos, ordinal).ok_or("key")?;
        assert_eq!(map.facts().pinned().object_revision(key), 1);
        if voice == Some(true) {
            let second_pos = crate::map::overlay::TilePos {
                y: dy + 1,
                ..target_pos
            };
            let mut second_placement = map.base().digest().to_vec();
            second_placement.extend_from_slice(
                &crate::map::view::placement_key(second_pos, 0)
                    .ok_or("second placement")?
                    .to_be_bytes(),
            );
            let second_intent = UseIntent {
                use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
                    placement: second_placement,
                    expected_revision: 0,
                })),
                ..intent.clone()
            };
            let (_, result, _) = exchange(
                &owner,
                next,
                2,
                &encode_item_use_intent(&second_intent).map_err(debug)?,
                reference(shovel),
            )
            .await?;
            assert_eq!(
                result,
                UseDisposition::Exhausted,
                "five-second per-character exhaustion"
            );
            assert_eq!(
                sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_terrain_tool_receipts")
                    .fetch_one(&harness.pool)
                    .await?,
                1
            );
        }
        if voice == Some(true) {
            let xp: (i64, i64) = sqlx::query_as("SELECT count(*),COALESCE(sum(experience_awarded),0)::bigint FROM game_character_xp_receipts WHERE character_id=encode($1,'hex')::uuid")
                .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&harness.pool).await?;
            assert_eq!(xp, (1, 20), "closed gobbler XP joins the terrain receipt");
            let shared: (bool, String, String) = sqlx::query_as("SELECT t.decay_at_unix_ms=(c.state->>'deadline_ms')::bigint,(c.state->'counts'->>0),p.counter::text FROM game_terrain_tool_transforms t JOIN game_world_change_counters c USING(world_id) JOIN game_world_change_personal_counters p ON p.world_id=c.world_id AND p.change_key=c.change_key WHERE c.change_key='their_masters_voice' AND p.character_id=encode($1,'hex')::uuid")
                .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&harness.pool).await?;
            assert_eq!(
                shared,
                (true, "1".into(), "1".into()),
                "same-transaction gobble/tally/shared restore deadline"
            );
        }
        // A new owner recovers the committed state and original receipt without current handles.
        drop(owner);
        let restored_map = crate::map::boot::boot(
            &bytes,
            &boot_pins,
            deps.admitted.world_id,
            deps.admitted.channel_id,
            definitions,
        )
        .map_err(debug)?;
        assert_eq!(restored_map.facts().pinned().object_revision(key), 0);
        let restored_cells = restored_map
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let mut restarted = deps.owner(&harness, &authority);
        restarted.active_generation = Some(active);
        restarted.reset_epoch = epoch;
        restarted.movement_cells = (&restored_cells).into();

        deps.initialize(&restarted).await;
        if shovel == "oteryn:item.tibia.i3457" && before == 867 {
            // Block only the terrain receipt read while the committed command is retried.
            let mut lock = harness.pool.begin().await?;
            sqlx::query("LOCK TABLE game_terrain_tool_receipts IN ACCESS EXCLUSIVE MODE")
                .execute(&mut *lock)
                .await?;
            let retry_intent = oteryn_protocol_oteryn::world_object::decode_use_intent_target(
                admitted.continuity.selected_capabilities.as_slice(),
                &payload,
            )
            .map_err(debug)?;
            let probe = restarted
                .use_craft(
                    deps.actor,
                    crate::gameplay_transport::connection::UseCommand {
                        game_session_id: admitted.game_session_id,
                        command_id: 1,
                        item_fence: Some(fence),
                    },
                    retry_intent,
                    None,
                    None,
                )
                .await;
            lock.rollback().await?;
            assert!(
                probe.is_none(),
                "a blocked terrain receipt must stay pending"
            );
        }
        let (_, result, _) = exchange(&restarted, admitted, 1, &payload, None)
            .await
            .map_err(|e| format!("replay: {e}"))?;
        assert_eq!(result, UseDisposition::Committed);
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_terrain_tool_receipts")
                .fetch_one(&harness.pool)
                .await?,
            1
        );
        if let Some((key, total, kind)) = award {
            super::achievement_granters::assert_progress(&harness, key, total, true, kind)
                .await?;
        }
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT object_revision FROM game_terrain_tool_transforms"
            )
            .fetch_one(&harness.pool)
            .await?,
            1
        );
        if voice == Some(true) {
            let counts = if near_slimer { i64::from(SLIMER.total) } else { 1 };
            let grant = super::achievement_granters::assert_progress(
                &harness, SLIMER.key, counts, near_slimer, TERRAIN_TOOL_SOURCE_KIND,
            ).await?;
            if let Some((_, event_id, _)) = grant {
                let expected = [fence.game_session_id.as_bytes().as_slice(), &1_u64.to_be_bytes()].concat();
                assert_eq!(event_id, expected);
            }
            assert_eq!(
                restored_map
                    .facts()
                    .pinned()
                    .base_entry(
                        target_pos,
                        ordinal,
                        reference(closed_hole).ok_or("fungus reference")?.get() - 1
                    )
                    .ok_or("fungus entry")?
                    .appearance_id,
                12065
            );
            sqlx::query(
                "DELETE FROM game_world_reset_active WHERE world_id=encode($1,'hex')::uuid",
            )
            .bind(deps.admitted.world_id.as_bytes().as_slice())
            .execute(&harness.pool)
            .await?;
            let second_pos = crate::map::overlay::TilePos {
                y: dy + 1,
                ..target_pos
            };
            let mut second_placement = restored_map.base().digest().to_vec();
            second_placement.extend_from_slice(
                &crate::map::view::placement_key(second_pos, 0)
                    .ok_or("second source")?
                    .to_be_bytes(),
            );
            let second_intent = UseIntent {
                use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
                    placement: second_placement,
                    expected_revision: 0,
                })),
                ..intent.clone()
            };
            let mut probe = admitted;
            probe.continuity.next_command_id = 3;
            restarted.admit_progression_session(&mut probe).await;
            // Removing the active epoch closes snapshot admission before USE can
            // dispatch. Assert that earlier authority boundary, rather than
            // expecting a command result from a connection that cannot enter.
            let refusal = exchange(
                &restarted,
                probe,
                3,
                &encode_item_use_intent(&second_intent).map_err(debug)?,
                reference(tool),
            )
            .await;
            let error = refusal.err().ok_or("missing epoch admitted a connection")?;
            assert_eq!(error.to_string(), "broken pipe");
            let xp_after: (i64, i64) = sqlx::query_as("SELECT count(*),COALESCE(sum(experience_awarded),0)::bigint FROM game_character_xp_receipts WHERE character_id=encode($1,'hex')::uuid")
                .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&harness.pool).await?;
            assert_eq!(xp_after, (1, 20), "closed admission cannot award XP");
            let gobbles_after: String = sqlx::query_scalar("SELECT counter::text FROM game_world_change_personal_counters WHERE character_id=encode($1,'hex')::uuid AND change_key='their_masters_voice'")
                .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&harness.pool).await?;
            assert_eq!(gobbles_after, "1", "closed admission cannot credit gobbles");
            assert_eq!(
                sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_terrain_tool_receipts")
                    .fetch_one(&harness.pool)
                    .await?,
                1
            );
            drop(restarted);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        let yield_item = match before {
            3653 => Some("oteryn:item.tibia.i3605"),
            5463 | 5464 => Some("oteryn:item.tibia.i5466"),
            _ => None,
        };
        if let Some(yield_item) = yield_item {
            let quantity: i64 = sqlx::query_scalar("SELECT sum(quantity)::bigint FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1")
                .bind(yield_item).fetch_one(&harness.pool).await?;
            assert_eq!(quantity, 1, "replay must not mint a second harvest yield");
            let tool_quantity: i64 = sqlx::query_scalar("SELECT sum(quantity)::bigint FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1")
                .bind(shovel).fetch_one(&harness.pool).await?;
            assert_eq!(tool_quantity, 1, "harvesting preserves the carried tool");
            let crafts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_craft_records")
                .fetch_one(&harness.pool)
                .await?;
            assert_eq!(crafts, 1);
        }
        // Still before the durable deadline: a server clock drain cannot revert early.
        restarted.refresh_terrain_tools().await;
        assert_eq!(restored_map.facts().pinned().object_revision(key), 1);
        assert_eq!(
            restored_map
                .facts()
                .pinned()
                .base_entry(
                    target_pos,
                    1,
                    reference(closed_hole).ok_or("closed reference")?.get() - 1
                )
                .ok_or("recovered entry")?
                .appearance_id,
            after
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT state_item_id FROM game_terrain_tool_transforms")
                .fetch_one(&harness.pool)
                .await?,
            i64::from(after)
        );
        // Advance each persisted deadline through the production clock path.
        // Harvest has two source-defined stages; check both, including the
        // retained deadline until the final stage and every recovered revision.
        for (step, expected) in decay.iter().enumerate() {
            sqlx::query("UPDATE game_terrain_tool_transforms SET decay_at_unix_ms=floor(extract(epoch FROM clock_timestamp())*1000)::bigint-1").execute(&harness.pool).await?;
            // A changed object that is nowhere on the map comes first in placement order.
            sqlx::query("INSERT INTO game_terrain_tool_transforms (world_id,channel_id,placement,reset_epoch,map_revision,content_generation,state_item_id,object_revision,decay_states,decay_delays) SELECT world_id,channel_id,substr(placement,1,32)||decode('0000000000000000','hex'),reset_epoch,map_revision,content_generation,state_item_id,1,'{}','{}' FROM game_terrain_tool_transforms").execute(&harness.pool).await?;
            restarted.refresh_terrain_tools().await;
            sqlx::query("DELETE FROM game_terrain_tool_transforms WHERE substr(placement,33)=decode('0000000000000000','hex')").execute(&harness.pool).await?;
            let revision = i64::try_from(step)? + 2;
            let state: (i64,i64,bool) = sqlx::query_as("SELECT state_item_id,object_revision,decay_at_unix_ms IS NULL FROM game_terrain_tool_transforms").fetch_one(&harness.pool).await?;
            assert_eq!(
                state,
                (i64::from(*expected), revision, step + 1 == decay.len())
            );
            assert_eq!(
                restored_map.facts().pinned().object_revision(key),
                u64::try_from(revision)?
            );
            assert_eq!(
                restored_map
                    .facts()
                    .pinned()
                    .base_entry(
                        target_pos,
                        1,
                        reference(closed_hole).ok_or("closed reference")?.get() - 1
                    )
                    .ok_or("reverted entry")?
                    .appearance_id,
                *expected
            );
        }
        let final_revision = i64::try_from(decay.len())? + 1;
        let final_state = decay.last().copied().unwrap_or(after);
        restarted.refresh_terrain_tools().await;
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT object_revision FROM game_terrain_tool_transforms"
            )
            .fetch_one(&harness.pool)
            .await?,
            final_revision
        );
        // A stale map revision cannot start another transform or create another receipt.
        next.continuity.next_command_id = 2;
        let (_, result, _) = exchange(&restarted, next, 2, &payload, reference(shovel))
            .await
            .map_err(|e| format!("stale target: {e}"))?;
        assert_eq!(result, UseDisposition::StaleState);
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_terrain_tool_receipts")
                .fetch_one(&harness.pool)
                .await?,
            1
        );
        // A changed payload cannot use the historical receipt's CommandRef.
        let mut changed = intent.clone();
        changed.use_with_map_item = Some(MapUseTarget::Object(WorldObjectTarget {
            expected_revision: u64::try_from(final_revision)?,
            ..target.clone()
        }));
        // Transport closes on altered duplicate CommandRef bytes before item dispatch. Probe
        // the durable boundary directly as well, so its own receipt binding is qualified.
        let permit = restarted.optional_spell_lane_permit().await.ok_or("permit")?;
        let scope = crate::durability::terrain_tool::TerrainScope {
            map_revision: crate::map::overlay::map_revision(restored_map.base()),
            content_generation: native.source_digest(),
            reset_epoch: 0,
        };
        let result = harness
            .root
            .apply_terrain_tool(
                &permit,
                &authority,
                restarted.holder,
                fence,
                crate::foundation::CommandRef::new(
                    admitted.game_session_id,
                    crate::foundation::CommandId::new(1).map_err(debug)?,
                ),
                encode_item_use_intent(&changed).map_err(debug)?,
                scope.clone(),
                None,
            )
            .await?
            .ok_or("changed replay outcome")?;
        assert_eq!(result, UseDisposition::Rejected);
        // Valid map and tool facts, but a stale lease: the durable owner must refuse.
        let mut stale_fence = fence;
        stale_fence.character_lease_generation += 1;
        let command = crate::foundation::CommandRef::new(
            admitted.game_session_id,
            crate::foundation::CommandId::new(3).map_err(debug)?,
        );
        let mutation = crate::durability::terrain_tool::TerrainMutation {
            quest_catalogue: None,
            tool: id(71),
            tool_key: shovel.into(),
            tool_revision: "definition-r1".into(),
            placement: target.placement.clone(),
            expected_revision: final_revision,
            before: u32::from(final_state),
            after: u32::from(after),
            decay: vec![(
                u32::from(before),
                if before == 867 { 600_000 } else { 300_000 },
            )],
        };
        let result = harness
            .root
            .apply_terrain_tool(
                &permit,
                &authority,
                restarted.holder,
                stale_fence,
                command,
                encode_item_use_intent(&changed).map_err(debug)?,
                scope.clone(),
                Some(mutation.clone()),
            )
            .await?
            .ok_or("stale fence outcome")?;
        assert_eq!(result, UseDisposition::Rejected);
        let absent_tool = crate::durability::terrain_tool::TerrainMutation {
            quest_catalogue: None,
            tool: id(99),
            ..mutation.clone()
        };
        let result = harness
            .root
            .apply_terrain_tool(
                &permit,
                &authority,
                restarted.holder,
                fence,
                command,
                encode_item_use_intent(&changed).map_err(debug)?,
                scope.clone(),
                Some(absent_tool),
            )
            .await?
            .ok_or("absent tool outcome")?;
        assert_eq!(result, UseDisposition::StaleState);
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_terrain_tool_receipts")
                .fetch_one(&harness.pool)
                .await?,
            1
        );
        // The same request with only current authority and real carried custody succeeds.
        let result = harness
            .root
            .apply_terrain_tool(
                &permit,
                &authority,
                restarted.holder,
                fence,
                command,
                encode_item_use_intent(&changed).map_err(debug)?,
                scope,
                Some(mutation),
            )
            .await?
            .ok_or("current fence outcome")?;
        drop(permit);
        assert_eq!(result, UseDisposition::Committed);
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_terrain_tool_receipts")
                .fetch_one(&harness.pool)
                .await?,
            2
        );
        drop(restarted);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}


async fn recover_dead_archer(
    owner: &mut super::ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    admitted: super::AdmittedSession,
    intent: &UseIntent,
    before: u16,
    after: u16,
    active: bool,
) -> TestResult {
    use crate::durability::terrain_tool::TerrainMutation;
    use crate::foundation::{AuthenticatedTransportRefV1, CommandId, CommandRef};
    use crate::gameplay_transport::connection::{
        AdmissionRefusal, ControlLossResult, ResumeAttempt, UseCommand,
    };
    use crate::gameplay_transport::session_ingress::{
        CommandAction, SessionCommandStream, UseReceipt,
    };
    use oteryn_gameplay_quests::quest::{QuestStateCatalogue, authored_bindings::Bindings};
    use std::sync::Arc;

    let Some(MapUseTarget::Object(target)) = &intent.use_with_map_item else {
        return Err("shovel target".into());
    };
    let placement_key = u64::from_be_bytes(target.placement[32..].try_into()?);
    let mut authored: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/authored-bindings/qmech-m01c-dead-archer.json"
    )))?;
    // Move the authored trigger onto the fixture's closed hole.
    let quest = &mut authored["quests"][0];
    for stage in quest["stages"].as_array_mut().ok_or("authored stages")? {
        stage["trigger"]["usage"]["placement_key"] = placement_key.into();
    }
    let track = quest["tracks"][0]["key"]
        .as_str()
        .ok_or("authored track")?
        .to_owned();
    let bindings = Bindings::parse(&serde_json::to_vec(&authored)?).map_err(debug)?;
    let base = QuestStateCatalogue::empty("content-1").ok_or("fixture catalogue")?;
    owner.quest_catalogue = Some(Arc::new(bindings.attach(&base).map_err(debug)?));
    owner.admit_quest_session(&admitted).await;

    let session = admitted.game_session_id;
    let fence = admitted.item_fence.ok_or("item fence")?;
    let ordinal = admitted.continuity.next_command_id;
    let reference = CommandRef::new(session, CommandId::new(ordinal).map_err(debug)?);
    if active {
        owner
            .states
            .quest_sessions
            .lock()
            .map_err(debug)?
            .get_mut(&session)
            .ok_or("quest session")?
            .replace_copy(None);
        let definition = owner
            .active_generation
            .and_then(|g| g.native_gameplay())
            .and_then(|native| native.item_index())
            .and_then(|index| {
                index.definition_ref("Item", "oteryn:item.tibia.i3457", "definition-r1")
            })
            .ok_or("shovel definition")?;
        let wire = encode_item_use_intent(intent).map_err(debug)?;
        let (_, result, _) = exchange(owner, admitted, ordinal, &wire, Some(definition)).await?;
        assert_eq!(result, UseDisposition::Committed);
        assert_eq!(
            owner
                .states
                .command_ingress
                .recovered_terrain_quest(session),
            Some(reference.command_id())
        );
        owner.refresh_due_quest_sessions().await;
        let receipts: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_quest_receipts WHERE cause_kind='command'",
        )
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(receipts, 1);
        assert!(
            owner
                .states
                .command_ingress
                .recovered_terrain_quest(session)
                .is_none()
        );
        eprintln!(
            "PG_EXECUTED active_terrain_use_retries_quest_observation_after_copy_is_unavailable"
        );
        return Ok(());
    }
    let ingress = &owner.states.command_ingress;
    ingress.admit(session);
    let mut stream =
        SessionCommandStream::open(Some(ingress), &admitted).ok_or("command stream")?;
    assert!(matches!(
        stream.begin(
            ordinal,
            admitted.continuity.connection_generation,
            admitted.continuity.server_sequence,
            false,
        ),
        Ok(CommandAction::Execute)
    ));
    let payload = encode_item_use_intent(intent).map_err(debug)?;
    ingress
        .remember_use_wire(reference, &payload)
        .ok_or("pending USE")?;
    owner.mark_use_receipt(
        UseCommand {
            game_session_id: session,
            command_id: ordinal,
            item_fence: Some(fence),
        },
        Some(UseReceipt::Terrain),
    );
    let permit = owner.optional_spell_lane_permit().await.ok_or("terrain lane")?;
    // Commit through the real terrain owner, then lose the connection before
    // dispatch receives the acknowledgement or invokes the quest callback.
    assert_eq!(
        harness
            .root
            .apply_terrain_tool(
                &permit,
                owner.character,
                owner.holder,
                fence,
                reference,
                payload,
                owner.terrain_scope().ok_or("terrain scope")?,
                Some(TerrainMutation {
                    quest_catalogue: None,
                    tool: id(71),
                    tool_key: "oteryn:item.tibia.i3457".into(),
                    tool_revision: "definition-r1".into(),
                    placement: target.placement.clone(),
                    expected_revision: 0,
                    before: before.into(),
                    after: after.into(),
                    decay: Vec::new(),
                }),
            )
            .await?,
        Some(UseDisposition::Committed)
    );
    drop(permit);
    drop(stream);

    let track_value = || async {
        sqlx::query_scalar::<_, i64>(
            "SELECT COALESCE((SELECT value FROM game_character_quest_tracks WHERE track_key=$1), 0)"
        ).bind(&track).fetch_one(&harness.pool).await
    };
    assert_eq!(
        track_value().await?,
        0,
        "quest effect has not been observed"
    );
    let mut resumed = admitted;
    for generation in [2_u8, 3] {
        assert_eq!(
            owner
                .lose_control(resumed, std::time::Duration::ZERO, None)
                .await,
            ControlLossResult::Recorded
        );
        if generation == 2 {
            // Reject unauthenticated reconnects before reconciling the original command.
            assert!(matches!(
                owner
                    .resume(ResumeAttempt {
                        game_session_id: session,
                        recovery_material: b"",
                        transport: AuthenticatedTransportRefV1::decode(&[90; 16]).map_err(debug)?,
                        last_applied_server_sequence: resumed.continuity.server_sequence,
                        supported_capabilities: admitted
                            .continuity
                            .selected_capabilities
                            .as_slice(),
                    })
                    .await,
                Err(AdmissionRefusal::Rejected)
            ));
            assert!(ingress.pending_reconciliation(reference));
            assert_eq!(
                track_value().await?,
                0,
                "a refused reconnect cannot write quest state"
            );
        }
        let token = super::house_transfer_fixtures::RecoverySource::token(generation)?;
        let resume = owner.resume(ResumeAttempt {
            game_session_id: session,
            recovery_material: token.as_bytes(),
            transport: AuthenticatedTransportRefV1::decode(&[generation; 16]).map_err(debug)?,
            last_applied_server_sequence: resumed.continuity.server_sequence,
            supported_capabilities: admitted.continuity.selected_capabilities.as_slice(),
        });
        resumed = if generation == 2 {
            // The reconnect is already durable at the quest admission fence read.
            // Keep the holder checked out through the entire post-resume retry window.
            let pause = crate::gameplay_transport::quest_admission::test_pause::install();
            let hold = async {
                pause.reached.notified().await;
                let held = crate::gameplay_transport::fixture_checkout(harness.root.checkout_ready());
                pause.resume.notify_one();
                held
            };
            let (resumed, held) = tokio::time::timeout(
                std::time::Duration::from_secs(30),
                super::fixture::join_two(resume, hold),
            )
            .await?;
            let resumed = resumed.map_err(debug)?;
            assert!(ingress.original_terminalized(reference));
            assert_eq!(track_value().await?, 0, "the quest effect is still pending");
            let returned = held?
                .return_to_pool_observed_until(
                    std::time::Instant::now() + std::time::Duration::from_secs(5),
                )
                .await;
            assert!(matches!(
                returned,
                sqlx::pool::PoolConnectionReturnDisposition::ReturnedToIdle
            ));
            owner.refresh_due_quest_sessions().await;
            resumed
        } else {
            resume.await.map_err(debug)?
        };
        assert_eq!(
            resumed.continuity.connection_generation,
            u64::from(generation)
        );
        assert_eq!(
            track_value().await?,
            1,
            "the recovered shovel must advance the quest after holder contention clears"
        );
        let mut stream =
            SessionCommandStream::open(Some(ingress), &resumed).ok_or("resumed stream")?;
        let Ok(CommandAction::Replay(frame, _)) = stream.begin(
            ordinal,
            resumed.continuity.connection_generation,
            resumed.continuity.server_sequence,
            false,
        ) else {
            return Err("expected retained USE result".into());
        };
        let replay = oteryn_protocol_oteryn::decode_wire_envelope(&frame)?;
        let result = oteryn_protocol_oteryn::decode_command_result(replay.payload())?;
        assert_eq!(result.command_id, ordinal);
        assert_eq!(
            result.status,
            oteryn_protocol_oteryn::CommandStatus::DuplicateReplay
        );
        assert_eq!(
            oteryn_protocol_oteryn::world_object::decode_use_result(result.payload)
                .map_err(debug)?,
            UseDisposition::Committed
        );
        resumed.continuity.server_sequence = replay.server_sequence();
        let receipts: (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_terrain_tool_receipts),
                    (SELECT count(*) FROM game_character_quest_receipts WHERE cause_kind='command')"
        ).fetch_one(&harness.pool).await?;
        assert_eq!(
            receipts,
            (1, 1),
            "resume and retry preserve one effect each"
        );
    }
    eprintln!("PG_EXECUTED dead_archer_terrain_receipt_recovery_advances_quest_once");
    Ok(())
}
