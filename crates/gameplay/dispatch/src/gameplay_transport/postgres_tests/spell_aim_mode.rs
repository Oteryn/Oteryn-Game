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
    ChannelContentPin, CharacterLease, MessageType, WorldId, decode_wire_envelope,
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
    ClientCommandValue, CommandStatus, actor_spell, decode_command_result, encode_client_command,
};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

/// The rat's health before the cast: far above one hit, so the health lost is the damage.
const RAT_HEALTH: i64 = 10_000;
/// Scorch: a level-1 sorcerer wave whose matrix centre is the tile next to the caster.
const SPELL: &str = "candidate:spell/scorch";
const MANA: i64 = 8;

#[test]
fn spell_aim_mode_postgres_cursor_wave_hits_the_cursor_direction_from_the_caster() -> TestResult {
    run_case("spell_aim_mode", false, None)
}

/// Capability 480: field 5 `aim_mode` CURSOR is refused without the capability and casts the
/// aimed wave with it, through the negotiated decode of the cast route.
#[test]
fn spell_aim_mode_postgres_capability_480_aim_mode_cursor_needs_the_capability() -> TestResult {
    run_case("spell_aim_mode_480", true, None)
}

#[test]
fn shield_slam_dispatch_halves_next_bite_health_damage_without_halving_reflection() -> TestResult {
    run_case("shield_slam", false, Some(false))
}

#[test]
fn shield_slam_dispatch_preserves_reflection_on_a_bite_with_conditions() -> TestResult {
    run_case("shield_slam_conditions", false, Some(true))
}

#[test]
fn shield_bash_hits_the_selected_creature_and_halves_only_its_next_bite() -> TestResult {
    if std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL").is_err() {
        return Ok(());
    }
    run_case("shield_bash", false, Some(false))
}

#[test]
fn divine_empowerment_mints_owned_ground_items_that_expire_after_five_seconds() -> TestResult {
    if std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL").is_err() {
        return Ok(());
    }
    run_case("divine_empowerment", false, None)
}

fn run_case(tag: &'static str, negotiated: bool, shield_slam_bite: Option<bool>) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(128 << 20)
        .spawn(move || {
            run(async move |admin| scenario(admin, tag, negotiated, shield_slam_bite).await)
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "spell aim mode thread panicked")?
        .map_err(Into::into)
}

async fn scenario(admin: String, tag: &str, negotiated: bool, shield_slam_bite: Option<bool>) -> TestResult {
    let field = tag == "divine_empowerment";
    let shield_slam = shield_slam_bite.is_some();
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
    owner.admit_premium(id(40), session);
    owner.admit_progression_session(&mut admitted).await;
    let progression = owner.progression_binding(session).ok_or("progression")?;
    let formula = native.training_formula().ok_or("training")?;
    let bash = tag == "shield_bash";
    let (vocation, spell_key, mana) = if field {
        ("paladin", "candidate:spell/divine_empowerment", 500)
    } else if bash {
        ("knight", "candidate:spell/shield_bash", 30)
    } else if shield_slam {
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
                amount: oteryn_simulation_determinism::ExactI64::new(if field { 30_000_000_000 } else { 6_000_000 }),
                context: progression.context.clone(),
                policy_revision: progression.policy_revision.clone(),
                reward_revision: progression.reward_revision.clone(),
                policy: progression.policy.clone(),
            },
        )
        .await
        .map_err(debug)?;
    if field {
        owner.states.test_owner_time.store(20_000_001, std::sync::atomic::Ordering::Relaxed);
        let data =
            oteryn_gameplay_progression::wheel_gem_data::WheelGemData::embedded().map_err(debug)?;
        let rules = std::sync::Arc::new(
            crate::durability::character_wheel::WheelRuleset::from_catalogue(
                data.revision(),
                data.wheel(),
            )
            .map_err(debug)?,
        );
        owner.wheel_ruleset = Some(rules.clone());
        let purchase = super::atelier_fixtures::fixture::prepare(&h).await?;
        let fence = current_fence(&owner, session).await?;
        assert!(matches!(
            owner
                .revision_sequencer
                .acquire(fence.character_id)
                .await
                .commit_npc_purchase(&h.root, &authority, &h.node, fence, purchase, &premium)
                .await
                .map_err(debug)?,
            crate::durability::npc_purchase::PurchaseOutcome::Committed(_)
        ));
        let mut points = [0; 36];
        for (index, slot) in data.wheel()["topology"]
            .as_array()
            .ok_or("Wheel topology")?
            .iter()
            .enumerate()
        {
            if slot["domain"] == "blue" {
                points[index] =
                    u16::try_from(slot["capacity"].as_u64().ok_or("Wheel slot capacity")?)?;
            }
        }
        let fence = current_fence(&owner, session).await?;
        assert!(matches!(
            owner
                .revision_sequencer
                .acquire(fence.character_id)
                .await
                .commit_wheel(
                    &h.root,
                    &authority,
                    &h.node,
                    fence,
                    crate::durability::character_wheel::WheelChangeRequest {
                        occurrence:
                            crate::durability::character_wheel::WheelOccurrence::from_bytes(id(92))
                                .map_err(debug)?,
                        expected_wheel_revision: 0,
                        slots: crate::durability::character_wheel::WheelSlots::new(points)
                            .map_err(debug)?,
                        vessels: None,
                    },
                    rules,
                    crate::durability::character_wheel::WheelChangeFacts { at_temple: false },
                    &premium,
                )
                .await
                .map_err(debug)?,
            crate::durability::character_wheel::WheelCommitOutcome::Committed(_)
        ));
    }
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
        // The rat stands on the tile east of the caster, the aimed wave's origin.
        runtime
            .realize_activation_spawns(vec![(
                vec![(caster.x + 1, caster.y, caster.floor)],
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
        runtime
            .set_test_creature_health(target, RAT_HEALTH)
            .map_err(debug)?;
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
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[6, 7])
            .ok_or("chat capabilities")?;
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
    let payload = if shield_slam || field {
        actor_spell::encode_spell_cast_intent(&actor_spell::SpellCastIntent {
            spell,
            target: if bash {
                actor_spell::SpellTarget::Position(actor_spell::SpellTargetPosition {
                    x: caster.x + 1,
                    y: caster.y,
                    floor: caster.floor.abs(),
                })
            } else {
                actor_spell::SpellTarget::None
            },
            aim_at_target: false,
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
        let refused = exchange(
            &owner,
            &mut admitted,
            &[(
                actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                payload.clone(),
            )],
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
    let results = exchange(
        &owner,
        &mut admitted,
        &[(
            actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            payload,
        )],
    )
    .await?;
    assert_eq!(
        actor_spell::decode_spell_cast_result(&results[0].1).map_err(debug)?,
        actor_spell::SpellCastDisposition::Cast
    );
    if !field {
    let hit = deps
        .runtime
        .lock()
        .await
        .live_creature_health(target)
        .ok_or("rat survives")?;
    assert!(
        hit < u64::try_from(RAT_HEALTH)?,
        "the aimed wave must damage the creature next to the caster: {hit}"
    );
    } else {
        assert_known_field_lifetime(&h, &owner, session).await?;
    }
    let after = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("after vitals")?
        .1
        .mana;
    assert_eq!(i64::from(before) - i64::from(after), mana, "mana");
    if let Some(with_conditions) = shield_slam_bite {
        assert_shield_slam_bites(&owner, actor, session, target, with_conditions).await?;
        eprintln!("SHIELD_SLAM_POSTGRES_CASE_COMPLETED");
    }
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    commands: &[(u32, Vec<u8>)],
) -> TestResult<Vec<(CommandStatus, Vec<u8>)>> {
    let session = *admitted;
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
            loop {
                let frame = super::item_look_fixtures::read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::CommandResult {
                    let result = decode_command_result(envelope.payload()).map_err(debug)?;
                    results.push((result.status, result.payload.to_vec()));
                    break;
                }
            }
        }
        client.shutdown().await?;
        Ok(results)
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

async fn assert_known_field_lifetime(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: crate::foundation::GameSessionId,
) -> TestResult {
    let lifetimes: Vec<i64> = sqlx::query_scalar(
        "SELECT l.expires_at_unix_ms-r.occurred_at_unix_ms
           FROM game_spell_item_lines l JOIN game_spell_item_receipts r USING(transaction_id)
           JOIN game_item_ground_locations g USING(item_instance_id)
          WHERE r.game_session_id=encode($1,'hex')::uuid AND l.operation_kind=1
            AND l.definition_production_key='oteryn:item.tibia.i40450'",
    )
    .bind(session.as_bytes().as_slice())
    .fetch_all(&h.pool)
    .await?;
    assert!(!lifetimes.is_empty() && lifetimes.len() <= 9);
    assert!(lifetimes.iter().all(|lifetime| *lifetime == 5000));

    // Advance only the fixture's recorded expiry. The real item owner performs the removal.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE game_spell_item_lines l SET expires_at_unix_ms=1
           FROM game_spell_item_receipts r WHERE l.transaction_id=r.transaction_id
            AND r.game_session_id=encode($1,'hex')::uuid AND l.operation_kind=1
            AND l.definition_production_key='oteryn:item.tibia.i40450'",
    )
    .bind(session.as_bytes().as_slice())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    owner
        .states
        .spell_states
        .lock()
        .await
        .next_item_deadline_pass_us = 0;
    owner.root.await_ready().await?;
    owner.drain_source_item_deadlines().await;
    let remaining: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_spell_item_lines l JOIN game_spell_item_receipts r USING(transaction_id)
           JOIN game_item_ground_locations g USING(item_instance_id)
          WHERE r.game_session_id=encode($1,'hex')::uuid AND l.operation_kind=1
            AND l.definition_production_key='oteryn:item.tibia.i40450'",
    ).bind(session.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(remaining, 0);
    Ok(())
}
