//! M09 marble gathering spends one map block across the donor yield bands.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::item_view::ItemKey;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};

#[derive(Clone, Copy)]
enum Case {
    YieldTiers,
    ClientReplay,
    FullLanding,
}

#[test]
fn marble_harvest_at_each_exact_tier_boundary_spends_one_block() -> TestResult {
    run_cases(
        Case::YieldTiers,
        "marble_harvest_at_each_exact_tier_boundary_spends_one_block",
    )
}

#[test]
fn marble_gathering_frames_replay_one_figurine_and_remove_the_block() -> TestResult {
    run_cases(
        Case::ClientReplay,
        "marble_gathering_frames_replay_one_figurine_and_remove_the_block",
    )
}

#[test]
fn marble_harvest_refuses_when_backpack_and_landing_are_full() -> TestResult {
    run_cases(
        Case::FullLanding,
        "marble_harvest_refuses_when_backpack_and_landing_are_full",
    )
}

fn run_cases(case: Case, name: &str) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            // Crystal 201189f8, data-global/scripts/actions/tools/skinning.lua:10-14,176-195.
            let boundaries = [
                (10_000, Some(10429)),
                (10_001, Some(10428)),
                (26_764, Some(10428)),
                (26_765, Some(10427)),
                (60_000, Some(10427)),
                (60_001, None),
            ];
            let cases = if matches!(case, Case::YieldTiers) {
                &boundaries[..]
            } else {
                &boundaries[..1]
            };
            for &(draw, output) in cases {
                scenario(draw, output, case)
                    .map_err(|error| format!("marble draw {draw}: {error}"))?;
            }
            Ok::<_, String>(())
        })?
        .join()
        .map_err(|_| format!("{name} panicked"))??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn scenario(draw: u32, output: Option<u16>, case: Case) -> TestResult {
    run(async move |admin| {
        let full_landing = matches!(case, Case::FullLanding);
        let harness =
            Harness::create_with_admission_seed(admin, "marble_harvest", true, false).await?;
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
        let material = "oteryn:item.tibia.i10426";
        let bag = "oteryn:item.tibia.i2854";
        let knife = "oteryn:item.tibia.i5908";
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let (bytes, pins) = crate::map::boot::tests::bundle_with_item_ids(
            (bag, reference(bag).ok_or("bag")?.get() - 1),
            (material, reference(material).ok_or("marble")?.get() - 1),
        );
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let boot_pins = crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: crate::map::overlay::TilePos {
                x: 6,
                y: 0,
                floor: -7,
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
            (6, 0, 7),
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
                    x: 6,
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(active);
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

        let mut carried = vec![(knife, 1)];
        if full_landing {
            // The setup moves each Ground root through one free backpack slot.
            carried.resize(19, ("oteryn:item.tibia.i3492", 1));
        }
        super::item_look_fixtures::seed_main_backpack(&harness, &carried).await?;
        let actor_cell =
            crate::durability::map_item_mint_audit::map_item_spatial_position(6, 0, -7);
        let ground_roots = async || -> TestResult<i64> {
            Ok(sqlx::query_scalar(
                "SELECT count(*) FROM game_item_ground_locations WHERE spatial_position=$1",
            )
            .bind(&actor_cell)
            .fetch_one(&harness.pool)
            .await?)
        };
        if full_landing {
            fill_landing_and_backpack(&owner, fence).await?;
            assert_eq!(ground_roots().await?, 64);
        }
        let session = deps.admitted.game_session_id;
        let target_pos = crate::map::overlay::TilePos {
            x: 7,
            y: 0,
            floor: -7,
        };
        let key = crate::map::view::placement_key(target_pos, 1).ok_or("marble placement")?;
        let mut placement = map.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        let mut intent = UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::MIN),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
                placement: placement.clone(),
                expected_revision: 0,
            })),
            use_with_position: None,
        };
        if matches!(case, Case::ClientReplay) {
            let mut admitted = deps.admitted;
            admitted.runtime_actor = Some(deps.actor);
            admitted.first_entry =
                crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
            admitted.item_fence = Some(fence);
            admitted.continuity.selected_capabilities =
                crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                    owner.offered_capabilities(),
                    &[4, 6, 11, 15, 18],
                )
                .ok_or("marble wire capabilities")?;
            // The main bag is first and the knife is its only entry.
            let counter = (0..1024)
                .find(|counter| {
                    let Some(tool) = std::num::NonZeroU64::new(counter + 2) else {
                        return false;
                    };
                    intent.target = UseTarget::Item(tool);
                    encode_item_use_intent(&intent)
                        .ok()
                        .and_then(|wire| {
                            crate::gameplay_transport::item_craft::gathering_roll(
                                native.source_digest(),
                                session,
                                admitted.continuity.next_command_id,
                                &wire,
                            )
                        })
                        .is_some_and(|roll| roll <= draw)
                })
                .ok_or("no masterwork marble draw")?;
            admitted.continuity.item_view.handle_counter = counter;
            let figurine = format!("oteryn:item.tibia.i{}", output.ok_or("marble yield item")?);
            observe_marble_frames(
                &owner,
                admitted,
                &intent,
                reference(knife).ok_or("knife reference")?,
                reference(&figurine).ok_or("figurine reference")?,
            )
            .await?;
        } else {
            let wire = encode_item_use_intent(&intent).map_err(debug)?;
            let first = if full_landing { 100_000 } else { 1 };
            let command_id = (first..=2_000_000)
                .find(|command| {
                    crate::gameplay_transport::item_craft::gathering_roll(
                        native.source_digest(),
                        session,
                        *command,
                        &wire,
                    ) == Some(draw)
                })
                .ok_or("no bounded exact marble draw")?;
            let reply = owner
                .use_craft(
                    deps.actor,
                    UseCommand {
                        game_session_id: session,
                        command_id,
                        item_fence: Some(fence),
                    },
                    intent,
                    Some(ItemKey::Instance(id(71))),
                    None,
                )
                .await
                .ok_or("no marble USE result")?;
            let expected = if full_landing {
                UseDisposition::NoRoom
            } else {
                UseDisposition::Committed
            };
            assert_eq!(reply.disposition, expected, "draw {draw}");
        }
        let committed = !full_landing;
        let state: Option<(i64, i64)> = sqlx::query_as(
            "SELECT state_item_id, object_revision FROM game_terrain_tool_transforms WHERE placement=$1",
        ).bind(&placement).fetch_optional(&harness.pool).await?;
        assert_eq!(state, committed.then_some((0, 1)));
        let transforms: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_terrain_tool_transforms")
                .fetch_one(&harness.pool)
                .await?;
        assert_eq!(transforms, i64::from(committed));
        let visible = owner.bundle_map().ok_or("gathering map")?;
        let tile =
            crate::map::view::compose_tile(&visible.overlay, &visible.facts.pinned(), target_pos)
                .map_err(debug)?
                .ok_or("gathering tile")?;
        assert_eq!(
            tile.entries
                .iter()
                .any(|entry| entry.facts.appearance_id == 10426),
            full_landing,
        );

        let figurines: Vec<(String, i64)> = sqlx::query_as(
            "SELECT definition_production_key, sum(quantity)::bigint FROM game_item_instances
             WHERE lifecycle=1 AND definition_production_key IN (
                 'oteryn:item.tibia.i10427','oteryn:item.tibia.i10428','oteryn:item.tibia.i10429'
             ) GROUP BY definition_production_key",
        )
        .fetch_all(&harness.pool)
        .await?;
        let expected = output
            .filter(|_| committed)
            .into_iter()
            .map(|item| (format!("oteryn:item.tibia.i{item}"), 1))
            .collect::<Vec<_>>();
        assert_eq!(figurines, expected, "draw {draw}");
        let (tool, receipts): (i64, i64) = sqlx::query_as(
            "SELECT (SELECT quantity FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1),
                    (SELECT count(*) FROM game_item_craft_records)",
        ).bind(knife).fetch_one(&harness.pool).await?;
        assert_eq!((tool, receipts), (1, i64::from(committed)));
        if full_landing {
            assert_eq!(ground_roots().await?, 64);
            let carried: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_item_container_entries")
                    .fetch_one(&harness.pool)
                    .await?;
            assert_eq!(carried, 20);
        }
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

async fn fill_landing_and_backpack(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
) -> TestResult {
    use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};

    let mut item = Offering {
        position: Position {
            x: 6,
            y: 0,
            floor: -7,
        },
        item: "oteryn:item.tibia.i3264".into(),
        count: 1,
    };
    for ordinal in 2_000..2_064 {
        super::quest_world_callbacks_fixtures::offering(owner, fence, &item, ordinal).await?;
    }
    // Mint the final carried item on the neighboring tile, where there is room.
    item.position.x = 7;
    super::quest_world_callbacks_fixtures::input_item(owner, fence, &item, 2_064, true).await
}

async fn observe_marble_frames(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    intent: &UseIntent,
    knife: std::num::NonZeroU32,
    figurine: std::num::NonZeroU32,
) -> TestResult {
    use oteryn_client_ui::inventory::InventoryPanel;
    use oteryn_protocol_oteryn::world_object::decode_use_result;

    let payload = encode_item_use_intent(intent).map_err(debug)?;
    super::f_m09_client_replay::record_and_replay(owner, admitted, async |mut client| {
        let mut panel = InventoryPanel::default();
        panel.apply(client.inventory().cloned());
        let original = panel.rows();
        let tool = original
            .iter()
            .find(|entry| entry.item_definition_ref == knife)
            .ok_or("marble tool in inventory")?
            .handle;
        assert_eq!(intent.target, UseTarget::Item(tool));
        assert!(
            !original
                .iter()
                .any(|entry| entry.item_definition_ref == figurine)
        );
        let visible_block = |client: &oteryn_session::Session<
            super::f_m09_client_replay::RecordingPeer,
        >|
         -> TestResult<bool> {
            let map = client.world_map_snapshot().ok_or("marble map snapshot")?;
            let tile = map
                .tiles
                .iter()
                .find(|tile| (tile.position.x, tile.position.y, tile.position.floor) == (7, 0, 7))
                .ok_or("marble tile in snapshot")?;
            Ok(tile.items.iter().any(|item| item.appearance_id == 10426))
        };
        assert!(visible_block(&client)?);
        let reply = client.world_context_use(&payload).await?;
        assert_eq!(
            decode_use_result(&reply.payload).map_err(debug)?,
            UseDisposition::Committed
        );
        loop {
            panel.apply(client.inventory().cloned());
            if !visible_block(&client)?
                && panel
                    .rows()
                    .iter()
                    .any(|entry| entry.item_definition_ref == figurine)
            {
                break;
            }
            client
                .service_liveness(std::time::Duration::from_millis(100))
                .await?;
        }
        let after = panel.rows();
        assert_eq!(after.len(), original.len() + 1);
        let figurines: Vec<_> = after
            .iter()
            .filter(|entry| entry.item_definition_ref == figurine)
            .map(|entry| entry.count.get())
            .collect();
        assert_eq!(figurines, [1]);
        let refused = client.world_context_use(&payload).await?;
        assert_eq!(
            decode_use_result(&refused.payload).map_err(debug)?,
            UseDisposition::StaleState
        );
        panel.apply(client.inventory().cloned());
        assert_eq!(panel.rows(), after);
        assert!(!visible_block(&client)?);
        Ok(())
    })
    .await
}
