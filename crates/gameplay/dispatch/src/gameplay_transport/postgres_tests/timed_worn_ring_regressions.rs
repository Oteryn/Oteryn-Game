//! Worn-ring regressions: a replacement ring's own regeneration clock, the
//! final pulse retained across a deferred or reserved actor, protection-zone
//! settlement at the crossing, and effect suspension after an ambiguous debit.

use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::timed_worn_ring_fixtures::{assert_ring_status, seed_custody};
use super::{Dependencies, TestResult};
use crate::foundation::{ChannelContentPin, ChannelId, WorldId};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{FirstEntryOutcome, GraceExpiryResult, UseCommand};
use crate::gameplay_transport::equipment_move::move_equipment;
use crate::gameplay_transport::item_move::{EquipmentMove, EquipmentMoveResult};
use crate::gameplay_transport::item_view::ItemKey;
use crate::map::boot::tests::{floor_items, floor_pins, teleport_bundle};
use oteryn_protocol_oteryn::item_view::EquipmentSlot;
use std::sync::atomic::Ordering;
use std::time::Duration;

const STEALTH_RING: u32 = 3049;
const LIFE_RING: u32 = 3052;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Replacement,
    StalledCadence,
    QualifiedVisibility,
    Status,
    ExpiryPublication,
    InterruptedMove,
    ReadmittedStatus,
    ForcedStopReplay,
    ParkedReplay,
    ActorEndReplay,
    PendingMoveRefusal,
    RecoveredWearStart,
    DeferredFinalPulse,
    ReservedFinalPulse,
    ZoneBoundary,
    AmbiguousDebit,
}

#[test]
fn timed_worn_rings_stall_credits_elapsed_wear_postgres() -> TestResult {
    run_ring("ring_stalled", LIFE_RING, Case::StalledCadence)
}

#[test]
fn timed_worn_rings_stealth_visibility_requires_positive_wear_postgres() -> TestResult {
    run_ring(
        "stealth_visibility_requires_positive_wear",
        STEALTH_RING,
        Case::QualifiedVisibility,
    )
}

#[test]
fn timed_worn_rings_project_condition_status_postgres() -> TestResult {
    run_ring("stealth_status", STEALTH_RING, Case::Status)?;
    run_ring("life_status", LIFE_RING, Case::Status)
}

#[test]
fn timed_worn_rings_clear_effect_before_expiry_publication_postgres() -> TestResult {
    run_ring(
        "stealth_expiry_publication",
        STEALTH_RING,
        Case::ExpiryPublication,
    )?;
    run_ring(
        "life_expiry_publication",
        LIFE_RING,
        Case::ExpiryPublication,
    )
}

#[test]
fn timed_worn_rings_reconcile_interrupted_move_publication_postgres() -> TestResult {
    run_ring("ring_interrupted_move", LIFE_RING, Case::InterruptedMove)
}

#[test]
fn timed_worn_rings_admission_projects_wear_before_first_sweep_postgres() -> TestResult {
    run_ring(
        "readmitted_stealth_status",
        STEALTH_RING,
        Case::ReadmittedStatus,
    )
}

#[test]
fn timed_worn_rings_forced_stop_debits_through_replay_postgres() -> TestResult {
    run_ring(
        "forced_stop_replays_ring_debit",
        LIFE_RING,
        Case::ForcedStopReplay,
    )
}

#[test]
fn timed_worn_rings_parked_item_replay_keeps_its_revision_postgres() -> TestResult {
    run_ring(
        "parked_item_replay_keeps_its_revision",
        LIFE_RING,
        Case::ParkedReplay,
    )
}

#[test]
fn timed_worn_rings_actor_end_reconciles_parked_gourmet_postgres() -> TestResult {
    run_ring(
        "actor_end_reconciles_parked_gourmet",
        LIFE_RING,
        Case::ActorEndReplay,
    )
}

#[test]
fn timed_worn_rings_pending_owner_refuses_equipment_move_postgres() -> TestResult {
    run_ring(
        "pending_owner_refuses_equipment_move",
        LIFE_RING,
        Case::PendingMoveRefusal,
    )
}

#[test]
fn timed_worn_rings_interrupted_equip_recovers_elapsed_wear_postgres() -> TestResult {
    run_ring(
        "interrupted_equip_recovers_elapsed_wear",
        LIFE_RING,
        Case::RecoveredWearStart,
    )
}

#[test]
fn timed_worn_rings_replacement_has_its_own_regeneration_clock_postgres() -> TestResult {
    run_ring("ring_replacement", LIFE_RING, Case::Replacement)
}

#[test]
fn timed_worn_rings_expiry_retains_the_final_pulse_postgres() -> TestResult {
    run_ring(
        "expiry_retains_the_final_pulse",
        LIFE_RING,
        Case::DeferredFinalPulse,
    )
}

#[test]
fn timed_worn_rings_reserved_actor_recovers_the_final_pulse_postgres() -> TestResult {
    run_ring("reserved_ring_expiry", LIFE_RING, Case::ReservedFinalPulse)
}

#[test]
fn timed_worn_rings_pz_crossing_settles_at_the_boundary_postgres() -> TestResult {
    run_ring(
        "pz_crossing_settles_at_the_boundary",
        LIFE_RING,
        Case::ZoneBoundary,
    )
}

#[test]
fn timed_worn_rings_ambiguous_debit_suspends_effects_postgres() -> TestResult {
    run_ring(
        "ambiguous_debit_suspends_effects",
        STEALTH_RING,
        Case::AmbiguousDebit,
    )?;
    run_ring("ambiguous_life_debit", LIFE_RING, Case::AmbiguousDebit)
}

fn run_ring(name: &'static str, base: u32, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async move |admin| {
            let h = Harness::create_with_admission_seed(admin, name, true, false).await?;
            eprintln!("POSTGRES_STARTED {name}");
            let result = exercise_ring(&h, base, case).await;
            let cleanup = h.cleanup().await;
            result.and(cleanup)
        })
    })
}

async fn exercise_ring(h: &Harness, base: u32, case: Case) -> TestResult {
    let recovery = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let active = controller.active().ok_or("active generation")?;
    let index = active
        .native_gameplay()
        .ok_or("native gameplay")?
        .item_index()
        .ok_or("item index")?;
    let channel = ChannelId::decode(&id(43)).map_err(debug)?;
    let (map_bytes, map_pins) = teleport_bundle();
    let map = crate::map::boot::boot(
        &map_bytes,
        &floor_pins(map_pins),
        world,
        channel,
        floor_items,
    )
    .map_err(debug)?;
    let cells = map
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = map.frame_binding_digest(world);
    let deps = Dependencies::with_content(
        ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            frame,
            map.map_revision_digest(),
            (6, 1, 8),
        ),
        pin.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    deps.runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    owner.evidence = &recovery.evidence;
    // Ring clocks read the actor's own Character lease, which normal first entry binds.
    deps.bind_current_lease(&owner).await?;
    let actor = deps.actor;
    let session = deps.admitted.game_session_id;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|_| "fence")?
        .ok_or("current fence")?;
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence.item_fence());
    owner.states.command_ingress.admit(session);
    // The equipment clock needs the Character lease that first entry binds.
    deps.bind_current_lease(&owner).await?;

    let base_key = format!("oteryn:item.tibia.i{base}");
    let ring_revision = index.revision(&base_key).ok_or("ring revision")?;
    let backpack_key = "oteryn:item.tibia.i2854";
    let food_revision = if matches!(
        case,
        Case::ParkedReplay | Case::ActorEndReplay | Case::PendingMoveRefusal
    ) {
        Some(
            index
                .revision("oteryn:item.tibia.i29409")
                .ok_or("gourmet definition")?,
        )
    } else {
        None
    };
    seed_custody(
        h,
        &[
            (
                backpack_key,
                index.revision(backpack_key).ok_or("backpack revision")?,
            ),
            (&base_key, ring_revision),
            (&base_key, ring_revision),
        ],
        food_revision,
    )
    .await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(active.identity().server_artifact_digest().as_slice())
        .bind(active.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;

    if case == Case::ActorEndReplay {
        // Match the admitted Character's durable Monk projection. The test
        // exercises item replay and wear without staging an unrelated Monk save.
        let runtime = owner.runtime.lock().await;
        assert!(
            owner
                .states
                .spell_states
                .lock()
                .await
                .initialize(
                    &runtime,
                    actor,
                    session,
                    crate::spell::cast::CharacterCastFacts {
                        vocation: crate::spell::Vocation::Monk,
                        ..crate::gameplay_transport::actor_spell::tests::FACTS
                    },
                    (0, 0),
                    owner.owner_now(),
                )
                .is_some()
        );
    } else {
        deps.initialize(&owner).await;
    }
    {
        let mut runtime = owner.runtime.lock().await;
        assert_eq!(
            crate::gameplay_transport::actor_spell::qualified_protection_zone(
                &mut runtime,
                owner.movement_cells(),
                actor,
            ),
            Some(false),
            "the fixture entry is outside protection zones"
        );
        let mut states = owner.states.spell_states.lock().await;
        states
            .get_mut(&runtime, actor, session)
            .ok_or("actor spell state")?
            .restore_saved_vitals(25, 0);
    }
    let invisible = base == STEALTH_RING;
    assert_eq!(ring_effects(&owner, &deps).await?, (false, 0, 25, 0));
    let command = |admitted: super::AdmittedSession, command_id| UseCommand {
        game_session_id: admitted.game_session_id,
        command_id,
        item_fence: admitted.item_fence,
    };
    let equip = EquipmentMove::Equip {
        item: ItemKey::Instance(id(90)),
        to: EquipmentSlot::Ring,
    };
    if case == Case::RecoveredWearStart {
        use crate::durability::character_equipment::EquipmentMove as DurableMove;
        use crate::foundation::{CommandId, CommandRef};
        use crate::gameplay_transport::item_ref_admission::NativeItemWeights;

        owner
            .root
            .commit_equipment_move(
                owner.character,
                owner.holder,
                &fence.item_fence(),
                CommandRef::new(session, CommandId::new(1).map_err(debug)?),
                &NativeItemWeights(active.native_gameplay().ok_or("native gameplay")?),
                DurableMove {
                    item: id(90),
                    from_slot: None,
                    to_slot: oteryn_protocol_oteryn::item_view::durable_slot(EquipmentSlot::Ring),
                },
            )
            .await
            .map_err(debug)?
            .map_err(debug)?;
        // The timestamp comes from the committed receipt's clock, so let that
        // clock advance before the first owner observation of the new slot.
        tokio::time::sleep(Duration::from_millis(6_050)).await;
        owner.tick_timed_items().await;
        assert_eq!(ring_effects(&owner, &deps).await?.2, 27);
        return Ok(());
    }
    // Five seconds on the first ring must stay below its six-second pulse, however long the
    // runner takes between the two moves.
    let _clock = (case == Case::Replacement).then(|| owner.freeze_owner_clock_for_test());
    let moved = move_equipment(&owner, actor, command(admitted, 1), equip).await;
    if moved != EquipmentMoveResult::Committed {
        return Err(format!("equip {base} through the durable equipment policy: {moved:?}").into());
    }
    assert_eq!(
        ring_effects(&owner, &deps).await?,
        (invisible, usize::from(!invisible), 25, 0)
    );
    let full_ms = budget(h).await?;

    match case {
        Case::StalledCadence => {
            for _ in 0..6 {
                tick_one_second(&mut owner, &deps).await;
            }
            let (_, _, health, mana) = ring_effects(&owner, &deps).await?;
            owner.clock_origin -= Duration::from_secs(7);
            owner.tick_timed_items().await;
            let _ = owner.tick_spell_periodic(actor, session).await;
            let (_, _, next_health, next_mana) = ring_effects(&owner, &deps).await?;
            assert_eq!(
                next_health,
                health + 2,
                "the stall includes a six-second pulse"
            );
            assert!(
                next_mana >= mana + 8,
                "the stall must credit the mana pulse"
            );
        }
        Case::QualifiedVisibility => {
            owner.clock_origin -= Duration::from_millis(u64::try_from(full_ms)?);
            assert!(
                !ring_effects(&owner, &deps).await?.0,
                "exhausted wear must hide the cached effect before SQL runs"
            );
            assert_eq!(budget(h).await?, full_ms, "the expiry SQL has not yet run");
        }
        Case::Status => {
            owner.clock_origin -= Duration::from_secs(7);
            assert_ring_status(&owner, admitted, invisible, full_ms - 7_000).await?;
        }
        Case::ExpiryPublication => {
            use crate::gameplay_transport::timed_item_clock::RETIRED_EQUIPMENT_READ;
            let entered = std::sync::Arc::new(tokio::sync::Notify::new());
            let proceed = std::sync::Arc::new(tokio::sync::Notify::new());
            // At this instant the ring still had wear, so only its retirement hides the effect.
            let worn_at = owner.owner_now().get();
            assert_eq!(
                retained_effect(&owner, &deps, worn_at).await?,
                (invisible, true)
            );
            owner.clock_origin -= Duration::from_millis(u64::try_from(full_ms)?);
            let expiry = RETIRED_EQUIPMENT_READ
                .scope((entered.clone(), proceed.clone()), owner.tick_timed_items());
            let inspect = async {
                entered.notified().await;
                let effects = ring_effects(&owner, &deps).await;
                let retained = retained_effect(&owner, &deps, worn_at).await;
                proceed.notify_one();
                (effects, retained)
            };
            let ((), (effects, retained)) = tokio::time::timeout(Duration::from_secs(10), async {
                tokio::join!(expiry, inspect)
            })
            .await?;
            let (hidden, regen, _, _) = effects?;
            assert_eq!(
                (hidden, regen),
                (false, 0),
                "commit must retire the effect before reread"
            );
            assert_eq!(
                retained?,
                (false, false),
                "commit must remove the effect, not only outlive its deadline"
            );
        }
        Case::InterruptedMove => {
            use crate::durability::character_equipment::EquipmentMove as DurableMove;
            use crate::foundation::{CommandId, CommandRef};
            use crate::gameplay_transport::item_ref_admission::NativeItemWeights;

            let native = active.native_gameplay().ok_or("native gameplay")?;
            let ring_slot = oteryn_protocol_oteryn::item_view::durable_slot(EquipmentSlot::Ring);
            for (command, from_slot, to_slot, expected) in
                [(2, ring_slot, None, 0), (3, None, ring_slot, 1)]
            {
                owner
                    .root
                    .commit_equipment_move(
                        owner.character,
                        owner.holder,
                        &fence.item_fence(),
                        CommandRef::new(session, CommandId::new(command).map_err(debug)?),
                        &NativeItemWeights(native),
                        DurableMove {
                            item: id(90),
                            from_slot,
                            to_slot,
                        },
                    )
                    .await
                    .map_err(debug)?
                    .map_err(debug)?;
                // The transaction committed, but its caller never published the new effects.
                owner.clock_origin -= Duration::from_secs(1);
                owner.tick_timed_items().await;
                assert_eq!(ring_effects(&owner, &deps).await?.1, expected);
            }
        }
        Case::ReadmittedStatus => {
            owner
                .states
                .timed_items
                .sessions
                .lock()
                .await
                .remove(&session);
            {
                // Drop the first admission's projection, so the status below can only be new.
                let runtime = owner.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                let state = states.get_mut(&runtime, actor, session).ok_or("actor")?;
                state.install_equipped_wear(Vec::new());
                state.install_equipped_invisibility(Vec::new());
            }
            assert!(!ring_effects(&owner, &deps).await?.0);
            let equipment = owner
                .read_fenced_equipment_effects(fence.item_fence())
                .await
                .map_err(debug)?;
            {
                let runtime = owner.runtime.lock().await;
                owner
                    .install_admission_suppressions(&runtime, actor, session, equipment)
                    .await
                    .ok_or("equipment publication")?;
                let states = owner.states.spell_states.lock().await;
                let page = crate::gameplay_transport::condition_status::snapshot(
                    &runtime,
                    &states,
                    actor,
                    session,
                    owner.owner_now().get(),
                )
                .ok_or("mechanics status snapshot")?;
                assert!(
                    page.conditions
                        .iter()
                        .any(|effect| effect.icon == 9 && effect.remaining_ms > 0)
                );
            }
            assert_ring_status(&owner, admitted, invisible, full_ms).await?;
        }
        Case::ParkedReplay | Case::ActorEndReplay | Case::PendingMoveRefusal => {
            use crate::durability::item_use::{
                ItemUseFlaskPlan, ItemUseKind, ItemUseRequest, gourmet::GourmetUseRequest,
            };
            use crate::gameplay_transport::item_use::gourmet::{PendingUse, resolve};
            use crate::spell::actor_conditions::{gourmet_conditions, stage_gourmet_food};

            let item_fence = fence.item_fence();
            let inventory = owner
                .root
                .read_item_use_inventory(owner.character, owner.holder, item_fence)
                .await
                .map_err(debug)?;
            let item = &inventory
                .backpack
                .as_ref()
                .ok_or("gourmet backpack")?
                .entries
                .iter()
                .find(|entry| entry.item.item_instance_id == id(96))
                .ok_or("seeded gourmet item")?
                .item;
            let request;
            let before = {
                let runtime = owner.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                let state = states.get(&runtime, actor, session).ok_or("actor")?;
                let revision = state.revision();
                let now = owner.owner_now().get() / 1_000;
                let prepared = stage_gourmet_food(state, 29409, now).map_err(debug)?;
                request = GourmetUseRequest {
                    wire_binding: [0x39; 32],
                    conditions: gourmet_conditions(&prepared, now * 1_000),
                    item: ItemUseRequest {
                        kind: ItemUseKind::HirelingFood {
                            origin_channel: *owner.channel_id.as_bytes(),
                        },
                        command_id: 70,
                        content_revision: inventory.content_revision.clone(),
                        ruleset_revision: inventory.ruleset_revision.clone(),
                        sim_revision: crate::interaction_chest_use::entry_chest::SIM_REVISION
                            .into(),
                        transaction_id: id(180),
                        event_id: id(181),
                        occurred_at_unix_ms:
                            crate::gameplay_transport::npc_trade_command::unix_ms_now(),
                        server_build_id: crate::durability::character_authority::SERVER_BUILD_ID
                            .into(),
                        source_item_instance_id: id(96),
                        source_definition: item.definition.clone(),
                        source_quantity_before: item.quantity,
                        flask: ItemUseFlaskPlan::None,
                    },
                };
                assert!(
                    PendingUse::new(
                        actor,
                        session,
                        item_fence,
                        request.clone(),
                        prepared,
                        revision
                    )
                    .park(&mut states)
                );
                revision
            };
            // Persist the write but leave its successor parked as on an unknown outcome.
            owner
                .root
                .commit_gourmet_use(owner.character, owner.holder, item_fence, request)
                .await
                .map_err(debug)?;
            if case == Case::ActorEndReplay {
                let transport = admitted.controller.ok_or("controller")?.transport;
                let result = owner
                    .release_terminal_in_scope(
                        admitted,
                        crate::gameplay_transport::TerminalRelease::StaffKick(transport),
                    )
                    .await;
                assert_eq!(
                    result,
                    GraceExpiryResult::Released,
                    "terminal release must resolve the parked successor before stopping wear"
                );
                return Ok(());
            }
            if case == Case::PendingMoveRefusal {
                assert!(
                    matches!(
                        move_equipment(
                            &owner,
                            actor,
                            command(admitted, 71),
                            EquipmentMove::Unequip {
                                item: ItemKey::Instance(id(90)),
                                from: EquipmentSlot::Ring
                            },
                        )
                        .await,
                        EquipmentMoveResult::Refused(_)
                    ),
                    "known pending owner must refuse the move before writing it"
                );
                let moves: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM game_character_equipment_receipts WHERE command_id=71",
                )
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(moves, 0);
                return Ok(());
            }
            owner.clock_origin -= Duration::from_secs(7);
            owner.tick_timed_items().await;
            {
                let runtime = owner.runtime.lock().await;
                let states = owner.states.spell_states.lock().await;
                assert_eq!(
                    states
                        .get(&runtime, actor, session)
                        .ok_or("actor")?
                        .revision(),
                    before
                );
            }
            assert!(
                resolve(&owner, actor, session).await,
                "the committed receipt must replay"
            );
            owner.clock_origin -= Duration::from_secs(1);
            owner.tick_timed_items().await;
            assert_eq!(ring_effects(&owner, &deps).await?.2, 27);
            let receipts: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_hireling_gourmet_receipts")
                    .fetch_one(&h.pool)
                    .await?;
            assert_eq!(receipts, 1);
            return Ok(());
        }
        Case::RecoveredWearStart => return Err("wear recovery must precede normal equip".into()),
        Case::Replacement => {
            for _ in 0..5 {
                tick_one_second(&mut owner, &deps).await;
            }
            let replacement = EquipmentMove::Equip {
                item: ItemKey::Instance(id(94)),
                to: EquipmentSlot::Ring,
            };
            assert_eq!(
                move_equipment(&owner, actor, command(admitted, 2), replacement).await,
                EquipmentMoveResult::Committed
            );
            assert_eq!(
                ring_effects(&owner, &deps).await?.2,
                25,
                "the first ring was taken off before its pulse"
            );
            tick_one_second(&mut owner, &deps).await;
            let (_, _, health, mana) = ring_effects(&owner, &deps).await?;
            // A pulse pays two health and eight mana. Natural regeneration has its own beat and
            // may add one mana by now.
            assert!(
                health == 25 && mana <= 1,
                "the replacement must wait for its own pulse: health {health}, mana {mana}"
            );
        }
        Case::DeferredFinalPulse | Case::ReservedFinalPulse => {
            owner.clock_origin -= Duration::from_millis(u64::try_from(full_ms - 1_000)?);
            owner.tick_timed_items().await;
            let reservation = {
                let mut runtime = owner.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                let state = states.get_mut(&runtime, actor, session).ok_or("actor")?;
                state.restore_saved_vitals(25, 0);
                if case == Case::ReservedFinalPulse {
                    use crate::foundation::{CharacterId, CharacterLease, CommandId, CommandRef};
                    use oteryn_gameplay_entities::carrier::runtime_actor_spell_types::{
                        OwnerCombatBatch, SpellAnchor, SpellOccurrenceBinding,
                    };
                    let attacker =
                        CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?;
                    runtime
                        .bind_attacker_lease(
                            actor,
                            session,
                            CharacterLease::new(attacker, fence.character_lease_generation)
                                .map_err(debug)?,
                        )
                        .map_err(debug)?;
                    let now = owner.owner_now();
                    let mut staged = runtime
                        .stage_spell_batch(&OwnerCombatBatch {
                            caster: actor,
                            attacker,
                            current_lease_generation: fence.character_lease_generation,
                            command: CommandRef::new(session, CommandId::new(37).map_err(debug)?),
                            occurrence: SpellOccurrenceBinding {
                                id: "ring-owner-reservation".into(),
                                revisions: std::array::from_fn(|_| "fixture:1".into()),
                            },
                            binding: b"ring-owner-reservation".to_vec(),
                            anchor: Some(SpellAnchor {
                                expected_revision: state.revision(),
                                next_revision: state.revision() + 1,
                                paid_mana: 0,
                                paid_soul: 0,
                                cooldown_deadlines: vec![],
                            }),
                            now_us: Some(now),
                            now_ms: now.get() / 1_000,
                            effects: vec![],
                            deferred: None,
                        })
                        .map_err(debug)?;
                    runtime.reserve_spell_batch(&mut staged).map_err(debug)?;
                    assert!(runtime.actor_spell_reserved(actor));
                    Some(staged)
                } else {
                    states.enchanting_pending.push((actor, session));
                    None
                }
            };
            owner.clock_origin -= Duration::from_secs(2);
            owner.tick_timed_items().await;
            assert_eq!(
                ring_effects(&owner, &deps).await?.2,
                25,
                "the pending write owns vitals"
            );
            let held: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM game_character_equipment_slots WHERE item_instance_id=encode($1,'hex')::uuid)",
            ).bind(id(90).as_slice()).fetch_one(&h.pool).await?;
            assert!(
                !held,
                "expiry commits while the actor cannot publish vitals"
            );
            if let Some(reservation) = reservation {
                owner
                    .runtime
                    .lock()
                    .await
                    .release_definitely_uncommitted_spell_batch(&reservation)
                    .map_err(debug)?;
            } else {
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .enchanting_pending
                    .retain(|pending| *pending != (actor, session));
            }
            // The clock pass gives way when the connection it needs is not back yet, so the
            // pulse may come a pass later; it is paid once and never again.
            for _ in 0..5 {
                owner.clock_origin -= Duration::from_secs(1);
                owner.tick_timed_items().await;
                if ring_effects(&owner, &deps).await? != (false, 0, 25, 0) {
                    break;
                }
            }
            assert_eq!(ring_effects(&owner, &deps).await?, (false, 0, 27, 8));
            owner.clock_origin -= Duration::from_secs(1);
            owner.tick_timed_items().await;
            assert_eq!(ring_effects(&owner, &deps).await?, (false, 0, 27, 8));
        }
        Case::ZoneBoundary => {
            owner.clock_origin -= Duration::from_secs(7);
            let (result, _) = owner
                .ordinary_paced_step(
                    actor,
                    session,
                    oteryn_protocol_oteryn::world_spatial::StepDirection::West,
                    None,
                    None,
                )
                .await;
            assert!(
                result.moved_to.is_some(),
                "fixture must move onto the PZ tile"
            );
            assert_eq!(
                crate::gameplay_transport::actor_spell::qualified_protection_zone(
                    &mut *owner.runtime.lock().await,
                    owner.movement_cells(),
                    actor,
                ),
                Some(true),
            );
            owner.tick_timed_items().await;
            assert_eq!(
                ring_effects(&owner, &deps).await?.2,
                27,
                "credit the wear before the zone crossing"
            );
        }
        Case::AmbiguousDebit | Case::ForcedStopReplay => {
            // Hold the write lane so that the debit outcome stays ambiguous.
            sqlx::raw_sql(
                "CREATE FUNCTION reject_ring_debit() RETURNS trigger LANGUAGE plpgsql AS $$
                 BEGIN RAISE EXCEPTION 'ring debit failure'; END $$;
                 CREATE TRIGGER reject_ring_debit BEFORE INSERT ON game_item_timed_state_writes
                 FOR EACH ROW EXECUTE FUNCTION reject_ring_debit();",
            )
            .execute(&h.pool)
            .await?;
            owner.clock_origin -= Duration::from_secs(60);
            owner.tick_timed_items().await;
            assert!(
                owner.states.timed_items.sessions.lock().await[&session].items[&id(90)]
                    .pending
                    .is_some()
            );
            if case == Case::AmbiguousDebit {
                owner.clock_origin -= Duration::from_secs(3);
                let equipment = owner
                    .read_fenced_equipment_effects(fence.item_fence())
                    .await
                    .map_err(debug)?;
                {
                    let runtime = owner.runtime.lock().await;
                    owner
                        .install_admission_suppressions(&runtime, actor, session, equipment)
                        .await
                        .ok_or("admission effect projection")?;
                    let mut states = owner.states.spell_states.lock().await;
                    let state = states.get_mut(&runtime, actor, session).ok_or("actor")?;
                    state.restore_saved_vitals(25, 0);
                    let now = owner.owner_now().get();
                    assert_eq!(state.equipped_remaining_ms(&id(90), now), None);
                    assert_eq!(state.owned_invisible_at(now), Ok(false));
                    state.settle_equipped_wear(now / 1_000 + 6_000, false);
                    assert_eq!((state.vitals().health, state.vitals().mana), (25, 0));
                }
            }
            sqlx::query("DROP TRIGGER reject_ring_debit ON game_item_timed_state_writes")
                .execute(&h.pool)
                .await?;
            if case == Case::ForcedStopReplay {
                let request = owner.states.timed_items.sessions.lock().await[&session].items
                    [&id(90)]
                    .pending
                    .as_ref()
                    .ok_or("parked checkpoint")?
                    .0
                    .clone();
                let result = owner
                    .root
                    .commit_timed_action_in_scope(
                        owner.character,
                        owner.holder,
                        fence,
                        request,
                        None,
                    )
                    .await
                    .map_err(debug)?;
                assert_eq!(
                    result.disposition,
                    oteryn_protocol_oteryn::timed_item::TimedDisposition::Ok
                );
                assert_debited(h, full_ms, 60_000).await?;
                owner.clock_origin -= Duration::from_secs(30);
                assert_eq!(
                    move_equipment(
                        &owner,
                        actor,
                        command(admitted, 2),
                        EquipmentMove::Unequip {
                            item: ItemKey::Instance(id(90)),
                            from: EquipmentSlot::Ring
                        },
                    )
                    .await,
                    EquipmentMoveResult::Committed
                );
                // Exactly the replayed minute plus the later half: neither is lost or repeated.
                assert_debited(h, full_ms, 90_000).await?;
                return Ok(());
            }
            owner.clock_origin -= Duration::from_secs(1);
            owner.tick_timed_items().await;
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            assert!(
                states
                    .get(&runtime, actor, session)
                    .ok_or("actor")?
                    .equipped_remaining_ms(&id(90), owner.owner_now().get())
                    .is_some(),
                "the replayed debit restores the worn effect"
            );
            drop((states, runtime));
            assert_debited(h, full_ms, 60_000).await?;
        }
    }
    eprintln!("POSTGRES_COMPLETED timed worn ring regression");
    Ok(())
}

async fn tick_one_second(owner: &mut ComposedFreshAdmission<'_, '_, '_>, deps: &Dependencies) {
    owner.clock_origin -= Duration::from_secs(1);
    let frozen = &owner.states.test_owner_time;
    if frozen.load(Ordering::Relaxed) != 0 {
        frozen.fetch_add(1_000_000, Ordering::Relaxed);
    }
    owner.tick_timed_items().await;
    let _ = owner
        .tick_spell_periodic(deps.actor, deps.admitted.game_session_id)
        .await;
}

async fn ring_effects(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
) -> TestResult<(bool, usize, u32, u32)> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let state = states
        .get(&runtime, deps.actor, deps.admitted.game_session_id)
        .ok_or("actor spell state")?;
    let vitals = state.vitals();
    Ok((
        state
            .owned_invisible_at(owner.owner_now().get())
            .map_err(debug)?,
        state.equipped_regeneration().len(),
        vitals.health,
        vitals.mana,
    ))
}

/// The invisibility and wear still projected for the ring at one earlier instant.
async fn retained_effect(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    at: u64,
) -> TestResult<(bool, bool)> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let state = states
        .get(&runtime, deps.actor, deps.admitted.game_session_id)
        .ok_or("actor spell state")?;
    Ok((
        state.owned_invisible_at(at).map_err(debug)?,
        state.equipped_remaining_ms(&id(90), at).is_some(),
    ))
}

/// The ring lost `worn_ms` once. The slack covers the real time the case itself takes and is
/// below the shortest debit here (30 seconds), so a repeated debit fails.
async fn assert_debited(h: &Harness, full_ms: i64, worn_ms: i64) -> TestResult {
    const SLACK_MS: i64 = 25_000;
    let debited = full_ms - budget(h).await?;
    assert!(
        (worn_ms..worn_ms + SLACK_MS).contains(&debited),
        "expected one debit of {worn_ms} ms, found {debited} ms"
    );
    Ok(())
}

async fn budget(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT remaining_ms FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(id(90).as_slice()).fetch_one(&h.pool).await?)
}
