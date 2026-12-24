//! C18a. The held opponent controls native wave aim while ordinary casts use facing.
use super::appearance_change_postgres_fixtures::observer_visibility_tests as observer;
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};
use super::fixture::{Harness, debug, id, join_two, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceRewardOccurrence,
};
use crate::foundation::{
    AuthenticatedTransportRefV1, ChannelContentPin, CharacterLease, ExactActorRef, GameSessionId,
    MessageType, WorldId, decode_wire_envelope,
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
    IDLE_LIVENESS, ResumeAttempt, serve_admitted,
};
use crate::gameplay_transport::spell_character_facts::{CastFactsLoad, load_character_cast_facts};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, actor_spell, attack, decode_command_result,
    encode_client_command, world_spatial_entities::EntityRef,
};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[path = "client_e2e/c18a.rs"]
mod c18a;

const HEALTH: u64 = 10_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    ClientAim,
    Aim,
    Facing,
    Stale,
    OutOfView,
    OffFloor,
    Obstructed,
    Protected,
    Player,
    InvisiblePlayer,
    Replay,
    KillReply,
}

#[test]
fn f_c18a_native_held_diagonal_aim_takes_precedence_over_facing() -> TestResult {
    run_case(
        "f_c18a_native_held_diagonal_aim_takes_precedence_over_facing",
        Case::Aim,
    )
}

#[test]
fn f_c18a_ordinary_cast_uses_facing_with_a_held_opponent() -> TestResult {
    run_case(
        "f_c18a_ordinary_cast_uses_facing_with_a_held_opponent",
        Case::Facing,
    )
}

#[test]
fn f_c18a_retired_held_target_refuses_without_facing_fallback() -> TestResult {
    run_case(
        "f_c18a_retired_held_target_refuses_without_facing_fallback",
        Case::Stale,
    )
}

#[test]
fn f_c18a_held_target_leaving_view_refuses_without_facing_fallback() -> TestResult {
    run_case(
        "f_c18a_held_target_leaving_view_refuses_without_facing_fallback",
        Case::OutOfView,
    )
}

#[test]
fn f_c18a_held_target_on_another_floor_refuses_without_payment() -> TestResult {
    run_case(
        "f_c18a_held_target_on_another_floor_refuses_without_payment",
        Case::OffFloor,
    )
}

#[test]
fn f_c18a_wall_between_caster_and_held_opponent_refuses_without_payment() -> TestResult {
    run_case(
        "f_c18a_wall_between_caster_and_held_opponent_refuses_without_payment",
        Case::Obstructed,
    )
}

#[test]
fn f_c18a_held_opponent_entering_protection_zone_refuses_without_payment() -> TestResult {
    run_case(
        "f_c18a_held_opponent_entering_protection_zone_refuses_without_payment",
        Case::Protected,
    )
}

#[test]
fn f_c18a_native_strike_harms_only_held_player_and_facing_strike_hits_the_rat() -> TestResult {
    run_case(
        "f_c18a_native_strike_harms_only_held_player_and_facing_strike_hits_the_rat",
        Case::Player,
    )
}

#[test]
fn f_c18a_held_player_turning_invisible_refuses_without_payment_or_harm() -> TestResult {
    run_case(
        "f_c18a_held_player_turning_invisible_refuses_without_payment_or_harm",
        Case::InvisiblePlayer,
    )
}

#[test]
fn f_c18a_lost_cast_reply_replays_after_retarget_and_fences_old_generation() -> TestResult {
    run_case(
        "f_c18a_lost_cast_reply_replays_after_retarget_and_fences_old_generation",
        Case::Replay,
    )
}

#[test]
fn f_c18a_lethal_cast_answers_before_its_kill_settles_and_logout_still_waits() -> TestResult {
    run_case(
        "f_c18a_lethal_cast_answers_before_its_kill_settles_and_logout_still_waits",
        Case::KillReply,
    )
}

fn run_case(name: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async move |admin| scenario(admin, name, case).await)
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "held-target test thread panicked")?
        .map_err(Into::into)
}

async fn scenario(admin: String, tag: &str, case: Case) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "c18a_held_wave", false, false).await?;
    h.run_clean(async |h| exercise(h, case).await).await?;
    eprintln!("POSTGRES_CASE_COMPLETED {tag}");
    Ok(())
}

async fn exercise(h: &Harness, case: Case) -> TestResult {
    let recovery = if case == Case::Replay {
        let evidence = RecoverySource::start(h).await?;
        prepare_owned_session(h).await?;
        Some(evidence)
    } else {
        prepare_current_session(h).await?;
        None
    };
    let pvp = matches!(case, Case::Player | Case::InvisiblePlayer);
    if pvp {
        h.seed_pvp_target().await?;
        observer::admit(h).await?;
    }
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
    let source_map = matches!(case, Case::OffFloor | Case::Obstructed | Case::Protected);
    let floor = if source_map { -7 } else { 7 };
    let room = if source_map {
        pin.qualified_room().clone()
    } else {
        let bundle =
            crate::map::spell_tiles::tests::movement_arena::rectangle((0, 0), (24, 24), -7);
        pin.qualified_room()
            .bundle_view(
                bundle
                    .movement_cells(pin.qualified_room().movement_cells())
                    .map_err(debug)?,
                bundle.frame_binding_digest(world),
                bundle.map_revision_digest(),
                crate::content::NativeEntryStart { x: 2, y: 11, floor },
            )
            .ok_or("native room")?
    };
    let start = if case == Case::Protected {
        (4, 9, floor)
    } else {
        (2, 11, floor)
    };
    let cp = ChannelContentPin::from_activation(
        world,
        1,
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        start,
    );
    let mut deps =
        Dependencies::with_content_and_capacity(cp, room.clone(), native.spell_book().clone(), 8)?;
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
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner
        .states
        .test_owner_time
        .store(1, std::sync::atomic::Ordering::Relaxed);
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
    owner.premium_coordinator = Some(&premium);
    let mut admitted = deps.admitted;
    let actor = deps.actor;
    let session = admitted.game_session_id;
    owner.admit_premium(id(40), session);
    owner.admit_progression_session(&mut admitted).await;
    let progression = owner.progression_binding(session).ok_or("progression")?;
    let formula = native.training_formula().ok_or("training")?;
    let build =
        convert_vocation(formula, &DurableBuildState::default(), "sorcerer").map_err(debug)?;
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
                amount: oteryn_simulation_determinism::ExactI64::new(if pvp { 98_800 } else { 1 }),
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
    assert_eq!(facts.magic_level, 0);
    if pvp {
        assert!(facts.level >= 8);
    } else {
        assert_eq!(facts.level, 1);
    }

    let (east, north, held, held_ref, replacement);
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
        let position = runtime.read_actor_position(actor).map_err(debug)?;
        let caster = position.position();
        runtime
            .borrow_movement_position()
            .commit_turn(
                position,
                if source_map {
                    crate::foundation::MovementFacing::South
                } else {
                    crate::foundation::MovementFacing::North
                },
            )
            .map_err(debug)?;
        runtime
            .install_companion_policies(native.policies().clone())
            .map_err(debug)?;
        let held_y = if case == Case::ClientAim {
            // The client sends ATTACK_TARGET, which uses the exact bearing.
            // Hold a rat due east to distinguish the wave from north-facing fallback.
            caster.y
        } else {
            caster.y + 3
        };
        let coordinates = [
            (caster.x + 1, caster.y, caster.floor),
            (
                caster.x,
                caster.y + if source_map { 1 } else { -1 },
                caster.floor,
            ),
            (caster.x + 3, held_y, caster.floor),
        ];
        let rat_maximum = runtime
            .companion_policy("oteryn:creature.rat")
            .map_err(debug)?
            .maximum_health;
        runtime
            .realize_activation_spawns(vec![(
                coordinates.to_vec(),
                60_000,
                5_000,
                "oteryn:creature.rat".into(),
                u64::try_from(rat_maximum)?,
            )])
            .map_err(|error| format!("realize wave fixture rats: {error:?}"))?;
        let visible = runtime.visible_entities();
        let rat_at = |index: usize| {
            let (x, y, floor) = coordinates[index];
            visible
                .creatures
                .iter()
                .find(|rat| (rat.position.x, rat.position.y, rat.position.floor) == (x, y, floor))
                .ok_or("wave probe rat")
        };
        east = rat_at(0)?.actor;
        let north_rat = rat_at(1)?;
        north = north_rat.actor;
        replacement = EntityRef {
            identity: north.placement_identity(),
            generation: north_rat.generation,
        };
        let opponent = rat_at(2)?;
        held = opponent.actor;
        held_ref = EntityRef {
            identity: held.placement_identity(),
            generation: opponent.generation,
        };
        for rat in [east, north, held] {
            runtime
                .set_test_creature_health(rat, i64::try_from(HEALTH)?)
                .map_err(debug)?;
        }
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
        tx.commit().await?;
    }
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
    h.root
        .initialize_familiar_group(&authority, &h.node, current_fence(&owner, session).await?)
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
    if pvp {
        let victim = observer::initialize(&deps, &owner).await?;
        let victim_session = GameSessionId::decode(&id(110)).map_err(debug)?;
        let victim_ref = {
            let mut runtime = deps.runtime.lock().await;
            runtime.remove_encounter_actor(east).map_err(debug)?;
            let original = runtime.read_actor_position(victim).map_err(debug)?;
            let next = crate::foundation::MovementLocalPosition {
                x: 3,
                ..original.position()
            };
            runtime
                .borrow_movement_position()
                .commit_cardinal(original, next)
                .map_err(debug)?;
            let visible = runtime.visible_entities();
            let player = visible
                .players
                .iter()
                .find(|player| player.actor == victim)
                .ok_or("visible victim")?;
            EntityRef {
                identity: victim.placement_identity(),
                generation: player.generation,
            }
        };
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(101).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')")
            .bind(id(42).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,'policy-1',2,1,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'c18a-cast')")
            .bind(id(42).as_slice()).execute(&h.pool).await?;
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[6, 7, 17, 21, 87])
                .ok_or("PvP capabilities")?;
        use oteryn_protocol_oteryn::pvp_expert::{ExpertFightModes, ExpertMode};
        assert_eq!(
            owner
                .expert_fight_modes(
                    actor,
                    session,
                    admitted.continuity.next_command_id,
                    ExpertFightModes {
                        modes: attack::FightModes {
                            secure: false,
                            ..attack::FightModes::DEFAULT
                        },
                        expert: ExpertMode::RedFist
                    },
                )
                .await
                .map_err(debug)?,
            attack::AttackIntentDisposition::Ok,
        );
        // Advance the PostgreSQL fixture clock past login protection while keeping
        // the admission decisions consistent with their historical evidence.
        let (admissions, expired_at): (i64, Option<i64>) = sqlx::query_as(
            "SELECT count(*), max(r.authorization_decided_at) + 11
             FROM game_durability_fresh_admission_receipts r
             JOIN game_durability_reconnect_sessions s
               ON r.replay_key=COALESCE(s.fresh_replay_key,s.initial_fresh_replay_key)
             WHERE s.game_session_id IN (encode($1,'hex')::uuid,encode($2,'hex')::uuid)",
        )
        .bind(session.as_bytes().as_slice())
        .bind(victim_session.as_bytes().as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(admissions, 2);
        let _clock = super::preadmission_fixtures::FrozenAdmissionClock::install(
            h,
            expired_at.ok_or("fixture admission decision")?,
        )
        .await?;
        assert_eq!(
            owner
                .select_attack_target_with_refusal(
                    actor,
                    session,
                    admitted.continuity.next_command_id,
                    Some(victim_ref)
                )
                .await,
            Ok(attack::AttackIntentDisposition::Ok),
        );
        assert_player_strikes(
            h,
            &mut owner,
            admitted,
            (victim, victim_session),
            north,
            case == Case::InvisiblePlayer,
        )
        .await?;
        drop(owner);
        drop(authority);
        drop(seal);
        return Ok(());
    }
    let spell = (1..=deps.spells.source_len())
        .find_map(|i| {
            std::num::NonZeroU32::new(u32::try_from(i).ok()?).filter(|i| {
                deps.spells
                    .source_indexed(*i)
                    .is_some_and(|(s, active)| active && s.key == "candidate:spell/scorch")
            })
        })
        .ok_or("spell index")?;

    if case == Case::ClientAim {
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[
                oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
                attack::CAPABILITY_ATTACK_V1,
            ],
        )
        .ok_or("Scorch target and visibility capabilities")?;
        deps.runtime.lock().await.set_test_creature_health(east, 1).map_err(debug)?;
        // Keep the held target as an aim point while the live connection publishes the cast.
        ComposedFreshAdmission::with_fixture_attack_turns(c18a::exercise(
            &owner, admitted, spell, held_ref, east, north,
        ))
        .await?;
        let costs: Vec<(i64, i64)> = sqlx::query_as(
            "SELECT (convert_from(cost, 'UTF8')::jsonb->>'mana_before')::bigint,
                    (convert_from(cost, 'UTF8')::jsonb->>'mana_after')::bigint
             FROM game_spell_item_receipts WHERE game_session_id=encode($1,'hex')::uuid
                AND spell_production_key='candidate:spell/scorch'",
        )
        .bind(session.as_bytes().as_slice())
        .fetch_all(&h.pool)
        .await?;
        let [(before, after)] = costs.as_slice() else {
            return Err("expected one paid Scorch receipt".into());
        };
        assert_eq!(before - after, 8);
        return Ok(());
    }

    assert_eq!(
        owner
            .select_attack_target(
                actor,
                session,
                admitted.continuity.next_command_id,
                Some(held_ref)
            )
            .await,
        attack::AttackIntentDisposition::Ok,
    );
    let destination = match case {
        Case::OutOfView => Some((2, 3, 7)),
        Case::OffFloor => Some((1, 10, -6)),
        // Thalom (3, 10, -7) blocks the sight line to (4, 9, -7).
        Case::Obstructed => Some((4, 9, -7)),
        Case::Protected => Some((4, 8, -7)),
        _ => None,
    };
    let refused = destination.is_some() || case == Case::Stale;
    if refused {
        let mut runtime = deps.runtime.lock().await;
        if let Some((x, y, floor)) = destination {
            let before = runtime.read_actor_position(held).map_err(debug)?;
            let after = runtime
                .borrow_movement_position()
                .commit_creature_relocation(
                    held,
                    before,
                    crate::foundation::MovementLocalPosition { x, y, floor },
                )
                .map_err(debug)?;
            assert_eq!(
                (
                    after.position().x,
                    after.position().y,
                    after.position().floor
                ),
                (x, y, floor)
            );
            if case == Case::OutOfView {
                // Scorch can also refuse the distant rat on reach. Check the
                // actual target resolver before the cast checks reach.
                let states = owner.states.spell_states.lock().await;
                let caster = runtime
                    .read_actor_position(actor)
                    .map_err(debug)?
                    .position();
                let scorch = deps
                    .spells
                    .indexed(spell)
                    .ok_or("Scorch fixture definition")?;
                assert_eq!(
                    crate::gameplay_transport::actor_spell::native_combat_cast::ordinary_combat::resolve_attack_target(
                        &runtime, &states, scorch, actor, caster, held_ref, owner.owner_now(),
                    ),
                    None
                );
            }
        } else {
            runtime.remove_encounter_actor(held).map_err(debug)?;
        }
    }
    let reward_before = if matches!(case, Case::Replay | Case::KillReply) {
        deps.runtime
            .lock()
            .await
            .set_test_creature_health(east, 1)
            .map_err(debug)?;
        Some(reward_state(h).await?)
    } else {
        None
    };
    let before = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("before cast")?
        .1
        .mana;
    let payload = actor_spell::encode_spell_cast_intent(&actor_spell::SpellCastIntent {
        spell,
        target: if refused {
            actor_spell::SpellTarget::AttackTarget
        } else {
            actor_spell::SpellTarget::None
        },
        aim_at_target: matches!(case, Case::Aim | Case::Replay | Case::KillReply),
    });
    if case == Case::KillReply {
        Box::pin(assert_reply_leads_the_reward(
            h,
            &owner,
            admitted,
            &payload,
            reward_before.ok_or("reward before the kill")?,
        ))
        .await?;
        assert_eq!(deps.runtime.lock().await.live_creature_health(east), None);
        drop(owner);
        drop(authority);
        drop(seal);
        return Ok(());
    }
    let initial = admitted;
    let generation = admitted.continuity.connection_generation;
    let command_id = admitted.continuity.next_command_id;
    let (end, replies) = exchange(
        &owner,
        admitted,
        &[(generation, command_id, &payload)],
        case != Case::Replay,
    )
    .await?;
    let ConnectionEnd::AdmittedThenDisconnected(mut ended) = end else {
        return Err(format!("unexpected cast connection end: {end:?}").into());
    };
    assert_eq!(ended.continuity.next_command_id, command_id + 1);
    let replies = if let Some((initial_xp, initial_count)) = reward_before {
        assert!(replies.is_empty(), "client did not consume the first reply");
        assert_eq!(deps.runtime.lock().await.live_creature_health(east), None);
        let awarded = settle_and_read_reward(&owner, h, session).await?;
        assert!(awarded.0 > initial_xp);
        assert_eq!(awarded.1, initial_count + 1);
        assert_eq!(
            owner
                .observe_vitals(actor, session)
                .await
                .ok_or("committed vitals")?
                .1
                .mana,
            before - 8
        );
        assert_eq!(
            owner.lose_control(ended, Duration::ZERO, None).await,
            ControlLossResult::Recorded
        );
        let token = RecoverySource::token(71)?;
        let resumed = owner
            .resume(ResumeAttempt {
                game_session_id: ended.game_session_id,
                recovery_material: token.as_bytes(),
                transport: AuthenticatedTransportRefV1::decode(&[71; 16]).map_err(debug)?,
                last_applied_server_sequence: initial.continuity.server_sequence,
                supported_capabilities: ended.continuity.selected_capabilities.as_slice(),
            })
            .await
            .map_err(debug)?;
        assert_eq!(resumed.continuity.connection_generation, generation + 1);
        assert_eq!(resumed.continuity.next_command_id, command_id + 1);
        // Reentry starts a four-second owner-clock window that prevents fresh ATTACK intents.
        // Advance the same clock used to qualify the target, then prove the window expired.
        owner
            .states
            .test_owner_time
            .fetch_add(4_000_000, std::sync::atomic::Ordering::Relaxed);
        assert!(
            !deps
                .runtime
                .lock()
                .await
                .current_player_reentry_protection(actor, session, owner.owner_now().get(),)
                .map_err(debug)?
        );

        assert_eq!(
            owner
                .select_attack_target(actor, session, command_id + 1, Some(replacement))
                .await,
            attack::AttackIntentDisposition::Ok,
        );
        // The replacement points north. Both packets reuse the first command ID, then an
        // unused ordinal arrives carrying the old transport generation.
        let (end, replayed) = exchange(
            &owner,
            resumed,
            &[
                (generation + 1, command_id, &payload),
                (generation + 1, command_id, &payload),
                (generation, command_id + 1, &payload),
            ],
            true,
        )
        .await?;
        let ConnectionEnd::AdmittedThenClosed(current, error) = end else {
            return Err(format!("old-generation cast did not close: {end:?}").into());
        };
        assert_eq!(
            error,
            oteryn_protocol_oteryn::FoundationProtocolError::StaleConnectionGeneration
        );
        ended = current;
        assert_eq!(ended.continuity.next_command_id, command_id + 1);
        assert_eq!(deps.runtime.lock().await.live_creature_health(east), None);
        assert_eq!(settle_and_read_reward(&owner, h, session).await?, awarded);
        let [(first_status, first_reply), (second_status, second_reply)] = replayed.as_slice()
        else {
            return Err("expected two replay replies".into());
        };
        assert_eq!(
            (*first_status, *second_status),
            (
                CommandStatus::DuplicateReplay,
                CommandStatus::DuplicateReplay
            )
        );
        assert_eq!(first_reply, second_reply);
        vec![(*first_status, first_reply.clone())]
    } else {
        replies
    };
    let [(status, reply)] = replies.try_into().map_err(|_| "expected one spell reply")?;
    let disposition = actor_spell::decode_spell_cast_result(&reply).map_err(debug)?;
    if refused {
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(
            disposition,
            actor_spell::SpellCastDisposition::TargetIllegal
        );
        let runtime = deps.runtime.lock().await;
        for rat in [east, north] {
            assert_eq!(runtime.live_creature_health(rat), Some(HEALTH));
        }
        assert_eq!(
            runtime.live_creature_health(held),
            (case != Case::Stale).then_some(HEALTH)
        );
    } else {
        assert_eq!(
            status,
            if case == Case::Replay {
                CommandStatus::DuplicateReplay
            } else {
                CommandStatus::Accepted
            }
        );
        assert_eq!(disposition, actor_spell::SpellCastDisposition::Cast);
        let runtime = deps.runtime.lock().await;
        let (hit, untouched) = if matches!(case, Case::Aim | Case::Replay) {
            (east, north)
        } else {
            (north, east)
        };
        // Crystal 201189f8 src/creatures/combat/spells.cpp:1238-1261 resolves the held target
        // before the direction fallback. Its data/scripts/spells/attack/scorch.lua:5-8,57
        // gives the 2–4 damage interval at level 1 / magic level 0 and the 8 mana cost.
        if case == Case::Replay {
            assert_eq!(runtime.live_creature_health(hit), None);
        } else {
            // The draw is keyed by the content source digest and the fixed cast occurrence, so
            // every content change moves it: replay the same draw instead of one fixed result.
            // The Rat's mitigation then truncates it; the 10 % intrinsic critical truncates back
            // to the same whole number for every value of this interval.
            let occurrence = oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(
                crate::gameplay_transport::actor_spell::native_combat_cast::cast_occurrence_bytes(
                    actor, session, command_id,
                ),
            );
            let ticket = oteryn_simulation_determinism::deterministic_decision_u64(
                &oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(
                    native.source_digest(),
                ),
                occurrence,
                "spell.cast.draw",
                0,
            )
            .map_err(debug)?;
            let mitigation = runtime
                .companion_snapshot(hit)
                .map_err(debug)?
                .state
                .policy
                .mitigation
                .ok_or("Rat mitigation")?;
            let damage = (crate::spell::uniform_draw(ticket, 2, 4) as f64
                * (1.0 - mitigation.numerator as f64 / mitigation.denominator as f64 / 100.0))
                .trunc() as u64;
            assert!((1..=3).contains(&damage), "Scorch damage {damage}");
            assert_eq!(
                runtime.live_creature_health(hit),
                Some(HEALTH - damage),
                "the held-target cast deals exactly its own draw"
            );
        }
        assert_eq!(runtime.live_creature_health(untouched), Some(HEALTH));
        assert_eq!(
            runtime.live_creature_health(held),
            Some(HEALTH),
            "aim point only rotates the wave"
        );
    }
    let after = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("after cast")?
        .1
        .mana;
    assert_eq!(before - after, if refused { 0 } else { 8 });
    let costs: Vec<(i64, i64, i64)> = sqlx::query_as(
        "SELECT command_id::bigint,
             (convert_from(cost, 'UTF8')::jsonb->>'mana_before')::bigint,
             (convert_from(cost, 'UTF8')::jsonb->>'mana_after')::bigint
         FROM game_spell_item_receipts
         WHERE game_session_id=encode($1,'hex')::uuid AND spell_production_key='candidate:spell/scorch'
         ORDER BY command_id LIMIT 2",
    ).bind(session.as_bytes().as_slice()).fetch_all(&h.pool).await?;
    if refused {
        assert!(
            costs.is_empty(),
            "refused cast wrote a cost receipt: {costs:?}"
        );
    } else {
        assert_eq!(
            costs,
            [(
                i64::try_from(command_id)?,
                i64::from(before),
                i64::from(after)
            )]
        );
    }
    drop(owner);
    drop(authority);
    drop(seal);
    Ok(())
}

async fn reward_state(h: &Harness) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT total_experience,
             (SELECT count(*) FROM game_character_xp_receipts r WHERE r.character_id = s.character_id)
         FROM game_character_progression_state s WHERE character_id=encode($1,'hex')::uuid",
    ).bind(id(41).as_slice()).fetch_one(&h.pool).await?)
}

async fn settle_and_read_reward(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    session: GameSessionId,
) -> TestResult<(i64, i64)> {
    use crate::gameplay_transport::kill_reward::DrainOutcome;

    for _ in 0..8 {
        if owner.drain_kill_rewards(session).await == DrainOutcome::Drained {
            return reward_state(h).await;
        }
        h.root.maintain_ready_once().await.map_err(debug)?;
    }
    Err("cast kill reward failed to drain".into())
}

/// Hold the experience ledger, so the kill of the cast cannot settle: its result must still
/// arrive, and a logout may not pass the unsettled kill.
async fn assert_reply_leads_the_reward(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    payload: &[u8],
    before: (i64, i64),
) -> TestResult {
    use crate::gameplay_transport::kill_reward::{KillRelease, ReleaseEnd};

    let session = admitted.game_session_id;
    let command_id = admitted.continuity.next_command_id;
    let frame = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id,
            command_type: actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            payload,
        },
    )
    .map_err(debug)?;
    // EXCLUSIVE blocks the award's insert and leaves the reads of this test open.
    let mut blocker = h.pool.begin().await?;
    sqlx::query("LOCK TABLE game_character_xp_receipts IN EXCLUSIVE MODE")
        .execute(&mut *blocker)
        .await?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    client.write_u32(u32::try_from(frame.len())?).await?;
    client.write_all(&frame).await?;
    let serving = async move {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let driving = async move {
        let reply = async {
            loop {
                let frame = super::item_look_fixtures::read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::CommandResult {
                    let result = decode_command_result(envelope.payload()).map_err(debug)?;
                    assert_eq!(result.command_id, command_id);
                    assert_eq!(result.status, CommandStatus::Accepted);
                    return actor_spell::decode_spell_cast_result(result.payload).map_err(debug);
                }
            }
        };
        let settling_first = async {
            award_waits(h).await?;
            // The award waits for the ledger: a result behind it cannot arrive in this time.
            tokio::time::sleep(Duration::from_millis(500)).await;
            TestResult::Ok(())
        };
        let disposition = tokio::select! {
            biased;
            reply = reply => reply?,
            settled = settling_first => {
                settled?;
                return Err("the result of the cast waited for its kill reward".into());
            }
        };
        assert_eq!(disposition, actor_spell::SpellCastDisposition::Cast);
        // The same connection settles the kill behind its result.
        tokio::time::timeout(Duration::from_secs(10), award_waits(h))
            .await
            .map_err(|_| "the kill of the cast never reached its settlement")??;
        assert_eq!(reward_state(h).await?, before);
        assert!(
            matches!(
                owner.seal_kill_rewards(session).await,
                KillRelease::Deferred
            ),
            "a logout passed the unsettled kill"
        );
        blocker.rollback().await?;
        client.shutdown().await?;
        TestResult::Ok(())
    };
    let (end, driven): (_, TestResult) =
        tokio::time::timeout(Duration::from_secs(45), join_two(serving, driving)).await?;
    driven?;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "unexpected cast connection end: {end:?}"
    );
    for _ in 0..8 {
        if let KillRelease::Send(mark) = owner.seal_kill_rewards(session).await {
            // The release may be sent only now, with the reward already durable.
            let after = reward_state(h).await?;
            assert!(after.0 > before.0);
            assert_eq!(after.1, before.1 + 1);
            owner.settle_kill_release(mark, ReleaseEnd::Retryable).await;
            return Ok(());
        }
        h.root.maintain_ready_once().await.map_err(debug)?;
    }
    Err("the logout never got past the settled kill".into())
}

/// Until a backend waits for the ledger that the caller holds.
async fn award_waits(h: &Harness) -> TestResult {
    loop {
        let waits: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM pg_locks
             WHERE relation='game_character_xp_receipts'::regclass AND NOT granted
               AND database=(SELECT oid FROM pg_database WHERE datname=current_database()))",
        )
        .fetch_one(&h.pool)
        .await?;
        if waits {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn assert_player_strikes(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    victim: (ExactActorRef, GameSessionId),
    facing_rat: ExactActorRef,
    invisible: bool,
) -> TestResult {
    let caster = admitted.runtime_actor.ok_or("admitted caster")?;
    let session = admitted.game_session_id;
    let spell = (1..=owner.spells.source_len())
        .filter_map(|i| std::num::NonZeroU32::new(u32::try_from(i).ok()?))
        .find(|i| {
            owner
                .spells
                .source_indexed(*i)
                .is_some_and(|(spell, active)| {
                    active && spell.key == "candidate:spell/flame_strike"
                })
        })
        .ok_or("Flame Strike")?;
    let health_before = owner
        .observe_vitals(victim.0, victim.1)
        .await
        .ok_or("victim before")?
        .1
        .health;
    let mana_before = owner
        .observe_vitals(caster, session)
        .await
        .ok_or("caster before")?
        .1
        .mana;
    if invisible {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        states
            .get_mut(&runtime, victim.0, victim.1)
            .ok_or("victim")?
            .install_equipped_invisibility(vec![[1;16]]);
 states
            .get_mut(&runtime, victim.0, victim.1)
            .ok_or("victim")?.install_equipped_wear(vec![crate::spell::cast::EquippedWear::new([1;16], 0, u64::MAX, Default::default())]);
        assert!(states.player_hidden_from(&runtime, caster, victim.0, owner.owner_now()));
    }
    let generation = admitted.continuity.connection_generation;
    let ordinal = admitted.continuity.next_command_id;
    let target_payload = actor_spell::encode_spell_cast_intent(&actor_spell::SpellCastIntent {
        spell,
        target: actor_spell::SpellTarget::AttackTarget,
        aim_at_target: true,
    });
    let (end, replies) = exchange(
        owner,
        admitted,
        &[(generation, ordinal, &target_payload)],
        true,
    )
    .await?;
    let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
        return Err(format!("native strike connection ended: {end:?}").into());
    };
    let [(status, reply)] = replies.as_slice() else {
        return Err("expected one native strike reply".into());
    };
    assert_eq!(*status, CommandStatus::Accepted);
    assert_eq!(
        actor_spell::decode_spell_cast_result(reply).map_err(debug)?,
        if invisible {
            // The cast owner clears a hidden held target before trying to resolve it.
            actor_spell::SpellCastDisposition::TargetRequired
        } else {
            actor_spell::SpellCastDisposition::Cast
        },
    );
    let health_after = owner
        .observe_vitals(victim.0, victim.1)
        .await
        .ok_or("victim after")?
        .1
        .health;
    let mana_after = owner
        .observe_vitals(caster, session)
        .await
        .ok_or("caster after")?
        .1
        .mana;
    assert_eq!(
        owner.runtime.lock().await.live_creature_health(facing_rat),
        Some(HEALTH)
    );
    let harms: Vec<(i64, Vec<u8>, i32)> = sqlx::query_as(
        "SELECT command_id::bigint, uuid_send(victim), damage
         FROM game_character_pvp_harm WHERE game_session_id=encode($1,'hex')::uuid
         ORDER BY command_id,ordinal LIMIT 2",
    )
    .bind(session.as_bytes().as_slice())
    .fetch_all(&h.pool)
    .await?;
    let costs: Vec<i64> = sqlx::query_scalar(
        "SELECT (convert_from(cost,'UTF8')::jsonb->>'mana_before')::bigint
              - (convert_from(cost,'UTF8')::jsonb->>'mana_after')::bigint
         FROM game_spell_item_receipts WHERE game_session_id=encode($1,'hex')::uuid
         ORDER BY command_id LIMIT 2",
    )
    .bind(session.as_bytes().as_slice())
    .fetch_all(&h.pool)
    .await?;
    if invisible {
        assert_eq!((health_after, mana_after), (health_before, mana_before));
        assert!(harms.is_empty());
        assert!(costs.is_empty());
        return Ok(());
    }
    // Current Tibia Flame Strike costs 20 mana, https://tibia.fandom.com/wiki/Flame_Strike.
    assert_eq!(mana_before - mana_after, 20);
    assert_eq!(costs, [20]);
    let damage = health_before - health_after;
    assert!(damage > 0);
    assert_eq!(
        harms,
        [(
            i64::try_from(ordinal)?,
            id(101).to_vec(),
            i32::try_from(damage)?
        )]
    );
    owner
        .states
        .test_owner_time
        .fetch_add(3_000_000, std::sync::atomic::Ordering::Relaxed);
    let facing_payload = actor_spell::encode_spell_cast_intent(&actor_spell::SpellCastIntent {
        spell,
        target: actor_spell::SpellTarget::None,
        aim_at_target: false,
    });
    let (end, replies) = exchange(
        owner,
        ended,
        &[(generation, ordinal + 1, &facing_payload)],
        true,
    )
    .await?;
    assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
    assert_eq!(
        replies,
        [(
            CommandStatus::Accepted,
            actor_spell::encode_spell_cast_result(actor_spell::SpellCastDisposition::Cast)
        )]
    );
    let rat = owner
        .runtime
        .lock()
        .await
        .live_creature_health(facing_rat)
        .ok_or("facing rat")?;
    assert!(rat < HEALTH);
    assert_eq!(
        owner
            .observe_vitals(victim.0, victim.1)
            .await
            .ok_or("victim after facing")?
            .1
            .health,
        health_after
    );
    let new_harm: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_character_pvp_harm
         WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2)",
    )
    .bind(session.as_bytes().as_slice())
    .bind(i64::try_from(ordinal + 1)?)
    .fetch_one(&h.pool)
    .await?;
    assert!(!new_harm);
    assert_eq!(
        owner
            .observe_vitals(caster, session)
            .await
            .ok_or("caster after facing")?
            .1
            .mana,
        mana_after - 20
    );
    Ok(())
}

async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    commands: &[(u64, u64, &[u8])],
    read_replies: bool,
) -> TestResult<(ConnectionEnd, Vec<(CommandStatus, Vec<u8>)>)> {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    for &(generation, command_id, payload) in commands {
        let frame = encode_client_command(
            generation,
            &ClientCommandValue {
                command_id,
                command_type: actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                payload,
            },
        )
        .map_err(debug)?;
        client.write_u32(u32::try_from(frame.len())?).await?;
        client.write_all(&frame).await?;
    }
    client.shutdown().await?;
    let serving = async move {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let driving = async {
        let mut results = Vec::new();
        if read_replies {
            let mut bytes = Vec::new();
            client.read_to_end(&mut bytes).await?;
            let mut cursor = bytes.as_slice();
            while let Some(header) = cursor.get(..4) {
                let len = usize::try_from(u32::from_be_bytes(header.try_into()?))?;
                let frame = cursor.get(4..4 + len).ok_or("incomplete reply frame")?;
                let envelope = decode_wire_envelope(frame).map_err(debug)?;
                if envelope.message_type() == MessageType::CommandResult {
                    let result = decode_command_result(envelope.payload()).map_err(debug)?;
                    let (_, expected_id, _) =
                        commands.get(results.len()).ok_or("extra command reply")?;
                    assert_eq!(result.command_id, *expected_id);
                    results.push((result.status, result.payload.to_vec()));
                }
                cursor = &cursor[4 + len..];
            }
            assert!(cursor.is_empty(), "trailing reply data");
        }
        Ok(results)
    };
    let (end, results): (_, TestResult<_>) =
        tokio::time::timeout(Duration::from_secs(45), join_two(serving, driving)).await?;
    Ok((end, results?))
}
