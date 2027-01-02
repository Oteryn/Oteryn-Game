use super::fixture::{Harness, debug, id, run};
use super::item_craft_fixtures::exchange;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};

use crate::durability::item_craft::gathering_roll;
use oteryn_gameplay_dispatch_items::gameplay_transport::item_craft::fishing_rolls;
use oteryn_gameplay_items::fishing::{self, FISHING_ROD, WORM};
use oteryn_gameplay_world_change::fishing::RIVER;
use std::num::NonZeroU64;

#[test]
fn river_runs_deep_full_journey() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    let start = std::time::Instant::now();
    let name = RIVER.quest;
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(name, 256 << 20, || {
            scenario(false)?;
            scenario(true)
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn scenario(with_bait: bool) -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "river_journey", true, false).await?;
        super::reset();
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                deps.admitted.world_id,
                None,
            );
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("index")?;

        let target_id = RIVER.water;
        let rod = FISHING_ROD;
        let water_key = format!("oteryn:item.tibia.i{target_id}");
        let water = water_key.as_str();
        let bag = "oteryn:item.tibia.i2854";
        // A World reset epoch refuses a later content cutover (0148): activate first, as the
        // World is activated before its first server save.
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;

        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let layers: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../../content/encounters/world-changes/layers.json"
        ))?;
        let layer = layers["layers"]
            .as_array()
            .ok_or("layers")?
            .iter()
            .find(|l| l["key"].as_str().is_some_and(|k| RIVER.admits_layer(k)))
            .ok_or("flowing layer")?;
        let flowing_key = layer["key"].as_str().ok_or("flowing key")?;
        let tile = layer["tiles"]
            .as_array()
            .ok_or("tiles")?
            .iter()
            .find(|t| t["entries"][0][0] == RIVER.water)
            .ok_or("river ground")?;
        let [x, y, z]: [u16; 3] = serde_json::from_value(tile["position"].clone())?;
        let start = crate::map::overlay::TilePos {
            x: x - 1,
            y,
            floor: -i8::try_from(z)?,
        };
        let alternate = format!("oteryn:item.tibia.i{}", RIVER.spent);
        let (mut bytes, mut pins) = crate::map::boot::tests::bundle_with_item_states(
            (bag, reference(bag).ok_or("bag")?.get() - 1),
            (water, reference(water).ok_or("water")?.get() - 1),
            &[],
        );
        // Re-anchor the verified fixture at the exact gathering source.
        let mut data = oteryn_world_bundle::bundle::read(&bytes)?;
        let dx = start.x - 6;
        let dy = start.y;
        data.manifest.world.min_x += dx;
        data.manifest.world.max_x += dx;
        data.manifest.world.min_y += dy;
        data.manifest.world.max_y += dy;
        data.manifest.world.floors = vec![start.floor];
        for sector in &mut data.sectors {
            sector.floor = start.floor;
            sector.sx = (sector.sx * 32 + dx) / 32;
            sector.sy = (sector.sy * 32 + dy) / 32;
            for tile in &mut sector.tiles {
                tile.x += dx;
                tile.y += dy;
            }
        }
        // The river is ground of the reset day's flowing layer; the authored bed is dry.
        use oteryn_world_bundle::bundle::{Family, PaletteEntry, Sector, Terrain, TerrainKind};
        let terrain = |item: &str| -> TestResult<PaletteEntry> {
            Ok(PaletteEntry {
                key: item.replace(":item.", ":terrain."),
                family: Family::Terrain,
                id: reference(item).ok_or("desert water state")?.get() - 1,
                terrain: Some(Terrain {
                    kind: TerrainKind::Ground,
                    walkable: Some(true),
                    ground_speed: Some(200),
                    blocks_projectile: None,
                }),
            })
        };
        // As compiled, the layer owns the palette entries of its water and successor.
        let palette = vec![terrain(water)?, terrain(&alternate)?];
        let removed = data.manifest.palette.pop();
        assert_eq!(removed.map(|entry| entry.key).as_deref(), Some(water));
        let (at, tile) = data
            .sectors
            .iter_mut()
            .find_map(|sector| {
                let at = (sector.floor, sector.sx, sector.sy);
                sector
                    .tiles
                    .iter_mut()
                    .find(|tile| (tile.x, tile.y) == (start.x + 1, start.y))
                    .map(|tile| (at, tile))
            })
            .ok_or("projected river tile")?;
        let mut flowing = tile.clone();
        flowing.items.truncate(1);
        flowing.items[0].palette = 0;
        tile.items.truncate(1);
        data.layers.push(oteryn_world_bundle::layers::Layer {
            key: flowing_key.into(),
            palette,
            sectors: vec![Sector {
                floor: at.0,
                sx: at.1,
                sy: at.2,
                tiles: vec![flowing],
            }],
        });
        bytes = oteryn_world_bundle_compiler::bundle::write_with_layers(
            &data.manifest,
            &data.sectors,
            &data.spawns,
            &data.npcs,
            &data.layers,
        )?;
        pins.digest = oteryn_world_bundle::bundle::read(&bytes)?.digest;
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let boot_pins = crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start,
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
        let map_revision = boot_pins.map_revision.clone();
        let checked = crate::map::boot::check(bytes, boot_pins).map_err(debug)?;

        let epoch =
            river_reset(&harness, deps.admitted.world_id, flowing_key, &map_revision).await?;
        // The production boot composes the layers of the committed day.
        let day = harness
            .root
            .world_changes(deps.admitted.world_id, epoch)
            .await?
            .ok_or("river day")?;
        assert!(
            day.layers().contains(&flowing_key),
            "river day layers {:?}",
            day.layers()
        );
        let checked = checked
            .compose_epoch_admitted_layers(epoch, &day.layers(), &day.exit_layers())
            .map_err(debug)?;
        let map = checked
            .boot(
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
            (
                i32::from(start.x),
                i32::from(start.y),
                -i16::from(start.floor),
            ),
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
                    x: i32::from(start.x),
                    y: i32::from(start.y),
                    floor: -i16::from(start.floor),
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(active);
        owner.reset_epoch = epoch;
        // A river sandfish also credits its journal quest.
        owner.quest_catalogue = Some(std::sync::Arc::new(
            oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                .map_err(debug)?
                .catalogue()
                .clone(),
        ));
        owner.movement_cells = (&cells).into();
        deps.initialize(&owner).await;
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
        // Fandom 887153, MWC Messages: the board and the Towncryer announce the same reset.
        let (change, _) = flowing_key.split_once('/').ok_or("river layer key")?;
        let board: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../../content/encounters/world-changes/world-board.json"
        ))?;
        let cryer: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../../content/npcs/towncryer.json"
        ))?;
        let notices = harness
            .root
            .world_board_announcements(&authority, &harness.node, fence, epoch)
            .await
            .map_err(debug)?;
        let calls = harness
            .root
            .towncryer_announcements(
                &authority,
                &harness.node,
                fence.runtime_scope,
                fence.scope_ownership_generation,
                epoch,
            )
            .await
            .map_err(debug)?;
        let notice = board["changes"][change].as_str().ok_or("river notice")?;
        let call = cryer["changes"][change].as_str().ok_or("river call")?;
        assert!(notices.iter().any(|line| line.as_ref() == notice));
        assert!(calls.contains(&call));

        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;

        let mut entries = vec![(rod, 1)];
        if with_bait {
            entries.push((WORM, 2));
        }
        super::item_look_fixtures::seed_main_backpack(&harness, &entries).await?;
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18])
                .ok_or("craft offer selectable")?;
        let (consumer, clock, activation, _) =
            crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(40));
        let premium =
            crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
                consumer,
                Some(clock),
                Some(activation.clone()),
                Some(harness.root.clone()),
            );
        harness
            .root
            .latch_premium_activation(
                &activation.activation_id,
                activation.switch_over_us,
                activation.switch_over_us + 60_000_000,
            )
            .await
            .map_err(debug)?;
        owner
            .runtime
            .lock()
            .await
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                crate::foundation::CharacterLease::new(
                    crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                        .map_err(debug)?,
                    fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        owner.premium_coordinator = Some(&premium);
        owner.admit_premium(id(40), admitted.game_session_id);

        let key = crate::map::view::placement_key(
            crate::map::overlay::TilePos {
                x,
                y,
                floor: start.floor,
            },
            0,
        )
        .ok_or("ground placement")?;
        assert!(RIVER.admits_placement(key));
        let mut placement = map.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        let mut intent = UseIntent {
            target: UseTarget::Item(NonZeroU64::MIN),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
                placement,
                expected_revision: 0,
            })),
            use_with_position: None,
        };
        let session = admitted.game_session_id;
        let command = admitted.continuity.next_command_id;
        let state = || {
            harness
                .root
                .read_character_quest_state(&authority, fence.character_id)
        };
        assert!(
            !state()
                .await
                .map_err(debug)?
                .tracks()
                .contains_key(RIVER.track)
        );
        assert_rewards(&harness, 0, if with_bait { 2 } else { 0 }).await?;
        if with_bait {
            // As in standard_fishing, choose a prior handle history for a winning cast.
            // The snapshot issues the rod third. Dispatch independently resolves it and rolls both draws.
            let digest = native.source_digest();
            admitted.continuity.item_view.handle_counter =
                (admitted.continuity.item_view.handle_counter..)
                    .take(100_000)
                    .find(|counter| {
                        intent.target = UseTarget::Item(
                            NonZeroU64::new(counter + 3).unwrap_or(NonZeroU64::MAX),
                        );
                        let Ok(bytes) = encode_item_use_intent(&intent) else {
                            return false;
                        };
                        gathering_roll(digest, session, command, &bytes)
                            .and_then(|roll| RIVER.yield_item(roll))
                            == Some(RIVER.fish)
                            && fishing_rolls(digest, session, command, &bytes)
                                .is_some_and(|roll| fishing::catches(10, roll.catch))
                    })
                    .ok_or("winning cast")?;
        }
        let payload = encode_item_use_intent(&intent).map_err(debug)?;
        let (next, result, actual) =
            exchange(&owner, admitted, command, &payload, reference(rod)).await?;
        if with_bait {
            assert_eq!(actual, payload);
            assert_eq!(result, UseDisposition::Committed);
            assert_rewards(&harness, 1, 1).await?;
            assert_eq!(
                state().await.map_err(debug)?.tracks().get(RIVER.track),
                Some(&1)
            );
            // A transport retry returns the original receipt. A new USE of the old water must fail.
            let (next, replay, _) = exchange(&owner, next, command, &actual, None).await?;
            assert_eq!(replay, UseDisposition::Committed);
            let fresh = next.continuity.next_command_id;
            assert!(fresh > command);
            let (_, refusal, _) = exchange(&owner, next, fresh, &payload, reference(rod)).await?;
            assert_eq!(refusal, UseDisposition::StaleState);
            assert_rewards(&harness, 1, 1).await?;
            assert_eq!(
                state().await.map_err(debug)?.tracks().get(RIVER.track),
                Some(&1)
            );
        } else {
            assert_eq!(result, UseDisposition::NothingToUse);
            assert_rewards(&harness, 0, 0).await?;
            assert!(
                !state()
                    .await
                    .map_err(debug)?
                    .tracks()
                    .contains_key(RIVER.track)
            );
        }
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

async fn assert_rewards(h: &Harness, expected: i64, worms: i64) -> TestResult {
    let fish = format!("oteryn:item.tibia.i{}", RIVER.fish);
    for (key, count) in [(fish.as_str(), expected), (WORM, worms), (FISHING_ROD, 1)] {
        let quantity: i64 = sqlx::query_scalar(
            "SELECT COALESCE(sum(quantity),0)::bigint FROM game_item_instances
             WHERE definition_production_key=$1",
        )
        .bind(key)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(quantity, count, "{key}");
    }
    let grants: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievement_grant_requests
         WHERE achievement_key=$1 AND source_kind='world_change_fishing'",
    )
    .bind(RIVER.achievement)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(grants, expected);
    let earned: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements
         WHERE account_id=encode($1,'hex')::uuid AND achievement_key=$2",
    )
    .bind(id(40).as_slice())
    .bind(RIVER.achievement)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(earned, expected);
    let completions: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE completes AND quest_key=$1",
    )
    .bind(RIVER.quest)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(completions, expected);
    let terrain: Vec<i64> =
        sqlx::query_scalar("SELECT state_item_id FROM game_terrain_tool_transforms")
            .fetch_all(&h.pool)
            .await?;
    assert_eq!(
        terrain,
        vec![i64::from(RIVER.spent); usize::try_from(expected)?]
    );
    Ok(())
}

async fn river_reset(
    h: &Harness,
    world: crate::foundation::WorldId,
    flowing: &str,
    map_revision: &str,
) -> TestResult<u64> {
    use oteryn_gameplay_world_change::recipes::Selected;
    let (change, _) = flowing.split_once('/').ok_or("river layer key")?;
    let epoch = (1..=1_000)
        .find(|epoch| {
            Selected::roll(world.as_bytes(), *epoch).is_ok_and(|selected| {
                selected
                    .active()
                    .any(|(definition, _)| definition.key == change)
            })
        })
        .ok_or("flowing Zao river epoch")?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,$2::text::numeric,$3,$4,$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,'1970-01-01T09:00:00Z','1970-01')")
        .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).bind([7_u8;32].as_slice()).bind(map_revision).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,$2::text::numeric) ON CONFLICT(world_id) DO UPDATE SET reset_epoch=excluded.reset_epoch")
        .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).execute(&mut *tx).await?;
    crate::durability::world_event::changes::finalize_reset_for_test(&mut tx, world, epoch).await?;
    tx.commit().await?;
    Ok(epoch)
}
