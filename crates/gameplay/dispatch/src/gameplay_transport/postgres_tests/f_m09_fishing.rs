//! M09 fishing refusals and catch boundary through composed USE and PostgreSQL.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{
    ChannelContentPin, ChannelRuntimeV1, CommandId, CommandRef, MovementLocalPosition,
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
    IDLE_LIVENESS, UseCommand, serve_admitted,
};
use crate::gameplay_transport::item_view::ItemKey;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};
use std::time::Duration;

#[derive(Clone, Copy)]
enum Case {
    MissingWorm,
    DryRiver,
    MechanicalSewer,
    OrdinarySewer,
    StaleWater,
    CatchBoundary,
    SkillCurve { level: u16, cutoff: i64 },
    LostAck,
    IceYield { roll: u32, item: u16 },
    ClientFrames,
}

#[test]
fn fishing_without_worm_refuses_a_winning_cast_without_spending_nails() -> TestResult {
    run_cases(
        [Case::MissingWorm],
        "fishing_without_worm_refuses_a_winning_cast_without_spending_nails",
    )
}

#[test]
fn fishing_on_an_inactive_river_cell_keeps_bait_and_mints_nothing() -> TestResult {
    // River Runs Deep Mini World Change, TibiaWiki revision 887153. The dry map
    // variant has sand (231) at the same placement as the rainy-season pool.
    run_cases(
        [Case::DryRiver],
        "fishing_on_an_inactive_river_cell_keeps_bait_and_mints_nothing",
    )
}

#[test]
fn mechanical_sewer_fishing_consumes_nail_and_keeps_worm() -> TestResult {
    // Crystal 201189f8, data-global/scripts/actions/other/mechanical_fishing.lua:212-249.
    run_cases(
        [Case::MechanicalSewer],
        "mechanical_sewer_fishing_consumes_nail_and_keeps_worm",
    )
}

#[test]
fn ordinary_rod_in_sewer_water_still_requires_and_spends_a_worm() -> TestResult {
    // Crystal 201189f8, data-global/scripts/actions/other/fishing.lua:276-283.
    run_cases(
        [Case::OrdinarySewer],
        "ordinary_rod_in_sewer_water_still_requires_and_spends_a_worm",
    )
}

#[test]
fn fishing_with_stale_water_revision_leaves_bait_and_yield_untouched() -> TestResult {
    run_cases(
        [Case::StaleWater],
        "fishing_with_stale_water_revision_leaves_bait_and_yield_untouched",
    )
}

#[test]
fn fishing_at_skill_ten_catches_at_ten_percent_and_spends_worm_before_nail() -> TestResult {
    run_cases(
        [Case::CatchBoundary],
        "fishing_at_skill_ten_catches_at_ten_percent_and_spends_worm_before_nail",
    )
}

#[test]
fn fishing_reads_owned_skill_and_rounds_the_curve_at_the_upper_cap() -> TestResult {
    // Crystal 201189f8, data-global/scripts/actions/other/fishing.lua:276-283.
    run_cases(
        [(20, 15_000), (77, 49_000), (78, 50_000)]
            .map(|(level, cutoff)| Case::SkillCurve { level, cutoff }),
        "fishing_reads_owned_skill_and_rounds_the_curve_at_the_upper_cap",
    )
}

#[test]
fn fishing_replays_committed_catch_after_lost_ack_without_second_debit() -> TestResult {
    run_cases(
        [Case::LostAck],
        "fishing_replays_committed_catch_after_lost_ack_without_second_debit",
    )
}

#[test]
fn ice_fishing_reaches_each_donor_yield_tier_and_refuses_a_spent_hole() -> TestResult {
    // Crystal 201189f8, data-global/scripts/actions/other/fishing.lua:285-303.
    run_cases(
        [
            (1_000, 7158),
            (1_001, 3580),
            (4_000, 3580),
            (4_001, 7159),
            (10_000, 7159),
            (10_001, 3578),
        ]
        .map(|(roll, item)| Case::IceYield { roll, item }),
        "ice_fishing_reaches_each_donor_yield_tier_and_refuses_a_spent_hole",
    )
}

#[test]
fn fishing_wire_updates_client_inventory_and_map_without_a_phantom_second_catch() -> TestResult {
    run_cases(
        [Case::ClientFrames],
        "fishing_wire_updates_client_inventory_and_map_without_a_phantom_second_catch",
    )
}

fn run_cases<const N: usize>(cases: [Case; N], name: &str) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            for case in cases {
                scenario(case).map_err(|error| error.to_string())?;
            }
            Ok::<_, String>(())
        })?
        .join()
        .map_err(|_| format!("{name} panicked"))??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn scenario(case: Case) -> TestResult {
    run(async move |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "standard_fishing", true, false).await?;
        super::reset();
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let recovery = if matches!(case, Case::LostAck) {
            Some(super::house_transfer_fixtures::RecoverySource::start(&harness).await?)
        } else {
            None
        };
        let mut deps = Dependencies::new()?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                deps.admitted.world_id,
                None,
            );
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("index")?;
        let mechanical = matches!(case, Case::MechanicalSewer);
        let sewer = mechanical || matches!(case, Case::OrdinarySewer);
        let water = match case {
            Case::IceYield { .. } | Case::ClientFrames => "oteryn:item.tibia.i7236",
            Case::DryRiver => "oteryn:item.tibia.i231",
            _ => "oteryn:item.tibia.i4597",
        };
        let bag = "oteryn:item.tibia.i2854";
        let rod = if mechanical {
            "oteryn:item.tibia.i9306"
        } else {
            "oteryn:item.tibia.i3483"
        };
        let start = crate::map::overlay::TilePos {
            x: if sewer { 32742 } else { 6 },
            y: if sewer { 31168 } else { 0 },
            floor: if sewer { -8 } else { -7 },
        };
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let (mut bytes, mut pins) = crate::map::boot::tests::bundle_with_item_ids(
            (bag, reference(bag).ok_or("bag")?.get() - 1),
            (water, reference(water).ok_or("water")?.get() - 1),
        );
        if sewer {
            // Place the fixture inside Crystal's Yalahar sewer rectangle. The original
            // room at (7, 0, -7) cannot reach the location-qualified mechanical branch.
            let mut data = oteryn_world_bundle::bundle::read(&bytes)?;
            data.manifest.world.min_x += 32736;
            data.manifest.world.max_x += 32736;
            data.manifest.world.min_y += 31168;
            data.manifest.world.max_y += 31168;
            data.manifest.world.floors = vec![-8];
            for sector in &mut data.sectors {
                sector.floor = -8;
                sector.sx += 32736 / 32;
                sector.sy += 31168 / 32;
                for tile in &mut sector.tiles {
                    tile.x += 32736;
                    tile.y += 31168;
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
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        deps.initialize(&owner).await;
        if let Case::SkillCurve { level, .. } = case {
            use crate::durability::character_build::DurableBuildState;
            use oteryn_gameplay_progression::hit_training::SkillFamily;

            let mut skills = [(10, 0); 7];
            skills[SkillFamily::Fishing.index()] = (level, 0);
            let magic =
                u16::try_from(crate::gameplay_transport::actor_spell::tests::FACTS.magic_level)?;
            let build = DurableBuildState::new("monk", (magic, 0), skills)?;
            let runtime = deps.runtime.lock().await;
            assert!(owner.states.spell_states.lock().await.load_owned_build(
                &runtime,
                deps.actor,
                deps.admitted.game_session_id,
                &build,
            ));
        }

        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        if recovery.is_some() {
            deps.runtime
                .lock()
                .await
                .bind_attacker_lease(
                    deps.actor,
                    deps.admitted.game_session_id,
                    current.current_character_lease(),
                )
                .map_err(debug)?;
        }
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
        let mut placement = map.base().digest().to_vec();
        let target_pos = crate::map::overlay::TilePos {
            x: start.x + 1,
            ..start
        };
        placement.extend_from_slice(
            &crate::map::view::placement_key(target_pos, 1)
                .ok_or("target placement")?
                .to_be_bytes(),
        );
        let target = WorldObjectTarget {
            placement,
            expected_revision: u64::from(matches!(case, Case::StaleWater)),
        };
        let mut intent = UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::MIN),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Object(target)),
            use_with_position: None,
        };

        let worm = "oteryn:item.tibia.i3492";
        let nail = "oteryn:item.tibia.i953";
        let yield_item = match case {
            Case::IceYield { item, .. } => item,
            Case::MechanicalSewer => 9307,
            _ => 3578,
        };
        let fish = format!("oteryn:item.tibia.i{yield_item}");
        let mut loadout = vec![(rod, 1), (nail, 3)];
        let has_worm = !matches!(case, Case::MissingWorm);
        if has_worm {
            loadout.push((worm, 2));
        }
        super::item_look_fixtures::seed_main_backpack(&harness, &loadout).await?;
        super::achievement_granters::seed_gathering(&harness).await?;

        let session = deps.admitted.game_session_id;
        let draw_root = GameplayDecisionRoot::from_bytes(native.source_digest());
        let mut admitted = deps.admitted;
        if matches!(case, Case::ClientFrames) {
            admitted.runtime_actor = Some(deps.actor);
            admitted.first_entry = FirstEntryOutcome::Positioned;
            admitted.item_fence = Some(fence);
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18])
                    .ok_or("craft offer selectable")?;
            let refs = [
                rod,
                worm,
                nail,
                "oteryn:item.tibia.i7158",
                "oteryn:item.tibia.i3580",
                "oteryn:item.tibia.i7159",
                "oteryn:item.tibia.i3578",
            ]
            .map(|key| reference(key).ok_or("fishing client item reference"));
            let [rod_ref, worm_ref, nail_ref, trout, pike, perch, fish] = refs;
            observe_fishing_frames(
                &owner,
                admitted,
                intent,
                [rod_ref?, worm_ref?, nail_ref?, trout?, pike?, perch?, fish?],
                native.source_digest(),
            )
            .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        let payload = if matches!(case, Case::LostAck) {
            admitted.runtime_actor = Some(deps.actor);
            admitted.first_entry = FirstEntryOutcome::Positioned;
            admitted.item_fence = Some(fence);
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18])
                    .ok_or("craft offer selectable")?;
            // The backpack is issued first, then its three entries in newest-first order.
            let rod_offset = 4;
            let (counter, bytes) = (0..128)
                .find_map(|counter| {
                    intent.target =
                        UseTarget::Item(std::num::NonZeroU64::new(counter + rod_offset)?);
                    let bytes = encode_item_use_intent(&intent).ok()?;
                    (catch_draw(
                        &draw_root,
                        session,
                        admitted.continuity.next_command_id,
                        &bytes,
                    )? <= 10_000)
                        .then_some((counter, bytes))
                })
                .ok_or("no winning cast for the initial command")?;
            admitted.continuity.item_view.handle_counter = counter;
            bytes
        } else {
            encode_item_use_intent(&intent).map_err(debug)?
        };
        // Crystal 201189f8, data-global/scripts/actions/other/fishing.lua:276-283.
        // Select commands with precise draws on either side of the skill-10 cutoff.
        let expected = match case {
            Case::MissingWorm | Case::DryRiver => vec![(10_000, UseDisposition::NothingToUse)],
            Case::StaleWater => vec![(10_000, UseDisposition::StaleState)],
            Case::LostAck | Case::IceYield { .. } | Case::MechanicalSewer | Case::OrdinarySewer => {
                vec![(10_000, UseDisposition::Committed)]
            }
            Case::ClientFrames => return Err("client fishing was not exercised".into()),
            Case::SkillCurve { cutoff, .. } => vec![
                (cutoff + 1, UseDisposition::NothingToUse),
                (cutoff, UseDisposition::Committed),
            ],
            Case::CatchBoundary => vec![
                (10_001, UseDisposition::NothingToUse),
                (10_000, UseDisposition::Committed),
            ],
        };
        let mut command_id = 0;
        for (wanted_roll, disposition) in expected {
            command_id = if matches!(case, Case::LostAck) {
                1
            } else if let Case::IceYield { roll, .. } = case {
                (1..=20_000_000)
                    .find(|id| {
                        catch_draw(&draw_root, session, *id, &payload)
                            .is_some_and(|draw| draw <= 10_000)
                            && crate::gameplay_transport::item_craft::gathering_roll(
                                native.source_digest(),
                                session,
                                *id,
                                &payload,
                            ) == Some(roll)
                    })
                    .ok_or("no winning cast at the requested rare yield cutoff")?
            } else {
                (command_id + 1..=2_000_000)
                    .find(|id| catch_draw(&draw_root, session, *id, &payload) == Some(wanted_roll))
                    .ok_or("no command at the requested fishing cutoff")?
            };
            let lost = if matches!(case, Case::LostAck) {
                Some(disconnect_during_committed_cast(&owner, admitted, &payload).await?)
            } else {
                let result = owner
                    .use_cooking_conversion(
                        deps.actor,
                        UseCommand {
                            game_session_id: session,
                            item_fence: Some(fence),
                            command_id,
                        },
                        intent.clone(),
                        Some(ItemKey::Instance(id(71))),
                        None,
                    )
                    .await
                    .ok_or("fishing dispatch returned no result")?;
                assert_eq!(result.disposition, disposition, "draw {wanted_roll}");
                None
            };
            let committed = i64::from(disposition == UseDisposition::Committed);
            let assert_quantities = async || -> TestResult {
                for (key, expected_quantity) in [
                    (rod, 1),
                    (nail, 3 - i64::from(mechanical) * committed),
                    (
                        worm,
                        i64::from(has_worm) * 2 - i64::from(!mechanical) * committed,
                    ),
                    (fish.as_str(), committed),
                ] {
                    let quantity: i64 = sqlx::query_scalar(
                        "SELECT coalesce(sum(quantity), 0)::bigint FROM game_item_instances \
                     WHERE definition_production_key=$1 AND lifecycle=1",
                    )
                    .bind(key)
                    .fetch_one(&harness.pool)
                    .await?;
                    assert_eq!(quantity, expected_quantity, "{key}, draw {wanted_roll}");
                }
                let receipts: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM game_item_craft_records")
                        .fetch_one(&harness.pool)
                        .await?;
                assert_eq!(receipts, committed);
                Ok(())
            };
            assert_quantities().await?;
            let earned = (committed == 1 && !mechanical).then_some(if yield_item == 3578 {
                "oteryn:achievement/here_fishy_fishy"
            } else {
                "oteryn:achievement/exquisite_taste"
            });
            if mechanical || matches!(case, Case::IceYield { .. }) {
                let spent_appearance = if sewer { 4609 } else { 7237 };
                let full_appearance = if sewer { 4597 } else { 7236 };
                let spent: i64 =
                    sqlx::query_scalar("SELECT state_item_id FROM game_terrain_tool_transforms")
                        .fetch_one(&harness.pool)
                        .await?;
                assert_eq!(spent, i64::from(spent_appearance));
                let map = owner.bundle_map().ok_or("fishing map")?;
                let tile =
                    crate::map::view::compose_tile(&map.overlay, &map.facts.pinned(), target_pos)
                        .map_err(debug)?
                        .ok_or("fishing tile")?;
                assert!(
                    tile.entries
                        .iter()
                        .any(|entry| entry.facts.appearance_id == spent_appearance)
                );
                assert!(
                    !tile
                        .entries
                        .iter()
                        .any(|entry| entry.facts.appearance_id == full_appearance)
                );
            }
            if matches!(case, Case::DryRiver) {
                let transforms: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM game_terrain_tool_transforms")
                        .fetch_one(&harness.pool)
                        .await?;
                assert_eq!(transforms, 0);
            }
            let progression =
                super::achievement_granters::assert_gathering(&harness, earned).await?;
            if matches!(case, Case::IceYield { roll: 10_001, .. }) {
                let mut repeat = intent.clone();
                let Some(MapUseTarget::Object(hole)) = &mut repeat.use_with_map_item else {
                    return Err("missing hole placement".into());
                };
                // Target the current spent object instead of provoking a stale-revision refusal.
                hole.expected_revision = 1;
                let refused = owner
                    .use_cooking_conversion(
                        deps.actor,
                        UseCommand {
                            game_session_id: session,
                            item_fence: Some(fence),
                            command_id: command_id + 1,
                        },
                        repeat,
                        Some(ItemKey::Instance(id(71))),
                        None,
                    )
                    .await
                    .ok_or("spent hole returned no disposition")?;
                assert_eq!(refused.disposition, UseDisposition::NothingToUse);
                assert_quantities().await?;
                assert_eq!(
                    super::achievement_granters::assert_gathering(&harness, earned).await?,
                    progression,
                );
            }
            if let Some((lost, command)) = lost {
                owner.root.await_ready().await?;
                assert_eq!(
                    owner
                        .lose_control_for_cause(lost, Duration::ZERO, None)
                        .await,
                    ControlLossResult::Recorded,
                );
                let (resumed, replay) = super::item_mutation_receipt::resume_replay_command(
                    &owner,
                    lost,
                    command,
                    oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
                    &payload,
                    admitted.continuity.server_sequence,
                )
                .await?;
                assert_eq!(resumed.continuity.next_command_id, command_id + 1);
                assert!(!owner.states.command_ingress.pending_reconciliation(command));
                assert_eq!(
                    oteryn_protocol_oteryn::world_object::decode_use_result(&replay)
                        .map_err(debug)?,
                    UseDisposition::Committed,
                );
                let next = resumed.continuity.next_command_id;
                let mut stale_cast = intent.clone();
                (1..=128)
                    .find(|handle| {
                        let Some(handle) = std::num::NonZeroU64::new(*handle) else {
                            return false;
                        };
                        stale_cast.target = UseTarget::Item(handle);
                        encode_item_use_intent(&stale_cast)
                            .ok()
                            .and_then(|bytes| catch_draw(&draw_root, session, next, &bytes))
                            .is_some_and(|roll| roll <= 10_000)
                    })
                    .ok_or("no winning cast for the stale generation")?;
                let stale = owner
                    .use_craft(
                        deps.actor,
                        UseCommand {
                            game_session_id: session,
                            item_fence: Some(fence),
                            command_id: next,
                        },
                        stale_cast,
                        Some(ItemKey::Instance(id(71))),
                        None,
                    )
                    .await
                    .ok_or("stale generation cast returned no disposition")?;
                assert_eq!(stale.disposition, UseDisposition::Rejected);
                assert_quantities().await?;
                assert_eq!(
                    super::achievement_granters::assert_gathering(&harness, earned).await?,
                    progression,
                );
            }
        }
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

async fn observe_fishing_frames(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    intent: UseIntent,
    refs: [std::num::NonZeroU32; 7],
    digest: [u8; 32],
) -> TestResult {
    use oteryn_client_ui::inventory::InventoryPanel;
    use oteryn_protocol_oteryn::{CommandStatus, world_object::decode_use_result};

    super::f_m09_client_replay::record_and_replay(owner, admitted, async |mut client| {
        let mut intent = intent.clone();
        let mut panel = InventoryPanel::default();
        panel.apply(client.inventory().cloned());
        let original = panel.rows();
        let rod = original
            .iter()
            .find(|item| item.item_definition_ref == refs[0])
            .ok_or("rod absent from original inventory")?
            .handle;
        assert_client_hole(&client, 7236)?;
        intent.target = UseTarget::Item(rod);
        let bytes = encode_item_use_intent(&intent).map_err(debug)?;
        let caught = async {
            for _ in 0..128 {
                let reply = client.world_context_use(&bytes).await?;
                assert_eq!(reply.status, CommandStatus::Accepted);
                match decode_use_result(&reply.payload).map_err(debug)? {
                    UseDisposition::Committed => return Ok(reply.command_id),
                    UseDisposition::NothingToUse => {
                        panel.apply(client.inventory().cloned());
                        assert_eq!(panel.rows(), original);
                        assert_client_hole(&client, 7236)?;
                    }
                    disposition => {
                        return Err(format!("unexpected cast reply {disposition:?}").into());
                    }
                }
            }
            Err::<u64, Box<dyn std::error::Error>>("no ice catch in 128 wire commands".into())
        }
        .await?;
        let roll = crate::gameplay_transport::item_craft::gathering_roll(
            digest,
            admitted.game_session_id,
            caught,
            &bytes,
        )
        .ok_or("draw for the committed reply")?;
        let expected_fish = match roll {
            1..=1_000 => refs[3],
            1_001..=4_000 => refs[4],
            4_001..=10_000 => refs[5],
            _ => refs[6],
        };
        loop {
            panel.apply(client.inventory().cloned());
            if panel
                .rows()
                .iter()
                .any(|entry| entry.item_definition_ref == expected_fish)
                && assert_client_hole(&client, 7237).is_ok()
            {
                break;
            }
            client.service_liveness(Duration::from_millis(100)).await?;
        }
        let quantities = |panel: &InventoryPanel| {
            refs.map(|reference| {
                panel
                    .rows()
                    .iter()
                    .filter(|entry| entry.item_definition_ref == reference)
                    .map(|entry| entry.count.get())
                    .sum::<u32>()
            })
        };
        let mut expected = [1, 1, 3, 0, 0, 0, 0];
        expected[refs
            .iter()
            .position(|reference| *reference == expected_fish)
            .ok_or("yield ref")?] = 1;
        assert_eq!(quantities(&panel), expected);
        assert_eq!(panel.rows().len(), original.len() + 1);
        let Some(MapUseTarget::Object(hole)) = &mut intent.use_with_map_item else {
            return Err("missing ice-hole placement".into());
        };
        hole.expected_revision = 1;
        // A fresh catch roll can miss by chance, so one refusal proves nothing.
        for _ in 0..128 {
            let refused = client
                .world_context_use(&encode_item_use_intent(&intent).map_err(debug)?)
                .await?;
            assert_eq!(
                decode_use_result(&refused.payload).map_err(debug)?,
                UseDisposition::NothingToUse
            );
        }
        panel.apply(client.inventory().cloned());
        assert_eq!(quantities(&panel), expected);
        assert_client_hole(&client, 7237)?;
        Ok(())
    })
    .await
}

fn assert_client_hole(
    client: &oteryn_session::Session<impl oteryn_session::SessionStream>,
    expected: u16,
) -> TestResult {
    let snapshot = client.world_map_snapshot().ok_or("no client map")?;
    let tile = snapshot
        .tiles
        .iter()
        .find(|tile| (tile.position.x, tile.position.y, tile.position.floor) == (7, 0, 7))
        .ok_or("no client fishing tile")?;
    let appearances: Vec<_> = tile
        .items
        .iter()
        .filter_map(|item| matches!(item.appearance_id, 7236 | 7237).then_some(item.appearance_id))
        .collect();
    if appearances.as_slice() != [expected] {
        return Err(
            format!("client hole appearances {appearances:?}, expected [{expected}]").into(),
        );
    }
    Ok(())
}

async fn disconnect_during_committed_cast(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    payload: &[u8],
) -> TestResult<(AdmittedSession, CommandRef)> {
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_protocol_oteryn::{
        ClientCommandValue, MessageType, decode_wire_envelope, encode_client_command,
    };
    use tokio::io::AsyncWriteExt;

    let command_id = admitted.continuity.next_command_id;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serve = crate::durability::item_craft::lose_item_craft_ack(serve_admitted(
        &mut server,
        admitted,
        owner,
        IDLE_LIVENESS,
    ));
    let cast = async {
        loop {
            let bytes = read_frame(&mut client).await?;
            if decode_wire_envelope(&bytes).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        let command = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id,
                command_type: oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
                payload,
            },
        )?;
        write_frame(&mut client, &command).await?;
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, sent) =
        tokio::time::timeout(Duration::from_secs(30), async { tokio::join!(serve, cast) }).await?;
    sent?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("cast connection ended with {end:?}").into());
    };
    let command = CommandRef::new(
        lost.game_session_id,
        CommandId::new(command_id).map_err(debug)?,
    );
    assert!(owner.states.command_ingress.pending_reconciliation(command));
    assert!(matches!(
        owner.states.command_ingress.pending_use_receipt(lost.game_session_id, lost.item_fence),
        Some(Some((reference, original, crate::gameplay_transport::session_ingress::UseReceipt::Fishing(_))))
            if reference == command && original == payload
    ));
    Ok((lost, command))
}

fn catch_draw(
    root: &GameplayDecisionRoot,
    session: crate::foundation::GameSessionId,
    command_id: u64,
    payload: &[u8],
) -> Option<i64> {
    let digest = Sha256::new()
        .chain_update(b"oteryn.fishing.catch.v1")
        .chain_update(session.as_bytes())
        .chain_update(command_id.to_be_bytes())
        .chain_update(payload)
        .finalize();
    let occurrence = DecisionOccurrenceId::from_bytes(digest[..16].try_into().ok()?);
    let draw = deterministic_decision_u64(root, occurrence, "fishing.catch", 0).ok()?;
    Some(crate::spell::uniform_draw(draw, 1, 100_000))
}
