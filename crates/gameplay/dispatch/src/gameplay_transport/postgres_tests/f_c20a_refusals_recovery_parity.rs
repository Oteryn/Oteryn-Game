//! Death experience settlement, refusal and recovery through the dispatch owner.
use super::death_ml_loss_composed_fixtures::current_fence;
use super::full_world_support::{
    CharacterLease, ComposedFreshAdmission, ExactActorRef, GameSessionId, Harness, TestResult,
    debug, id, relogin, world_scenario,
};
use super::kill_reward_e2e_fixtures::scenario_thread;
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildFormula, BuildOccurrence, convert_vocation,
};
use crate::durability::character_progression::{
    CharacterProgressionError, ExperienceAwardRequest, ExperienceRewardOccurrence,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, ControlLossResult, FreshAdmissionAuthority, GraceExpiryResult,
};
use crate::gameplay_transport::spell_character_facts::{CastFactsLoad, load_character_cast_facts};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::gameplay_transport::{AdmissionRetryBudget, SessionDeath, player_death_request};
use crate::spell::mana_training::{CompiledTrainingFormula, RetainedTrainingCheckpoint};
use oteryn_gameplay_progression::hit_training::SkillFamily;
use oteryn_protocol_oteryn::cyclopedia_character as cyclopedia;
use oteryn_simulation_determinism::ExactI64;
use std::time::Duration;

#[derive(Clone, Copy)]
enum Case {
    TradeTransition,
    TrainingFlush,
    MissingBinding,
    StaleBinding,
    UnavailableWriter,
    LostProgressionUpdate,
    StaleGeneration,
    Reference(Reference),
}

#[test]
fn death_during_trade_transition_retries_without_debit() -> TestResult {
    run_case(
        "death_during_trade_transition_retries_without_debit",
        Case::TradeTransition,
    )
}

#[test]
fn death_with_failed_training_flush_retries_without_debit() -> TestResult {
    run_case(
        "death_with_failed_training_flush_retries_without_debit",
        Case::TrainingFlush,
    )
}

#[test]
fn unavailable_death_writer_leaves_experience_and_respawn_untouched() -> TestResult {
    run_case(
        "unavailable_death_writer_leaves_experience_and_respawn_untouched",
        Case::UnavailableWriter,
    )
}

#[test]
fn death_without_progression_binding_leaves_no_durable_settlement() -> TestResult {
    run_case(
        "death_without_progression_binding_leaves_no_durable_settlement",
        Case::MissingBinding,
    )
}

#[test]
fn death_with_stale_progression_binding_unbinds_without_debit() -> TestResult {
    run_case(
        "death_with_stale_progression_binding_unbinds_without_debit",
        Case::StaleBinding,
    )
}

#[test]
fn reconnect_after_lost_death_update_reads_the_single_committed_debit() -> TestResult {
    run_case(
        "reconnect_after_lost_death_update_reads_the_single_committed_debit",
        Case::LostProgressionUpdate,
    )
}

#[test]
fn stale_connection_generation_cannot_debit_or_publish_death_experience() -> TestResult {
    run_case(
        "stale_connection_generation_cannot_debit_or_publish_death_experience",
        Case::StaleGeneration,
    )
}

#[derive(Clone, Copy)]
struct Reference {
    level: u32,
    xp: i64,
    blessings: u8,
    promoted: bool,
    retro: bool,
    loss: i64,
}

#[test]
fn death_debits_pinned_promotion_blessing_breakpoint_and_clamp_vectors() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let name = "death_debits_pinned_promotion_blessing_breakpoint_and_clamp_vectors";
    // Crystal 201189f8 src/creatures/players/player.cpp:4076-4136 and
    // https://tibia.fandom.com/wiki/Death describe the reduction and low-level rules.
    // D58/D59 and D68 in the first-player-death decision set Oteryn's canonical
    // level span, additive reductions, one floor and cap at the available XP.
    // The Retro rule credits seven blessings as 50% below 24 and 44.17% at 24.
    for (level, xp, blessings, promoted, retro, loss) in [
        (1, 17, 0, false, false, 17),
        (24, 179_400, 0, false, false, 25_400),
        (24, 179_400, 5, false, false, 15_240),
        (24, 179_400, 5, true, false, 7_620),
        (24, 179_400, 7, true, false, 3_556),
        (23, 156_200, 7, false, true, 11_600),
        (24, 179_400, 7, false, true, 14_180),
    ] {
        run_case(
            name,
            Case::Reference(Reference {
                level,
                xp,
                blessings,
                promoted,
                retro,
                loss,
            }),
        )?;
    }
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn run_case(name: &'static str, case: Case) -> TestResult {
    scenario_thread::run(name, move || scenario(name, case))
}

fn scenario(name: &'static str, case: Case) -> TestResult {
    world_scenario!(
        "c20a_refusals",
        |h,
         _request,
         seal,
         authority,
         world_id,
         native,
         world,
         cells,
         room,
         pin,
         deps,
         actor,
         session,
         owner,
         fence,
         admitted| {
            let xp = match case {
                Case::Reference(vector) => vector.xp,
                _ => 98_800,
            };
            let binding = owner
                .progression_binding(session)
                .ok_or("progression binding")?;
            let current = current_fence(&owner, session).await?;
            h.root
                .commit_character_experience(
                    &authority,
                    &h.node,
                    current,
                    ExperienceAwardRequest {
                        occurrence: ExperienceRewardOccurrence::from_bytes(id(132))
                            .map_err(debug)?,
                        amount: ExactI64::new(xp),
                        context: binding.context.clone(),
                        policy_revision: binding.policy_revision.clone(),
                        reward_revision: binding.reward_revision.clone(),
                        policy: binding.policy.clone(),
                    },
                )
                .await
                .map_err(debug)?;
            assert_eq!(durable_state(&h).await?, (xp, 0, 0));

            let formula = native.training_formula().ok_or("training formula")?;
            if matches!(case, Case::TrainingFlush) {
                let before = h
                    .root
                    .read_character_build_state(&authority, current.character_id)
                    .await
                    .map_err(debug)?;
                let druid = convert_vocation(formula, &before, "druid").map_err(debug)?;
                h.root
                    .commit_character_build(
                        &authority,
                        &h.node,
                        current_fence(&owner, session).await?,
                        BuildChangeRequest {
                            occurrence: BuildOccurrence::from_bytes(id(133)).map_err(debug)?,
                            cause: BuildCause::VocationChoice,
                            before,
                            after: druid.clone(),
                            pruned_stance: None,
                        },
                        formula,
                    )
                    .await
                    .map_err(debug)?;
                let CastFactsLoad::Ready { facts, .. } =
                    load_character_cast_facts(&h.root, &authority, current.character_id).await
                else {
                    return Err("druid cast facts unavailable".into());
                };
                let mut druid_state = crate::spell::cast::PlayerSpellState::new(facts, 0, 0)
                    .ok_or("druid spell state")?;
                druid_state
                    .make_playable(owner.owner_now())
                    .map_err(debug)?;
                druid_state.load_owned_build(&druid).map_err(debug)?;
                druid_state
                    .enable_owned_training(&druid, formula)
                    .map_err(debug)?;
                let runtime = owner.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                let state = states.get_mut(&runtime, actor, session).ok_or("actor")?;
                *state = druid_state;
                state
                    .train_skill(SkillFamily::Sword, owner.owner_now().get(), formula, |_| 1)
                    .map_err(debug)?;
                assert!(state.has_training_to_flush());
            }
            owner.revision_sequencer =
                crate::durability::character_revision_sequencer::CharacterRevisionSequencer::new()
                    .into();
            let death = {
                let runtime = owner.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                let hit = states
                    .apply_creature_damage_native(
                        &runtime,
                        actor,
                        session,
                        100_000,
                        crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                            owner.owner_now().get(),
                        ),
                    )
                    .ok_or("lethal hit")?;
                assert_eq!(hit.damage.health_after, 0);
                states
                    .player_death(&runtime, actor, session)
                    .ok_or("death")?
            };
            let premium = if let Case::Reference(vector) = case {
                seed_reference(&h, vector).await?
            } else {
                None
            };
            if let Some(premium) = &premium {
                owner.premium_coordinator = Some(premium);
                owner.admit_premium(id(40), session);
                assert!(owner.session_premium_gate(session).await.premium_current());
            }
            let expected = match case {
                Case::Reference(vector) => {
                    let (decision, receipt) =
                        owner.settle_death(actor, session, death, false).await;
                    assert_eq!(
                        decision,
                        SessionDeath::Durable,
                        "level {}, blessings {}, promoted {}, retro {}",
                        vector.level,
                        vector.blessings,
                        vector.promoted,
                        vector.retro
                    );
                    let receipt = receipt.ok_or("reference death receipt")?;
                    assert_eq!(receipt.level_before, vector.level);
                    assert_eq!(receipt.experience_before.get(), vector.xp);
                    assert_eq!(
                        receipt.experience_lost.get(),
                        vector.loss,
                        "level {}, blessings {}, promoted {}, retro {}",
                        vector.level,
                        vector.blessings,
                        vector.promoted,
                        vector.retro
                    );
                    assert_eq!(durable_state(&h).await?, (vector.xp - vector.loss, 1, 1));
                    None
                }
                Case::LostProgressionUpdate => {
                    assert_lost_update_recovers(&h, &owner, admitted, actor, death).await?;
                    None
                }
                Case::StaleGeneration => {
                    assert_stale_generation_refused(&h, &owner, admitted, &binding, death).await?;
                    None
                }
                Case::TradeTransition => {
                    let assignment = owner.runtime.lock().await.binding();
                    owner
                        .states
                        .player_trades
                        .seed_offered_for_test(
                            assignment,
                            session,
                            GameSessionId::decode(&id(91)).map_err(debug)?,
                            id(92),
                        )
                        .ok_or("open trade")?;
                    owner
                        .states
                        .player_trades
                        .retain_test_request(assignment, fence)?;
                    assert!(owner.states.player_trades.transitioning(session));
                    Some(SessionDeath::Retry)
                }
                Case::TrainingFlush => {
                    retain_fenced_training_checkpoint(&owner, actor, session, formula).await?;
                    Some(SessionDeath::Retry)
                }
                Case::UnavailableWriter => {
                    // Fail the receipt INSERT inside the production death transaction.
                    // Reads and the training flush still have their normal database path.
                    sqlx::query("CREATE FUNCTION c20a_interrupt_death() RETURNS trigger LANGUAGE plpgsql AS 'BEGIN RAISE EXCEPTION ''death writer unavailable''; END;'")
                        .execute(&h.pool).await?;
                    sqlx::query("CREATE TRIGGER c20a_interrupt_death BEFORE INSERT ON game_character_death_receipts FOR EACH ROW EXECUTE FUNCTION c20a_interrupt_death()")
                        .execute(&h.pool).await?;
                    Some(SessionDeath::Retry)
                }
                Case::StaleBinding => {
                    let mut bound = owner.states.progression_sessions.lock().map_err(debug)?;
                    let stale = std::sync::Arc::make_mut(
                        bound.get_mut(&session).ok_or("progression binding")?,
                    );
                    stale.reward_revision = "previous-reward-revision".into();
                    stale.policy.reward_revision = stale.reward_revision.clone();
                    Some(SessionDeath::NoDurableDeath)
                }
                Case::MissingBinding => {
                    assert!(
                        owner
                            .states
                            .progression_sessions
                            .lock()
                            .map_err(debug)?
                            .remove(&session)
                            .is_some()
                    );
                    Some(SessionDeath::NoDurableDeath)
                }
            };
            if let Some(expected) = expected {
                let result = owner.settle_death(actor, session, death, false).await;
                assert_eq!(result, (expected, None));
                assert_eq!(durable_state(&h).await?, (xp, 0, 0));
                assert!(owner.states.spell_states.lock().await.is_dead(actor));
                if matches!(case, Case::StaleBinding) {
                    assert!(owner.progression_binding(session).is_none());
                    assert_eq!(
                        owner.settle_death(actor, session, death, false).await,
                        (SessionDeath::NoDurableDeath, None)
                    );
                    assert_eq!(durable_state(&h).await?, (xp, 0, 0));
                }
            }
            if matches!(case, Case::UnavailableWriter) {
                sqlx::query("DROP TRIGGER c20a_interrupt_death ON game_character_death_receipts")
                    .execute(&h.pool)
                    .await?;
                let (decision, receipt) = owner.settle_death(actor, session, death, false).await;
                assert_eq!(decision, SessionDeath::Durable);
                assert_eq!(
                    receipt
                        .ok_or("recovered death commit")?
                        .experience_lost
                        .get(),
                    17_200
                );
                assert_eq!(durable_state(&h).await?, (81_600, 1, 1));
            }

            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            if !matches!(case, Case::Reference(_)) {
                eprintln!("POSTGRES_CASE_COMPLETED {name}");
            }
            Ok(())
        }
    )
}

async fn durable_state(h: &Harness) -> TestResult<(i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT total_experience,
                (SELECT count(*) FROM game_character_death_receipts),
                (SELECT count(*) FROM game_character_pending_respawns)
         FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

async fn retain_fenced_training_checkpoint(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    formula: &CompiledTrainingFormula,
) -> TestResult {
    let mut stale = current_fence(owner, session).await?;
    stale.character_lease_generation = 1;
    let runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let state = states
        .get_mut(&runtime, actor, session)
        .ok_or("dead actor")?;
    let prepared = state
        .prepare_training_checkpoint(
            owner.owner_now().get(),
            formula,
            BuildOccurrence::from_bytes(id(134)).map_err(debug)?,
            true,
        )
        .map_err(debug)?
        .ok_or("pending training checkpoint")?;
    state
        .retain_training_checkpoint(RetainedTrainingCheckpoint::new(
            stale,
            prepared,
            formula.digest(),
        ))
        .map_err(debug)?;
    Ok(())
}

async fn general_stats_experience(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<(u64, u32)> {
    let reply = owner
        .cyclopedia_character_wire(
            admitted,
            1,
            cyclopedia::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[1, 0, 0, 1],
        )
        .await
        .map_err(|()| "GeneralStats refused")?;
    assert_eq!(reply.first(), Some(&1));
    let xp = u64::from_le_bytes(reply.get(1..9).ok_or("GeneralStats XP")?.try_into()?);
    let level = u32::from_le_bytes(reply.get(9..13).ok_or("GeneralStats level")?.try_into()?);
    Ok((xp, level))
}

async fn seed_reference(
    h: &Harness,
    vector: Reference,
) -> TestResult<Option<SpellPremiumCoordinator>> {
    let keys = [
        "blood_of_the_mountain",
        "embrace_of_tibia",
        "fire_of_the_suns",
        "heart_of_the_mountain",
        "spiritual_shielding",
        "spark_of_the_phoenix",
        "wisdom_of_solitude",
    ];
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for key in keys.into_iter().take(usize::from(vector.blessings)) {
        sqlx::query("INSERT INTO game_character_blessings(character_id, blessing_key, provenance) VALUES (encode($1,'hex')::uuid,$2,'fixture')")
            .bind(id(41).as_slice()).bind(key).execute(&mut *tx).await?;
    }
    if vector.promoted {
        sqlx::query("INSERT INTO game_character_promotions(character_id, purchase_occurrence_id) VALUES (encode($1,'hex')::uuid,encode($2,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(135).as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    if vector.retro {
        use super::fixture::pvp_source_death_fixture::{seed_ledger, seed_root};
        seed_root(&h.pool, 41, 60, 42).await?;
        sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')")
            .bind(id(42).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,'policy-1',4,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'c20a-reference')")
            .bind(id(42).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_character_pvp_state(character_id,world_id)
            VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid) ON CONFLICT(character_id) DO NOTHING")
            .bind(id(41).as_slice()).bind(id(42).as_slice()).execute(&h.pool).await?;
        seed_ledger(&h.pool, 41, 60, true, Some(1), "0 seconds").await?;
        sqlx::query("INSERT INTO game_character_pvp_harm(game_session_id,command_id,ordinal,victim,attacker,binding,damage,unjustified)
            VALUES(encode($1,'hex')::uuid,1,0,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,100,false)")
            .bind(id(77).as_slice()).bind(id(41).as_slice()).bind(id(60).as_slice())
            .bind([7_u8; 32].as_slice()).execute(&h.pool).await?;
    }
    if !vector.promoted {
        return Ok(None);
    }
    let (premium, _expire) = purchase_fixture::expiring_travel(id(40), &h.root).await?;
    Ok(Some(premium))
}

fn select_general_stats(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[cyclopedia::CAPABILITY_CYCLOPEDIA_CHARACTER_V1],
        )
        .ok_or("GeneralStats capability")?;
    Ok(())
}

async fn assert_lost_update_recovers(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    actor: ExactActorRef,
    death: crate::gameplay_transport::actor_spell::PlayerDeath,
) -> TestResult {
    select_general_stats(owner, &mut admitted)?;
    let session = admitted.game_session_id;
    let (decision, receipt) = owner.settle_death(actor, session, death, false).await;
    assert_eq!(decision, SessionDeath::Durable);
    let receipt = receipt.ok_or("committed death")?;
    assert_eq!(receipt.experience_lost.get(), 17_200);
    assert_eq!(durable_state(h).await?, (81_600, 1, 1));
    assert_eq!(
        owner.settle_death(actor, session, death, false).await,
        (SessionDeath::Durable, Some(receipt.clone())),
        "the unacknowledged occurrence replays the same committed result"
    );
    assert_eq!(durable_state(h).await?, (81_600, 1, 1));
    // The connection is lost before observing any progression update.
    assert_eq!(
        owner.lose_control(admitted, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
    assert_eq!(
        owner.expire_control_loss(admitted).await,
        GraceExpiryResult::Released
    );
    assert_eq!(durable_state(h).await?, (81_600, 1, 1));

    let next_session = relogin(h).await?;
    let next_actor = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(next_session).map_err(debug)?;
        let next_actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_first_entry_position(next_actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                next_actor,
                next_session,
                CharacterLease::new(
                    crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                    3,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        next_actor
    };
    let next_fence = current_fence(owner, next_session).await?;
    assert_eq!(next_fence.character_lease_generation, 3);
    let budget = AdmissionRetryBudget::for_root(&next_session, &h.root);
    assert!(
        owner
            .consume_admitted_respawn(&budget, next_session, next_actor, None)
            .await
    );
    assert_eq!(durable_state(h).await?, (81_600, 1, 0));
    let next = AdmittedSession {
        game_session_id: next_session,
        runtime_actor: Some(next_actor),
        item_fence: Some(next_fence.item_fence()),
        ..admitted
    };
    assert_eq!(
        general_stats_experience(owner, next).await?,
        (81_600, receipt.level_after)
    );
    assert!(
        owner
            .respawn_after_death(actor, session, death)
            .await
            .is_none()
    );
    assert!(
        owner
            .cyclopedia_character_wire(
                admitted,
                1,
                cyclopedia::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
                &[1, 0, 0, 1],
            )
            .await
            .is_err(),
        "the expired generation cannot publish GeneralStats"
    );
    assert_eq!(durable_state(h).await?, (81_600, 1, 0));
    Ok(())
}

async fn assert_stale_generation_refused(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    binding: &crate::gameplay_transport::SessionProgressionBinding,
    death: crate::gameplay_transport::actor_spell::PlayerDeath,
) -> TestResult {
    select_general_stats(owner, &mut admitted)?;
    let session = admitted.game_session_id;
    assert_eq!(
        general_stats_experience(owner, admitted).await?,
        (98_800, 20)
    );
    let old = current_fence(owner, session).await?;
    let map = owner.runtime.lock().await.map_revision_digest();
    let temple = owner.home_temple(session).await.ok_or("home temple")?;
    let request = player_death_request(binding, old.runtime_scope, map, death, temple);

    // Install the successor generation while the lethal intent still holds the
    // original fence. All other durable fence fields remain current.
    let advanced: String = sqlx::query_scalar(
        "UPDATE game_durability_reconnect_sessions
    SET current_generation=current_generation+1 WHERE game_session_id=encode($1,'hex')::uuid
    RETURNING current_generation::text",
    )
    .bind(session.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    let current = crate::durability::character_progression::CurrentCharacterGameplayFence {
        connection_generation: crate::foundation::ConnectionGeneration::new(advanced.parse()?)
            .map_err(debug)?,
        ..old
    };
    assert_eq!(
        current.connection_generation.get(),
        old.connection_generation.get() + 1
    );
    let refused = owner
        .settle_source_player_death(old, request.clone(), None, None)
        .await;
    assert!(
        matches!(refused, Err(CharacterProgressionError::AuthorityRejected)),
        "{refused:?}"
    );
    assert!(
        owner
            .cyclopedia_character_wire(
                admitted,
                1,
                cyclopedia::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
                &[1, 0, 0, 1],
            )
            .await
            .is_err()
    );
    assert_eq!(durable_state(h).await?, (98_800, 0, 0));
    let receipt = owner
        .settle_source_player_death(current, request, None, None)
        .await
        .map_err(debug)?;
    assert_eq!(receipt.experience_lost.get(), 17_200);
    assert_eq!(durable_state(h).await?, (81_600, 1, 1));
    Ok(())
}
