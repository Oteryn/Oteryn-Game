//! M09 corpse skinning eligibility and single settlement through the durable USE owner.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::item_mint::{
    CORPSE_MATERIALIZATION_PURPOSE_KEY, GroundPlacement, ItemMintCause, ItemMintOutcome,
    ItemMintRequest, TypedDefinitionRef,
};
use crate::foundation::{
    ChannelContentPin, ChannelRuntimeV1, CommandId, CommandRef, MovementLocalPosition,
};
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::item_view::ItemKey;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};

#[derive(Clone, Copy)]
enum Case {
    ToolEligibility,
    CompetingCommands,
    FullBackpack,
    ForeignGround,
    LostSettlement,
    ClientReplay,
}

#[test]
fn skinning_requires_the_corpse_specific_knife_or_stake() -> TestResult {
    run_case(
        Case::ToolEligibility,
        "skinning_requires_the_corpse_specific_knife_or_stake",
    )
}

#[test]
fn skinning_allows_one_settlement_for_competing_commands_on_the_same_corpse() -> TestResult {
    run_case(
        Case::CompetingCommands,
        "skinning_allows_one_settlement_for_competing_commands_on_the_same_corpse",
    )
}

#[test]
fn skinning_with_no_backpack_room_leaves_the_corpse_and_tools_intact() -> TestResult {
    run_case(
        Case::FullBackpack,
        "skinning_with_no_backpack_room_leaves_the_corpse_and_tools_intact",
    )
}

#[test]
fn skinning_refuses_a_corpse_outside_the_current_ground_owner() -> TestResult {
    run_case(
        Case::ForeignGround,
        "skinning_refuses_a_corpse_outside_the_current_ground_owner",
    )
}

#[test]
fn skinning_replays_after_disconnect_between_commit_and_projection() -> TestResult {
    run_case(
        Case::LostSettlement,
        "skinning_replays_after_disconnect_between_commit_and_projection",
    )
}

#[test]
fn skinning_frames_replay_one_leather_and_the_spent_corpse() -> TestResult {
    run_case(
        Case::ClientReplay,
        "skinning_frames_replay_one_leather_and_the_spent_corpse",
    )
}

fn run_case(case: Case, name: &str) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| format!("{name} panicked"))??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn scenario(case: Case) -> TestResult {
    run(async move |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "srx2_scavenge", true, false).await?;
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
        let station = "oteryn:item.tibia.i3600";
        let bag = "oteryn:item.tibia.i2854";
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let (bytes, pins) = crate::map::boot::tests::bundle_with_item_ids(
            (bag, reference(bag).ok_or("bag")?.get() - 1),
            (station, reference(station).ok_or("water")?.get() - 1),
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
            map.map_revision_digest(),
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
            3, // Player and both distinct native corpse sources.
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

        let knife = "oteryn:item.tibia.i5908";
        let stake = "oteryn:item.tibia.i5942";
        let mut tools = vec![(knife, 1), (stake, 1)];
        if matches!(case, Case::FullBackpack) {
            tools.resize(20, ("oteryn:item.tibia.i3492", 1));
        }
        super::item_look_fixtures::seed_main_backpack(&harness, &tools).await?;
        super::achievement_granters::seed_gathering(&harness).await?;
        // Crystal 201189f8, data-crystal/scripts/actions/tools/skinning.lua:2-16,307-319.
        // A 2% draw wins both the 7% minotaur leather and 3% demon dust rolls.
        let cases = [
            (
                "minotaur",
                5969,
                "oteryn:item.tibia.i4012",
                "oteryn:item.tibia.i5878",
                71,
                72,
                "oteryn:achievement/skin_deep",
            ),
            (
                "demon",
                5995,
                "oteryn:item.tibia.i4098",
                "oteryn:item.tibia.i5906",
                72,
                71,
                "oteryn:achievement/ashes_to_dust",
            ),
        ];
        for (offset, (species, source, spent, yield_key, tool, wrong_tool, achievement)) in cases
            .into_iter()
            .take(if matches!(case, Case::ToolEligibility) {
                2
            } else {
                1
            })
            .enumerate()
        {
            let race = native
                .reward_table()
                .row(&format!("oteryn:creature.{species}"))
                .map_err(debug)?
                .race
                .clone()
                .ok_or("corpse race")?;
            let corpse = mint_corpse(
                &owner,
                &harness,
                native,
                source,
                Some(race),
                900 + u32::try_from(offset)?,
            )
            .await?;
            let (low, high, first) = if matches!(case, Case::ClientReplay) {
                // Reserve command one for an explicit wrong-tool refusal.
                (0, 70_000_000, 2)
            } else {
                (20_000_000, 21_000_000, 100)
            };
            let command_id = draw_command(native, fence.game_session_id, corpse, low, high, first)?;
            let command = UseCommand {
                game_session_id: fence.game_session_id,
                command_id,
                item_fence: Some(fence),
            };
            let intent = UseIntent {
                target: UseTarget::Item(std::num::NonZeroU64::MIN),
                use_with: None,
                use_with_map_item: Some(MapUseTarget::Item(
                    std::num::NonZeroU64::new(2).ok_or("corpse handle")?,
                )),
                use_with_position: None,
            };
            let durable_use = async |seed, id_for_action| -> TestResult<UseDisposition> {
                use crate::durability::item_craft::{ItemCraftRequest, SkinningRequest};
                use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
                let permit = owner
                    .optional_spell_lane_permit()
                    .await
                    .ok_or("skinning permit")?;
                let request = SkinningRequest {
                    craft: ItemCraftRequest {
                        command: CommandRef::new(
                            fence.game_session_id,
                            CommandId::new(id_for_action).map_err(debug)?,
                        ),
                        source: id(seed),
                        tool: None,
                        ingredient: None,
                        station: None,
                        gathering: None,
                        enchanting: None,
                        intent: encode_item_use_intent(&intent).map_err(debug)?,
                    },
                    corpse,
                    actor_position: [6, 0, 7],
                    actor_map_revision_digest: map.map_revision_digest(),
                };
                let weights = NativeItemWeights(native).for_admission(&owner);
                // Every item USE with a target asks this first. The question alone writes nothing,
                // so a holder busy afterwards may repeat the command.
                let probed = crate::durability::track_holder_use(async {
                    owner
                        .root
                        .skin_corpse(
                            &permit,
                            owner.character,
                            owner.holder,
                            fence,
                            request.clone(),
                            native,
                            &weights,
                            owner.imported_charms,
                            true,
                        )
                        .await?;
                    Ok::<_, crate::durability::DurabilityError>(
                        crate::durability::holder_use_fields(),
                    )
                })
                .await?
                .ok_or("probe accounting")?;
                assert!(probed.ends_with("unproven=none"), "{probed}");
                let result = owner
                    .root
                    .skin_corpse(
                        &permit,
                        owner.character,
                        owner.holder,
                        fence,
                        request,
                        native,
                        &weights,
                        owner.imported_charms,
                        false,
                    )
                    .await?
                    .ok_or("skinning disposition")?;
                Ok(result.disposition)
            };
            let before = skinning_state(&harness, corpse, yield_key).await?;
            assert_eq!(before, (format!("oteryn:item.tibia.i{source}"), 1, 0, 0),);
            if matches!(case, Case::ToolEligibility) {
                assert_eq!(
                    durable_use(wrong_tool, command_id).await?,
                    UseDisposition::NothingToUse
                );
                assert_eq!(skinning_state(&harness, corpse, yield_key).await?, before);
            }
            if matches!(case, Case::ForeignGround) {
                let mut tx = harness.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role = replica")
                    .execute(&mut *tx)
                    .await?;
                let changed = sqlx::query(
                    "UPDATE game_item_ground_locations SET runtime_scope_ownership_generation=2
                     WHERE item_instance_id=encode($1,'hex')::uuid",
                )
                .bind(corpse.as_slice())
                .execute(&mut *tx)
                .await?;
                assert_eq!(changed.rows_affected(), 1);
                tx.commit().await?;
            }
            if let Some(expected) = match case {
                Case::ForeignGround => Some(UseDisposition::NothingToUse),
                Case::FullBackpack => Some(UseDisposition::NoRoom),
                _ => None,
            } {
                assert_eq!(durable_use(tool, command_id).await?, expected);
                assert_eq!(skinning_state(&harness, corpse, yield_key).await?, before);
                super::achievement_granters::assert_gathering(&harness, None).await?;
                continue;
            }
            if matches!(case, Case::CompetingCommands) {
                let contender_id = draw_command(
                    native,
                    fence.game_session_id,
                    corpse,
                    20_000_000,
                    21_000_000,
                    command_id + 1,
                )?;
                let (first, second) = tokio::join!(
                    durable_use(tool, command_id),
                    durable_use(tool, contender_id)
                );
                let mut dispositions = [first?, second?];
                dispositions.sort_by_key(|disposition| *disposition as u8);
                assert_eq!(
                    dispositions,
                    [UseDisposition::Committed, UseDisposition::NothingToUse]
                );
            } else if matches!(case, Case::LostSettlement) {
                use crate::gameplay_transport::item_craft::FAIL_SKINNING_PROJECTION;
                use std::sync::{
                    Arc,
                    atomic::{AtomicUsize, Ordering},
                };

                let projection_attempts = Arc::new(AtomicUsize::new(0));
                let mut disconnected = Box::pin(FAIL_SKINNING_PROJECTION.scope(
                    (usize::MAX, Arc::clone(&projection_attempts)),
                    owner.use_craft(
                        deps.actor,
                        command,
                        intent.clone(),
                        Some(ItemKey::Instance(id(tool))),
                        Some(ItemKey::Instance(corpse)),
                    ),
                ));
                tokio::time::timeout(std::time::Duration::from_secs(15), async {
                    tokio::select! {
                        result = &mut disconnected => Err(format!(
                            "skinning settled before the projection fault: {result:?}"
                        )),
                        () = async {
                            while projection_attempts.load(Ordering::Acquire) == 0 {
                                tokio::task::yield_now().await;
                            }
                        } => Ok(()),
                    }
                })
                .await??;
                drop(disconnected);

                let settled = skinning_state(&harness, corpse, yield_key).await?;
                assert_eq!(settled, (spent.into(), 2, 1, 1));
                let progress =
                    super::achievement_granters::assert_gathering(&harness, Some(achievement))
                        .await?;
                super::maintain_ready(owner.root).await?;
                let replay = owner
                    .use_craft(deps.actor, command, intent.clone(), None, None)
                    .await
                    .ok_or("skinning emitted no recovered disposition")?;
                assert_eq!(replay.disposition, UseDisposition::Committed);
                assert_eq!(skinning_state(&harness, corpse, yield_key).await?, settled);
                assert_eq!(
                    super::achievement_granters::assert_gathering(&harness, Some(achievement))
                        .await?,
                    progress,
                );
            } else if matches!(case, Case::ClientReplay) {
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
                    .ok_or("skinning wire capabilities")?;
                replay_skinning_frames(
                    &owner,
                    admitted,
                    reference(knife).ok_or("knife reference")?,
                    reference(stake).ok_or("stake reference")?,
                    reference(yield_key).ok_or("leather reference")?,
                    command_id,
                )
                .await?;
            } else {
                let result = owner
                    .use_craft(
                        deps.actor,
                        command,
                        intent.clone(),
                        Some(ItemKey::Instance(id(tool))),
                        Some(ItemKey::Instance(corpse)),
                    )
                    .await
                    .ok_or("skinning reply")?;
                assert_eq!(result.disposition, UseDisposition::Committed);
            }
            assert_eq!(
                skinning_state(&harness, corpse, yield_key).await?,
                (spent.into(), 2, 1, 1)
            );
            if matches!(case, Case::CompetingCommands) {
                super::achievement_granters::assert_gathering(&harness, Some(achievement)).await?;
            }
        }
        let tool_counts: Vec<(String, i64)> = sqlx::query_as(
            "SELECT definition_production_key, sum(quantity)::bigint
             FROM game_item_instances WHERE lifecycle=1 AND definition_production_key IN ($1,$2)
             GROUP BY definition_production_key ORDER BY definition_production_key",
        )
        .bind(knife)
        .bind(stake)
        .fetch_all(&harness.pool)
        .await?;
        assert_eq!(tool_counts, [(knife.into(), 1), (stake.into(), 1)]);
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

async fn replay_skinning_frames(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: crate::gameplay_transport::connection::AdmittedSession,
    knife: std::num::NonZeroU32,
    stake: std::num::NonZeroU32,
    leather: std::num::NonZeroU32,
    winning_command: u64,
) -> TestResult {
    use oteryn_client_ui::inventory::InventoryPanel;
    use oteryn_protocol_oteryn::{world_map::MapOrigin, world_object::decode_use_result};

    // The corpse rots ten seconds after the kill. One refusal is enough, so the session starts
    // at the command before the winning draw.
    let refused_command = winning_command.checked_sub(1).ok_or("refused command")?;
    admitted.continuity.next_command_id = refused_command;
    owner
        .states
        .command_ingress
        .start_at_for_test(admitted.game_session_id, refused_command)
        .ok_or("session at the refused command")?;
    super::f_m09_client_replay::record_and_replay(owner, admitted, async |mut client| {
        let mut panel = InventoryPanel::default();
        panel.apply(client.inventory().cloned());
        let original = panel.rows();
        let tool = original
            .iter()
            .find(|item| item.item_definition_ref == knife)
            .ok_or("knife in inventory")?
            .handle;
        let wrong_tool = original
            .iter()
            .find(|item| item.item_definition_ref == stake)
            .ok_or("stake in inventory")?
            .handle;
        assert!(
            !original
                .iter()
                .any(|item| item.item_definition_ref == leather)
        );
        let corpse_on_map = |client: &oteryn_session::Session<
            super::f_m09_client_replay::RecordingPeer,
        >,
                             appearance| {
            client
                .world_map_snapshot()?
                .tiles
                .into_iter()
                .find(|tile| (tile.position.x, tile.position.y, tile.position.floor) == (7, 0, 7))?
                .items
                .into_iter()
                .find_map(|item| match item.origin {
                    MapOrigin::Handle(handle) if item.appearance_id == appearance => Some(handle),
                    _ => None,
                })
        };
        let payload = |tool, corpse| {
            encode_item_use_intent(&UseIntent {
                target: UseTarget::Item(tool),
                use_with: None,
                use_with_map_item: Some(MapUseTarget::Item(corpse)),
                use_with_position: None,
            })
            .map_err(debug)
        };
        let original_corpse = corpse_on_map(&client, 5969).ok_or("corpse in original map")?;
        assert_eq!(client.next_command_id(), refused_command);
        let refused = client
            .world_context_use(&payload(wrong_tool, original_corpse)?)
            .await
            .map_err(|error| format!("wrong stake, command {refused_command}: {error}"))?;
        assert_eq!(refused.command_id, refused_command);
        assert_eq!(
            decode_use_result(&refused.payload).map_err(debug)?,
            UseDisposition::NothingToUse
        );
        panel.apply(client.inventory().cloned());
        assert_eq!(panel.rows(), original);
        assert_eq!(corpse_on_map(&client, 5969), Some(original_corpse));
        let received = client
            .world_context_use(&payload(tool, original_corpse)?)
            .await
            .map_err(|error| format!("winning knife, command {winning_command}: {error}"))?;
        assert_eq!(received.command_id, winning_command);
        assert_eq!(
            decode_use_result(&received.payload).map_err(debug)?,
            UseDisposition::Committed
        );
        let spent = loop {
            panel.apply(client.inventory().cloned());
            if let Some(spent) = corpse_on_map(&client, 4012)
                && panel
                    .rows()
                    .iter()
                    .any(|item| item.item_definition_ref == leather)
            {
                break spent;
            }
            client
                .service_liveness(std::time::Duration::from_millis(100))
                .await?;
        };
        assert!(corpse_on_map(&client, 5969).is_none());
        let rows = panel.rows();
        assert_eq!(rows.len(), original.len() + 1);
        let quantities: Vec<_> = rows
            .iter()
            .filter(|item| item.item_definition_ref == leather)
            .map(|item| item.count.get())
            .collect();
        assert_eq!(quantities, [1]);
        let refused = client
            .world_context_use(&payload(tool, spent)?)
            .await
            .map_err(|error| format!("spent corpse: {error}"))?;
        assert_eq!(
            decode_use_result(&refused.payload).map_err(debug)?,
            UseDisposition::NothingToUse
        );
        panel.apply(client.inventory().cloned());
        assert_eq!(panel.rows(), rows);
        assert_eq!(corpse_on_map(&client, 4012), Some(spent));
        Ok(())
    })
    .await
}

async fn skinning_state(
    harness: &Harness,
    corpse: [u8; 16],
    yield_key: &str,
) -> TestResult<(String, i64, i64, i64)> {
    Ok(sqlx::query_as("SELECT definition_production_key,state_revision::bigint,
        (SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key=$2 AND lifecycle=1),
        (SELECT count(*) FROM game_corpse_skinning_records WHERE corpse_item_instance_id=i.item_instance_id)
        FROM game_item_instances i WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(corpse.as_slice()).bind(yield_key).fetch_one(&harness.pool).await?)
}

fn draw_command(
    native: &crate::content::native_gameplay::NativeGameplayState,
    session: crate::foundation::GameSessionId,
    corpse: [u8; 16],
    low: u64,
    high: u64,
    first: u64,
) -> TestResult<u64> {
    use oteryn_simulation_determinism::{
        DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
    };
    use sha2::{Digest, Sha256};
    for command in first..first + 1_000_000 {
        let digest = Sha256::new()
            .chain_update(session.as_bytes())
            .chain_update(command.to_be_bytes())
            .chain_update(corpse)
            .finalize();
        let mut occurrence = [0; 16];
        occurrence.copy_from_slice(&digest[..16]);
        let draw = deterministic_decision_u64(
            &GameplayDecisionRoot::from_bytes(native.source_digest()),
            DecisionOccurrenceId::from_bytes(occurrence),
            "oteryn.skinning.v1",
            0,
        )
        .map_err(debug)?;
        let scaled = u128::from(draw) * 1_000_000_000;
        if scaled >= u128::from(low) << 64 && scaled < u128::from(high) << 64 {
            return Ok(command);
        }
    }
    Err("no bounded deterministic draw in test interval".into())
}

async fn mint_corpse(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    native: &crate::content::native_gameplay::NativeGameplayState,
    source: u32,
    race: Option<crate::domain::bestiary::BestiaryRace>,
    local: u32,
) -> TestResult<[u8; 16]> {
    let key = format!("oteryn:item.tibia.i{source}");
    native
        .item_index()
        .ok_or("item index")?
        .definition_ref("Item", &key, "definition-r1")
        .ok_or("source corpse admitted in current Item index")?;
    super::maintain_ready(owner.root).await?;
    let definition = TypedDefinitionRef {
        family: "Item".into(),
        production_key: key,
        revision_ref: "definition-r1".into(),
    };
    let (generation, map_digest, content_digest, frame_digest) = {
        let runtime = owner.runtime.lock().await;
        let pin = runtime.content_pin();
        (
            runtime.owner_fence().map_err(debug)?.generation(),
            pin.map_revision_digest(),
            pin.server_artifact_digest(),
            pin.frame_binding_digest(),
        )
    };
    if let Some(race) = &race {
        let record = native
            .creature_profiles()
            .records
            .iter()
            .find(|record| record.profile.target.key == race.key())
            .ok_or("canonical source creature")?;
        let crate::content::ProjectV2AuthoringProfileData::Creature(profile) = &record.profile.data
        else {
            return Err("canonical Creature profile".into());
        };
        assert_eq!(
            profile
                .details
                .as_ref()
                .and_then(|d| d.corpse_item.as_ref())
                .map(|r| r.key.as_str()),
            Some(definition.production_key.as_str()),
            "fixture corpse must be the actual source Creature corpse"
        );
    }
    let mut cause = ItemMintCause::for_test(
        owner.world_id,
        owner.channel_id,
        generation,
        local,
        1,
        definition.clone(),
        CORPSE_MATERIALIZATION_PURPOSE_KEY.into(),
        0,
    );
    if let Some(race) = race {
        cause = cause.with_corpse_race(race).map_err(debug)?;
    }
    let mut candidate = owner
        .root
        .freeze_item_mint(
            owner.character,
            owner.holder,
            ItemMintRequest {
                cause,
                item: definition,
                quantity: 1,
                ground: GroundPlacement {
                    spatial_position:
                        crate::durability::map_item_mint_audit::map_item_spatial_position(7, 0, 7),
                    corpse_ref: vec![5; 16],
                    map_revision: crate::durability::map_item_mint_audit::map_revision_of(
                        &map_digest,
                    ),
                    content_revision: crate::durability::map_item_mint_audit::map_revision_of(
                        &content_digest,
                    ),
                    native_room_placement_context: frame_digest.to_vec(),
                },
                content_revision: "content-1".into(),
                ruleset_revision: "ruleset-1".into(),
                sim_revision: "sim-1".into(),
            },
        )
        .await
        .map_err(debug)?;
    let permit = candidate.fresh_death_lane_permit().await;
    match owner
        .root
        .commit_corpse_mint(
            &permit,
            owner.character,
            &harness.node,
            &mut candidate,
            id(41),
        )
        .await
        .map_err(debug)?
    {
        ItemMintOutcome::Committed(v) => Ok(v.item_instance_id),
        other => Err(format!("fresh corpse {other:?}").into()),
    }
}
