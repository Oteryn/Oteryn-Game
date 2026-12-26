use super::autowalk_fixtures::{read, send};
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};
use super::fixture::{Harness, debug, id, join_two, run};
use super::held_spell_lane_fixtures::HeldSpellLane;
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::srx3_native_source_cast_fixtures::NativeOwnerClock;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::durability::character_progression::{
    CharacterProgressionError, ExperienceAwardRequest, ExperienceRewardOccurrence,
};
use crate::foundation::{ChannelContentPin, CharacterLease, MessageType, decode_wire_envelope};
use crate::gameplay_transport::AdmissionRetryBudget;
use crate::gameplay_transport::actor_spell::{
    TrainingSave, native_combat_cast::NativeCastDispatch,
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmissionRefusal, ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
    IDLE_LIVENESS, ResumeAttempt, serve_admitted,
};
use crate::gameplay_transport::spell_access_facts::{
    AccessFactsError, CurrentSpellAccessOwner, owner_registration,
};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::spell::Vocation;
use crate::spell::owned_cast_facts::{AccessProjections, CastFactsBinding, CurrentProjection};
use oteryn_protocol_oteryn::actor_spell::{self, ActorVitals, SpellCastDisposition as Cast};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, FoundationProtocolError, decode_command_result,
    decode_protocol_error, decode_snapshot_chunk, decode_state_delta, encode_client_command,
    presentation,
};
use oteryn_protocol_oteryn::{attack, world_spatial_entities::EntityRef};
use std::{num::NonZeroU32, time::Duration};
use tokio::io::{AsyncWriteExt, DuplexStream};

#[path = "client_e2e/c04.rs"]
mod c04;
#[path = "client_e2e/c11.rs"]
mod c11;
#[path = "client_e2e/c17d.rs"]
mod c17d;

struct NonPremiumAccess;

impl owner_registration::Registered for NonPremiumAccess {}

impl CurrentSpellAccessOwner for NonPremiumAccess {
    fn read_current(
        &self,
        binding: &CastFactsBinding,
        now_micros: u64,
    ) -> Result<AccessProjections, AccessFactsError> {
        Ok(AccessProjections {
            premium: Some(CurrentProjection {
                binding: binding.clone(),
                authority_revision: 1,
                valid_until_micros: now_micros + 1_000_000,
                value: false,
            }),
            ..AccessProjections::default()
        })
    }
}

#[test]
fn indexed_heal_replies_with_exact_payment_and_reloads_mana_training() -> TestResult {
    pg_case(
        "indexed_heal_replies_with_exact_payment_and_reloads_mana_training",
        Case::Payment,
    )
}

#[test]
fn healing_group_refuses_a_second_spell_until_the_exact_deadline() -> TestResult {
    pg_case(
        "healing_group_refuses_a_second_spell_until_the_exact_deadline",
        Case::Deadline,
    )
}

#[test]
fn lost_indexed_cast_reply_replays_after_resume_without_repaying() -> TestResult {
    pg_case(
        "lost_indexed_cast_reply_replays_after_resume_without_repaying",
        Case::LostReply,
    )
}

#[test]
fn malformed_and_overlapping_cast_gates_refuse_without_effects() -> TestResult {
    pg_case(
        "malformed_and_overlapping_cast_gates_refuse_without_effects",
        Case::Refusals,
    )
}

#[test]
fn secondary_special_group_blocks_a_different_strike_after_attack_group_expires() -> TestResult {
    pg_case(
        "secondary_special_group_blocks_a_different_strike_after_attack_group_expires",
        Case::Secondary,
    )
}

#[test]
fn native_combat_runtime_wait_leaves_the_durability_holder_ready() -> TestResult {
    pg_case("native_combat_runtime_wait", Case::AttackLock)
}

/// ARCH-SPELL-LOCK-2 §1.5: the caster's rows are read with no Channel guard held, and a cast
/// at the held target follows the target the caster holds afterwards.
#[test]
fn a_target_switched_during_the_caster_reads_takes_the_strike() -> TestResult {
    pg_case(
        "a_target_switched_during_the_caster_reads_takes_the_strike",
        Case::TargetSwitched,
    )
}

/// §1.5: the tiles of a cast whose target stays are all read before the guarded span.
#[test]
fn a_target_kept_during_the_caster_reads_leaves_no_tile_to_read() -> TestResult {
    pg_case(
        "a_target_kept_during_the_caster_reads_leaves_no_tile_to_read",
        Case::TargetKept,
    )
}

#[test]
fn a_target_cleared_during_the_caster_reads_refuses_the_strike() -> TestResult {
    pg_case(
        "a_target_cleared_during_the_caster_reads_refuses_the_strike",
        Case::TargetCleared,
    )
}

#[test]
fn busy_spell_lane_refuses_a_fresh_cast_and_keeps_the_connection() -> TestResult {
    pg_case(
        "busy_spell_lane_refuses_a_fresh_cast_and_keeps_the_connection",
        Case::BusyLane,
    )
}

#[derive(Clone, Copy)]
enum Case {
    Client,
    ClientFocus,
    ClientChallenge,
    AttackLock,
    BusyLane,
    Payment,
    Deadline,
    LostReply,
    Refusals,
    Secondary,
    TargetKept,
    TargetSwitched,
    TargetCleared,
}

pub(super) fn client_case(name: &'static str) -> TestResult {
    pg_case(name, Case::Client)
}

fn client_focus(name: &'static str) -> TestResult {
    pg_case(name, Case::ClientFocus)
}

fn client_challenge(name: &'static str) -> TestResult {
    pg_case(name, Case::ClientChallenge)
}

fn pg_case(name: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                let harness =
                    Harness::create_with_admission_seed(admin, "f_c04_native_cast", false, false)
                        .await?;
                super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(
                    harness,
                    async |harness| exercise(harness, case).await,
                )
                .await
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "C04 PostgreSQL thread panicked")??;
    println!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn exercise(h: &Harness, case: Case) -> TestResult {
    use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
    let _schedule = test_clock::set(Schedule::default(), 0);
    let recovery = if matches!(case, Case::LostReply) {
        let source = RecoverySource::start(h).await?;
        prepare_owned_session(h).await?;
        Some(source)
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
    let (controller, pin) = production_generation_with_source(
        world,
        "content-1",
        Some(include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        )),
    )
    .map_err(debug)?;
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let room = pin.qualified_room().clone();
    let target_change = matches!(
        case,
        Case::TargetKept | Case::TargetSwitched | Case::TargetCleared
    );
    let secondary = target_change || matches!(case, Case::Secondary);
    let focus = matches!(case, Case::ClientFocus);
    let challenge = matches!(case, Case::ClientChallenge);
    let premium_cast = secondary || focus || challenge;
    let level = match case {
        Case::ClientFocus => 150,
        Case::Secondary | Case::TargetKept | Case::TargetSwitched | Case::TargetCleared => 80,
        Case::Refusals => 22,
        _ => 20,
    };
    let content = ChannelContentPin::from_activation(
        world,
        1,
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        if secondary || challenge {
            (2, 11, -7)
        } else {
            (12, 14, -7)
        },
    );
    let book = native.spell_book();
    let mut deps = Dependencies::with_content_and_capacity(
        content,
        room.clone(),
        book.clone(),
        // The caster and rat need a slot each, with half the carrier reserved for players.
        if secondary || challenge { 5 } else { 2 },
    )?;
    deps.combat_room = Some(room.clone());
    let premium = if premium_cast {
        let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
        h.root
            .latch_premium_activation(
                &activation.activation_id,
                activation.switch_over_us,
                activation.switch_over_us + 60_000_000,
            )
            .await
            .map_err(debug)?;
        Some(SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(activation),
            Some(h.root.clone()),
        ))
    } else {
        None
    };
    let mut owner = deps.owner(h, &authority);
    owner.premium_coordinator = premium.as_ref();
    owner.active_generation = Some(active);
    if matches!(case, Case::Refusals) {
        super::quest_world_callbacks_fixtures::scenario::install_rooms(&mut owner, &room, true);
    }
    if let Some(source) = &recovery {
        owner.evidence = &source.evidence;
    }
    let clock = NativeOwnerClock::new(&owner);
    clock.set(1_000_000);
    let mut admitted = deps.admitted;
    let actor = deps.actor;
    let session = admitted.game_session_id;
    if premium_cast {
        owner.admit_premium(id(40), session);
    }
    owner.admit_progression_session(&mut admitted).await;
    let progression = owner
        .progression_binding(session)
        .ok_or("caster progression")?;
    let experience = progression
        .policy
        .thresholds
        .iter()
        .find(|threshold| threshold.level == level)
        .ok_or("caster level threshold")?
        .minimum_experience;
    let formula = native.training_formula().ok_or("training formula")?;
    let initial = DurableBuildState::default();
    let vocation = match case {
        Case::ClientFocus => "monk",
        Case::ClientChallenge => "elite_knight",
        _ => "druid",
    };
    let caster_build = convert_vocation(formula, &initial, vocation).map_err(debug)?;
    let fence = current_fence(&owner, session).await?;
    h.root
        .commit_character_build(
            &authority,
            &h.node,
            fence,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before: initial,
                after: caster_build.clone(),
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
                amount: experience,
                context: progression.context.clone(),
                policy_revision: progression.policy_revision.clone(),
                reward_revision: progression.reward_revision.clone(),
                policy: progression.policy.clone(),
            },
        )
        .await
        .map_err(debug)?;
    let target = {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        if matches!(case, Case::Refusals) {
            let before = runtime.read_actor_position(actor).map_err(debug)?;
            runtime
                .borrow_movement_position()
                .commit_turn(before, crate::foundation::MovementFacing::North)
                .map_err(debug)?;
        }
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(
                    oteryn_protocol_oteryn::CharacterId::decode(fence.character_id.as_bytes())?,
                    fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        let target = if secondary || challenge {
            let origin = runtime
                .read_actor_position(actor)
                .map_err(debug)?
                .position();
            let creature = "oteryn:creature.rat";
            runtime
                .install_companion_policies(native.policies().clone())
                .map_err(debug)?;
            let health = runtime
                .companion_policy(creature)
                .map_err(debug)?
                .maximum_health;
            let mut spawns = vec![(
                vec![(
                    origin.x + if challenge { -1 } else { 1 },
                    origin.y,
                    origin.floor,
                )],
                60_000,
                5_000,
                creature.into(),
                u64::try_from(health)?,
            )];
            if target_change {
                let mut other = spawns[0].clone();
                other.0[0].0 = origin.x - 1;
                spawns.push(other);
            }
            runtime.realize_activation_spawns(spawns).map_err(debug)?;
            let visible = runtime.visible_entities();
            let rat = visible.creatures.first().ok_or("strike target")?;
            runtime.companion_snapshot(rat.actor).map_err(debug)?;
            if secondary {
                // No strike can kill a test target.
                for rat in &visible.creatures {
                    runtime
                        .set_test_creature_health(rat.actor, 10_000)
                        .map_err(debug)?;
                }
            }
            Some((
                rat.actor,
                EntityRef {
                    identity: rat.actor.placement_identity(),
                    generation: rat.generation,
                },
            ))
        } else {
            None
        };
        let mut states = owner.states.spell_states.lock().await;
        let facts = crate::spell::cast::CharacterCastFacts {
            vocation: Vocation::from_key(caster_build.vocation()).ok_or("caster vocation")?,
            magic_level: u32::from(caster_build.magic().0),
            level,
            max_mana: if premium_cast { 1000 } else { 90 },
            max_soul: if matches!(case, Case::Refusals) {
                0
            } else {
                100
            },
            ..crate::gameplay_transport::actor_spell::tests::FACTS
        };
        assert!(
            states
                .initialize(&runtime, actor, session, facts, (0, 0), owner.owner_now())
                .is_some()
        );
        assert!(states.load_owned_build(&runtime, actor, session, &caster_build));
        let state = states.get_mut(&runtime, actor, session).ok_or("caster")?;
        state
            .enable_owned_training(&caster_build, formula)
            .map_err(debug)?;
        if premium_cast {
            // Seed the already-admitted entitlement before projecting the initial
            // vitals revision. The first cast must observe a stable owner state.
            state
                .apply_owner_premium_transition(true, Some(60_000_000))
                .map_err(debug)?;
        }
        crate::gameplay_transport::actor_spell::tests::wound(
            &mut states,
            actor,
            session,
            facts.max_health - 1,
        );
        target
    };
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(pin.identity().server_artifact_digest().as_slice())
        .bind(pin.identity().client_artifact_digest().as_slice())
        .bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
    h.root
        .initialize_familiar_group(&authority, &h.node, current_fence(&owner, session).await?)
        .await
        .map_err(debug)?;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session)
            .await?
            .0;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    if focus {
        // The indexed cast and Harmony in actor vitals are core wire features.
        admitted.continuity.selected_capabilities = SelectedCapabilities::NONE;
        let spell = (1..=u32::try_from(book.source_len())?)
            .filter_map(NonZeroU32::new)
            .find(|index| {
                book.indexed(*index)
                    .is_some_and(|spell| spell.name == "Focus Serenity")
            })
            .ok_or("Focus Serenity index")?;
        c11::exercise(&owner, admitted, spell).await?;
        assert_eq!(
            owner.save_monk_state(&admitted, actor).await,
            crate::gameplay_transport::monk_save::MonkSave::Saved,
        );
        let budget = AdmissionRetryBudget::for_root(&session, &h.root);
        let saved = loop {
            match crate::durability::with_holder_deadline(
                budget.deadline,
                h.root
                    .read_character_monk_state(&authority, fence.character_id),
            )
            .await
            {
                Ok(saved) => break saved,
                Err(CharacterProgressionError::Unavailable(error))
                    if error.is_holder_unavailable()
                        && budget
                            .retries_unavailable(AdmissionRefusal::Unavailable)
                            .await => {}
                Err(error) => return Err(debug(error)),
            }
        };
        assert_eq!(
            (saved.harmony(), saved.serene_forced_remaining_micros()),
            (5, 7_000_000)
        );
        return Ok(());
    }
    let offered =
        crate::gameplay_transport::native_cue_offer::offered(owner.offered_capabilities(), true);
    let supported: &[u32] = if challenge {
        &[6, presentation::CAPABILITY_PRESENTATION_V1]
    } else {
        &[4, 6, 7, presentation::CAPABILITY_PRESENTATION_V1]
    };
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(&offered, supported)
        .ok_or("spell, chat and presentation capabilities")?;

    if challenge {
        let spell = (1..=u32::try_from(book.source_len())?)
            .filter_map(NonZeroU32::new)
            .find(|index| {
                book.indexed(*index)
                    .is_some_and(|spell| spell.name == "Challenge")
            })
            .ok_or("Challenge index")?;
        let (rat, _) = target.ok_or("Challenge target")?;
        c17d::exercise(&owner, admitted, spell, rat).await?;
        let [(_, cost, operations)]: [(i64, String, i32); 1] =
            paid_receipts(h)
                .await?
                .try_into()
                .map_err(|_| "one Challenge receipt")?;
        let cost: serde_json::Value = serde_json::from_str(&cost)?;
        assert_eq!(operations, 0);
        assert_eq!(
            cost["mana_before"].as_u64().ok_or("mana before")?
                - cost["mana_after"].as_u64().ok_or("mana after")?,
            40
        );
        return Ok(());
    }
    let exura = index(book, "exura")?;
    let exura_key = &book.indexed(exura).ok_or("indexed Exura")?.key;
    if matches!(case, Case::AttackLock) {
        use crate::gameplay_transport::actor_spell::native_combat_cast::check_cast_owner_lock_wait;
        let guard = owner.states.attack.lock().await;
        let intent = actor_spell::SpellCastIntent {
            spell: exura,
            target: actor_spell::SpellTarget::None,
            aim_at_target: false,
        };
        let response = check_cast_owner_lock_wait(
            owner.root,
            guard,
            owner.cast_native_combat(actor, session, 1, &intent, &NonPremiumAccess),
        ).await?;
        assert!(matches!(response, NativeCastDispatch::Outcome(_)));
        return Ok(());
    }
    if matches!(case, Case::Client) {
        let before = owner
            .observe_vitals(actor, session)
            .await
            .ok_or("initial vitals")?
            .1;
        c04::exercise(&owner, admitted, exura, before).await?;
        return assert_exura_receipt(h, exura_key, before).await;
    }
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS);
    let driving = async {
        wait_for_snapshot(&mut client).await?;
        let before = owner
            .observe_vitals(actor, session)
            .await
            .ok_or("initial vitals")?
            .1;
        if let Some((target, target_ref)) = target {
            let ice = index(book, "exori gran frigo")?;
            if target_change {
                strike_after_target_change(
                    &owner,
                    &mut client,
                    (actor, session),
                    ice,
                    target_ref,
                    case,
                )
                .await?;
                client.shutdown().await?;
                return Ok(());
            }
            let terra = index(book, "exori gran tera")?;
            let mismatched_floor =
                actor_spell::encode_spell_cast_intent(&actor_spell::SpellCastIntent {
                    spell: ice,
                    target: actor_spell::SpellTarget::Position(actor_spell::SpellTargetPosition {
                        x: 2,
                        y: 11,
                        floor: 8,
                    }),
                    aim_at_target: false,
                });
            send_aimed_cast(&mut client, 1, ice).await?;
            let missing = reply(&mut client, 1).await?;
            assert_eq!(
                (missing.status, missing.payload.as_slice()),
                (
                    CommandStatus::Accepted,
                    &[8, Cast::TargetRequired as u8][..]
                )
            );
            assert!(missing.cooldowns.is_empty());
            assert!(missing.vitals.is_empty());
            send(
                &mut client,
                2,
                actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                &mismatched_floor,
            )
            .await?;
            let wrong_floor = reply(&mut client, 2).await?;
            assert_eq!(
                (wrong_floor.status, wrong_floor.payload.as_slice()),
                (CommandStatus::Accepted, &[8, Cast::TargetIllegal as u8][..])
            );
            assert!(wrong_floor.cooldowns.is_empty());
            assert!(wrong_floor.vitals.is_empty());
            assert_eq!(
                owner
                    .observe_vitals(actor, session)
                    .await
                    .ok_or("target refusal vitals")?
                    .1,
                before
            );

            assert_eq!(
                owner
                    .select_attack_target(actor, session, 3, Some(target_ref))
                    .await,
                attack::AttackIntentDisposition::Ok,
            );
            let health_at_start = deps
                .runtime
                .lock()
                .await
                .live_creature_health(target)
                .ok_or("target health")?;
            send_aimed_cast(&mut client, 3, ice).await?;
            let first = reply(&mut client, 3).await?;
            assert!(
                first.vitals.is_empty(),
                "paid strike vitals follow the result"
            );
            assert_eq!(
                (first.status, first.payload.as_slice()),
                (CommandStatus::Accepted, &[8, Cast::Cast as u8][..])
            );
            // https://tibia.fandom.com/wiki/Strong_Ice_Strike and
            // https://tibia.fandom.com/wiki/Strong_Terra_Strike give 60 mana and 8 s
            // spell and secondary group cooldowns. The primary attack group is 2 s.
            use presentation::{ActorCooldown, ActorCooldownKind};
            assert_eq!(
                first.cooldowns,
                vec![presentation::ActorCooldowns {
                    server_now_ms: 1000,
                    rtt_ms: None,
                    entries: vec![
                        ActorCooldown {
                            kind: ActorCooldownKind::Spell,
                            id: ice.get(),
                            expires_at_ms: 9000
                        },
                        ActorCooldown {
                            kind: ActorCooldownKind::Group,
                            id: 1,
                            expires_at_ms: 3000
                        },
                        ActorCooldown {
                            kind: ActorCooldownKind::Group,
                            id: 4,
                            expires_at_ms: 9000
                        },
                    ],
                }]
            );
            let paid = cast_vitals(&mut client).await?;
            assert_eq!(paid.mana, before.mana - 60);
            let hit = deps
                .runtime
                .lock()
                .await
                .live_creature_health(target)
                .ok_or("health after ice strike")?;
            assert!(hit < health_at_start);
            for (command, now) in [(4, 3_000_000), (5, 8_999_999)] {
                clock.set(now);
                send_aimed_cast(&mut client, command, terra).await?;
                let refused = reply(&mut client, command).await?;
                assert_eq!(
                    (refused.status, refused.payload.as_slice()),
                    (CommandStatus::Accepted, &[8, Cast::CoolingDown as u8][..])
                );
                assert!(refused.cooldowns.is_empty());
                assert!(refused.vitals.is_empty());
                assert_eq!(
                    deps.runtime.lock().await.live_creature_health(target),
                    Some(hit)
                );
                assert_eq!(
                    owner
                        .observe_vitals(actor, session)
                        .await
                        .ok_or("refused strike vitals")?
                        .1,
                    paid
                );
            }
            clock.set(9_000_000);
            send_aimed_cast(&mut client, 6, terra).await?;
            let at_expiry = reply(&mut client, 6).await?;
            assert!(at_expiry.vitals.is_empty());
            assert_eq!(
                (at_expiry.status, at_expiry.payload.as_slice()),
                (CommandStatus::Accepted, &[8, Cast::Cast as u8][..])
            );
            assert_eq!(cast_vitals(&mut client).await?.mana, paid.mana - 60);
            assert!(
                deps.runtime
                    .lock()
                    .await
                    .live_creature_health(target)
                    .ok_or("health after terra strike")?
                    < hit
            );
            client.shutdown().await?;
            return Ok(());
        }
        if matches!(case, Case::Refusals) {
            let beam = index(book, "exevo vis lux")?;
            let wave = index(book, "exevo flam hur")?;
            // The Thalom fixture places the caster in a PZ. An overlapping attack lock
            // must not mask the PZ gate (Canary Spell::playerSpellCheck order).
            {
                let runtime = owner.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                let state = states.get_mut(&runtime, actor, session).ok_or("caster")?;
                state.cooldowns.groups.insert(
                    "attack".into(),
                    oteryn_simulation_determinism::SemanticTimeMicros::from_micros(2_000_000),
                );
            }
            let premium_spell = index(book, "exana vis")?;
            let cases = [
                (
                    "malformed",
                    vec![0xff],
                    CommandStatus::Rejected,
                    Cast::Rejected,
                ),
                (
                    "unknown index",
                    cast_payload(
                        NonZeroU32::new(u32::try_from(book.source_len())? + 1)
                            .ok_or("unknown index")?,
                    ),
                    CommandStatus::Rejected,
                    Cast::Rejected,
                ),
                (
                    "protection zone before attack cooldown for native beam",
                    cast_payload(beam),
                    CommandStatus::Rejected,
                    Cast::Rejected,
                ),
                (
                    "protection zone before attack cooldown for ordinary wave",
                    cast_payload(wave),
                    CommandStatus::Rejected,
                    Cast::Rejected,
                ),
                (
                    "level before insufficient mana",
                    cast_payload(index(book, "exura vita")?),
                    CommandStatus::Accepted,
                    Cast::LevelTooLow,
                ),
                (
                    "vocation",
                    cast_payload(index(book, "exura infir ico")?),
                    CommandStatus::Accepted,
                    Cast::NotAvailable,
                ),
                (
                    "missing premium projection",
                    cast_payload(premium_spell),
                    CommandStatus::Rejected,
                    Cast::Rejected,
                ),
                (
                    "soul before vocation",
                    cast_payload(index(book, "exevo infir con")?),
                    CommandStatus::Accepted,
                    Cast::NotEnoughSoul,
                ),
            ];
            let next_command = u64::try_from(cases.len())? + 1;
            for (offset, (gate, payload, status, disposition)) in cases.into_iter().enumerate() {
                let command = u64::try_from(offset)? + 1;
                send(
                    &mut client,
                    command,
                    actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                    &payload,
                )
                .await?;
                let refused = reply(&mut client, command).await?;
                assert_eq!(refused.status, status, "{gate}");
                assert_eq!(
                    actor_spell::decode_spell_cast_result_with_detail(&refused.payload)
                        .map_err(debug)?,
                    (
                        disposition,
                        gate.starts_with("protection zone before attack cooldown")
                            .then_some(actor_spell::SpellCastRefusalDetail::ProtectionZone),
                    ),
                    "{gate}"
                );
                assert!(refused.cooldowns.is_empty(), "{gate}");
                for published in refused.vitals {
                    assert_eq!(published, before, "{gate} published changed vitals");
                }
                assert_eq!(
                    owner
                        .observe_vitals(actor, session)
                        .await
                        .ok_or("refused vitals")?
                        .1,
                    before,
                    "{gate}"
                );
            }
            // Keep Exura otherwise admissible and exercise the mana gate without
            // introducing the separate movement-source prerequisites of a haste.
            let low_mana = ActorVitals { mana: 19, ..before };
            {
                let runtime = owner.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                states
                    .get_mut(&runtime, actor, session)
                    .ok_or("caster")?
                    .restore_saved_vitals(low_mana.health, low_mana.mana);
            }
            send_cast(&mut client, next_command, exura).await?;
            let refused = reply(&mut client, next_command).await?;
            assert_eq!(
                (refused.status, refused.payload.as_slice()),
                (CommandStatus::Accepted, &[8, Cast::NotEnoughMana as u8][..])
            );
            assert!(refused.cooldowns.is_empty());
            for published in refused.vitals {
                assert_eq!(published, low_mana, "mana refusal published changed vitals");
            }
            assert_eq!(
                owner
                    .observe_vitals(actor, session)
                    .await
                    .ok_or("after mana refusal")?
                    .1,
                low_mana
            );

            // A barrier makes a vitals or cooldown delta sent after the final refusal observable.
            send(&mut client, next_command + 1, 65_535, &[]).await?;
            let barrier = reply(&mut client, next_command + 1).await?;
            assert!(barrier.cooldowns.is_empty());
            for published in barrier.vitals {
                assert_eq!(published, low_mana, "refused cast published changed vitals");
            }
            assert!(paid_receipts(h).await?.is_empty());
            {
                let runtime = owner.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                states
                    .get_mut(&runtime, actor, session)
                    .ok_or("caster")?
                    .restore_saved_vitals(before.health, before.mana);
            }
            // The live Premium coordinator supplies positive or missing evidence.
            // Inject the known-negative projection at the native access-owner
            // port to exercise the rule with the same fenced actor and spell.
            let intent = actor_spell::SpellCastIntent {
                spell: premium_spell,
                target: actor_spell::SpellTarget::None,
                aim_at_target: false,
            };
            let non_premium = owner
                .cast_native_combat(actor, session, next_command + 2, &intent, &NonPremiumAccess)
                .await;
            let NativeCastDispatch::Outcome(non_premium) = non_premium else {
                return Err(format!("expected a native spell reply, got {non_premium:?}").into());
            };
            assert_eq!(non_premium.disposition, Cast::NotAvailable);
            assert_eq!(non_premium.vitals.map(|(_, vitals)| vitals), Some(before));
            assert!(paid_receipts(h).await?.is_empty());

            client.shutdown().await?;
            return Ok(());
        }

        if matches!(case, Case::BusyLane) {
            let lane = HeldSpellLane::take(&owner).await?;
            send_cast(&mut client, 1, exura).await?;
            let refused = reply(&mut client, 1).await?;
            assert_eq!(refused.status, CommandStatus::Rejected);
            assert_eq!(
                actor_spell::decode_spell_cast_result_with_detail(&refused.payload)
                    .map_err(debug)?,
                (Cast::Rejected, None)
            );
            assert!(refused.cooldowns.is_empty());
            assert!(paid_receipts(h).await?.is_empty());
            assert_eq!(
                owner
                    .observe_vitals(actor, session)
                    .await
                    .ok_or("refused vitals")?
                    .1,
                before
            );
            lane.release().await?;

            // The same connection casts again and pays once.
            send_cast(&mut client, 2, exura).await?;
            let cast = reply(&mut client, 2).await?;
            assert_eq!(
                (cast.status, cast.payload.as_slice()),
                (CommandStatus::Accepted, &[8, Cast::Cast as u8][..])
            );
            assert_eq!(cast_vitals(&mut client).await?.mana, before.mana - 20);

            // A committed original is never refused: its command stays owed until it replays.
            let intent = actor_spell::SpellCastIntent {
                spell: exura,
                target: actor_spell::SpellTarget::None,
                aim_at_target: false,
            };
            let lane = HeldSpellLane::take(&owner).await?;
            let owed = lane
                .past_deadline(owner.cast_native_combat(
                    actor,
                    session,
                    2,
                    &intent,
                    &NonPremiumAccess,
                ))
                .await?;
            assert!(matches!(owed, NativeCastDispatch::Pending), "{owed:?}");
            lane.release().await?;
            // A command has its own holder owner. The connection polled by this task may hold the
            // spell lane now, and under its owner the fence read could not wait for its turn.
            let replay = crate::durability::DurabilityRoot::with_holder_owner(
                owner.cast_native_combat(actor, session, 2, &intent, &NonPremiumAccess),
            )
            .await;
            assert!(
                matches!(replay, NativeCastDispatch::Outcome(outcome)
                    if outcome.disposition == Cast::Cast),
                "{replay:?}"
            );
            let receipts = paid_receipts(h).await?;
            assert_eq!(
                receipts.iter().map(|receipt| receipt.0).collect::<Vec<_>>(),
                [2]
            );
            client.shutdown().await?;
            return Ok(());
        }
        send_cast(&mut client, 1, exura).await?;
        if matches!(case, Case::LostReply) {
            // The cooldown publication follows payment and precedes the command result.
            // Stop reading at that frame to model a client that never applied its reply.
            let published = next_cooldown(&mut client).await?;
            assert_eq!(published.entries, expected_cooldowns(exura));
            assert_exura_receipt(h, exura_key, before).await?;
            drop(client);
            return Ok(());
        }
        let first = reply(&mut client, 1).await?;
        assert!(
            first.vitals.is_empty(),
            "paid heal vitals follow the result"
        );
        // https://tibia.fandom.com/wiki/Light_Healing lists 20 mana and 1000 ms
        // for both Exura and its healing group.
        assert_eq!(
            first.cooldowns,
            vec![presentation::ActorCooldowns {
                server_now_ms: 1000,
                rtt_ms: None,
                entries: expected_cooldowns(exura),
            }]
        );
        assert_eq!(
            (first.status, first.payload.as_slice()),
            (CommandStatus::Accepted, &[8, Cast::Cast as u8][..])
        );
        let paid = cast_vitals(&mut client).await?;
        assert_eq!(
            paid,
            ActorVitals {
                health: before.max_health,
                mana: before.mana - 20,
                ..before
            }
        );

        match case {
            Case::Payment => {
                assert_exura_receipt(h, exura_key, before).await?;
                send_cast(&mut client, 1, exura).await?;
                let replay = reply(&mut client, 1).await?;
                assert_eq!(
                    (replay.status, replay.payload),
                    (CommandStatus::DuplicateReplay, first.payload)
                );
                assert!(replay.cooldowns.is_empty());
                assert!(replay.vitals.is_empty());
                assert_exura_receipt(h, exura_key, before).await?;
                assert_eq!(
                    owner
                        .observe_vitals(actor, session)
                        .await
                        .ok_or("replay vitals")?
                        .1,
                    paid
                );
            }
            Case::Deadline => {
                // https://tibia.fandom.com/wiki/Intense_Healing shares the healing group with Exura.
                let exura_gran = index(book, "exura gran")?;
                clock.set(1_999_999);
                send_cast(&mut client, 2, exura_gran).await?;
                let early = reply(&mut client, 2).await?;
                assert_eq!(
                    (early.status, early.payload.as_slice()),
                    (CommandStatus::Accepted, &[8, Cast::CoolingDown as u8][..])
                );
                assert!(early.cooldowns.is_empty());
                assert!(early.vitals.is_empty());
                assert_eq!(
                    owner
                        .observe_vitals(actor, session)
                        .await
                        .ok_or("vitals before expiry")?
                        .1,
                    paid
                );
                clock.set(2_000_000);
                send_cast(&mut client, 3, exura_gran).await?;
                let at_expiry = reply(&mut client, 3).await?;
                assert!(at_expiry.vitals.is_empty());
                assert_eq!(
                    (at_expiry.status, at_expiry.payload.as_slice()),
                    (CommandStatus::Accepted, &[8, Cast::Cast as u8][..])
                );
                assert_eq!(cast_vitals(&mut client).await?.mana, paid.mana - 70);
            }
            Case::Client
            | Case::ClientFocus
            | Case::ClientChallenge
            | Case::AttackLock
            | Case::BusyLane
            | Case::LostReply
            | Case::Refusals
            | Case::Secondary
            | Case::TargetKept
            | Case::TargetSwitched
            | Case::TargetCleared => {
                return Err("unexpected C04 cast scenario".into());
            }
        }
        client.shutdown().await?;
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let (end, result) =
        tokio::time::timeout(Duration::from_secs(45), join_two(serving, driving)).await?;
    result?;
    let ConnectionEnd::AdmittedThenDisconnected(retained) = end else {
        return Err(format!("C04 connection ended: {end:?}").into());
    };
    if matches!(case, Case::LostReply) {
        assert_eq!(
            owner.lose_control(retained, Duration::ZERO, None).await,
            ControlLossResult::Recorded
        );
        let paid = owner
            .observe_vitals(actor, session)
            .await
            .ok_or("vitals after lost reply")?
            .1;
        let token = RecoverySource::token(2)?;
        let resumed = owner
            .resume(ResumeAttempt {
                game_session_id: session,
                recovery_material: token.as_bytes(),
                transport: crate::foundation::AuthenticatedTransportRefV1::decode(&[2; 16])
                    .map_err(debug)?,
                last_applied_server_sequence: admitted.continuity.server_sequence,
                supported_capabilities: supported,
            })
            .await
            .map_err(debug)?;
        assert_eq!(resumed.continuity.connection_generation, 2);
        clock.set(1_250_000);
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let serving = serve_admitted(&mut server, resumed, &owner, IDLE_LIVENESS);
        let driving = async {
            let snapshot = wait_for_snapshot(&mut client).await?;
            assert_eq!(snapshot.server_now_ms, 1250);
            assert_eq!(snapshot.entries, expected_cooldowns(exura));
            let frame = encode_client_command(
                2,
                &ClientCommandValue {
                    command_id: 1,
                    command_type: actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                    payload: &cast_payload(exura),
                },
            )?;
            crate::gameplay_transport::tcp_tls::write_frame(&mut client, &frame).await?;
            // Queue a command from the superseded controller while the original
            // result is still pending at the client. The deadline has expired, so
            // this would incur another payment if it reached the spell owner.
            clock.set(2_000_000);
            send_cast(&mut client, 2, exura).await?;
            let replayed = reply(&mut client, 1).await?;
            assert_eq!(
                (replayed.status, replayed.payload.as_slice()),
                (CommandStatus::DuplicateReplay, &[8, Cast::Cast as u8][..])
            );
            assert!(replayed.cooldowns.is_empty());
            assert!(replayed.vitals.is_empty());
            loop {
                let raw = read(&mut client).await?;
                let frame = decode_wire_envelope(&raw)?;
                match frame.message_type() {
                    MessageType::ProtocolError => {
                        assert_eq!(
                            decode_protocol_error(frame.payload())?.error_code,
                            FoundationProtocolError::StaleConnectionGeneration.code()
                        );
                        break;
                    }
                    MessageType::CommandResult => {
                        return Err("stale cast received a command result".into());
                    }
                    MessageType::StateDelta => {
                        let delta = decode_state_delta(frame.payload())?;
                        assert_ne!(delta.domain_id, presentation::STATE_DOMAIN_ACTOR_COOLDOWNS);
                        assert_ne!(delta.domain_id, actor_spell::STATE_DOMAIN_ACTOR_VITALS);
                    }
                    _ => (),
                }
            }
            assert_eq!(
                owner
                    .observe_vitals(actor, session)
                    .await
                    .ok_or("after stale cast")?
                    .1,
                paid
            );
            Ok::<(), Box<dyn std::error::Error>>(())
        };
        let (end, result) =
            tokio::time::timeout(Duration::from_secs(45), join_two(serving, driving)).await?;
        result?;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenClosed(
                session, FoundationProtocolError::StaleConnectionGeneration
            ) if session.continuity.next_command_id == 2),
            "{end:?}"
        );
        let receipts = paid_receipts(h).await?;
        let [(command, cost, operations)] = receipts.as_slice() else {
            return Err(format!(
                "expected one original spell receipt, got {}",
                receipts.len()
            )
            .into());
        };
        assert_eq!((*command, *operations), (1, 0));
        let cost: serde_json::Value = serde_json::from_str(cost)?;
        assert_eq!(cost["mana_after"], paid.mana);
        assert_eq!(
            cost["cooldowns_after"],
            serde_json::json!([
                ["group:healing", 2_000_000],
                [format!("spell:{exura_key}"), 2_000_000],
            ])
        );
    }

    if matches!(case, Case::Payment | Case::LostReply) {
        if matches!(case, Case::Payment) {
            assert_eq!(
                owner.save_spell_training(actor, session, true).await,
                TrainingSave::Saved
            );
        }
        let receipts: Vec<(String, i64, i64)> = sqlx::query_as(
            "SELECT cause, mana_spent_before, mana_spent_after
             FROM game_character_build_receipts
             WHERE character_id = encode($1,'hex')::uuid AND cause = 'training'",
        )
        .bind(id(41).as_slice())
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(receipts, vec![("training".into(), 0, 20)]);
        let reloaded = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let build = h
            .root
            .read_character_build_state(&reloaded, fence.character_id)
            .await
            .map_err(debug)?;
        assert_eq!(build.vocation(), "druid");
        assert_eq!(build.magic(), (0, 20));
    } else if matches!(case, Case::Refusals) {
        assert_eq!(
            owner.save_spell_training(actor, session, true).await,
            TrainingSave::NotApplicable
        );
        assert_eq!(
            h.root
                .read_character_build_state(&authority, fence.character_id)
                .await
                .map_err(debug)?,
            caster_build,
        );
    }
    Ok(())
}

async fn paid_receipts(h: &Harness) -> TestResult<Vec<(i64, String, i32)>> {
    Ok(sqlx::query_as(
        "SELECT command_id::bigint, convert_from(cost, 'UTF8'), operation_count
         FROM game_spell_item_receipts
         WHERE character_id = encode($1,'hex')::uuid
         ORDER BY command_id",
    )
    .bind(id(41).as_slice())
    .fetch_all(&h.pool)
    .await?)
}

async fn assert_exura_receipt(h: &Harness, spell_key: &str, before: ActorVitals) -> TestResult {
    let receipts = paid_receipts(h).await?;
    let [(command, cost, operations)] = receipts.as_slice() else {
        return Err(format!("expected one Exura receipt, got {}", receipts.len()).into());
    };
    assert_eq!((*command, *operations), (1, 0));
    let cost: serde_json::Value = serde_json::from_str(cost)?;
    assert_eq!(cost["mana_before"], before.mana);
    assert_eq!(cost["mana_after"], before.mana - 20);
    assert_eq!(cost["soul_before"], before.soul);
    assert_eq!(cost["soul_after"], before.soul);
    assert_eq!(cost["cooldowns_before"], serde_json::json!([]));
    assert_eq!(
        cost["cooldowns_after"],
        serde_json::json!([
            ["group:healing", 2_000_000],
            [format!("spell:{spell_key}"), 2_000_000],
        ])
    );
    Ok(())
}

fn expected_cooldowns(spell: NonZeroU32) -> Vec<presentation::ActorCooldown> {
    use presentation::{ActorCooldown, ActorCooldownKind};
    vec![
        ActorCooldown {
            kind: ActorCooldownKind::Spell,
            id: spell.get(),
            expires_at_ms: 2000,
        },
        ActorCooldown {
            kind: ActorCooldownKind::Group,
            id: 2,
            expires_at_ms: 2000,
        },
    ]
}

fn index(book: &crate::spell::SpellBook, words: &str) -> TestResult<NonZeroU32> {
    let key = &book.spoken(words).ok_or("spoken spell")?.spell.key;
    (1..=u32::try_from(book.source_len())?)
        .filter_map(NonZeroU32::new)
        .find(|index| book.indexed(*index).is_some_and(|spell| &spell.key == key))
        .ok_or_else(|| format!("no index for {words}").into())
}

fn cast_payload(spell: NonZeroU32) -> Vec<u8> {
    actor_spell::encode_spell_cast_intent(&actor_spell::SpellCastIntent {
        spell,
        target: actor_spell::SpellTarget::None,
        aim_at_target: false,
    })
}

async fn send_cast(client: &mut DuplexStream, command: u64, spell: NonZeroU32) -> TestResult {
    send(
        client,
        command,
        actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
        &cast_payload(spell),
    )
    .await
}

async fn send_aimed_cast(client: &mut DuplexStream, command: u64, spell: NonZeroU32) -> TestResult {
    let payload = actor_spell::encode_spell_cast_intent(&actor_spell::SpellCastIntent {
        spell,
        target: actor_spell::SpellTarget::AttackTarget,
        aim_at_target: true,
    });
    send(
        client,
        command,
        actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
        &payload,
    )
    .await
}

/// Holds the cast right after its caster reads, changes the held target there and checks who is
/// hit. The other owners take every Channel guard while the cast waits.
async fn strike_after_target_change(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    client: &mut DuplexStream,
    (actor, session): (
        crate::foundation::ExactActorRef,
        crate::foundation::GameSessionId,
    ),
    spell: NonZeroU32,
    first: EntityRef,
    case: Case,
) -> TestResult {
    use crate::gameplay_transport::rune_use_bridge::test_faults::{
        Read, pause_after, take_guarded_tile_sql, take_tile_reads,
    };
    let health = async || -> TestResult<Vec<(EntityRef, u64)>> {
        let runtime = owner.runtime.lock().await;
        runtime
            .visible_entities()
            .creatures
            .iter()
            .map(|rat| {
                let entity = EntityRef {
                    identity: rat.actor.placement_identity(),
                    generation: rat.generation,
                };
                let health = runtime
                    .live_creature_health(rat.actor)
                    .ok_or("rat health")?;
                Ok((entity, health))
            })
            .collect()
    };
    let before = health().await?;
    let second = before
        .iter()
        .map(|(rat, _)| *rat)
        .find(|rat| *rat != first)
        .ok_or("second rat")?;
    let struck = match case {
        Case::TargetKept => Some(first),
        Case::TargetSwitched => Some(second),
        _ => None,
    };
    assert_eq!(
        owner
            .select_attack_target(actor, session, 1, Some(first))
            .await,
        attack::AttackIntentDisposition::Ok,
    );
    let mana = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("vitals before the strike")?
        .1
        .mana;
    take_tile_reads();
    take_guarded_tile_sql();
    let pause = pause_after(Read::Caster);
    send_aimed_cast(client, 1, spell).await?;
    tokio::time::timeout(Duration::from_secs(30), pause.reached.notified())
        .await
        .map_err(|_| "the cast never finished its caster reads")?;
    tokio::time::timeout(Duration::from_secs(5), async {
        let runtime = owner.runtime.lock().await;
        let _states = owner.states.spell_states.lock().await;
        let _objects = owner.door.lock().await;
        let mut attack = owner.states.attack.lock().await;
        assert_eq!(
            attack.set_target(
                &runtime,
                owner.rooms().gate_attack_target(),
                actor,
                session,
                owner.owner_now(),
                struck,
                2,
            ),
            attack::AttackIntentDisposition::Ok,
        );
    })
    .await
    .map_err(|_| "a Channel guard was held across the caster reads")?;
    pause.resume.notify_one();
    let answer = reply(client, 1).await?;
    let (prefetched, missing) = take_tile_reads();
    match case {
        Case::TargetKept => assert!(prefetched > 0 && missing == 0),
        // The new target's own tile was not planned. The cast reads it in another round.
        Case::TargetSwitched => assert!(prefetched > 0 && missing > 0),
        _ => {}
    }
    assert_eq!(
        take_guarded_tile_sql(),
        0,
        "a tile was read under the Channel guards"
    );
    let expected = if struck.is_some() {
        Cast::Cast
    } else {
        Cast::TargetRequired
    };
    assert_eq!(
        (answer.status, answer.payload.as_slice()),
        (CommandStatus::Accepted, &[8, expected as u8][..])
    );
    if struck.is_some() {
        assert_eq!(cast_vitals(client).await?.mana, mana - 60);
    }
    for ((rat, before), (_, after)) in before.into_iter().zip(health().await?) {
        assert_eq!(after < before, struck == Some(rat), "{rat:?}");
    }
    Ok(())
}

async fn wait_for_snapshot(client: &mut DuplexStream) -> TestResult<presentation::ActorCooldowns> {
    let mut cooldowns = None;
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        match envelope.message_type() {
            MessageType::SnapshotChunk => {
                for domain in decode_snapshot_chunk(envelope.payload())?.1 {
                    if domain.domain_id == presentation::STATE_DOMAIN_ACTOR_COOLDOWNS {
                        cooldowns = Some(
                            presentation::decode_actor_cooldowns(domain.payload).map_err(debug)?,
                        );
                    }
                }
            }
            MessageType::SnapshotCommit => {
                return cooldowns.ok_or_else(|| "missing cooldown snapshot".into());
            }
            _ => (),
        }
    }
}

async fn next_cooldown(client: &mut DuplexStream) -> TestResult<presentation::ActorCooldowns> {
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        assert_ne!(envelope.message_type(), MessageType::CommandResult);
        if envelope.message_type() == MessageType::StateDelta {
            let delta = decode_state_delta(envelope.payload())?;
            if delta.domain_id == presentation::STATE_DOMAIN_ACTOR_COOLDOWNS {
                return presentation::decode_actor_cooldowns(delta.payload).map_err(debug);
            }
        }
    }
}

struct Reply {
    status: CommandStatus,
    payload: Vec<u8>,
    cooldowns: Vec<presentation::ActorCooldowns>,
    vitals: Vec<ActorVitals>,
}

async fn reply(client: &mut DuplexStream, command: u64) -> TestResult<Reply> {
    let mut cooldowns = Vec::new();
    let mut vitals = Vec::new();
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        match envelope.message_type() {
            MessageType::CommandResult => {
                let result = decode_command_result(envelope.payload())?;
                assert_eq!(result.command_id, command);
                return Ok(Reply {
                    status: result.status,
                    payload: result.payload.to_vec(),
                    cooldowns,
                    vitals,
                });
            }
            MessageType::StateDelta => {
                let delta = decode_state_delta(envelope.payload())?;
                if delta.domain_id == actor_spell::STATE_DOMAIN_ACTOR_VITALS {
                    vitals.push(actor_spell::decode_actor_vitals(delta.payload).map_err(debug)?);
                }
                if delta.domain_id == presentation::STATE_DOMAIN_ACTOR_COOLDOWNS {
                    assert_eq!(
                        delta.delta_type,
                        presentation::DELTA_TYPE_ACTOR_COOLDOWNS_V1
                    );
                    cooldowns
                        .push(presentation::decode_actor_cooldowns(delta.payload).map_err(debug)?);
                }
            }
            _ => (),
        }
    }
}

async fn cast_vitals(client: &mut DuplexStream) -> TestResult<ActorVitals> {
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::StateDelta {
            let delta = decode_state_delta(envelope.payload())?;
            if delta.domain_id == actor_spell::STATE_DOMAIN_ACTOR_VITALS {
                assert_eq!(delta.delta_type, actor_spell::DELTA_TYPE_ACTOR_VITALS_V1);
                return actor_spell::decode_actor_vitals(delta.payload).map_err(debug);
            }
        }
    }
}
