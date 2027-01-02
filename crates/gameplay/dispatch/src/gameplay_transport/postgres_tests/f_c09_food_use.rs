use super::*;
use crate::domain::condition::ConflictKey;
use crate::gameplay_transport::connection::{
    ConnectionIdentifiers, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
    LogoutReply, ResumeAttempt, UseCommand,
};
use crate::gameplay_transport::item_use::item_use_postgres_tests::wire_dispatch;
use crate::gameplay_transport::item_view::ItemKey;
use crate::gameplay_transport::spell_character_facts::{CastFactsLoad, load_character_cast_facts};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, decode_use_result, encode_item_use_intent,
};
use oteryn_protocol_oteryn::{
    CommandStatus, MessageType, decode_command_result, decode_wire_envelope,
};
use std::sync::atomic::Ordering;
use std::time::Duration;

#[derive(Clone, Copy)]
enum Case {
    Refusals,
    EatAndReadmit,
    StaleGeneration,
    FullZeroUnit,
    PassesOfOneUse,
}

#[test]
fn f_c09_food_use_refuses_full_missing_unsupported_and_stale_sources() -> TestResult {
    run_case(
        Case::Refusals,
        "f_c09_food_use_refuses_full_missing_unsupported_and_stale_sources",
    )
}

#[test]
fn f_c09_food_use_replay_preserves_one_serving_and_readmission_restores_vitals() -> TestResult {
    run_case(
        Case::EatAndReadmit,
        "f_c09_food_use_replay_preserves_one_serving_and_readmission_restores_vitals",
    )
}

#[test]
fn f_c09_old_generation_cannot_consume_food() -> TestResult {
    run_case(
        Case::StaleGeneration,
        "f_c09_old_generation_cannot_consume_food",
    )
}

#[test]
fn f_c09_zero_unit_food_is_refused_when_full() -> TestResult {
    run_case(Case::FullZeroUnit, "f_c09_zero_unit_food_is_refused_when_full")
}

/// The owners of a carried USE share one read, and the meal itself is the second pass.
#[test]
fn f_c09_one_plain_use_makes_two_passes() -> TestResult {
    run_case(
        Case::PassesOfOneUse,
        "f_c09_one_plain_use_makes_two_passes",
    )
}

fn run_case(case: Case, name: &'static str) -> TestResult {
    let Some(admin) = crate::bestiary_postgres_harness::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let rt =
                crate::bestiary_postgres_harness::runtime().map_err(|error| error.to_string())?;
            rt.block_on(async {
                let h =
                    Harness::create_with_admission_seed(admin, "f_c09_food", true, false).await?;
                let result = Box::pin(exercise(&h, case)).await;
                let cleanup = h.cleanup().await;
                result?;
                cleanup?;
                println!("POSTGRES_CASE_COMPLETED {name}");
                Ok::<_, Box<dyn std::error::Error>>(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "C09 food USE thread panicked")??;
    Ok(())
}

/// The soul core, converter and catalyst owners, asked with a food that is none of theirs.
async fn passes_of_owners_with_a_target(
    owner: &mut crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    [unasked, admitted]: [UseCommand; 2],
    handle: oteryn_protocol_oteryn::item_view::ItemHandle,
) -> TestResult {
    use crate::durability::observe_passes;
    use crate::gameplay_transport::weapon_proficiency::ProductionProficiencyCatalogue;
    use crate::gameplay_transport::weapon_proficiency_select::catalyst::use_catalyst;
    use crate::gameplay_transport::{WriteState, with_command_write};
    let food = ItemKey::Instance(id(71));
    let intent = UseIntent {
        target: UseTarget::Item(handle),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Item(handle)),
        use_with_position: None,
    };
    let catalogue = ProductionProficiencyCatalogue::embedded().ok_or("catalogue")?;
    let before = owner.proficiency_catalogue.replace(catalogue);
    for (command, admit, expected) in [
        // Without an answer from the admission: the soul core question and one inventory.
        (unasked, false, 2),
        // The admission answered for all three.
        (admitted, true, 0),
    ] {
        let owner = &*owner;
        let ((asked, _), _) = observe_passes(with_command_write(
            WriteState::not_issued(),
            Box::pin(async {
                if admit {
                    owner
                        .admit_carried_use(command, Some(food))
                        .await
                        .map_err(debug)?;
                }
                let (declined, passes) = observe_passes(Box::pin(async {
                    let core = owner
                        .use_soul_core(actor, command, &intent, Some(food), Some(food))
                        .await;
                    let converter = owner.use_gold_converter(actor, command, food, food).await;
                    let catalyst = use_catalyst(owner, actor, command, food, food).await;
                    matches!(core, Ok(None)) && converter.is_none() && catalyst.is_none()
                }))
                .await;
                assert!(declined, "food belongs to no owner with a target");
                Ok::<_, Box<dyn std::error::Error>>(passes)
            }),
        ))
        .await;
        assert_eq!(asked?, expected, "admitted: {admit}");
    }
    owner.proficiency_catalogue = before;
    Ok(())
}

async fn exercise(h: &Harness, case: Case) -> TestResult {
    const FISH: &str = "oteryn:item.tibia.i3578";
    const ZERO_UNIT: &str = "oteryn:item.tibia.i15795";
    const PEAR: &str = "oteryn:item.tibia.i3584";
    const SWORD: &str = "oteryn:item.tibia.i3264";

    use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
    let recovery = if matches!(case, Case::EatAndReadmit) {
        let recovery = RecoverySource::start(h).await?;
        prepare_owned_session(h).await?;
        Some(recovery)
    } else {
        prepare_current_session(h).await?;
        None
    };
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let generation = controller.active().ok_or("active generation")?;
    let index = generation
        .native_gameplay()
        .ok_or("native gameplay")?
        .item_index()
        .ok_or("item index")?;
    let room = pin.qualified_room().clone();
    let frame = room.frame_binding().digest();
    let channel_pin = pin.into_channel_pin();
    let deps = Dependencies::with_content(
        channel_pin.clone(),
        room.clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
    if !matches!(case, Case::EatAndReadmit) {
        deps.initialize(&owner).await;
    }
    let mut admitted = deps.admitted;
    let session = admitted.game_session_id;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(session)
        .await?
        .0;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        super::receipt_all_use_fixtures::select_capabilities(
            super::receipt_all_use_fixtures::Case::Food,
        )
        .ok_or("food capabilities")?;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(deps.actor, session, current.current_character_lease())
            .map_err(debug)?;
    }
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice()).bind(generation.identity().client_artifact_digest().as_slice()).bind(frame.as_slice()).execute(&h.pool).await?;
    let stock = if matches!(case, Case::FullZeroUnit) {
        [(ZERO_UNIT, 2), (SWORD, 1)]
    } else {
        [(FISH, 2), (SWORD, 1)]
    };
    super::item_look_fixtures::seed_main_backpack(h, &stock).await?;

    let fish = index
        .definition_ref("Item", FISH, index.revision(FISH).ok_or("revision")?)
        .ok_or("fish definition")?;
    match case {
        Case::EatAndReadmit => {
            let fence = admitted.item_fence.ok_or("old fence")?;
            let facts =
                match load_character_cast_facts(&h.root, &authority, fence.character_id).await {
                    CastFactsLoad::NoVocation { facts, .. }
                    | CastFactsLoad::Ready { facts, .. } => facts,
                    CastFactsLoad::Unavailable => return Err("durable character facts".into()),
                };
            assert_eq!(facts.vocation, crate::spell::Vocation::None);
            let monk = owner
                .load_monk_state(fence.character_id)
                .await
                .ok_or("monk checkpoint")?;
            {
                let runtime = deps.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                states
                    .initialize(
                        &runtime,
                        deps.actor,
                        session,
                        facts,
                        monk,
                        owner.owner_now(),
                    )
                    .ok_or("actor state")?;
                states
                    .get_mut(&runtime, deps.actor, session)
                    .ok_or("actor state")?
                    .restore_saved_vitals(100, 0);
            }
            // The seeded actor bypassed first-entry admission, so register the
            // same last-position owner that normally checkpoints vitals at logout.
            let gameplay_fence = crate::gameplay_transport::character_gameplay_fence::current(
                &owner, session, false,
            )
            .await
            .ok_or("initial gameplay fence")?;
            assert!(owner.track_restored(
                session,
                deps.actor,
                &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
                gameplay_fence,
            ));
            let payload = hotkey(fish)?;
            let ordinal = admitted.continuity.next_command_id;
            let (retained, lost_reply) =
                wire_dispatch::exchange_retained(&owner, admitted, [(ordinal, &payload)]).await?;
            // Drop the outgoing buffer before the reconnecting client applies its reply.
            drop(lost_reply);
            assert_inventory(h, 1, 1).await?;
            let start = {
                let runtime = deps.runtime.lock().await;
                let states = owner.states.spell_states.lock().await;
                let state = states
                    .get(&runtime, deps.actor, session)
                    .ok_or("fed actor")?;
                let food = state
                    .conditions
                    .get(ConflictKey::FoodRegeneration)
                    .ok_or("food timer")?;
                // https://tibia.fandom.com/wiki/Fish
                assert_eq!(food.remaining_duration_ms(food.started_at()), Some(144_000));
                food.started_at()
            };
            owner
                .states
                .test_owner_time
                .store(start + 1, Ordering::Relaxed);
            assert_eq!(
                owner.lose_control(retained, Duration::ZERO, None).await,
                ControlLossResult::Recorded,
            );
            let token = RecoverySource::token(2)?;
            let resumed = Box::pin(
                owner.resume(ResumeAttempt {
                    game_session_id: session,
                    recovery_material: token.as_bytes(),
                    transport: crate::foundation::AuthenticatedTransportRefV1::decode(&[2; 16])
                        .map_err(debug)?,
                    last_applied_server_sequence: admitted.continuity.server_sequence,
                    supported_capabilities: admitted.continuity.selected_capabilities.as_slice(),
                }),
            )
            .await
            .map_err(debug)?;
            assert_eq!(resumed.continuity.connection_generation, 2);
            assert_eq!(resumed.game_session_id, session);
            let (retained, status, result, replayed_intent) =
                Box::pin(super::special_potions_fixtures::exchange(
                    &owner, resumed, ordinal, &payload, None, None,
                ))
                .await?;
            assert_eq!(replayed_intent, payload);
            assert_eq!(status, CommandStatus::DuplicateReplay);
            assert_eq!(
                decode_use_result(&result).map_err(debug)?,
                UseDisposition::Committed
            );
            {
                let runtime = deps.runtime.lock().await;
                let states = owner.states.spell_states.lock().await;
                let state = states
                    .get(&runtime, deps.actor, session)
                    .ok_or("resumed actor")?;
                assert_eq!((state.vitals().health, state.vitals().mana), (100, 0));
                let food = state
                    .conditions
                    .get(ConflictKey::FoodRegeneration)
                    .ok_or("resumed food")?;
                assert_eq!(food.started_at(), start);
                assert_eq!(food.remaining_duration_ms(start), Some(144_000));
            }
            assert_inventory(h, 1, 1).await?;
            for (second, expected) in [
                (1, (100, 0)),
                (2, (100, 0)),
                (3, (101, 0)),
                (4, (101, 0)),
                (5, (101, 2)),
                (6, (102, 2)),
            ] {
                let now = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(
                    start + second * 1_000_000,
                );
                owner
                    .states
                    .test_owner_time
                    .store(now.get() + 1, Ordering::Relaxed);
                let mut runtime = deps.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                let _ = states.tick_in_environment(
                    &mut runtime,
                    room.movement_cells(),
                    deps.actor,
                    session,
                    now,
                );
                let state = states
                    .get(&runtime, deps.actor, session)
                    .ok_or("regenerated actor")?;
                assert_eq!(
                    (state.vitals().health, state.vitals().mana),
                    expected,
                    "second {second}"
                );
                assert_eq!(
                    state.bed_rest_snapshot(now.get())[1],
                    144_000 - u32::try_from(second)? * 1000
                );
            }
            assert_eq!(
                owner.logout_session(retained).await,
                LogoutReply::Result(oteryn_protocol_oteryn::logout::LogoutResult::Accepted),
            );

            let (health, mana, rest): (i32, i32, Vec<i32>) = sqlx::query_as(
                "SELECT health, mana, rest FROM game_character_last_positions WHERE character_id = encode($1, 'hex')::uuid",
            )
            .bind(id(41).as_slice())
            .fetch_one(&h.pool)
            .await?;
            assert_eq!((health, mana), (102, 2));
            assert_eq!(rest[1..], [138_000, 0, 1000]);

            let fresh_deps = Dependencies::with_content(
                channel_pin,
                room.clone(),
                crate::spell::cast::v1_spell_book().map_err(debug)?,
            )?;
            let mut fresh_owner = fresh_deps.owner(h, &authority);
            fresh_owner.active_generation = Some(generation);
            fresh_owner.evidence = &recovery.as_ref().ok_or("recovery source")?.evidence;
            fresh_owner
                .states
                .test_owner_time
                .store(1_000_001, Ordering::Relaxed);
            let token = RecoverySource::fresh_token(91)?;
            let frame = oteryn_protocol_oteryn::encode_client_bootstrap(
                &oteryn_protocol_oteryn::ClientBootstrapValue {
                    schema_revision: 1,
                    character_id: crate::foundation::CharacterId::decode(
                        fence.character_id.as_bytes(),
                    )
                    .map_err(debug)?,
                    admission_material: token.as_bytes(),
                    client_build_id: "f-c09-food",
                    supported_capabilities: &[],
                },
            )
            .map_err(debug)?;
            let (mut server, _client) = tokio::io::duplex(1 << 20);
            let fresh = Box::pin(crate::gameplay_transport::connection::admit_frame(
                &mut server,
                &frame,
                &fresh_owner,
                &FreshIds,
            ))
            .await
            .map_err(debug)?;
            assert_ne!(fresh.game_session_id, session);
            assert!(
                fresh
                    .item_fence
                    .ok_or("fresh fence")?
                    .character_lease_generation
                    > fence.character_lease_generation
            );
            assert_inventory(h, 1, 1).await?;
            let runtime = fresh_deps.runtime.lock().await;
            let states = fresh_owner.states.spell_states.lock().await;
            let state = states
                .get(
                    &runtime,
                    fresh.runtime_actor.ok_or("fresh actor")?,
                    fresh.game_session_id,
                )
                .ok_or("restored state")?;
            assert_eq!((state.vitals().health, state.vitals().mana), (102, 2));
            assert_eq!(
                state.bed_rest_snapshot(fresh_owner.owner_now().get())[1..],
                [138_000, 0, 1000]
            );
            return Ok(());
        }
        Case::StaleGeneration => {
            let fence = admitted.item_fence.ok_or("old fence")?;
            set_receipt_replay_generation(&h.pool, fence, 2).await?;
            let refusal = owner
                .use_item_definition(
                    deps.actor,
                    UseCommand {
                        game_session_id: session,
                        command_id: admitted.continuity.next_command_id,
                        item_fence: Some(fence),
                    },
                    fish,
                )
                .await;
            assert_eq!(refusal.disposition, UseDisposition::Rejected);
            assert_inventory(h, 2, 0).await?;
            let runtime = deps.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            assert!(
                states
                    .get(&runtime, deps.actor, session)
                    .ok_or("actor state")?
                    .conditions
                    .get(ConflictKey::FoodRegeneration)
                    .is_none()
            );
            return Ok(());
        }
        Case::PassesOfOneUse => {
            let key = ItemKey::Instance(id(71));
            let handle = oteryn_protocol_oteryn::item_view::ItemHandle::new(1).ok_or("handle")?;
            let intent = UseIntent {
                target: UseTarget::Item(handle),
                use_with: None,
                use_with_map_item: None,
                use_with_position: None,
            };
            let command = |offset| UseCommand {
                game_session_id: session,
                command_id: admitted.continuity.next_command_id + offset,
                item_fence: admitted.item_fence,
            };
            passes_of_owners_with_a_target(
                &mut owner,
                deps.actor,
                [command(2), command(3)],
                handle,
            )
            .await?;
            let owners = |command| {
                owner.use_event_item(deps.actor, command, intent.clone(), Some(key), true)
            };
            // Outside a command attempt nothing is handed on: each owner reads for itself.
            let (declined, cold) =
                crate::durability::observe_passes(Box::pin(owners(command(0)))).await;
            assert!(declined.map_err(debug)?.is_none(), "food belongs to no event owner");
            assert!(cold > 10, "the cold control made {cold} passes");
            let (((eaten, owned), _), used) = crate::durability::observe_passes(
                crate::gameplay_transport::with_command_write(
                    crate::gameplay_transport::WriteState::not_issued(),
                    async {
                        let command = command(1);
                        let (declined, owned) =
                            crate::durability::observe_passes(owners(command)).await;
                        let eaten = match declined {
                            Ok(None) => {
                                owner
                                    .complete_carried_use(deps.actor, command, key, Some(handle))
                                    .await
                            }
                            _ => None,
                        };
                        (eaten, owned)
                    },
                ),
            )
            .await;
            assert_eq!(eaten.ok_or("eaten")?.disposition, UseDisposition::Committed);
            assert_eq!(owned, 1, "all event owners together");
            assert_eq!(used, 1, "the meal, which reads no inventory again");
            return assert_inventory(h, 1, 1).await;
        }
        Case::FullZeroUnit => {
            {
                let runtime = deps.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                let state = states.get_mut(&runtime, deps.actor, session).ok_or("state")?;
                *state = state.after_food(1_201, owner.owner_now().get() / 1000).ok_or("full food")?;
            }
            let wanted = index.definition_ref("Item", ZERO_UNIT, index.revision(ZERO_UNIT).ok_or("revision")?)
                .ok_or("zero-unit food definition")?;
            let command_id = admitted.continuity.next_command_id;
            let payload = hotkey(wanted)?;
            let (_, output) =
                wire_dispatch::exchange_retained(&owner, admitted, [(command_id, &payload)]).await?;
            assert_eq!(use_replies(&output)?, [(command_id, CommandStatus::Accepted, UseDisposition::Full)]);
            return assert_inventory(h, 2, 0).await;
        }
        Case::Refusals => {}
    }

    let initial_food = {
        let runtime = deps.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let state = states
            .get_mut(&runtime, deps.actor, session)
            .ok_or("state")?;
        *state = state
            .after_food(1199, owner.owner_now().get() / 1000)
            .ok_or("near-cap food")?;
        state
            .conditions
            .get(ConflictKey::FoodRegeneration)
            .cloned()
            .ok_or("food condition")?
    };
    for (key, expected) in [
        (FISH, UseDisposition::Full),
        (PEAR, UseDisposition::NothingToUse),
        (SWORD, UseDisposition::NothingToUse),
    ] {
        let wanted = index
            .definition_ref("Item", key, index.revision(key).ok_or("revision")?)
            .ok_or("item definition")?;
        let command_id = admitted.continuity.next_command_id;
        let payload = hotkey(wanted)?;
        let (retained, output) =
            wire_dispatch::exchange_retained(&owner, admitted, [(command_id, &payload)]).await?;
        assert_eq!(
            use_replies(&output)?,
            [(command_id, CommandStatus::Accepted, expected)],
            "{key}"
        );
        admitted = retained;
        assert_inventory(h, 2, 0).await?;
        let runtime = deps.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        assert_eq!(
            states
                .get(&runtime, deps.actor, session)
                .ok_or("state")?
                .conditions
                .get(ConflictKey::FoodRegeneration),
            Some(&initial_food),
        );
    }
    // Simulate the source leaving carried custody after its instance was selected.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    let removed = sqlx::query(
        "DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(71).as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(removed.rows_affected(), 1);
    tx.commit().await?;
    let disposition = owner
        .use_backpack_item(
            deps.actor,
            UseCommand {
                game_session_id: session,
                command_id: admitted.continuity.next_command_id,
                item_fence: admitted.item_fence,
            },
            ItemKey::Instance(id(71)),
        )
        .await
        .disposition;
    assert_eq!(disposition, UseDisposition::StaleState);
    assert_inventory(h, 2, 0).await?;
    let runtime = deps.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    assert_eq!(
        states
            .get(&runtime, deps.actor, session)
            .ok_or("state")?
            .conditions
            .get(ConflictKey::FoodRegeneration),
        Some(&initial_food),
    );
    Ok(())
}

fn hotkey(definition: std::num::NonZeroU32) -> TestResult<Vec<u8>> {
    encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(definition),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)
}

fn use_replies(mut cursor: &[u8]) -> TestResult<Vec<(u64, CommandStatus, UseDisposition)>> {
    let mut replies = Vec::new();
    while !cursor.is_empty() {
        let len = u32::from_be_bytes(cursor[..4].try_into()?) as usize;
        let frame = decode_wire_envelope(&cursor[4..4 + len])?;
        if frame.message_type() == MessageType::CommandResult {
            let reply = decode_command_result(frame.payload())?;
            replies.push((
                reply.command_id,
                reply.status,
                decode_use_result(reply.payload).map_err(debug)?,
            ));
        }
        cursor = &cursor[4 + len..];
    }
    Ok(replies)
}

async fn assert_inventory(h: &Harness, fish: i64, receipts: i64) -> TestResult {
    let quantities: Vec<i64> = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id IN (encode($1,'hex')::uuid,encode($2,'hex')::uuid) ORDER BY item_instance_id")
        .bind(id(71).as_slice()).bind(id(72).as_slice()).fetch_all(&h.pool).await?;
    assert_eq!(quantities, [fish, 1]);
    let records: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_use_records")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(records, receipts);
    Ok(())
}

struct FreshIds;

impl ConnectionIdentifiers for FreshIds {
    fn game_session_id(&self) -> Option<GameSessionId> {
        GameSessionId::decode(&id(91)).ok()
    }

    fn transport_ref(&self) -> Option<crate::foundation::AuthenticatedTransportRefV1> {
        crate::foundation::AuthenticatedTransportRefV1::decode(&[91; 16]).ok()
    }
}

mod regeneration_vectors {
    use super::TestResult;
    use crate::domain::condition::ConflictKey;
    use crate::spell::Vocation;
    use crate::spell::actor_conditions::{eat_food, tick};
    use crate::spell::cast::{CharacterCastFacts, PlayerSpellState};
    use oteryn_gameplay_foundation::foundation::condition::TickFacts;

    fn player(vocation: Vocation) -> TestResult<PlayerSpellState> {
        let mut state = PlayerSpellState::new(
            CharacterCastFacts {
                vocation,
                level: 100,
                magic_level: 10,
                max_health: 1000,
                max_mana: 500,
                max_soul: 100,
            },
            0,
            0,
        )
        .ok_or("player")?;
        state.restore_saved_vitals(100, 100);
        Ok(state)
    }

    #[test]
    fn f_c09_vocation_tiers_credit_exact_fed_and_hungry_pulses() -> TestResult {
        // https://tibia.fandom.com/wiki/Regeneration documents the vocation and promotion
        // floors. Oteryn's percentage credits and 3/5 s fed, 4/6 s hungry periods are
        // REGEN-PCT-4 and FOOD-REGEN-1. These goldens use 1,000 max HP and 500 max MP.
        use Vocation::*;
        for (vocation, active, lapsed) in [
            (None, (1000_u32, 2000_u32), (1000_u32, 2000_u32)),
            (Druid, (800, 2000), (800, 2000)),
            (ElderDruid, (1000, 3000), (800, 2000)),
            (Sorcerer, (800, 2000), (800, 2000)),
            (MasterSorcerer, (1000, 3000), (800, 2000)),
            (Knight, (1000, 1000), (1000, 1000)),
            (EliteKnight, (1500, 1000), (1000, 1000)),
            (Paladin, (800, 1500), (800, 1500)),
            (RoyalPaladin, (1000, 2000), (800, 1500)),
            (Monk, (800, 1500), (800, 1500)),
            (ExaltedMonk, (1000, 2000), (800, 1500)),
        ] {
            for (premium, (hp, mp)) in [(true, active), (false, lapsed)] {
                let mut state = player(vocation)?;
                if premium {
                    state
                        .apply_owner_premium_transition(true, Some(u64::MAX))
                        .map_err(super::debug)?;
                }
                eat_food(&mut state, 6, 0).map_err(super::debug)?;
                for (second, (hp_pulses, mp_pulses)) in [
                    (0, 0),
                    (0, 0),
                    (1, 0),
                    (1, 0),
                    (1, 1),
                    (2, 1),
                    (2, 1),
                    (2, 1),
                    (2, 1),
                    (3, 1),
                    (3, 2),
                    (3, 2),
                    (3, 2),
                    (4, 2),
                    (4, 2),
                    (4, 2),
                    (4, 3),
                    (5, 3),
                ]
                .into_iter()
                .enumerate()
                {
                    let second = second as u64 + 1;
                    tick(&mut state, second * 1000, TickFacts::default()).map_err(super::debug)?;
                    let vitals = state.vitals();
                    // The two fed pulses each have a one-point floor. Hungry
                    // pulses keep the vocation floor and the fractional carry.
                    let fed_pulses = hp_pulses.min(2);
                    let health = fed_pulses * hp.max(1000) + (hp_pulses - fed_pulses) * hp;
                    assert_eq!(
                        (vitals.health, vitals.mana),
                        (100 + health / 1000, 100 + mp_pulses * mp / 1000),
                        "{vocation:?} premium={premium}, second {second}",
                    );
                    assert_eq!(
                        state
                            .conditions
                            .active_at(ConflictKey::FoodRegeneration, second * 1_000_000)
                            .is_some(),
                        second < 6,
                        "{vocation:?} food expiry at second {second}",
                    );
                }
            }
        }
        Ok(())
    }

    #[test]
    fn f_c09_rest_doubles_rounded_food_credits_and_preserves_expiry() -> TestResult {
        // https://tibia.fandom.com/wiki/Daily_Reward_System#Reward_Streak
        // Tier six doubles both pools. Oteryn applies the multiplier after the ordinary
        // pulse rounds, so Elite Knight's 1.5 HP pays 2 HP then 4 HP.
        let mut state = player(Vocation::EliteKnight)?;
        state
            .apply_owner_premium_transition(true, Some(u64::MAX))
            .map_err(super::debug)?;
        state.set_resting_streak(6);
        eat_food(&mut state, 3, 0).map_err(super::debug)?;
        eat_food(&mut state, 3, 0).map_err(super::debug)?;
        let pz = TickFacts {
            in_protection_zone: true,
            ..TickFacts::default()
        };
        for (second, expected) in [
            (100, 100),
            (100, 100),
            (102, 100),
            (102, 100),
            (102, 102),
            (106, 102),
            (106, 102),
            (106, 102),
            (106, 102),
            (108, 102),
            (108, 104),
        ]
        .into_iter()
        .enumerate()
        {
            let second = second as u64 + 1;
            tick(&mut state, second * 1000, pz).map_err(super::debug)?;
            let vitals = state.vitals();
            assert_eq!((vitals.health, vitals.mana), expected, "second {second}");
            assert_eq!(
                state
                    .conditions
                    .active_at(ConflictKey::FoodRegeneration, second * 1_000_000)
                    .is_some(),
                second < 6
            );
        }
        Ok(())
    }

    #[test]
    fn f_c09_food_extends_to_one_second_below_cap_and_refuses_the_cap() -> TestResult {
        // https://tibia.fandom.com/wiki/Regeneration records the 20-minute stomach limit.
        // FOOD-REGEN-1 refuses a serving that reaches the limit.
        let mut state = player(Vocation::Knight)?;
        eat_food(&mut state, 1198, 0).map_err(super::debug)?;
        eat_food(&mut state, 1, 0).map_err(super::debug)?;
        assert_eq!(state.bed_rest_snapshot(0)[1], 1_199_000);
        let below_cap = state.clone();
        assert!(eat_food(&mut state, 1, 0).is_err());
        assert_eq!(state, below_cap);
        tick(&mut state, 1000, TickFacts::default()).map_err(super::debug)?;
        eat_food(&mut state, 1, 1000).map_err(super::debug)?;
        assert_eq!(state.bed_rest_snapshot(1_000_000)[1], 1_199_000);
        Ok(())
    }
}
