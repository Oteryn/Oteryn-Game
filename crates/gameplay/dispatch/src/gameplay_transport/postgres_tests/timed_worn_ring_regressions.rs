//! Worn-ring regressions: a replacement ring's own regeneration clock, the
//! final pulse retained across a deferred or reserved actor, protection-zone
//! settlement at the crossing, and effect suspension after an ambiguous debit.

use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::{Dependencies, TestResult};
use crate::foundation::{ChannelContentPin, ChannelId, WorldId};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{FirstEntryOutcome, UseCommand};
use crate::gameplay_transport::equipment_move::move_equipment;
use crate::gameplay_transport::item_move::{EquipmentMove, EquipmentMoveResult};
use crate::gameplay_transport::item_view::ItemKey;
use crate::map::boot::tests::{floor_items, floor_pins, teleport_bundle};
use oteryn_protocol_oteryn::item_view::EquipmentSlot;
use std::time::Duration;

const STEALTH_RING: u32 = 3049;
const LIFE_RING: u32 = 3052;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Replacement,
    DeferredFinalPulse,
    ReservedFinalPulse,
    ZoneBoundary,
    AmbiguousDebit,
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

    let base_key = format!("oteryn:item.tibia.i{base}");
    let ring_revision = index.revision(&base_key).ok_or("ring revision")?;
    let backpack_key = "oteryn:item.tibia.i2854";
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
    )
    .await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(active.identity().server_artifact_digest().as_slice())
        .bind(active.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;

    deps.initialize(&owner).await;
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
            tick_one_second(&mut owner, &deps).await;
            let (_, _, health, mana) = ring_effects(&owner, &deps).await?;
            assert_eq!(
                (health, mana),
                (25, 1),
                "the replacement must wait for its own pulse"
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
            for _ in 0..2 {
                owner.clock_origin -= Duration::from_secs(1);
                owner.tick_timed_items().await;
                assert_eq!(ring_effects(&owner, &deps).await?, (false, 0, 27, 8));
            }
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
        Case::AmbiguousDebit => {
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
            sqlx::query("DROP TRIGGER reject_ring_debit ON game_item_timed_state_writes")
                .execute(&h.pool)
                .await?;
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
        }
    }
    eprintln!("POSTGRES_COMPLETED timed worn ring regression");
    Ok(())
}

async fn tick_one_second(owner: &mut ComposedFreshAdmission<'_, '_, '_>, deps: &Dependencies) {
    owner.clock_origin -= Duration::from_secs(1);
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

async fn budget(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT remaining_ms FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(id(90).as_slice()).fetch_one(&h.pool).await?)
}

/// Seeds a backpack holding two rings of the same definition and a Monk build.
async fn seed_custody(h: &Harness, items: &[(&str, &str); 3]) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for (seed, (key, revision)) in [70, 90, 94].into_iter().zip(items.iter().copied()) {
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,1,1,encode($5,'hex')::uuid)")
            .bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(key).bind(revision).bind(id(seed + 1).as_slice()).execute(&mut *tx).await?;
    }
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(42).as_slice()).bind(id(72).as_slice()).execute(&mut *tx).await?;
    for (ordinal, seed) in [(1, 90), (2, 94)] {
        sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5,encode($6,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(ordinal).bind(id(seed + 2).as_slice()).execute(&mut *tx).await?;
    }
    sqlx::query("INSERT INTO game_character_build_state(character_id,vocation,magic_level,mana_spent,fist_level,fist_tries,club_level,club_tries,sword_level,sword_tries,axe_level,axe_tries,distance_level,distance_tries,shielding_level,shielding_tries,fishing_level,fishing_tries,committed_character_revision,last_build_occurrence_id) VALUES(encode($1,'hex')::uuid,'monk',10,0,10,0,10,0,10,0,10,0,10,0,10,0,10,0,2,encode($2,'hex')::uuid) ON CONFLICT(character_id) DO UPDATE SET vocation='monk'")
        .bind(id(41).as_slice()).bind(id(30).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}
