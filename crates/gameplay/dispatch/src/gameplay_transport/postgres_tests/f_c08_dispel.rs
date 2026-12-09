//! Antidote USE and its durable successor after a lost acknowledgement.
use super::special_potions_fixtures::exchange;
use super::srx3_native_source_cast_fixtures::NativeOwnerClock;

use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::domain::condition::{ConflictKey, DotElement};
use crate::foundation::{
    ApplicationFacts, ConditionDefinition, ConditionSourceKind, ConditionValues,
};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::command_write::with_lost_use_ack;
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use crate::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_progression::condition_potions::{ConditionPotion, DURATION_MS, SUB_ID};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::actor_spell::encode_actor_vitals;
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, UseIntent, UseTarget, decode_use_result, encode_item_use_intent,
};
use std::num::NonZeroU64;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    LostAck,
    HealAfterCleanse,
    LongerModifier,
    ExpiredSelfTarget,
    ImmuneTarget,
    CleanTarget,
}

impl Case {
    const fn name(self) -> &'static str {
        match self {
            Self::HealAfterCleanse => {
                "native_poison_tick_then_antidote_allows_healing_and_checkpoints"
            }
            Self::LongerModifier => {
                "longer_skill_modifier_refuses_potion_without_consumption_until_expiry"
            }
            Self::ExpiredSelfTarget => {
                "antidote_rejects_expired_self_target_without_burning_the_dose"
            }
            Self::LostAck => "antidote_lost_ack_recovery_does_not_revive_poison_or_charge_twice",
            Self::ImmuneTarget => "immune_target_refuses_skill_potion_without_consuming_a_dose",
            Self::CleanTarget => "antidote_on_clean_target_charges_once_and_preserves_fire",
        }
    }
}

#[test]
fn antidote_lost_ack_recovery_does_not_revive_poison_or_charge_twice() -> TestResult {
    run_case(Case::LostAck)
}

#[test]
fn antidote_on_clean_target_charges_once_and_preserves_fire() -> TestResult {
    run_case(Case::CleanTarget)
}

#[test]
fn native_poison_tick_then_antidote_allows_healing_and_checkpoints() -> TestResult {
    run_case(Case::HealAfterCleanse)
}

#[test]
fn longer_skill_modifier_refuses_potion_without_consumption_until_expiry() -> TestResult {
    run_case(Case::LongerModifier)
}

#[test]
fn antidote_rejects_expired_self_target_without_burning_the_dose() -> TestResult {
    run_case(Case::ExpiredSelfTarget)
}

#[test]
fn immune_target_refuses_skill_potion_without_consuming_a_dose() -> TestResult {
    run_case(Case::ImmuneTarget)
}

fn run_case(case: Case) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "C08 PostgreSQL thread panicked")??;
    Ok(())
}

fn scenario(case: Case) -> TestResult {
    run(async move |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "f_c08_dispel", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let channel = crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?;
        let (controller, activation) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
        let generation = controller.active().ok_or("active generation")?;
        let native = generation.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("item index")?;
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let (bytes, map_pins) = crate::map::boot::tests::bundle_with_item_ids(
            (
                "oteryn:item.tibia.i2854",
                reference("oteryn:item.tibia.i2854").ok_or("bag")?.get() - 1,
            ),
            (
                "oteryn:item.tibia.i2535",
                reference("oteryn:item.tibia.i2535").ok_or("oven")?.get() - 1,
            ),
        );
        let base = crate::map::load(&bytes, &map_pins).map_err(debug)?;
        let map = crate::map::boot::boot(
            &bytes,
            &crate::map::boot::BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: map_pins,
                start: crate::map::overlay::TilePos {
                    x: 6,
                    y: 0,
                    floor: -7,
                },
            },
            world,
            channel,
            |key| {
                let policy = native.item_policy(key, "definition-r1")?.record();
                let crate::content::ReferenceItemField::Known(physical) =
                    &policy.semantics.physical
                else {
                    return None;
                };
                Some(crate::map::facts::ItemDefinition {
                    reference: reference(key)?,
                    solid: policy.attributes.blocks_movement,
                    blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                    pickupable: physical.pickupable
                        == crate::content::ReferenceItemField::Known(true),
                    door: false,
                })
            },
        )
        .map_err(debug)?;
        let cells = map
            .movement_cells(activation.qualified_room().movement_cells())
            .map_err(debug)?;
        let room = super::rust_lottery_fixtures::bundle_action_room(
            activation.qualified_room(),
            &map,
            world,
            &cells,
        )?;
        let pin = ChannelContentPin::from_activation(
            world,
            activation.activation_sequence(),
            activation.identity().server_artifact_digest(),
            activation.identity().client_artifact_digest(),
            room.frame_binding().digest(),
            room.map_revision_digest(),
            (6, 0, 7),
        );
        let deps = Dependencies::with_content(
            pin.clone(),
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        sqlx::query("INSERT INTO game_control_scope_grants(control_role,world_id,channel_id,operation) VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(pin.server_artifact_digest().as_slice())
            .bind(pin.client_artifact_digest().as_slice())
            .bind(pin.frame_binding_digest().as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?
                .0;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
        {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .bind_attacker_lease(
                    deps.actor,
                    deps.admitted.game_session_id,
                    current.current_character_lease(),
                )
                .map_err(debug)?;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
        }
        let key = if matches!(case, Case::LongerModifier | Case::ImmuneTarget) {
            ConditionPotion::Mastermind.key()
        } else {
            "oteryn:item.tibia.i7644"
        };
        super::item_look_fixtures::seed_main_backpack(&h, &[(key, 5)]).await?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&deps.room));
        let clock = NativeOwnerClock::new(&owner);
        clock.set(60_000_000);
        {
            let runtime = deps.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let facts = crate::spell::cast::CharacterCastFacts {
                vocation: crate::spell::Vocation::from_key("druid").ok_or("vocation")?,
                level: 50,
                magic_level: 12,
                max_health: 500,
                max_mana: 1_000,
                max_soul: 100,
            };
            states
                .initialize(
                    &runtime,
                    deps.actor,
                    deps.admitted.game_session_id,
                    facts,
                    (0, 0),
                    owner.owner_now(),
                )
                .ok_or("potion player state")?;
            let build = crate::durability::character_build::DurableBuildState::new(
                "druid",
                (12, 0),
                [(50, 0); 7],
            )
            .map_err(debug)?;
            let state = states
                .get_mut(&runtime, deps.actor, deps.admitted.game_session_id)
                .ok_or("state")?;
            state.load_owned_build(&build).map_err(debug)?;
            let decision = oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes([9; 32]);
            let facts = ApplicationFacts {
                now: owner.owner_now().get(),
                base_speed: 0,
                mana_shield_capacity: 0,
                target_reentry_protected: false,
                source_reentry_protected: false,
                target_is_player: true,
                decision_root: &decision,
                occurrence: oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(id(90)),
            };
            let mut definitions = vec![(
                "oteryn:test.fire",
                ConditionValues::DamageOverTime {
                    element: DotElement::Fire,
                    total_min: 5,
                    total_max: 5,
                    per_tick: 1,
                    interval_ms: 30_000,
                    delayed: true,
                },
            )];
            if case == Case::LongerModifier {
                // Crystal 201189f8 condition.cpp:436-447,552-563 preserves an
                // active attribute condition against a shorter replacement.
                definitions.push((
                    "oteryn:test.longer-skill-modifier",
                    ConditionValues::SpellSkills {
                        duration_ms: 2 * DURATION_MS,
                        sub_id: SUB_ID,
                        magic_level: 9,
                        fist: 0,
                        melee: 0,
                        distance: 0,
                        shielding: 0,
                    },
                ));
            } else if !matches!(case, Case::CleanTarget | Case::ImmuneTarget) {
                definitions.push((
                    "oteryn:test.poison",
                    ConditionValues::DamageOverTime {
                        element: DotElement::Poison,
                        total_min: 98,
                        total_max: 98,
                        per_tick: 7,
                        interval_ms: 10_000,
                        delayed: true,
                    },
                ));
            }
            if case == Case::HealAfterCleanse {
                definitions.push((
                    "oteryn:test.regeneration",
                    ConditionValues::SpellRegeneration {
                        duration_ms: 21_000,
                        sub_id: 1,
                        health_gain: 3,
                        health_interval_ms: 20_000,
                        mana_gain: 0,
                        mana_interval_ms: 20_000,
                    },
                ));
            }
            for (key, values) in definitions {
                let definition =
                    ConditionDefinition::new(key, 1, values).ok_or("fixture condition")?;
                state
                    .conditions
                    .apply(&definition, None, ConditionSourceKind::SelfUse, &[], &facts)
                    .map_err(debug)?;
            }
            if case == Case::ImmuneTarget {
                // Crystal 201189f8 src/creatures/creature.cpp:1290-1308 checks
                // condition suppression before adding a new instance.
                let potion_kind = ConditionDefinition::new(
                    ConditionPotion::Mastermind.key(),
                    1,
                    ConditionPotion::Mastermind.values(),
                )
                .ok_or("Mastermind Potion definition")?
                .condition_type();
                assert_eq!(state.conditions.set_suppressed([potion_kind].into()), 0);
            }
            if case == Case::HealAfterCleanse {
                record_phase(
                    "apply",
                    &runtime,
                    &states,
                    deps.actor,
                    deps.admitted.game_session_id,
                    owner.owner_now().get(),
                    &[(1, 0, 140_000), (2, 0, 150_000), (21, 1, 21_000)],
                )?;
            }
        }
        let session = deps.admitted.game_session_id;
        if case == Case::HealAfterCleanse {
            clock.set(70_000_000);
            let mut runtime = deps.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let receipt = states
                .tick_source_player_conditions(
                    &mut runtime,
                    deps.actor,
                    session,
                    oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(id(92)),
                    Default::default(),
                    crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                        owner.owner_now().get(),
                    ),
                )
                .ok_or("first poison pulse")?;
            assert_eq!(receipt.damage, 7);
            let state = states
                .get(&runtime, deps.actor, session)
                .ok_or("poisoned player")?;
            assert_eq!(state.vitals().health, 493);
            record_phase(
                "tick",
                &runtime,
                &states,
                deps.actor,
                session,
                owner.owner_now().get(),
                &[(1, 0, 130_000), (2, 0, 140_000), (21, 1, 11_000)],
            )?;
        }
        let source = ItemKey::Instance(id(71));
        let command = UseCommand {
            game_session_id: session,
            command_id: 1,
            item_fence: Some(fence),
        };

        if case == Case::ExpiredSelfTarget {
            // The target of this item route is the acting Character. Give
            // the existing grace-release owner an already elapsed deadline.
            assert!(
                owner
                    .save_conditions_at_actor_end(deps.actor, session)
                    .await
            );
            let before = h
                .root
                .read_character_conditions(&authority, fence.character_id)
                .await
                .map_err(debug)?
                .ok_or("condition checkpoint before expiry")?;
            deps.loss(&h, -1).await?;
            let mut admitted = deps.admitted;
            admitted.item_fence = Some(fence);
            admitted.first_entry = FirstEntryOutcome::Positioned;
            let release = tokio::time::timeout(
                std::time::Duration::from_secs(8),
                owner.release_after_grace(admitted),
            )
            .await?;
            assert_eq!(
                release,
                crate::gameplay_transport::connection::GraceExpiryResult::Released
            );
            assert_eq!(
                owner
                    .use_backpack_item(deps.actor, command, source)
                    .await
                    .disposition,
                UseDisposition::Rejected
            );
            let after = h
                .root
                .read_character_conditions(&authority, fence.character_id)
                .await
                .map_err(debug)?
                .ok_or("condition checkpoint after expiry")?;
            assert_eq!(after.conditions, before.conditions);
            assert_eq!(after.lease_generation, before.lease_generation);
            let (quantity, receipts) = condition_potion_costs(&h).await?;
            assert_eq!((quantity, receipts), (5, 0));
            drop(clock);
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            eprintln!("POSTGRES_CASE_COMPLETED {}", case.name());
            return Ok(());
        }

        if matches!(case, Case::LongerModifier | Case::ImmuneTarget) {
            verify_skill_potion_refusal(&h, &deps, &owner, &clock, command, source, case).await?;
            drop(clock);
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            eprintln!("POSTGRES_CASE_COMPLETED {}", case.name());
            return Ok(());
        }

        // Crystal 201189f8 potions.lua:21-26 limits Antidote to poison and allows
        // use without poison. Lines 141-147 return the container and count the dose.
        if case == Case::LostAck {
            let reply =
                with_lost_use_ack(owner.use_backpack_item(deps.actor, command, source)).await;
            assert_eq!(reply.disposition, UseDisposition::Rejected);
            assert!(deps.runtime.lock().await.actor_spell_reserved(deps.actor));
            let receipts: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_item_condition_potion_receipts")
                    .fetch_one(&h.pool)
                    .await?;
            assert_eq!(
                receipts, 1,
                "COMMIT completed before the acknowledgement was lost"
            );
            h.root.await_ready().await?;

            super::set_receipt_replay_generation(
                &h.pool,
                fence,
                fence.connection_generation.get() + 1,
            )
            .await?;
            let permit = owner.spell_lane_permit().await.map_err(debug)?;
            drop(permit);
            assert_eq!(
                owner
                    .use_backpack_item(
                        deps.actor,
                        UseCommand {
                            command_id: 2,
                            ..command
                        },
                        source,
                    )
                    .await
                    .disposition,
                UseDisposition::Rejected,
                "the predecessor connection cannot consume another dose"
            );
            super::set_receipt_replay_generation(&h.pool, fence, fence.connection_generation.get())
                .await?;
            assert_eq!(
                owner
                    .use_backpack_item(deps.actor, command, source)
                    .await
                    .disposition,
                UseDisposition::Committed
            );
        } else {
            let mut admitted = deps.admitted;
            admitted.first_entry = FirstEntryOutcome::Positioned;
            admitted.item_fence = Some(fence);
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 15, 18])
                    .ok_or("potion capabilities")?;
            let payload = encode_item_use_intent(&UseIntent {
                target: UseTarget::Item(NonZeroU64::new(2).ok_or("potion handle")?),
                use_with: None,
                use_with_map_item: None,
                use_with_position: None,
            })
            .map_err(debug)?;
            let (_, status, result, _) =
                exchange(&owner, admitted, 1, &payload, reference(key), None).await?;
            assert_eq!(status, CommandStatus::Accepted);
            assert_eq!(
                decode_use_result(&result).map_err(debug)?,
                UseDisposition::Committed
            );
        }
        {
            let runtime = deps.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let state = states
                .get(&runtime, deps.actor, session)
                .ok_or("recovered condition owner")?;
            assert!(!runtime.actor_spell_reserved(deps.actor));
            assert!(
                state
                    .conditions
                    .get(ConflictKey::Element(DotElement::Poison))
                    .is_none()
            );
            assert!(
                state
                    .conditions
                    .get(ConflictKey::Element(DotElement::Fire))
                    .is_some()
            );
        }

        if case == Case::HealAfterCleanse {
            let mut runtime = deps.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            record_phase(
                "dispel",
                &runtime,
                &states,
                deps.actor,
                session,
                owner.owner_now().get(),
                &[(2, 0, 140_000), (21, 1, 11_000)],
            )?;
            clock.set(80_000_000);
            let (_, vitals) = states
                .tick_in_environment(&mut runtime, &cells, deps.actor, session, owner.owner_now())
                .ok_or("healing pulse")?;
            assert_eq!(vitals.health, 496, "the second poison pulse was cleansed");
            let status = crate::gameplay_transport::condition_status::snapshot(
                &runtime,
                &states,
                deps.actor,
                session,
                owner.owner_now().get(),
            )
            .ok_or("live icons after healing")?;
            assert_eq!(
                status
                    .conditions
                    .iter()
                    .map(|row| (row.icon, row.sub_id, row.remaining_ms))
                    .collect::<Vec<_>>(),
                [(2, 0, 130_000), (21, 1, 1_000)],
            );
        }

        assert!(
            owner
                .save_conditions_at_actor_end(deps.actor, session)
                .await
        );
        let saved = h
            .root
            .read_character_conditions(&authority, fence.character_id)
            .await
            .map_err(debug)?
            .ok_or("condition checkpoint")?;
        assert_eq!(saved.lease_generation, fence.character_lease_generation);
        let rows = saved.conditions["conditions"]
            .as_array()
            .ok_or("condition rows")?;
        if case == Case::HealAfterCleanse {
            assert_eq!(rows.len(), 2);
            let restored = crate::gameplay_transport::condition_persistence::prepare(
                Some(&saved),
                fence.character_lease_generation + 1,
                pin.server_artifact_digest(),
                1_000_000,
            )
            .flatten()
            .ok_or("saved condition reload")?;
            let live = {
                let runtime = deps.runtime.lock().await;
                let states = owner.states.spell_states.lock().await;
                states
                    .get(&runtime, deps.actor, session)
                    .ok_or("live condition owner")?
                    .owned_conditions()
                    .visible_statuses(owner.owner_now().get())
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                restored.visible_statuses(1_000_000).collect::<Vec<_>>(),
                live
            );
        } else {
            assert_eq!(rows.len(), 1);
        }
        assert_eq!(rows[0]["definition"]["key"], "oteryn:test.fire");

        if case == Case::HealAfterCleanse {
            let position_fence = owner
                .current_quest_fence(session)
                .await
                .map_err(|()| "current vitals fence")?
                .ok_or("vitals fence")?;
            let previous = owner
                .read_admission_position(position_fence)
                .await
                .map_err(|()| "admission position")?;
            assert!(owner.track_restored(session, deps.actor, &previous, position_fence));
            assert_eq!(owner.write_due_last_positions(true).await, 0);
            let checkpoint = h
                .root
                .read_character_last_position(&authority, &h.node, position_fence)
                .await
                .map_err(debug)?
                .ok_or("durable vitals checkpoint")?;
            let vitals = checkpoint
                .record
                .vitals
                .ok_or("saved damaged-player vitals")?;
            assert_eq!((vitals.health(), vitals.mana()), (496, 1_000));

            clock.set(81_000_000);
            let mut runtime = deps.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let (_, vitals) = states
                .tick_in_environment(&mut runtime, &cells, deps.actor, session, owner.owner_now())
                .ok_or("regeneration expiry")?;
            assert_eq!(vitals.health, 496);
            record_phase(
                "expiry",
                &runtime,
                &states,
                deps.actor,
                session,
                owner.owner_now().get(),
                &[(2, 0, 129_000)],
            )?;
        }
        let costs: (i64, i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid),
                    (SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances
                     WHERE definition_production_key='oteryn:item.tibia.i285' AND lifecycle=1),
                    (SELECT count(*) FROM game_item_condition_potion_receipts),
                    (SELECT progress FROM game_character_achievement_progress
                     WHERE character_id=encode($2,'hex')::uuid AND achievement_key='oteryn:achievement/potion_addict')",
        )
        .bind(id(71).as_slice())
        .bind(id(41).as_slice())
        .fetch_one(&h.pool).await?;
        assert_eq!(costs, (4, 1, 1, 1));
        drop(clock);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED {}", case.name());
        Ok(())
    })
}

fn record_phase(
    phase: &str,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    now: u64,
    expected: &[(u8, u8, i64)],
) -> TestResult {
    let status =
        crate::gameplay_transport::condition_status::snapshot(runtime, states, actor, session, now)
            .ok_or("C08 condition projection")?;
    assert_eq!(
        status
            .conditions
            .iter()
            .map(|row| (row.icon, row.sub_id, row.remaining_ms))
            .collect::<Vec<_>>(),
        expected,
        "{phase} condition icons and remaining time",
    );
    let vitals = states
        .get(runtime, actor, session)
        .ok_or("C08 vitals owner")?
        .vitals();
    let status = status.encode().ok_or("C08 status payload")?;
    let vitals = encode_actor_vitals(&vitals).map_err(debug)?;
    eprintln!("C08_WIRE {phase} conditions={status:?} vitals={vitals:?}");
    Ok(())
}

async fn verify_skill_potion_refusal(
    h: &Harness,
    deps: &Dependencies,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    clock: &NativeOwnerClock<'_>,
    command: UseCommand,
    source: ItemKey,
    case: Case,
) -> TestResult {
    let read_state = || async {
        let runtime = deps.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let state = states
            .get(&runtime, deps.actor, command.game_session_id)
            .ok_or("active modifier owner")?;
        Ok::<_, Box<dyn std::error::Error>>((state.owned_conditions().clone(), state.vitals()))
    };
    let before = read_state().await?;
    assert_eq!(
        owner
            .use_backpack_item(deps.actor, command, source)
            .await
            .disposition,
        UseDisposition::Rejected
    );
    assert_eq!(read_state().await?, before);
    assert_eq!(condition_potion_costs(h).await?, (5, 0));

    if case == Case::ImmuneTarget {
        let runtime = deps.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let state = states
            .get_mut(&runtime, deps.actor, command.game_session_id)
            .ok_or("suppressed potion target")?;
        assert_eq!(state.conditions.set_suppressed(Default::default()), 0);
    } else {
        clock.set(owner.owner_now().get() + u64::from(2 * DURATION_MS) * 1_000);
    }
    let next = UseCommand {
        command_id: 2,
        ..command
    };
    assert_eq!(
        owner
            .use_backpack_item(deps.actor, next, source)
            .await
            .disposition,
        UseDisposition::Committed
    );
    let (conditions, vitals) = read_state().await?;
    let modifier = conditions
        .get(ConflictKey::SpellSkills(SUB_ID))
        .ok_or("new modifier")?;
    assert_eq!(
        modifier.definition().key(),
        ConditionPotion::Mastermind.key()
    );
    assert_eq!(
        modifier.remaining_duration_ms(owner.owner_now().get()),
        Some(i32::try_from(DURATION_MS)?)
    );
    assert_eq!(vitals, before.1);
    if case == Case::ImmuneTarget {
        let fire = ConflictKey::Element(DotElement::Fire);
        assert_eq!(conditions.get(fire), before.0.get(fire));
    }
    assert_eq!(condition_potion_costs(h).await?, (4, 1));
    Ok(())
}

async fn condition_potion_costs(h: &Harness) -> Result<(i64, i64), sqlx::Error> {
    sqlx::query_as(
        "SELECT (SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid),
                (SELECT count(*) FROM game_item_condition_potion_receipts)",
    )
    .bind(id(71).as_slice())
    .fetch_one(&h.pool)
    .await
}
