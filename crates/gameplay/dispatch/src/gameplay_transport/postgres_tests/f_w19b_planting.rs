use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use crate::gameplay_transport::item_view::ItemKey;
use crate::map::view;
use oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_STACK_COUNT_V1;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};

#[derive(Clone, Copy)]
enum Case {
    Distant,
    StaleTarget,
    WrongSubstrate,
    BlockedGround,
    StaleGeneration,
    IceGrowth,
    LostPlant,
    LostPreservation,
    NativeClient,
    GardenEntry,
    GardenExit,
}

macro_rules! native_case {
    ($name:ident, $case:ident) => {
        #[test]
        fn $name() -> TestResult {
            let name = stringify!($name);
            if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
                eprintln!("POSTGRES_CASE_COMPLETED {name} status=SKIPPED no_admin_url");
                return Ok(());
            }
            super::kill_reward_e2e_fixtures::scenario_thread::run(name, || scenario(Case::$case))?;
            eprintln!("POSTGRES_CASE_COMPLETED {name}");
            Ok(())
        }
    };
}

native_case!(distant_pot_refuses_planting_and_retains_seed, Distant);
native_case!(
    stale_ground_target_refuses_planting_and_retains_seed,
    StaleTarget
);
native_case!(
    wrong_substrate_refuses_planting_and_retains_seed,
    WrongSubstrate
);
native_case!(
    unqualified_ground_refuses_planting_and_retains_seed,
    BlockedGround
);
native_case!(stale_connection_generation_cannot_plant, StaleGeneration);
native_case!(
    ice_seeds_plant_in_empty_pot_with_two_twenty_hour_stages,
    IceGrowth
);

native_case!(
    ground_planting_reconnect_replays_original_plant_and_debits_once,
    LostPlant
);
native_case!(
    ground_preservation_reconnect_replays_one_grant,
    LostPreservation
);
native_case!(
    native_client_replays_planting_map_and_selected_seed_updates,
    NativeClient
);

native_case!(
    garden_entry_commits_donor_destination_before_watersplash,
    GardenEntry
);
native_case!(
    garden_exit_commits_donor_destination_before_watersplash,
    GardenExit
);

fn garden(case: Case) -> TestResult {
    use super::quest_world_callbacks_fixtures::{callback, local, world};
    use oteryn_gameplay_quests::quest::world_callbacks::Position;

    // Crystal 201189f8 data-global/scripts/actions/other/dryad_garden.lua:7-24.
    let outside = Position {
        x: 33264,
        y: 32012,
        floor: -7,
    };
    let inside = Position {
        x: 33202,
        y: 32012,
        floor: -11,
    };
    let (name, trigger, destination) = if matches!(case, Case::GardenEntry) {
        ("dryad-garden-enter", outside, inside)
    } else {
        ("dryad-garden-leave", inside, outside)
    };
    let callback = callback(name)?;
    assert_eq!(callback.teleport, Some(destination));
    let world = world(&callback, trigger)?;
    let start = local(Position {
        x: trigger.x - 1,
        ..trigger
    });
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "f_w19b_garden", false, false).await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, activation) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let generation = controller.active().ok_or("active garden generation")?;
        let frame = activation.frame_binding().digest();
        let cells = world
            .movement_cells(activation.qualified_room().movement_cells())
            .map_err(debug)?;
        let room = activation
            .qualified_room()
            .bundle_view(
                cells.clone(),
                frame,
                world.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: start.x,
                    y: start.y,
                    floor: start.floor,
                },
            )
            .ok_or("qualified garden room")?;
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            frame,
            world.map_revision_digest(),
            (start.x, start.y, start.floor),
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
            pin,
        )
        .map_err(debug)?;
        runtime.use_classic_creature_deaths().map_err(debug)?;
        let reserved = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(deps.actor, start)
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);

        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        owner.rooms = crate::gameplay_transport::composed_test_owner::test_rooms(None, Some(&room));
        owner.quest_catalogue = Some(std::sync::Arc::new(
            oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                .map_err(debug)?
                .catalogue()
                .clone(),
        ));
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let fence = owner
            .current_quest_fence_durable(admitted.game_session_id)
            .await
            .map_err(debug)?
            .ok_or("current garden character fence")?;
        admitted.item_fence = Some(fence.item_fence());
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
        sqlx::query(
            "INSERT INTO game_control_scope_grants VALUES
                     (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)",
        )
        .bind(id(42).as_slice())
        .bind(id(43).as_slice())
        .execute(&harness.pool)
        .await?;
        sqlx::query(
            "SELECT game_content_record_activation(encode($1,'hex')::uuid,
                     encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)",
        )
        .bind(id(42).as_slice())
        .bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice())
        .execute(&harness.pool)
        .await?;
        let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
        harness
            .root
            .initialize_admission_equipment(
                &authority,
                &harness.node,
                &fence.item_fence(),
                generation.identity().server_artifact_digest(),
                fresh.operation(),
            )
            .await
            .map_err(debug)?;
        let native = generation
            .native_gameplay()
            .ok_or("native garden content")?;
        harness
            .root
            .grant_starter_items(
                &authority,
                &harness.node,
                &fence.item_fence(),
                &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
                &crate::durability::starter_grant::StarterTemplate {
                    definition: crate::durability::item_mint::TypedDefinitionRef {
                        family: "Item".into(),
                        production_key: "oteryn:item.tibia.i2854".into(),
                        revision_ref: "definition-r1".into(),
                    },
                    ..crate::durability::starter_grant::StarterTemplate::main()
                },
            )
            .await
            .map_err(debug)?;
        owner.admit_progression_session(&mut admitted).await;
        deps.initialize(&owner).await;
        super::srvwld_dryad_garden_fixtures::exercise(
            &owner,
            &mut admitted,
            deps.actor,
            &callback,
            trigger,
        )
        .await?;
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

fn scenario(case: Case) -> TestResult {
    if matches!(case, Case::GardenEntry | Case::GardenExit) {
        return garden(case);
    }
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "f_w19b_planting", true, false).await?;
        super::reset();
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let recovery = if matches!(case, Case::LostPlant | Case::LostPreservation) {
            Some(super::house_transfer_fixtures::RecoverySource::start(&harness).await?)
        } else {
            None
        };
        let seed_key = "oteryn:item.tibia.i13844";
        let substrate = match case {
            Case::WrongSubstrate => 14032,
            Case::LostPreservation => 14029,
            _ => 306,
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
        let pot_key = format!("oteryn:item.tibia.i{substrate}");
        let pot = pot_key.as_str();
        let bag = "oteryn:item.tibia.i2854";
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let state_keys: Vec<_> = [14031, 14032]
            .into_iter()
            .filter(|id| *id != substrate)
            .map(|id| format!("oteryn:item.tibia.i{id}"))
            .collect();
        let states = state_keys
            .iter()
            .map(|key| Ok((key.as_str(), reference(key).ok_or("plant state")?.get() - 1)))
            .collect::<Result<Vec<_>, &str>>()?;
        let (bytes, pins) = crate::map::boot::tests::bundle_with_item_states(
            (bag, reference(bag).ok_or("bag")?.get() - 1),
            (pot, reference(pot).ok_or("substrate definition")?.get() - 1),
            &states,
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
            .movement_cells(pin.qualified_room().movement_cells())
            .map_err(debug)?;
        let room = super::rust_lottery_fixtures::bundle_action_room(
            pin.qualified_room(),
            &map,
            deps.admitted.world_id,
            &cells,
        )?;
        let content_pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            map.frame_binding_digest(deps.admitted.world_id),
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
                    x: if matches!(case, Case::Distant) { 5 } else { 6 },
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(active);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        owner.movement_cells = (&cells).into();
        owner.rooms = crate::gameplay_transport::composed_test_owner::test_rooms(None, Some(&room));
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
        super::item_look_fixtures::seed_main_backpack(&harness, &[(seed_key, 2)]).await?;
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 11, 12, 14, 15, 18, CAPABILITY_ITEM_STACK_COUNT_V1],
        )
        .ok_or("craft offer selectable")?;
        assert_eq!(admitted.continuity.next_command_id, 1);
        let pos = crate::map::overlay::TilePos {
            x: 7,
            y: 0,
            floor: -7,
        };
        let key = view::placement_key(pos, 1).ok_or("pot placement")?;
        let definition = crate::gameplay_transport::item_look::typed_definition(
            index,
            reference(pot).ok_or("empty or preserved pot")?,
        )
        .ok_or("pot definition")?;
        let request = crate::durability::map_item_mint::MapItemMintRequest {
            flat_crate: None,
            key_number: None,
            command: crate::foundation::CommandRef::new(
                admitted.game_session_id,
                crate::foundation::CommandId::new(900).map_err(debug)?,
            ),
            base_bundle_digest: map.base().digest(),
            placement_key: key,
            reset_epoch: 0,
            item: crate::gameplay_transport::item_ref_admission::generation_item_facts(
                native,
                &definition,
            )
            .map_err(debug)?,
            quantity: 1,
            content_revision: format!(
                "sha256:{}",
                native
                    .source_digest()
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            ),
            ruleset_revision: crate::interaction_chest_use::entry_chest::RULESET_REVISION.into(),
            sim_revision: crate::interaction_chest_use::entry_chest::SIM_REVISION.into(),
        };
        let mut candidate = owner
            .root
            .freeze_map_item_mint(owner.character, owner.holder, fence, request)
            .await
            .map_err(debug)?;
        let permit = owner.optional_spell_lane_permit().await.ok_or("pot lane")?;
        let minted = owner
            .root
            .commit_map_item_mint(
                &permit,
                owner.character,
                owner.holder,
                fence,
                &mut candidate,
            )
            .await
            .map_err(debug)?;
        let crate::durability::map_item_mint::MapItemMintOutcome::Committed(minted) = minted else {
            return Err("fresh empty pot mint expected".into());
        };

        drop(permit);
        owner.states.loop_ground.invalidate();
        let intent = UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::MIN),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Item(
                std::num::NonZeroU64::new(2).ok_or("pot handle")?,
            )),
            use_with_position: None,
        };
        if matches!(case, Case::IceGrowth) {
            let payload = encode_item_use_intent(&intent).map_err(debug)?;
            let (_, disposition, _) = super::rust_lottery_fixtures::exchange(
                &owner,
                admitted,
                1,
                &payload,
                reference(seed_key),
                reference(pot),
            )
            .await?;
            assert_eq!(disposition, UseDisposition::Committed);
            // Crystal 201189f8 data/scripts/actions/items/ice_flower_seeds.lua:4-14
            // and data/items/items.xml:32372-32384.
            let stages: Vec<(String, i32, i64, i64, String)> = sqlx::query_as(
                "SELECT s.definition_production_key, s.source_stage, s.duration_millis,
                        s.expires_at_unix_ms - r.occurred_at, s.target_production_key
                 FROM game_spell_field_temporal_schedules s
                 JOIN game_item_consume_transform_records r
                   ON r.transaction_id=s.event_source_transaction_id
                 JOIN game_item_instances i USING(item_instance_id)
                 WHERE i.lifecycle=1 AND i.definition_production_key='oteryn:item.tibia.i14031'
                 ORDER BY s.source_stage",
            )
            .fetch_all(&harness.pool)
            .await?;
            assert_eq!(
                stages,
                [
                    (
                        "oteryn:item.tibia.i14031".into(),
                        1,
                        72_000_000,
                        72_000_000,
                        "oteryn:item.tibia.i14032".into()
                    ),
                    (
                        "oteryn:item.tibia.i14032".into(),
                        2,
                        72_000_000,
                        144_000_000,
                        "oteryn:item.tibia.i306".into()
                    ),
                ]
            );
            assert_eq!(seed_quantity(&harness).await?, 1);
        } else if matches!(case, Case::NativeClient) {
            client_updates(
                &owner,
                admitted,
                reference(seed_key).ok_or("seed reference")?,
                reference(pot).ok_or("pot reference")?,
                reference("oteryn:item.tibia.i14031").ok_or("plant reference")?,
            )
            .await?;
        } else if matches!(case, Case::LostPlant | Case::LostPreservation) {
            let preserve = matches!(case, Case::LostPreservation);
            let payload = encode_item_use_intent(&intent).map_err(debug)?;
            let (stream, command) =
                super::item_mutation_receipt::reserve(&owner, &admitted, &payload)?;
            use crate::durability::consume_transform::{
                ConsumeTransformRequest, GroundActionContext,
            };
            use crate::gameplay_transport::session_ingress::UseReceipt;

            let ground = owner
                .root
                .read_ground_action_source(owner.character, fence, minted.item_instance_id)
                .await?
                .ok_or("current pot custody")?;
            let context = {
                let runtime = owner.runtime.lock().await;
                GroundActionContext::from_native_owner(
                    &room,
                    &runtime,
                    deps.actor,
                    fence.game_session_id,
                    ground,
                )
                .map_err(debug)?
            };
            let permit = owner
                .optional_spell_lane_permit()
                .await
                .ok_or("ground action permit")?;
            owner.mark_use_receipt(
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: command.command_id().get(),
                    item_fence: admitted.item_fence,
                },
                Some(UseReceipt::Planting(payload.clone())),
            );
            // Arm only the durable Ground write, after the preceding authority reads.
            let weights = crate::gameplay_transport::item_ref_admission::NativeItemWeights(native);
            let (result, stalled) = crate::durability::with_stalled_commit_response(
                owner.root.consume_transform_on_ground(
                    &permit,
                    owner.character,
                    owner.holder,
                    fence,
                    ConsumeTransformRequest {
                        command,
                        source: minted.item_instance_id,
                        target: Some(id(71)),
                        intent: payload.clone(),
                    },
                    native,
                    &weights,
                    &context,
                ),
            )
            .await;
            assert!(
                stalled,
                "the planting transaction must commit before losing its response"
            );
            assert!(
                matches!(
                    result,
                    Err(crate::durability::DurabilityError::CommitOutcomeUnknown)
                ),
                "{result:?}"
            );
            drop(permit);
            drop(stream);
            let before = committed_plant(&harness, preserve).await?;
            if preserve {
                assert_eq!(before, minted.item_instance_id);
            }
            assert_eq!(seed_quantity(&harness).await?, 1);
            owner.root.await_ready().await?;
            assert_eq!(
                owner
                    .lose_control_for_cause(admitted, std::time::Duration::ZERO, None)
                    .await,
                crate::gameplay_transport::connection::ControlLossResult::Recorded,
            );
            let (resumed, replay) = super::item_mutation_receipt::resume_replay_command(
                &owner,
                admitted,
                command,
                oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
                &payload,
                admitted.continuity.server_sequence,
            )
            .await?;
            assert_eq!(resumed.continuity.next_command_id, 2);
            assert_eq!(
                oteryn_protocol_oteryn::world_object::decode_use_result(&replay).map_err(debug)?,
                UseDisposition::Committed,
            );
            assert_eq!(committed_plant(&harness, preserve).await?, before);
            assert_eq!(seed_quantity(&harness).await?, 1);
        } else {
            let mut target = minted.item_instance_id;
            let expected = match case {
                Case::Distant => UseDisposition::TooFar,
                Case::StaleTarget => {
                    target = id(99);
                    UseDisposition::StaleState
                }
                Case::WrongSubstrate => UseDisposition::NothingToUse,
                Case::BlockedGround => {
                    owner.rooms = crate::gameplay_transport::composed_test_owner::test_rooms(None, None);
                    UseDisposition::NotPossible
                }
                Case::StaleGeneration => UseDisposition::Rejected,
                _ => return Err("successful case unexpectedly reached refusal path".into()),
            };
            let pot_before: serde_json::Value = sqlx::query_scalar(
                "SELECT to_jsonb(i) FROM game_item_instances i
                 WHERE item_instance_id=encode($1,'hex')::uuid",
            )
            .bind(minted.item_instance_id.as_slice())
            .fetch_one(&harness.pool)
            .await?;
            if matches!(case, Case::StaleGeneration) {
                use crate::durability::consume_transform::{
                    ConsumeTransformRequest, GroundActionContext,
                };
                let ground = owner
                    .root
                    .read_ground_action_source(owner.character, fence, minted.item_instance_id)
                    .await?
                    .ok_or("current pot custody")?;
                let context = {
                    let runtime = owner.runtime.lock().await;
                    GroundActionContext::from_native_owner(
                        &room,
                        &runtime,
                        deps.actor,
                        fence.game_session_id,
                        ground,
                    )
                    .map_err(debug)?
                };
                let permit = owner
                    .optional_spell_lane_permit()
                    .await
                    .ok_or("ground action permit")?;
                let weights =
                    crate::gameplay_transport::item_ref_admission::NativeItemWeights(native);
                super::set_receipt_replay_generation(
                    &harness.pool,
                    fence,
                    fence.connection_generation.get() + 1,
                )
                .await?;
                let result = owner
                    .root
                    .consume_transform_on_ground(
                        &permit,
                        owner.character,
                        owner.holder,
                        fence,
                        ConsumeTransformRequest {
                            command: crate::foundation::CommandRef::new(
                                admitted.game_session_id,
                                crate::foundation::CommandId::new(1).map_err(debug)?,
                            ),
                            source: minted.item_instance_id,
                            target: Some(id(71)),
                            intent: encode_item_use_intent(&intent).map_err(debug)?,
                        },
                        native,
                        &weights,
                        &context,
                    )
                    .await?
                    .ok_or("the expired generation should be refused")?;
                assert_eq!(result.disposition, expected);
            } else {
                let outcome = owner
                    .use_craft(
                        deps.actor,
                        UseCommand {
                            game_session_id: admitted.game_session_id,
                            command_id: 1,
                            item_fence: Some(fence),
                        },
                        intent,
                        Some(ItemKey::Instance(id(71))),
                        Some(ItemKey::Instance(target)),
                    )
                    .await
                    .ok_or("planting should refuse without a commit")?;
                assert_eq!(outcome.disposition, expected);
                assert!(outcome.committed.is_none());
            }
            assert_eq!(seed_quantity(&harness).await?, 2);
            let (pot_after, receipts, schedules): (serde_json::Value, i64, i64) = sqlx::query_as(
                "SELECT to_jsonb(i),
                        (SELECT count(*) FROM game_item_consume_transform_records),
                        (SELECT count(*) FROM game_spell_field_temporal_schedules)
                 FROM game_item_instances i WHERE item_instance_id=encode($1,'hex')::uuid",
            )
            .bind(minted.item_instance_id.as_slice())
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!((pot_after, receipts, schedules), (pot_before, 0, 0));
        }
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

async fn seed_quantity(harness: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(71).as_slice())
    .fetch_one(&harness.pool)
    .await?)
}

async fn committed_plant(harness: &Harness, preserve: bool) -> TestResult<Vec<u8>> {
    let key = if preserve {
        "oteryn:item.tibia.i14029"
    } else {
        "oteryn:item.tibia.i14031"
    };
    let rows: Vec<(Vec<u8>, i64, i64)> = sqlx::query_as(
        "SELECT uuid_send(i.item_instance_id),
                (SELECT count(*) FROM game_item_consume_transform_records),
                (SELECT count(*) FROM game_account_achievements
                 WHERE achievement_key='oteryn:achievement/preservationist')
         FROM game_item_instances i WHERE i.lifecycle=1 AND i.definition_production_key=$1",
    )
    .bind(key)
    .fetch_all(&harness.pool)
    .await?;
    let [(plant, receipts, grants)] = rows.as_slice() else {
        return Err(format!("expected one live plant, found {}", rows.len()).into());
    };
    assert_eq!((*receipts, *grants), (1, i64::from(preserve)));
    Ok(plant.clone())
}

async fn client_updates(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    seed_definition: std::num::NonZeroU32,
    pot_definition: std::num::NonZeroU32,
    plant_definition: std::num::NonZeroU32,
) -> TestResult {
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use oteryn_protocol_oteryn::{ServerAcceptedValue, encode_server_accepted};
    use oteryn_session::{read_frame, write_frame};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let (mut server, stream) = tokio::io::duplex(1 << 20);
    let recording = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let serving = async {
        let bootstrap = read_frame(&mut server).await?;
        assert_eq!(
            crate::foundation::decode_wire_envelope(&bootstrap)?.message_type(),
            crate::foundation::MessageType::ClientBootstrap
        );
        let accepted = encode_server_accepted(&ServerAcceptedValue {
            game_session_id: admitted.game_session_id,
            world_id: admitted.world_id,
            channel_id: admitted.channel_id,
            connection_generation: admitted.continuity.connection_generation,
            current_server_sequence: admitted.continuity.server_sequence,
            next_command_id: admitted.continuity.next_command_id,
            schema_revision: 1,
            selected_capabilities: admitted.continuity.selected_capabilities.as_slice(),
        })
        .map_err(debug)?;
        write_frame(&mut server, &accepted).await?;
        Ok::<_, Box<dyn std::error::Error>>(
            serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await,
        )
    };
    let driving = assert_client_planting(
        RecordingStream {
            stream,
            recording: recording.clone(),
        },
        seed_definition,
        pot_definition,
        plant_definition,
    );
    let (end, ()) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::select! {
            result = async { tokio::try_join!(serving, driving) } => result,
            result = super::item_craft_fixtures::maintain_ready(owner) => {
                result?;
                Err("ready driver ended".into())
            }
        }
    })
    .await??;
    assert!(
        matches!(
            end,
            ConnectionEnd::AdmittedThenDisconnected(_) | ConnectionEnd::AdmittedThenControlLost(_)
        ),
        "{end:?}"
    );
    let frames = std::mem::take(&mut *recording.borrow_mut());
    let (mut peer, replay) = tokio::io::duplex(1 << 20);
    let script = async {
        let _bootstrap = read_frame(&mut peer).await?;
        peer.write_all(&frames).await?;
        let mut sent = Vec::new();
        peer.read_to_end(&mut sent).await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(
            script,
            assert_client_planting(replay, seed_definition, pot_definition, plant_definition),
        )
    })
    .await??;
    Ok(())
}

async fn assert_client_planting(
    stream: impl oteryn_session::SessionStream,
    seed_definition: std::num::NonZeroU32,
    pot_definition: std::num::NonZeroU32,
    plant_definition: std::num::NonZeroU32,
) -> TestResult {
    use oteryn_session::{self as client, world_map};
    use std::time::Duration;

    let mut session = client::Session::admit(
        stream,
        client::Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: oteryn_protocol_oteryn::CharacterId::decode(&id(41)).map_err(debug)?,
            admission_material: b"committed fixture admission",
            client_build_id: "f-w19b-planting",
            supported_capabilities: client::CLIENT_SUPPORTED_CAPABILITIES,
            deadline: Duration::from_secs(10),
        },
    )
    .await?;
    let seed = session
        .inventory()
        .ok_or("inventory snapshot")?
        .entries
        .iter()
        .find(|entry| entry.item_definition_ref == seed_definition)
        .ok_or("selected seed stack")?;
    assert_eq!(seed.count.get(), 2);
    let seed_handle = seed.handle;
    let map = session.world_map_snapshot().ok_or("map snapshot")?;
    let (position, pot_handle) = map
        .tiles
        .iter()
        .find_map(|tile| {
            tile.items
                .iter()
                .find_map(|item| match (item.definition, item.origin) {
                    (
                        world_map::MapDefinition::Item(definition),
                        world_map::MapOrigin::Handle(handle),
                    ) if definition == pot_definition => Some((tile.position, handle)),
                    _ => None,
                })
        })
        .ok_or("materialized empty pot on native tile")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(seed_handle),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Item(pot_handle)),
        use_with_position: None,
    })
    .map_err(debug)?;
    let result = session.world_context_use(&payload).await?;
    assert_eq!(result.status, client::CommandStatus::Accepted);
    assert_eq!(
        oteryn_protocol_oteryn::world_object::decode_use_result(&result.payload).map_err(debug)?,
        UseDisposition::Committed,
    );
    let mut map_delta = false;
    let mut inventory_delta = false;
    while !map_delta || !inventory_delta {
        for event in session.wait_for_events(Duration::from_secs(10)).await? {
            match event {
                client::SessionEvent::WorldMap(delta) => {
                    map_delta |= delta
                        .value
                        .tiles
                        .iter()
                        .any(|tile| tile.position == position);
                }
                client::SessionEvent::Inventory(_) => inventory_delta = true,
                _ => {}
            }
        }
    }
    let inventory = session.inventory().ok_or("inventory after planting")?;
    let selected = inventory
        .entries
        .iter()
        .find(|entry| entry.handle == seed_handle)
        .ok_or("same selected seed stack after planting")?;
    assert_eq!(
        (selected.item_definition_ref, selected.count.get()),
        (seed_definition, 1)
    );
    let map = session.world_map_snapshot().ok_or("map after planting")?;
    let tile = map
        .tiles
        .iter()
        .find(|tile| tile.position == position)
        .ok_or("same native tile")?;
    assert_eq!(
        tile.items
            .iter()
            .filter(|item| { item.definition == world_map::MapDefinition::Item(plant_definition) })
            .count(),
        1
    );
    assert!(tile.items.iter().all(|item| {
        item.origin != world_map::MapOrigin::Handle(pot_handle)
            && item.definition != world_map::MapDefinition::Item(pot_definition)
    }));
    Ok::<_, Box<dyn std::error::Error>>(())
}

struct RecordingStream {
    stream: tokio::io::DuplexStream,
    recording: std::rc::Rc<std::cell::RefCell<Vec<u8>>>,
}

impl tokio::io::AsyncRead for RecordingStream {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buffer: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        let initial = buffer.filled().len();
        let result = std::pin::Pin::new(&mut self.stream).poll_read(cx, buffer);
        if matches!(result, std::task::Poll::Ready(Ok(()))) {
            self.recording
                .borrow_mut()
                .extend_from_slice(&buffer.filled()[initial..]);
        }
        result
    }
}

impl tokio::io::AsyncWrite for RecordingStream {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        bytes: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.stream).poll_write(cx, bytes)
    }

    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}
