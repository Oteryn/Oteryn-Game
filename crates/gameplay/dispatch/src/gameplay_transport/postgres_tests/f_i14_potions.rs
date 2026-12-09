use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::item_view::ItemKey;
use crate::spell::{Vocation, cast::CharacterCastFacts};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};
use std::time::Duration;

#[derive(Clone, Copy)]
enum Case {
    Vocation,
    Level,
    Cooldown,
    Endpoints,
    FoodLimit,
    StaleCustody,
    InvalidTarget,
    LastCharge,
    Overweight,
    Replay,
    Gourmet,
    RecordedWire,
}

#[test]
fn i14_wrong_vocation_cannot_spend_a_strong_health_potion() -> TestResult {
    potion_case(
        Case::Vocation,
        "i14_wrong_vocation_cannot_spend_a_strong_health_potion",
    )
}

#[test]
fn i14_below_level_cannot_spend_a_strong_health_potion() -> TestResult {
    potion_case(
        Case::Level,
        "i14_below_level_cannot_spend_a_strong_health_potion",
    )
}

#[test]
fn i14_potion_cooldown_preserves_vitals_and_the_second_dose() -> TestResult {
    potion_case(
        Case::Cooldown,
        "i14_potion_cooldown_preserves_vitals_and_the_second_dose",
    )
}

#[test]
fn i14_health_potion_restores_both_inclusive_endpoints_and_returns_flasks() -> TestResult {
    potion_case(
        Case::Endpoints,
        "i14_health_potion_restores_both_inclusive_endpoints_and_returns_flasks",
    )
}

#[test]
fn i14_food_that_would_reach_the_limit_preserves_the_serving_and_vitals() -> TestResult {
    potion_case(
        Case::FoodLimit,
        "i14_food_that_would_reach_the_limit_preserves_the_serving_and_vitals",
    )
}

#[test]
fn i14_stale_potion_handle_cannot_spend_an_item_outside_the_backpack() -> TestResult {
    potion_case(
        Case::StaleCustody,
        "i14_stale_potion_handle_cannot_spend_an_item_outside_the_backpack",
    )
}

#[test]
fn i14_invalid_potion_target_preserves_the_potion_and_vitals() -> TestResult {
    potion_case(
        Case::InvalidTarget,
        "i14_invalid_potion_target_preserves_the_potion_and_vitals",
    )
}

#[test]
fn i14_competing_flasks_fill_once_and_the_exhausted_keg_refuses() -> TestResult {
    potion_case(
        Case::LastCharge,
        "i14_competing_flasks_fill_once_and_the_exhausted_keg_refuses",
    )
}

#[test]
fn i14_keg_weight_refusal_preserves_ingredients_and_charges() -> TestResult {
    potion_case(
        Case::Overweight,
        "i14_keg_weight_refusal_preserves_ingredients_and_charges",
    )
}

#[test]
fn i14_lost_potion_reply_replays_after_resume_without_a_second_effect_or_award() -> TestResult {
    potion_case(
        Case::Replay,
        "i14_lost_potion_reply_replays_after_resume_without_a_second_effect_or_award",
    )
}

#[test]
fn i14_gourmet_health_restore_preserves_the_prior_haste_without_returning_a_flask() -> TestResult {
    potion_case(
        Case::Gourmet,
        "i14_gourmet_health_restore_preserves_the_prior_haste_without_returning_a_flask",
    )
}

#[test]
fn i14_server_wire_records_potion_vitals_flask_return_and_keg_charges() -> TestResult {
    potion_case(
        Case::RecordedWire,
        "i14_server_wire_records_potion_vitals_flask_return_and_keg_charges",
    )
}

fn potion_case(case: Case, name: &'static str) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async move |admin| {
                scenario(admin, case).await?;
                println!("POSTGRES_CASE_COMPLETED {name}");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "I14 potion scenario panicked")??;
    Ok(())
}

async fn scenario(admin: String, case: Case) -> TestResult {
    let harness = Harness::create_with_admission_seed(admin, "f_i14_potions", true, false).await?;
    let recovery_source = if matches!(case, Case::Replay) {
        let source = super::house_transfer_fixtures::RecoverySource::start(&harness).await?;
        super::house_transfer_fixtures::prepare_owned_session(&harness).await?;
        Some(source)
    } else {
        prepare_current_session(&harness).await?;
        None
    };
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, activation) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let generation = controller.active().ok_or("active generation")?;
    let mut room = activation.qualified_room().clone();
    let combat_cells = if matches!(case, Case::RecordedWire) {
        let fixture = Dependencies::new()?;
        let map = super::cyclopedia_fixtures::support::world(&fixture, generation)?;
        let cells = map.movement_cells(room.movement_cells()).map_err(debug)?;
        room = super::rust_lottery_fixtures::bundle_action_room(&room, &map, world, &cells)?;
        Some(cells)
    } else {
        None
    };
    let pin = if combat_cells.is_some() {
        let start = room.entry_start();
        crate::foundation::ChannelContentPin::from_activation(
            world,
            activation.activation_sequence(),
            activation.identity().server_artifact_digest(),
            activation.identity().client_artifact_digest(),
            room.frame_binding().digest(),
            room.map_revision_digest(),
            (start.x, start.y, start.floor),
        )
    } else {
        activation.into_channel_pin()
    };
    let deps = Dependencies::with_content(
        pin.clone(),
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    sqlx::query("INSERT INTO game_control_scope_grants(control_role,world_id,channel_id,operation) VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,NULL,$4,$5,$6)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.activation_sequence().to_string())
        .bind(pin.server_artifact_digest().as_slice()).bind(pin.client_artifact_digest().as_slice())
        .bind(pin.frame_binding_digest().as_slice()).execute(&harness.pool).await?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING")
        .bind(id(41).as_slice()).execute(&harness.pool).await?;
    let session = deps.admitted.game_session_id;
    let current = FreshAdmissionStore::from_root(harness.root.clone())
        .current_session_at(session)
        .await?
        .0;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
    let actor = deps.actor;
    let mut owner = deps.owner(&harness, &authority);
    owner.active_generation = Some(generation);
    if let Some(source) = &recovery_source {
        owner.evidence = &source.evidence;
    }
    owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&deps.room));
    if let Some(cells) = combat_cells.as_ref() {
        owner.movement_cells = cells.into();
    }
    owner.clock_origin = std::time::Instant::now()
        .checked_sub(Duration::from_secs(60))
        .ok_or("clock")?;
    let key = match case {
        Case::Vocation | Case::Level => "oteryn:item.tibia.i236",
        Case::FoodLimit => "oteryn:item.tibia.i3577",
        Case::LastCharge | Case::Overweight => "oteryn:item.tibia.i283",
        Case::Gourmet => "oteryn:item.tibia.i29412",
        Case::Cooldown
        | Case::Endpoints
        | Case::StaleCustody
        | Case::InvalidTarget
        | Case::Replay
        | Case::RecordedWire => "oteryn:item.tibia.i266",
    };
    let mut entries = if matches!(case, Case::RecordedWire) {
        vec![(key, 1), ("oteryn:item.tibia.i25903", 1)]
    } else {
        vec![(key, 3)]
    };
    if matches!(case, Case::LastCharge | Case::Overweight) {
        entries.extend([("oteryn:item.tibia.i25904", 1), (key, 2)]);
    }
    if matches!(case, Case::Gourmet) {
        entries.push(("oteryn:item.tibia.i29414", 1));
    }
    super::item_look_fixtures::seed_main_backpack(&harness, &entries).await?;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        let mut states = owner.states.spell_states.lock().await;
        states
            .initialize(
                &runtime,
                actor,
                session,
                CharacterCastFacts {
                    vocation: if matches!(case, Case::Vocation) {
                        Vocation::Sorcerer
                    } else {
                        Vocation::Knight
                    },
                    level: if matches!(case, Case::Level) { 49 } else { 50 },
                    max_health: 1000,
                    ..crate::gameplay_transport::actor_spell::tests::FACTS
                },
                (0, 0),
                owner.owner_now(),
            )
            .ok_or("spell state")?;
        states
            .get_mut(&runtime, actor, session)
            .ok_or("player")?
            .restore_saved_vitals(100, 0);
        if matches!(case, Case::FoodLimit) {
            states
                .apply_food(&runtime, actor, session, 1190, 1)
                .ok_or("seed regeneration")?;
        }
    }
    let use_item = async |command_id| {
        owner
            .use_item(
                actor,
                UseCommand {
                    game_session_id: session,
                    command_id,
                    item_fence: Some(fence),
                },
                ItemKey::Instance(id(71)),
            )
            .await
            .disposition
    };
    let snapshot = async || {
        let runtime = deps.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        states
            .read_owned_player_state_test_snapshot(&runtime, actor, session)
            .map(|state| {
                let vitals = state.vitals();
                let food = state
                    .conditions
                    .get(oteryn_gameplay_domain::domain::condition::ConflictKey::FoodRegeneration)
                    .and_then(|condition| condition.remaining_duration_ms(condition.started_at()));
                (vitals.health, vitals.mana, food)
            })
            .ok_or("player state")
    };
    let before = snapshot().await?;
    let (uses, flasks) = match case {
        Case::RecordedWire => {
            let mut admitted = deps.admitted;
            admitted.item_fence = Some(fence);
            record_wire(&owner, admitted, generation).await?;
            let charges: i32 = sqlx::query_scalar(
                "SELECT charges FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid",
            ).bind(id(72).as_slice()).fetch_one(&harness.pool).await?;
            assert_eq!(charges, 499);
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        Case::Replay => {
            use crate::gameplay_transport::capabilities::SelectedCapabilities;
            use crate::gameplay_transport::connection::{ControlLossResult, FirstEntryOutcome};
            use oteryn_protocol_oteryn::world_object::{
                COMMAND_TYPE_USE_INTENT, decode_use_result, encode_use_item_intent,
            };
            let mut lost = deps.admitted;
            lost.item_fence = Some(fence);
            lost.first_entry = FirstEntryOutcome::Positioned;
            lost.continuity.selected_capabilities =
                SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 12, 14, 15])
                    .ok_or("potion recovery capabilities")?;
            let key = oteryn_gameplay_progression::item_use_achievement::POTION_ADDICT.key;
            sqlx::query("INSERT INTO game_character_achievement_progress(character_id,achievement_key,progress) VALUES(encode($1,'hex')::uuid,$2,99999)")
                .bind(id(41).as_slice()).bind(key).execute(&harness.pool).await?;
            let wire = encode_use_item_intent(2_u64.try_into()?);
            let (stream, reference) = super::item_mutation_receipt::reserve(&owner, &lost, &wire)?;
            let command_id = reference.command_id().get();
            assert_eq!(use_item(command_id).await, UseDisposition::Committed);
            let after = snapshot().await?;
            assert!((225..=275).contains(&after.0));
            // Lose the client reply after the durable write and live effect are known.
            drop(stream);
            assert_eq!(
                owner
                    .lose_control_for_cause(lost, Duration::ZERO, None)
                    .await,
                ControlLossResult::Recorded
            );
            let (resumed, replay) = super::item_mutation_receipt::resume_replay_command(
                &owner,
                lost,
                reference,
                COMMAND_TYPE_USE_INTENT,
                &wire,
                lost.continuity.server_sequence,
            )
            .await?;
            assert_eq!(
                decode_use_result(&replay).map_err(debug)?,
                UseDisposition::Committed
            );
            assert_eq!(
                resumed.continuity.connection_generation,
                lost.continuity.connection_generation + 1
            );
            assert_eq!(snapshot().await?, after);
            let stale = owner
                .use_item(
                    actor,
                    UseCommand {
                        game_session_id: session,
                        command_id: resumed.continuity.next_command_id,
                        item_fence: Some(fence),
                    },
                    ItemKey::Instance(id(71)),
                )
                .await;
            assert_eq!(stale.disposition, UseDisposition::Rejected);
            assert_eq!(snapshot().await?, after);
            let progress: i64 = sqlx::query_scalar("SELECT progress::bigint FROM game_character_achievement_progress WHERE achievement_key=$1")
                .bind(key).fetch_one(&harness.pool).await?;
            assert_eq!(progress, 100_000);
            let grants: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_account_achievement_grant_requests WHERE account_id=encode($1,'hex')::uuid AND achievement_key=$2 AND source_kind='oteryn:item-use'",
            ).bind(id(40).as_slice()).bind(key).fetch_one(&harness.pool).await?;
            assert_eq!(grants, 1);
            (1, 1)
        }
        Case::Gourmet => {
            // Crystal 201189f8 data/scripts/actions/items/hireling_foods.lua:1-35,51-60.
            // Speed is +80 for 3,600 seconds. Carrion casserole restores 30% max HP.
            assert_eq!(use_item(1).await, UseDisposition::Committed);
            let haste = async || {
                let runtime = deps.runtime.lock().await;
                let states = owner.states.spell_states.lock().await;
                let state = states
                    .read_owned_player_state_test_snapshot(&runtime, actor, session)
                    .ok_or("gourmet state")?;
                let speed = state
                    .conditions
                    .get(oteryn_gameplay_domain::domain::condition::ConflictKey::Speed)
                    .ok_or("gourmet haste")?;
                Ok::<_, Box<dyn std::error::Error>>((
                    speed.started_at(),
                    speed.remaining_duration_ms(speed.started_at()),
                ))
            };
            let original_haste = haste().await?;
            assert_eq!(original_haste.1, Some(3_600_000));
            assert_eq!(snapshot().await?, before);
            assert_eq!(
                owner
                    .use_item(
                        actor,
                        UseCommand {
                            game_session_id: session,
                            command_id: 2,
                            item_fence: Some(fence)
                        },
                        ItemKey::Instance(id(72))
                    )
                    .await
                    .disposition,
                UseDisposition::Exhausted
            );

            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role = replica")
                .execute(&mut *tx)
                .await?;
            assert_eq!(sqlx::query("UPDATE game_hireling_gourmet_state SET cooldown_until=clock_timestamp() - interval '1 second' WHERE character_id=encode($1,'hex')::uuid")
                .bind(id(41).as_slice()).execute(&mut *tx).await?.rows_affected(), 1);
            tx.commit().await?;
            assert_eq!(
                owner
                    .use_item(
                        actor,
                        UseCommand {
                            game_session_id: session,
                            command_id: 3,
                            item_fence: Some(fence)
                        },
                        ItemKey::Instance(id(72))
                    )
                    .await
                    .disposition,
                UseDisposition::Committed
            );
            assert_eq!(snapshot().await?, (400, before.1, None));
            assert_eq!(haste().await?, original_haste);
            let retired: (i64, i16) = sqlx::query_as("SELECT quantity,lifecycle FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(72).as_slice()).fetch_one(&harness.pool).await?;
            assert_eq!(retired, (0, 2));
            (2, 0)
        }
        Case::LastCharge | Case::Overweight => {
            check_keg(
                &harness,
                &owner,
                actor,
                UseCommand {
                    game_session_id: session,
                    command_id: 1,
                    item_fence: Some(fence),
                },
                case,
            )
            .await?;
            assert_eq!(snapshot().await?, before);
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        Case::StaleCustody => {
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role = replica")
                .execute(&mut *tx)
                .await?;
            let deleted = sqlx::query("DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(71).as_slice()).execute(&mut *tx).await?;
            assert_eq!(deleted.rows_affected(), 1);
            tx.commit().await?;
            assert_eq!(use_item(1).await, UseDisposition::StaleState);
            assert_eq!(snapshot().await?, before);
            (0, 0)
        }
        Case::InvalidTarget => {
            use crate::gameplay_transport::capabilities::SelectedCapabilities;
            use crate::gameplay_transport::connection::FirstEntryOutcome;
            use oteryn_protocol_oteryn::world_object::{
                COMMAND_TYPE_USE_INTENT, UseIntent, UseTarget, decode_use_result,
                encode_item_use_intent,
            };
            use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
            let mut admitted = deps.admitted;
            admitted.item_fence = Some(fence);
            admitted.first_entry = FirstEntryOutcome::Positioned;
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 12, 14, 15])
                    .ok_or("item use capabilities")?;
            let payload = encode_item_use_intent(&UseIntent {
                target: UseTarget::Item(2_u64.try_into()?),
                use_with: Some(EntityRef {
                    identity: [0xff; 16],
                    generation: 1,
                }),
                use_with_map_item: None,
                use_with_position: None,
            })
            .map_err(debug)?;
            let (status, reply) = super::cyclopedia_fixtures::support::exchange(
                &owner,
                &mut admitted,
                1,
                COMMAND_TYPE_USE_INTENT,
                &payload,
            )
            .await?;
            assert_eq!(status, oteryn_protocol_oteryn::CommandStatus::Rejected);
            assert_eq!(
                decode_use_result(&reply).map_err(debug)?,
                UseDisposition::Rejected
            );
            assert_eq!(snapshot().await?, before);
            (0, 0)
        }
        Case::Vocation | Case::Level | Case::FoodLimit => {
            // Crystal 201189f8 data/scripts/actions/items/foods.lua:144-154
            // refuses a serving that brings remaining regeneration to 1,200 seconds.
            let expected = if matches!(case, Case::FoodLimit) {
                UseDisposition::Full
            } else {
                UseDisposition::RequirementNotMet
            };
            assert_eq!(use_item(1).await, expected);
            assert_eq!(snapshot().await?, before);
            (0, 0)
        }
        Case::Cooldown => {
            assert_eq!(use_item(1).await, UseDisposition::Committed);
            let after = snapshot().await?;
            assert!(after.0 > before.0);
            // Rewind the observed time inside the first use's cooldown window.
            // The owner sees the same clock source, including on a slow database.
            owner.clock_origin = std::time::Instant::now()
                .checked_sub(Duration::from_secs(60))
                .ok_or("clock")?;
            let second = owner
                .use_item(
                    actor,
                    UseCommand {
                        game_session_id: session,
                        command_id: 2,
                        item_fence: Some(fence),
                    },
                    ItemKey::Instance(id(71)),
                )
                .await;
            assert_eq!(second.disposition, UseDisposition::Exhausted);
            assert_eq!(snapshot().await?, after);
            (1, 1)
        }
        Case::Endpoints => {
            // Crystal 201189f8 data/scripts/actions/items/potions.lua:44-68.
            // Health potion 266 restores 125–175 HP and returns empty flask 285.
            let root = GameplayDecisionRoot::from_bytes(pin.server_artifact_digest());
            let endpoint_command = |start: u64, residue| {
                (start..start + 4096)
                    .find(|command_id| {
                        let digest = Sha256::new()
                            .chain_update(b"oteryn:item-use-occurrence:v1")
                            .chain_update(actor.placement_identity())
                            .chain_update(session.as_bytes())
                            .chain_update(command_id.to_be_bytes())
                            .finalize();
                        let mut occurrence = [0; 16];
                        occurrence.copy_from_slice(&digest[..16]);
                        deterministic_decision_u64(
                            &root,
                            DecisionOccurrenceId::from_bytes(occurrence),
                            "item.use.draw",
                            0,
                        )
                        .is_ok_and(|value| value % 51 == residue)
                    })
                    .ok_or("command that draws a potion endpoint")
            };
            let low = endpoint_command(1, 0)?;
            let high = endpoint_command(low + 1, 50)?;
            assert_eq!(use_item(low).await, UseDisposition::Committed);
            assert_eq!(snapshot().await?, (225, before.1, None));
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(Duration::from_secs(10))
                .ok_or("clock")?;
            let second = owner
                .use_item(
                    actor,
                    UseCommand {
                        game_session_id: session,
                        command_id: high,
                        item_fence: Some(fence),
                    },
                    ItemKey::Instance(id(71)),
                )
                .await;
            assert_eq!(second.disposition, UseDisposition::Committed);
            assert_eq!(snapshot().await?, (400, before.1, None));
            (2, 2)
        }
    };
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_use_records")
        .fetch_one(&harness.pool)
        .await?;
    assert_eq!(receipts, uses);
    let quantity: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid AND lifecycle=1")
        .bind(id(71).as_slice()).fetch_one(&harness.pool).await?;
    assert_eq!(
        quantity,
        if matches!(case, Case::Gourmet) {
            2
        } else {
            3 - uses
        }
    );
    let returned: i64 = sqlx::query_scalar("SELECT coalesce(sum(i.quantity),0)::bigint FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id) WHERE i.definition_production_key IN ('oteryn:item.tibia.i283','oteryn:item.tibia.i285') AND i.lifecycle=1 AND e.parent_item_instance_id=encode($1,'hex')::uuid")
        .bind(id(70).as_slice()).fetch_one(&harness.pool).await?;
    assert_eq!(returned, flasks);
    drop(owner);
    drop(authority);
    drop(seal);
    harness.cleanup().await
}

async fn check_keg(
    harness: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    command: UseCommand,
    case: Case,
) -> TestResult {
    use oteryn_protocol_oteryn::world_object::{MapUseTarget, UseIntent, UseTarget};

    // Crystal 201189f8 data/scripts/actions/objects/cask_and_kegs.lua:14,33-54
    // spends at most the remaining charges and removes the keg at zero.
    let last = matches!(case, Case::LastCharge);
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    let initial_charges: i32 = if last { 1 } else { 500 };
    sqlx::query("INSERT INTO game_item_timed_states(item_instance_id,charges,state_revision) VALUES(encode($1,'hex')::uuid,$2,1)")
        .bind(id(72).as_slice()).bind(initial_charges).execute(&mut *tx).await?;
    if !last {
        sqlx::query("INSERT INTO game_adm_g10_capacity(character_id,capacity_centi_ounces,build_occurrence_id) VALUES(encode($1,'hex')::uuid,0,encode($2,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(90).as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;

    let fill = async |command_id, handle, flask| {
        let intent = UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::new(handle).ok_or("flask handle")?),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Item(3_u64.try_into()?)),
            use_with_position: None,
        };
        let outcome = owner
            .use_dispenser_action(
                actor,
                UseCommand {
                    command_id,
                    ..command
                },
                intent,
                Some(ItemKey::Instance(id(flask))),
                Some(ItemKey::Instance(id(72))),
            )
            .await
            .map_err(|()| "dispenser did not settle")?;
        Ok::<_, Box<dyn std::error::Error>>(outcome.map(|outcome| outcome.disposition))
    };
    if last {
        let (first, second) = tokio::join!(fill(1, 2, 71), fill(2, 4, 73));
        let (winner, loser) = (Some(UseDisposition::Committed), None);
        assert!([(winner, loser), (loser, winner)].contains(&(first?, second?)));
        assert_eq!(
            fill(3, 4, 73).await?,
            None,
            "retired keg cannot accept another fill"
        );
        // The dispenser declines the retired instance, and the enclosing USE owner
        // emits the terminal refusal for the stale target.
        let rejected = owner
            .use_craft(
                actor,
                UseCommand {
                    command_id: 4,
                    ..command
                },
                UseIntent {
                    target: UseTarget::Item(4_u64.try_into()?),
                    use_with: None,
                    use_with_map_item: Some(MapUseTarget::Item(3_u64.try_into()?)),
                    use_with_position: None,
                },
                Some(ItemKey::Instance(id(73))),
                Some(ItemKey::Instance(id(72))),
            )
            .await
            .ok_or("retired keg must settle as a refusal")?;
        assert_eq!(rejected.disposition, UseDisposition::Rejected);
    } else {
        assert_eq!(fill(1, 2, 71).await?, Some(UseDisposition::NotPossible));
    }
    let inventory: (i64, i64, i16, i64) = sqlx::query_as(
        "SELECT (SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i283' AND lifecycle=1),
                (SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i236' AND lifecycle=1),
                (SELECT lifecycle FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid),
                (SELECT count(*) FROM game_item_consume_transform_records WHERE recipe='oteryn:dispenser.fill')",
    ).bind(id(72).as_slice()).fetch_one(&harness.pool).await?;
    assert_eq!(inventory, if last { (4, 1, 2, 1) } else { (5, 0, 1, 0) });
    let timed: (i32, String) = sqlx::query_as(
        "SELECT charges,state_revision::text FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid",
    ).bind(id(72).as_slice()).fetch_one(&harness.pool).await?;
    assert_eq!(timed, (initial_charges, "1".to_owned()));
    Ok(())
}

async fn record_wire(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: crate::gameplay_transport::connection::AdmittedSession,
    generation: &crate::content::ActiveGeneration,
) -> TestResult {
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use crate::gameplay_transport::connection::{FirstEntryOutcome, IDLE_LIVENESS, serve_admitted};
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_protocol_oteryn as wire;
    use tokio::io::AsyncWriteExt;
    use wire::actor_spell::{STATE_DOMAIN_ACTOR_VITALS, decode_actor_vitals};
    use wire::item_view::{
        STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory_with_equip_drop,
    };
    use wire::world_object::{self, MapUseTarget, UseIntent, UseTarget};

    const CAPS: &[u32] = &[4, 6, 11, 12, 15, 18, 39, 593];
    let index = generation
        .native_gameplay()
        .and_then(|native| native.item_index())
        .ok_or("item index")?;
    let definition = |key| {
        index
            .definition_ref("Item", key, "definition-r1")
            .ok_or("item definition")
    };
    let potion_ref = definition("oteryn:item.tibia.i266")?;
    let flask_ref = definition("oteryn:item.tibia.i285")?;
    let keg_ref = definition("oteryn:item.tibia.i25903")?;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), CAPS)
            .ok_or("wire capture capabilities")?;
    assert_eq!(admitted.continuity.selected_capabilities.as_slice(), CAPS);
    let (mut server, mut client) = tokio::io::duplex(64 * 1024);
    let serving = async move { serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await };
    let driving = async {
        let mut snapshot = Vec::new();
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = wire::decode_wire_envelope(&frame).map_err(debug)?;
            match envelope.message_type() {
                wire::MessageType::SnapshotChunk => {
                    let (_, bytes) =
                        wire::decode_snapshot_chunk_framing(envelope.payload()).map_err(debug)?;
                    snapshot.extend(bytes);
                }
                wire::MessageType::SnapshotCommit => break,
                _ => {}
            }
        }
        let domains = wire::decode_snapshot_body(&snapshot).map_err(debug)?;
        let snapshot_payload = |id| {
            domains
                .iter()
                .find(|domain| domain.domain_id == id)
                .map(|domain| domain.payload)
                .ok_or("capture snapshot domain")
        };
        let inventory_before = snapshot_payload(STATE_DOMAIN_CHARACTER_INVENTORY)?;
        let vitals_before = snapshot_payload(STATE_DOMAIN_ACTOR_VITALS)?;
        let inventory =
            decode_character_inventory_with_equip_drop(inventory_before, true).map_err(debug)?;
        let item = |reference| {
            inventory
                .entries
                .iter()
                .find(|entry| entry.item_definition_ref == reference)
                .map(|entry| entry.handle)
                .ok_or("capture snapshot item")
        };
        let potion = item(potion_ref)?;
        let keg = item(keg_ref)?;
        let (drink, drink_inventory, drink_vitals) = capture_use(
            &mut client,
            1,
            &world_object::encode_use_item_intent(potion),
            true,
        )
        .await?;
        let before = decode_actor_vitals(vitals_before).map_err(debug)?;
        let after = decode_actor_vitals(&drink_vitals).map_err(debug)?;
        assert!((125..=175).contains(&(after.health - before.health)));
        assert_eq!(before.mana, after.mana);
        let inventory =
            decode_character_inventory_with_equip_drop(&drink_inventory, true).map_err(debug)?;
        assert!(
            !inventory
                .entries
                .iter()
                .any(|entry| entry.item_definition_ref == potion_ref)
        );
        let flask = inventory
            .entries
            .iter()
            .find(|entry| entry.item_definition_ref == flask_ref)
            .ok_or("returned flask")?;
        assert_eq!(flask.count.get(), 1);
        let fill = world_object::encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(flask.handle),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Item(keg)),
            use_with_position: None,
        })
        .map_err(debug)?;
        let (refill, refill_inventory, _) = capture_use(&mut client, 2, &fill, false).await?;
        let inventory =
            decode_character_inventory_with_equip_drop(&refill_inventory, true).map_err(debug)?;
        assert!(
            !inventory
                .entries
                .iter()
                .any(|entry| entry.item_definition_ref == flask_ref)
        );
        assert_eq!(
            inventory
                .entries
                .iter()
                .find(|entry| entry.item_definition_ref == potion_ref)
                .ok_or("refilled potion")?
                .count
                .get(),
            1
        );
        let inspect =
            wire::timed_item::encode_timed_item_intent(wire::timed_item::TimedItemIntent {
                action: wire::timed_item::TimedAction::Inspect,
                target: keg,
                expected_revision: 0,
                npc: None,
            })
            .map_err(debug)?;
        write_capture_command(
            &mut client,
            3,
            wire::timed_item::COMMAND_TYPE_TIMED_ITEM_INTENT,
            &inspect,
        )
        .await?;
        let charges = loop {
            let frame = read_frame(&mut client).await?;
            let envelope = wire::decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == wire::MessageType::CommandResult {
                let result = wire::decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(result.command_id, 3);
                assert_eq!(result.status, wire::CommandStatus::Accepted);
                break result.payload.to_vec();
            }
        };
        let timed = wire::timed_item::decode_timed_item_result(&charges).map_err(debug)?;
        assert_eq!(timed.charges, Some(499));
        client.shutdown().await?;
        for (name, payload) in [
            ("INVENTORY_BEFORE", inventory_before),
            ("VITALS_BEFORE", vitals_before),
            ("DRINK_REPLY", &drink),
            ("DRINK_INVENTORY", &drink_inventory),
            ("DRINK_VITALS", &drink_vitals),
            ("REFILL_REPLY", &refill),
            ("REFILL_INVENTORY", &refill_inventory),
            ("CHARGES_REPLY", &charges),
        ] {
            println!("I14_WIRE_CAPTURE {name} {payload:?}");
        }
        println!("I14_WIRE_CAPTURE_FACTS {potion_ref} {flask_ref} {keg_ref} {before:?} {after:?}");
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, result) = tokio::time::timeout(
        Duration::from_secs(30),
        super::fixture::join_two(serving, driving),
    )
    .await?;
    result.map_err(|error| format!("I14 capture transport ended {end:?}: {error}").into())
}

async fn write_capture_command(
    client: &mut tokio::io::DuplexStream,
    command_id: u64,
    command_type: u32,
    payload: &[u8],
) -> TestResult {
    use oteryn_protocol_oteryn::{ClientCommandValue, encode_client_command};
    let command = encode_client_command(
        1,
        &ClientCommandValue {
            command_id,
            command_type,
            payload,
        },
    )
    .map_err(debug)?;
    crate::gameplay_transport::tcp_tls::write_frame(client, &command).await?;
    Ok(())
}

async fn capture_use(
    client: &mut tokio::io::DuplexStream,
    command_id: u64,
    payload: &[u8],
    expect_vitals: bool,
) -> TestResult<(Vec<u8>, Vec<u8>, Vec<u8>)> {
    use crate::gameplay_transport::tcp_tls::read_frame;
    use oteryn_protocol_oteryn as wire;
    use wire::world_object::{COMMAND_TYPE_USE_INTENT, decode_use_result_with_utterance};
    write_capture_command(client, command_id, COMMAND_TYPE_USE_INTENT, payload).await?;
    let (mut reply, mut inventory, mut vitals) = (Vec::new(), Vec::new(), Vec::new());
    while reply.is_empty() || inventory.is_empty() || (expect_vitals && vitals.is_empty()) {
        let frame = read_frame(client).await?;
        let envelope = wire::decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            wire::MessageType::CommandResult => {
                let result = wire::decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(result.command_id, command_id);
                assert_eq!(result.status, wire::CommandStatus::Accepted);
                assert_eq!(
                    decode_use_result_with_utterance(result.payload)
                        .map_err(debug)?
                        .0,
                    UseDisposition::Committed
                );
                reply = result.payload.to_vec();
            }
            wire::MessageType::StateDelta => {
                let delta = wire::decode_state_delta(envelope.payload()).map_err(debug)?;
                match delta.domain_id {
                    wire::item_view::STATE_DOMAIN_CHARACTER_INVENTORY => {
                        inventory = delta.payload.to_vec()
                    }
                    wire::actor_spell::STATE_DOMAIN_ACTOR_VITALS => vitals = delta.payload.to_vec(),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    Ok((reply, inventory, vitals))
}
