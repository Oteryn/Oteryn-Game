use super::cyclopedia_fixtures::support::exchange;
use super::full_world_support::*;
use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
use super::kill_reward_e2e_fixtures::scenario_thread;
use crate::durability::character_build::{BuildCommitOutcome, BuildOccurrence};
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence,
};
use crate::gameplay_transport::{
    AdmissionRetryBudget,
    actor_spell::TrainingSave,
    connection::{AdmittedSession, ControlLossResult, ControllerBinding, SessionContinuity},
    hunting_stamina::STAMINA_READBACK_PAUSE,
    kill_reward::{PendingKillSettlement, TakeOutcome},
};
use oteryn_client_ui::cyclopedia_character::{
    CyclopediaCharacterPanel, Intent, apply_result, overview_bars, overview_cards, request,
};
use oteryn_protocol_oteryn::{attack, cyclopedia_character as character};
use oteryn_session::{CommandStatus, GatedCommandResult};
use tokio::sync::Notify;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    LiveReply,
    LostCheckpointAck,
    Parity,
    ZeroExperience,
    ClientReplay,
}

#[test]
fn native_hunt_shows_tier_crossing_in_reply_checkpoint_and_readmission() -> TestResult {
    run_case(
        "native_hunt_shows_tier_crossing_in_reply_checkpoint_and_readmission",
        || hunt(842, false, 840, 5, Case::LiveReply),
    )
}

#[test]
fn lost_checkpoint_ack_and_attack_replay_debit_once_and_fence_the_old_lease() -> TestResult {
    run_case(
        "lost_checkpoint_ack_and_attack_replay_debit_once_and_fence_the_old_lease",
        || hunt(842, false, 840, 5, Case::LostCheckpointAck),
    )
}

#[test]
fn native_hunt_chooses_free_and_premium_bands_after_spending() -> TestResult {
    run_case(
        "native_hunt_chooses_free_and_premium_bands_after_spending",
        || {
            // Crystal 201189f8 data/events/scripts/player.lua:99-135,484-507
            // and data/libs/functions/player.lua:434-446. TibiaWiki, Experience Point,
            // revision 1161628 gives the level-one starter bonus of 100%.
            for (before, premium, after, xp) in [
                (841, false, 839, 5),
                (842, true, 840, 5),
                (843, false, 841, 10),
                (2341, true, 2339, 10),
                (2342, true, 2340, 10),
                (2343, true, 2341, 15),
                (2519, true, 2517, 15),
                (2520, true, 2518, 15),
                (2520, false, 2518, 10),
            ] {
                hunt(before, premium, after, xp, Case::Parity)?;
            }
            Ok(())
        },
    )
}

#[test]
fn zero_experience_kill_preserves_hunting_minutes_and_deadline() -> TestResult {
    run_case(
        "zero_experience_kill_preserves_hunting_minutes_and_deadline",
        || hunt(842, false, 842, 0, Case::ZeroExperience),
    )
}

#[test]
fn client_replays_native_stamina_threshold_and_rest_gain_after_readmission() -> TestResult {
    run_case(
        "client_replays_native_stamina_threshold_and_rest_gain_after_readmission",
        || hunt(842, false, 840, 5, Case::ClientReplay),
    )
}

fn run_case(
    name: &'static str,
    scenario: impl FnOnce() -> TestResult + Send + 'static,
) -> TestResult {
    if std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL").is_err() {
        return Ok(());
    }
    scenario_thread::run(name, scenario)?;
    println!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn hunt(before: u16, premium: bool, after: u16, xp: u64, case: Case) -> TestResult {
    world_scenario!(
        "c15_native_hunt",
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
            let recovery = if case == Case::LostCheckpointAck {
                Some(RecoverySource::start(&h).await?)
            } else {
                None
            };
            if let Some(source) = &recovery {
                owner.evidence = &source.evidence;
            }
            // Establish the starting band through the build owner so the admission
            // receipt and the stamina projection remain consistent.
            if before < 2520 {
                let seed_fence = owner
                    .current_quest_fence(session)
                    .await
                    .map_err(|()| "seed gameplay fence unavailable")?
                    .ok_or("seed gameplay fence")?;
                let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
                let seeded = h
                    .root
                    .commit_hunting_stamina(
                        &authority,
                        &h.node,
                        seed_fence,
                        BuildOccurrence::from_bytes(id(200))?,
                        (2520, before),
                    )
                    .await?;
                assert!(matches!(seeded, BuildCommitOutcome::Committed(_)));
                slot.observe_loop_training();
            }
            assert_eq!(
                h.root
                    .read_hunting_stamina(&authority, fence.character_id)
                    .await?,
                before
            );
            step_west(&mut owner, actor, session).await?;
            step_west(&mut owner, actor, session).await?;
            let (rat, target) = {
                let mut runtime = owner.runtime.lock().await;
                runtime
                    .realize_native_qualification_spawn(
                        pin.clone(),
                        "oteryn:creature.rat",
                        RAT_CELL,
                    )
                    .map_err(debug)?;
                let creature = runtime
                    .visible_entities()
                    .creatures
                    .first()
                    .copied()
                    .ok_or("visible rat")?;
                runtime
                    .set_test_creature_health(creature.actor, 1000)
                    .map_err(debug)?;
                let mut states = owner.states.spell_states.lock().await;
                states.hunting_stamina.clear();
                states.load_stamina_at(&runtime, actor, session, before, owner.owner_now().get());
                (
                    creature.actor,
                    EntityRef {
                        identity: creature.actor.placement_identity(),
                        generation: creature.generation,
                    },
                )
            };
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(Duration::from_secs(61))
                .ok_or("hunting clock")?;
            let capabilities = [
                6,
                7,
                attack::CAPABILITY_ATTACK_V1,
                character::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            ];
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(owner.offered_capabilities(), &capabilities)
                    .ok_or("hunting capabilities")?;
            let before_payload = if case == Case::ClientReplay {
                Some(stats_payload(&owner, admitted).await?)
            } else {
                None
            };
            let command = admitted.continuity.next_command_id;
            let intent = attack::encode_attack_target_intent(Some(&target)).map_err(debug)?;
            if case == Case::ZeroExperience {
                assert_eq!(
                    owner
                        .select_attack_target(actor, session, command, Some(target))
                        .await,
                    AttackIntentDisposition::Ok
                );
            } else {
                let (status, payload) = exchange(
                    &owner,
                    &mut admitted,
                    command,
                    attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
                    &intent,
                )
                .await?;
                assert_eq!(status, CommandStatus::Accepted);
                assert_eq!(
                    attack::decode_attack_intent_result(&payload).map_err(debug)?,
                    AttackIntentDisposition::Ok
                );
                if case == Case::LostCheckpointAck {
                    let (status, replay) = exchange(
                        &owner,
                        &mut admitted,
                        command,
                        attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
                        &intent,
                    )
                    .await?;
                    assert_eq!((status, replay), (CommandStatus::DuplicateReplay, payload));
                }
            }
            if premium {
                let runtime = owner.runtime.lock().await;
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .get_mut(&runtime, actor, session)
                    .ok_or("hunter state")?
                    .apply_owner_premium_transition(true, Some(u64::MAX))
                    .map_err(debug)?;
            }
            // The wire exchange can service a swing. Make the next hit lethal only
            // after the command and any duplicate have returned.
            owner
                .runtime
                .lock()
                .await
                .set_test_creature_health(rat, 1)
                .map_err(debug)?;
            swing_until_queued(&mut owner, actor, session).await?;
            if case == Case::ZeroExperience {
                let mut entry =
                    retained_kill(&owner, session, fence.character_lease_generation).await?;
                let profile = entry.row.as_mut().ok_or("reward profile")?;
                Arc::make_mut(profile).xp_amount = oteryn_simulation_determinism::ExactI64::new(0);
                let permit = owner
                    .optional_spell_lane_permit()
                    .await
                    .ok_or("reward lane")?;
                let settled = owner.settle_party_experience(&permit, &entry).await?;
                assert!(matches!(
                    settled.xp,
                    Err(crate::combat::CombatDeathRewardXpError::NoExperienceAward)
                ));
                drop(settled);
                drop(permit);
                let when = entry.activity_observed_at.ok_or("native kill clock")?.get();
                let states = owner.states.spell_states.lock().await;
                assert_eq!(states.live_stamina(actor, session), Some(before));
                assert_eq!(
                    states.stamina_after_experience(actor, session, when),
                    Some(before - 2)
                );
                drop(states);
                assert_eq!(
                    owner.save_hunting_stamina(actor, session).await,
                    TrainingSave::NotApplicable
                );
                assert_eq!(
                    h.root
                        .read_hunting_stamina(&authority, fence.character_id)
                        .await?,
                    before
                );
                let observed = ledger(&h).await?;
                assert_eq!((observed.xp_receipts, observed.experience), (0, 0));
                drop(owner);
                drop(authority);
                drop(seal);
                return h.cleanup().await;
            }
            let retained = if case == Case::LostCheckpointAck {
                Some(retained_kill(&owner, session, fence.character_lease_generation).await?)
            } else {
                None
            };
            assert_eq!(
                owner.drain_kill_rewards(session).await,
                DrainOutcome::Drained
            );
            let award: (i64, i64, i32) = sqlx::query_as(
                "SELECT raw_share,xp_awarded,stamina_minutes FROM game_party_kill_xp_members",
            )
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(
                award,
                (5, i64::try_from(xp)?, i32::from(after)),
                "starting stamina {before}, premium {premium}"
            );
            if let Some(entry) = retained {
                let permit = owner
                    .optional_spell_lane_permit()
                    .await
                    .ok_or("reward lane")?;
                drop(owner.settle_party_experience(&permit, &entry).await?);
            }
            assert_eq!(
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .live_stamina(actor, session),
                Some(after)
            );
            if case == Case::LiveReply {
                let reply = decoded_stats(&stats_payload(&owner, admitted).await?)?;
                assert_eq!(reply, (xp, after), "live GeneralStats before checkpoint");
            }
            if case == Case::LostCheckpointAck {
                let pause = Arc::new((Notify::new(), Notify::new()));
                let checkpoint = STAMINA_READBACK_PAUSE.scope(
                    Arc::clone(&pause),
                    owner.save_hunting_stamina(actor, session),
                );
                tokio::pin!(checkpoint);
                tokio::time::timeout(Duration::from_secs(15), async {
                tokio::select! {
                    () = pause.0.notified() => Ok(()),
                    result = &mut checkpoint => Err(format!("checkpoint returned before ACK loss: {result:?}")),
                }
            }).await??;
                // Drop the caller after PostgreSQL commits and before readback acknowledges.
            } else {
                assert_eq!(
                    owner.save_hunting_stamina(actor, session).await,
                    TrainingSave::Saved
                );
            }
            assert_eq!(
                h.root
                    .read_hunting_stamina(&authority, fence.character_id)
                    .await?,
                after
            );
            if case == Case::LostCheckpointAck {
                let previous = admitted;
                assert_eq!(
                    owner
                        .lose_control_for_cause(previous, Duration::ZERO, None)
                        .await,
                    ControlLossResult::Recorded,
                );
                let token = RecoverySource::token(96)?;
                admitted = resume_same_session(
                    &owner,
                    session,
                    &token,
                    96,
                    previous.continuity.selected_capabilities.as_slice(),
                )
                .await?;
                assert_eq!(admitted.runtime_actor, Some(actor));
                assert_eq!(
                    admitted.continuity.connection_generation,
                    previous.continuity.connection_generation + 1
                );
                assert_eq!(
                    owner
                        .states
                        .spell_states
                        .lock()
                        .await
                        .live_stamina(actor, session),
                    Some(after)
                );
            }
            if case != Case::Parity {
                let checkpoint = stats_payload(&owner, admitted).await?;
                assert_eq!(decoded_stats(&checkpoint)?, (xp, after));
                let old_fence = owner
                    .current_quest_fence(session)
                    .await
                    .map_err(|()| "old gameplay fence unavailable")?
                    .ok_or("old gameplay fence")?;
                owner.clock_origin = owner
                    .clock_origin
                    .checked_sub(Duration::from_secs(120))
                    .ok_or("logout clock")?;
                assert_eq!(
                    owner.logout_session(admitted).await,
                    LogoutReply::Result(LogoutResult::Accepted)
                );
                let next_session = relogin(&h).await?;
                let current = FreshAdmissionStore::from_root(h.root.clone())
                    .current_session(next_session)
                    .await?;
                let item = crate::gameplay_transport::item_fence_of(current)
                    .ok_or("successor item fence")?;
                assert!(item.character_lease_generation > fence.character_lease_generation);
                let gameplay = owner
                    .current_quest_fence(next_session)
                    .await
                    .map_err(|()| "successor gameplay fence unavailable")?
                    .ok_or("successor gameplay fence")?;
                let position = owner
                    .read_admission_position(gameplay)
                    .await
                    .map_err(|()| "successor position unavailable")?;
                assert!(matches!(position, AdmissionPosition::Stored(_)));
                // The bundle fixture supplies its synthetic avatar facts just as at first
                // admission. The actual placement and training admission owners reload PG state.
                let next_actor = {
                    let mut runtime = deps.runtime.lock().await;
                    let reserved = runtime.reserve_fresh_session(next_session).map_err(debug)?;
                    let next_actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
                    runtime
                        .bind_attacker_lease(
                            next_actor,
                            next_session,
                            current.current_character_lease(),
                        )
                        .map_err(debug)?;
                    owner
                        .initialize_admitted_position(
                            &mut runtime,
                            next_actor,
                            next_session,
                            &position,
                        )
                        .await
                        .map_err(debug)?;
                    assert!(
                        owner
                            .states
                            .spell_states
                            .lock()
                            .await
                            .initialize(
                                &runtime,
                                next_actor,
                                next_session,
                                crate::gameplay_transport::actor_spell::tests::FACTS,
                                (0, 0),
                                owner.owner_now(),
                            )
                            .is_some()
                    );
                    next_actor
                };
                assert!(owner.track_restored(next_session, next_actor, &position, gameplay));
                let transport = current.current_transport().ok_or("successor transport")?;
                let mut successor = AdmittedSession {
                    game_session_id: next_session,
                    runtime_actor: Some(next_actor),
                    item_fence: Some(item),
                    controller: Some(ControllerBinding {
                        transport,
                        account_id: id(40),
                    }),
                    continuity: SessionContinuity {
                        connection_generation: item.connection_generation.get(),
                        selected_capabilities: admitted.continuity.selected_capabilities,
                        ..SessionContinuity::FRESH
                    },
                    ..admitted
                };
                owner.admit_progression_session(&mut successor).await;
                assert!(owner.progression_binding(next_session).is_some());
                owner.admit_loop_training(&mut successor).await;
                assert_eq!(successor.first_entry, FirstEntryOutcome::Positioned);
                let reloaded = stats_payload(&owner, successor).await?;
                assert_eq!(decoded_stats(&reloaded)?, (xp, after));
                assert_eq!(
                    owner
                        .states
                        .spell_states
                        .lock()
                        .await
                        .live_stamina(next_actor, next_session),
                    Some(after)
                );
                if case == Case::LostCheckpointAck {
                    let revision = h
                        .root
                        .read_current_character(&authority, fence.character_id)
                        .await
                        .map_err(debug)?
                        .revision;
                    let denied = h
                        .root
                        .commit_hunting_stamina(
                            &authority,
                            &h.node,
                            CurrentCharacterGameplayFence {
                                expected_character_revision: revision,
                                ..old_fence
                            },
                            BuildOccurrence::from_bytes(id(203))?,
                            (after, after - 2),
                        )
                        .await;
                    assert!(
                        matches!(denied, Err(CharacterProgressionError::AuthorityRejected)),
                        "{denied:?}"
                    );
                    let stamina_receipts: Vec<(i32, i32)> = sqlx::query_as(
                    "SELECT stamina_minutes_before,stamina_minutes_after FROM game_character_build_receipts
                     WHERE stamina_minutes_before<>stamina_minutes_after
                     ORDER BY committed_character_revision",
                ).fetch_all(&h.pool).await?;
                    assert_eq!(
                        stamina_receipts,
                        [
                            (2520, i32::from(before)),
                            (i32::from(before), i32::from(after))
                        ]
                    );
                    let observed = ledger(&h).await?;
                    assert_eq!(
                        (observed.xp_receipts, observed.experience),
                        (1, i64::try_from(xp)?)
                    );
                    assert_eq!(
                        h.root
                            .read_hunting_stamina(&authority, fence.character_id)
                            .await?,
                        after
                    );
                }
                if let Some(before_payload) = before_payload {
                    let mut panel = CyclopediaCharacterPanel {
                        selected: true,
                        ..Default::default()
                    };
                    replay_stats(&mut panel, before_payload, 0, before, "14:02")?;
                    replay_stats(&mut panel, checkpoint, xp, after, "14:00")?;
                    let mut panel = CyclopediaCharacterPanel {
                        selected: true,
                        ..Default::default()
                    };
                    assert!(overview_bars(&panel).is_none());
                    replay_stats(&mut panel, reloaded, xp, after, "14:00")?;
                    assert!(
                        owner
                            .states
                            .spell_states
                            .lock()
                            .await
                            .gain_resting_stamina(next_actor, next_session)
                    );
                    let budget =
                        AdmissionRetryBudget::for_foreground_root(&next_session, owner.root)?;
                    assert_eq!(
                        owner
                            .save_resting_stamina_with_budget(next_actor, next_session, &budget)
                            .await,
                        TrainingSave::Saved
                    );
                    replay_stats(
                        &mut panel,
                        stats_payload(&owner, successor).await?,
                        xp,
                        after + 1,
                        "14:01",
                    )?;
                }
            }
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            Ok(())
        }
    )
}

async fn swing_until_queued(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
) -> TestResult {
    for _ in 0..32 {
        owner.refresh_attack_weapon(actor, session).await;
        owner.drain_auto_attacks().await;
        if owner
            .states
            .attack
            .lock()
            .await
            .kills()
            .has_session(session)
        {
            return Ok(());
        }
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(Duration::from_secs(3))
            .ok_or("swing clock")?;
    }
    Err("native rat kill did not queue".into())
}

async fn retained_kill(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
    lease: u64,
) -> TestResult<PendingKillSettlement> {
    let attack = owner.states.attack.lock().await;
    let TakeOutcome::Taken(taken) = attack.kills().take(session, lease) else {
        return Err("native kill queued for settlement".into());
    };
    Ok(taken.entry().ok_or("retained kill")?.clone())
}

async fn stats_payload(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<Vec<u8>> {
    owner
        .cyclopedia_character_wire(
            admitted,
            admitted.continuity.next_command_id,
            character::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[1, 0, 0, 1],
        )
        .await
        .map_err(|()| "GeneralStats route refused".into())
}

fn decoded_stats(bytes: &[u8]) -> TestResult<(u64, u16)> {
    assert_eq!(bytes.first(), Some(&1));
    let xp = u64::from_le_bytes(bytes.get(1..9).ok_or("GeneralStats XP")?.try_into()?);
    let stamina = u16::from_le_bytes(
        bytes
            .get(29..31)
            .ok_or("GeneralStats stamina")?
            .try_into()?,
    );
    Ok((xp, stamina))
}

fn replay_stats(
    panel: &mut CyclopediaCharacterPanel,
    payload: Vec<u8>,
    xp: u64,
    minutes: u16,
    shown: &str,
) -> TestResult {
    let command = request(panel, Intent::Tab).ok_or("client stats command")?;
    assert_eq!((command.capability, command.kind), (199, 388));
    assert!(apply_result(
        panel,
        &GatedCommandResult {
            command_id: 1,
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload,
        }
    ));
    let stats = panel.general.ok_or("decoded GeneralStats")?;
    assert_eq!((stats.experience, stats.stamina_minutes), (xp, minutes));
    assert_eq!(
        overview_bars(panel).ok_or("visible stamina bar")?[0],
        (minutes, 2520)
    );
    assert!(
        overview_cards(panel)
            .iter()
            .any(|(label, value)| *label == "Stamina" && value == shown)
    );
    Ok(())
}
