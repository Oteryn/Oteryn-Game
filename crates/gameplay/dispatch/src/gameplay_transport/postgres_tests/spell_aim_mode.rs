//! WU26-14 (Winter Update 2026 test server): a wave cast aimed at the cursor tile through the
//! wire command, the cast route and the ordinary combat preparation, with real Character owners.
//! The old `aim_at_target` flag with a POSITION is the CURSOR option; a session holding capability
//! 480 sends field 5 `aim_mode` CURSOR instead, which a session without it has refused.
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};
use super::fixture::{Harness, debug, id, join_two, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceRewardOccurrence,
};
use crate::foundation::{
    ChannelContentPin, CharacterLease, ExactActorRef, MessageType, WorldId, decode_wire_envelope,
};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::spell_character_facts::{CastFactsLoad, load_character_cast_facts};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, actor_spell, attack, decode_command_result,
    decode_state_delta, encode_client_command, presentation, world_spatial,
    world_spatial_entities as entities,
};
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

/// The rat's health before the cast: far above one hit, so the health lost is the damage.
const RAT_HEALTH: i64 = 10_000;
/// Scorch: a level-1 sorcerer wave whose matrix centre is the tile next to the caster.
const SPELL: &str = "candidate:spell/scorch";
const MANA: i64 = 8;

#[test]
fn spell_aim_mode_postgres_cursor_wave_hits_the_cursor_direction_from_the_caster() -> TestResult {
    run_case("spell_aim_mode", Case::Cursor)
}

/// Capability 480: field 5 `aim_mode` CURSOR is refused without the capability and casts the
/// aimed wave with it, through the negotiated decode of the cast route.
#[test]
fn spell_aim_mode_postgres_capability_480_aim_mode_cursor_needs_the_capability() -> TestResult {
    run_case("spell_aim_mode_480", Case::NegotiatedCursor)
}

#[test]
fn shield_slam_dispatch_halves_next_bite_health_damage_without_halving_reflection() -> TestResult {
    run_case("shield_slam", Case::ShieldSlam { conditions: false })
}

#[test]
fn shield_slam_dispatch_preserves_reflection_on_a_bite_with_conditions() -> TestResult {
    run_case(
        "shield_slam_conditions",
        Case::ShieldSlam { conditions: true },
    )
}

/// A fed Sorcerer keeps receiving three-second mana regeneration after Scorch while another
/// spell work item holds the Channel spell lane.
#[test]
fn fed_sorcerer_publishes_mana_every_three_seconds_after_scorch_with_a_busy_spell_lane()
-> TestResult {
    run_case("mana_regen_cadence", Case::ManaCadence)
}

#[test]
fn creature_damage_postgres_aimed_scorch_projects_health_and_damage() -> TestResult {
    run_case("creature_damage_scorch", Case::HeldTarget)
}

#[derive(Clone, Copy)]
enum Case {
    Cursor,
    NegotiatedCursor,
    HeldTarget,
    ShieldSlam { conditions: bool },
    ManaCadence,
}

fn run_case(tag: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(128 << 20)
        .spawn(move || {
            run(async move |admin| scenario(admin, tag, case).await)
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "spell aim mode thread panicked")?
        .map_err(Into::into)
}

async fn scenario(admin: String, tag: &str, case: Case) -> TestResult {
    let held_target = matches!(case, Case::HeldTarget);
    let negotiated = matches!(case, Case::NegotiatedCursor);
    let check_mana_cadence = matches!(case, Case::ManaCadence);
    let shield_slam = matches!(case, Case::ShieldSlam { .. });
    let h = Harness::create_with_admission_seed(admin, tag, false, false).await?;
    prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = production_generation_with_source(
        world,
        "content-1",
        Some(include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        )),
    )
    .map_err(debug)?;
    let active = controller.active().ok_or("active")?;
    let native = active.native_gameplay().ok_or("native")?;
    let room = pin.qualified_room().clone();
    let cp = ChannelContentPin::from_activation(
        world,
        1,
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (2, 11, -7),
    );
    let mut deps = Dependencies::with_content_and_capacity(
        cp,
        room.clone(),
        native.spell_book().clone(),
        3,
    )?;
    deps.combat_room = Some(room);
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(active);
    owner.premium_coordinator = Some(&premium);
    let mut admitted = deps.admitted;
    let actor = deps.actor;
    let session = admitted.game_session_id;
    if check_mana_cadence {
        owner.states.test_owner_time.store(1, Ordering::Relaxed);
    }
    owner.admit_premium(id(40), session);
    owner.admit_progression_session(&mut admitted).await;
    let progression = owner.progression_binding(session).ok_or("progression")?;
    let formula = native.training_formula().ok_or("training")?;
    let (vocation, spell_key, mana) = if shield_slam {
        ("knight", "candidate:spell/shield_slam", 110)
    } else {
        ("sorcerer", SPELL, MANA)
    };
    let build = convert_vocation(formula, &DurableBuildState::default(), vocation)
        .map_err(debug)?;
    h.root
        .commit_character_build(
            &authority,
            &h.node,
            current_fence(&owner, session).await?,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before: DurableBuildState::default(),
                after: build.clone(),
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
    h.root
        .commit_character_experience(
            &authority,
            &h.node,
            current_fence(&owner, session).await?,
            ExperienceAwardRequest {
                occurrence: ExperienceRewardOccurrence::from_bytes(id(91)).map_err(debug)?,
                amount: oteryn_simulation_determinism::ExactI64::new(if held_target {
                    17_400
                } else {
                    6_000_000
                }),
                context: progression.context.clone(),
                policy_revision: progression.policy_revision.clone(),
                reward_revision: progression.reward_revision.clone(),
                policy: progression.policy.clone(),
            },
        )
        .await
        .map_err(debug)?;
    let CastFactsLoad::Ready { facts, .. } = load_character_cast_facts(
        &h.root,
        &authority,
        current_fence(&owner, session).await?.character_id,
    )
    .await
    else {
        return Err("durable caster facts".into());
    };
    assert!(i64::from(facts.max_mana) >= mana, "max mana");
    let target;
    let target_health;
    let caster;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(
                    crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                    2,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        // A first entry has no facing yet: the aim gives the wave its direction.
        caster = runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        if shield_slam {
            let position = runtime.read_actor_position(actor).map_err(debug)?;
            runtime.borrow_movement_position().commit_turn(
                position, crate::foundation::MovementFacing::East,
            ).map_err(debug)?;
        }
        runtime
            .install_companion_policies(native.policies().clone())
            .map_err(debug)?;
        let health = runtime
            .companion_policy("oteryn:creature.rat")
            .map_err(debug)?
            .maximum_health;
        // A held target stays out of melee range so only the spell can damage it.
        let distance = if held_target { 2 } else { 1 };
        runtime
            .realize_activation_spawns(vec![(
                vec![(caster.x + distance, caster.y, caster.floor)],
                60_000,
                5_000,
                "oteryn:creature.rat".into(),
                u64::try_from(health)?,
            )])
            .map_err(|error| format!("realize aim target spawn: {error:?}"))?;
        target = runtime
            .visible_entities()
            .creatures
            .first()
            .ok_or("rat")?
            .actor;
        target_health = if held_target {
            u64::try_from(health)?
        } else {
            runtime
                .set_test_creature_health(target, RAT_HEALTH)
                .map_err(debug)?;
            u64::try_from(RAT_HEALTH)?
        };
        let mut states = owner.states.spell_states.lock().await;
        assert!(
            states
                .initialize(&runtime, actor, session, facts, (0, 0), owner.owner_now())
                .is_some()
        );
        assert!(states.load_owned_build(&runtime, actor, session, &build));
        states
            .get_mut(&runtime, actor, session)
            .ok_or("caster")?
            .enable_owned_training(&build, formula)
            .map_err(debug)?;
        if check_mana_cadence {
            let state = states.get_mut(&runtime, actor, session).ok_or("caster")?;
            *state = state.after_food(176, 0).ok_or("feed Sorcerer")?;
        }
    }
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&h.pool).await?;
    {
        let mut tx = h.pool.begin().await?;
        // Fixture custody only, as in the crosshair cases.
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        // Combat mode 1 is Attack; the attack formulas refuse an unknown mode.
        sqlx::query("UPDATE game_character_equipment_state SET combat_mode=1 WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(41).as_slice())
            .execute(&mut *tx)
            .await?;
        if shield_slam {
            sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item','oteryn:item.tibia.i3420','definition-r1',1,1,encode($1,'hex')::uuid)")
                .bind(id(112).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,6,encode($3,'hex')::uuid,encode($3,'hex')::uuid)")
                .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(id(112).as_slice()).execute(&mut *tx).await?;
        }
        tx.commit().await?;
    }
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
    h.root
        .initialize_familiar_group(
            &authority,
            &h.node,
            current_fence(&owner, session).await?,
        )
        .await
        .map_err(debug)?;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session)
            .await?
            .0;
    admitted.item_fence = item_fence_of(current);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let offered = crate::gameplay_transport::native_cue_offer::offered(
        owner.offered_capabilities(),
        held_target,
    );
    let requested: &[u32] = if held_target {
        &[
            4,
            6,
            7,
            attack::CAPABILITY_ATTACK_V1,
            presentation::CAPABILITY_PRESENTATION_V1,
        ]
    } else {
        &[6, 7]
    };
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(&offered, requested).ok_or("cast capabilities")?;
    let spell = (1..=deps.spells.source_len())
        .find_map(|i| {
            std::num::NonZeroU32::new(u32::try_from(i).ok()?).filter(|i| {
                deps.spells
                    .source_indexed(*i)
                    .is_some_and(|(s, active)| active && s.key == spell_key)
            })
        })
        .ok_or("spell index")?;
    let before = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("before vitals")?
        .1
        .mana;
    // The cursor lies four tiles beyond the rat: a position cast would start the wave there and
    // miss it; the aimed wave turns east and starts next to the caster.
    let cursor = actor_spell::SpellTarget::Position(actor_spell::SpellTargetPosition {
        x: caster.x + 5,
        y: caster.y,
        floor: caster.floor.abs(),
    });
    let payload = if shield_slam {
        actor_spell::encode_spell_cast_intent(&actor_spell::SpellCastIntent {
            spell,
            target: actor_spell::SpellTarget::None,
            aim_at_target: false,
        })
    } else if held_target {
        actor_spell::encode_spell_cast_intent(&actor_spell::SpellCastIntent {
            spell,
            target: actor_spell::SpellTarget::AttackTarget,
            aim_at_target: true,
        })
    } else if negotiated {
        actor_spell::encode_aimed_spell_cast_intent(&actor_spell::AimedSpellCastIntent {
            intent: actor_spell::SpellCastIntent {
                spell,
                target: cursor,
                aim_at_target: false,
            },
            aim_mode: Some(actor_spell::SpellAimMode::Cursor),
        })
        .map_err(debug)?
    } else {
        actor_spell::encode_spell_cast_intent(&actor_spell::SpellCastIntent {
            spell,
            target: cursor,
            aim_at_target: true,
        })
    };
    if negotiated {
        // Without capability 480 field 5 is unknown: the route refuses it and nothing is spent.
        let (refused, _) = exchange(
            &owner,
            &mut admitted,
            &[(
                actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                payload.clone(),
            )],
            None,
        )
        .await?;
        assert_eq!(
            actor_spell::decode_spell_cast_result(&refused[0].1).map_err(debug)?,
            actor_spell::SpellCastDisposition::Rejected
        );
        assert_eq!(
            deps.runtime.lock().await.live_creature_health(target),
            Some(u64::try_from(RAT_HEALTH)?),
            "the refused cast must not damage the creature"
        );
        let unchanged = owner
            .observe_vitals(actor, session)
            .await
            .ok_or("refused vitals")?
            .1
            .mana;
        assert_eq!(unchanged, before, "the refused cast must not spend mana");
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[6, 7, actor_spell::CAPABILITY_SPELL_AIM_MODE_V1],
        )
        .ok_or("aim mode capabilities")?;
        assert!(
            admitted
                .continuity
                .selected_capabilities
                .contains(actor_spell::CAPABILITY_SPELL_AIM_MODE_V1),
            "capability 480 selected"
        );
    }
    if check_mana_cadence {
        owner
            .states
            .test_owner_time
            .store(250_001, Ordering::Relaxed);
    }
    let mut commands = Vec::new();
    if held_target {
        commands.push((
            attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
            attack::encode_attack_target_intent(Some(&entity(target))).map_err(debug)?,
        ));
    }
    commands.push((
        actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
        payload,
    ));
    let damage_target = held_target.then_some((
        target,
        world_spatial::ActorPosition {
            x: caster.x + 2,
            y: caster.y,
            floor: caster.floor.abs(),
        },
    ));
    let (results, damage) = exchange(&owner, &mut admitted, &commands, damage_target).await?;
    if held_target {
        assert_eq!(results[0].0, CommandStatus::Accepted);
        assert_eq!(
            attack::decode_attack_intent_result(&results[0].1).map_err(debug)?,
            attack::AttackIntentDisposition::Ok,
        );
    }
    let cast = results.last().ok_or("cast reply")?;
    assert_eq!(cast.0, CommandStatus::Accepted);
    assert_eq!(
        actor_spell::decode_spell_cast_result(&cast.1).map_err(debug)?,
        actor_spell::SpellCastDisposition::Cast
    );
    let hit = deps
        .runtime
        .lock()
        .await
        .live_creature_health(target)
        .ok_or("rat survives")?;
    assert!(
        hit < target_health,
        "the aimed wave must damage the creature next to the caster: {hit}"
    );
    if held_target {
        assert_eq!(damage, target_health - hit);
        eprintln!("AIMED_SCORCH_PRESENTATION_POSTGRES_CASE_COMPLETED");
    }
    let after = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("after vitals")?
        .1
        .mana;
    assert_eq!(i64::from(before) - i64::from(after), mana, "mana");
    if let Case::ShieldSlam { conditions } = case {
        assert_shield_slam_bites(&owner, actor, session, target, conditions).await?;
        eprintln!("SHIELD_SLAM_POSTGRES_CASE_COMPLETED");
    }
    if check_mana_cadence {
        crate::gameplay_transport::connection::check_mana_publication_while_spell_lane_is_held(
            &owner, admitted, after,
        )
        .await
        .map_err(|error| error.to_string())?;
        eprintln!("MANA_REGEN_CADENCE_POSTGRES_CASE_COMPLETED");
    }
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

fn entity(actor: ExactActorRef) -> entities::EntityRef {
    entities::EntityRef {
        identity: actor.placement_identity(),
        generation: actor.actor_local_generation(),
    }
}

async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    commands: &[(u32, Vec<u8>)],
    damage_target: Option<(ExactActorRef, world_spatial::ActorPosition)>,
) -> TestResult<(Vec<(CommandStatus, Vec<u8>)>, u64)> {
    let session = *admitted;
    let attacker = session.runtime_actor;
    let first_command_id = admitted.continuity.next_command_id;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async move { serve_admitted(&mut server, session, owner, IDLE_LIVENESS).await };
    let driving = async move {
        loop {
            let frame = super::item_look_fixtures::read_frame(&mut client).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        let mut results = Vec::new();
        let mut damage = 0;
        let mut damaged = false;
        for (offset, (kind, payload)) in commands.iter().enumerate() {
            let frame = encode_client_command(
                session.continuity.connection_generation,
                &ClientCommandValue {
                    command_id: first_command_id + offset as u64,
                    command_type: *kind,
                    payload,
                },
            )
            .map_err(debug)?;
            client.write_u32(u32::try_from(frame.len())?).await?;
            client.write_all(&frame).await?;
            let observe_damage = damage_target.filter(|_| offset + 1 == commands.len());
            while results.len() <= offset || (observe_damage.is_some() && (damage == 0 || !damaged))
            {
                let frame = super::item_look_fixtures::read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::CommandResult {
                    let result = decode_command_result(envelope.payload()).map_err(debug)?;
                    assert_eq!(result.command_id, first_command_id + offset as u64);
                    assert_eq!(results.len(), offset, "one terminal cast result");
                    results.push((result.status, result.payload.to_vec()));
                }
                if let Some((target, impact)) = observe_damage
                    && envelope.message_type() == MessageType::StateDelta
                {
                    let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                    if delta.domain_id == presentation::STATE_DOMAIN_WORLD_PRESENTATION {
                        for event in
                            presentation::decode_presentation_batch(delta.payload).map_err(debug)?
                        {
                            if let presentation::PresentationEventKind::ValueText {
                                kind: presentation::PresentationValueKind::DamageDealt,
                                position,
                                target: affected,
                                attacker: source,
                                primary,
                                ..
                            } = event.kind
                                && affected == entity(target)
                            {
                                assert_eq!(source, attacker.map(entity));
                                assert_eq!(position, impact);
                                assert_eq!(primary.color, presentation::PresentationColor::Orange);
                                assert_eq!(damage, 0, "the cast publishes one hit on the Rat");
                                damage = primary.value;
                            }
                        }
                    }
                    if delta.domain_id == world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY {
                        let view = entities::decode_world_spatial_entities_delta(delta.payload)
                            .map_err(debug)?;
                        damaged |= view.update.iter().any(|row| row.entity == entity(target)
                            && matches!(row.detail, entities::EntityDetail::Actor { health_percent, .. } if health_percent < 100));
                    }
                }
            }
        }
        client.shutdown().await?;
        Ok((results, damage))
    };
    let (end, results): (_, TestResult<_>) =
        tokio::time::timeout(Duration::from_secs(45), join_two(serving, driving)).await?;
    match end {
        crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenDisconnected(current) => {
            *admitted = current
        }
        other => return Err(format!("spell aim mode serving ended: {other:?}").into()),
    }
    results
}

async fn assert_shield_slam_bites(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
    target: crate::foundation::ExactActorRef,
    with_conditions: bool,
) -> TestResult {
    use crate::ability::creature_bite::CreatureBiteVitals;
    use crate::gameplay_transport::attack::player_block::{
        IncomingCharm, IncomingMeleeConditions, PlayerBiteVitals,
    };
    use crate::foundation::ConditionDefinition;
    use oteryn_gameplay_domain::domain::condition::{ConditionValues, SpeedRange};
    use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

    let mut runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let mut attacks = owner.states.attack.lock().await;
    let mut trained = Default::default();
    let start = owner.owner_now().get();
    let mut health = states.get(&runtime, actor, session).ok_or("player state")?.vitals().health;
    states.get_mut(&runtime, actor, session).ok_or("player state")?
        .install_equipped_offence(
            oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence {
                reflect_percent: 250,
                ..Default::default()
            },
        );
    // Use the live monster auto-attack's hit commit, with a fixed post-block magnitude.
    for (sequence, expected) in [(1, 20), (2, 40)] {
        let now = crate::foundation::owner_timer::SemanticTimeMicros::from_micros(start + sequence);
        let source_before = runtime.live_creature_health(target).ok_or("live source")?;
        let occurrence = DecisionOccurrenceId::from_bytes(id(u8::try_from(sequence)?));
        let root = GameplayDecisionRoot::from_bytes([1; 32]);
        let conditions = if with_conditions {
            Some(IncomingMeleeConditions {
                source: target,
                definitions: vec![ConditionDefinition::new(
                    "fixture.bite_haste",
                    1,
                    ConditionValues::Speed {
                        paralysis: false,
                        duration_ms: 1_000,
                        range: SpeedRange { a_min: 0, a_max: 0, b_min: 5, b_max: 5 },
                    },
                ).ok_or("bite condition")?],
                root: root.clone(),
                occurrence,
                occurrence_text: format!("shield-slam-bite:{sequence}"),
                stamp: runtime.issue_owner_work().map_err(debug)?,
            })
        } else {
            None
        };
        let mut bite = PlayerBiteVitals {
            quest_sessions: None,
            charm: Some(IncomingCharm {
                source: target,
                catalogue: owner.imported_charms,
                root,
                occurrence,
                sequence,
                race: "oteryn:creature.rat",
                base_damage: 40,
            }),
            conditions,
            states: &mut states,
            attack: &mut attacks,
            formula: None,
            trained: &mut trained,
        };
        let hit = bite.apply_creature_damage(&mut runtime, actor, session, 40, now)
            .ok_or("monster auto-attack hit")?;
        assert_eq!(hit.damage.applied, expected, "committed auto-attack {sequence}");
        assert_eq!(
            runtime.live_creature_health(target),
            Some(source_before - 1),
            "2.5% reflection uses the full 40-point bite",
        );
        let after = states.get(&runtime, actor, session).ok_or("player state")?.vitals().health;
        assert_eq!(health - after, expected, "auto-attack {sequence} damage");
        health = after;
    }
    Ok(())
}
