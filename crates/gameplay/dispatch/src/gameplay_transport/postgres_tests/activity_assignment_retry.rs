use super::fixture::{Harness, debug, run};
use super::srx3_activity_source_fixture::{SourceScene, install_scene, prepare_player};
use super::{TestResult, reset};
use crate::content::bosses::activity_template::{PinnedActivitySourceRoom, captured_boss_levers};
use crate::durability::quest_state::soul_war::SoulWarCommand;
use crate::foundation::{CommandStatus, MovementLocalPosition, RuntimeScopeRefV1};
use crate::gameplay_transport::COMMAND_HOLDER_WINDOW;
use crate::gameplay_transport::activity_content::{ASSIGNMENT_READ_FAILURES, AssignmentReadFault};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use oteryn_gameplay_quests::quest::soul_war::MINIMUM_LEVEL;
use oteryn_protocol_oteryn::boss_encounter::{
    self as wire, BossActivityRefusal, BossActivityReply,
};
use std::cell::Cell;

#[test]
fn activity_assignment_retry_enters_after_one_unavailable_read_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    boss_lever(AssignmentReadFault::UnavailableOnce, false)
}

#[test]
fn activity_assignment_retry_refuses_persistent_unavailability_without_writes_postgres()
-> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    boss_lever(AssignmentReadFault::Unavailable, false)
}

#[test]
fn activity_assignment_retry_rejects_invalid_stored_state_without_retry_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    boss_lever(AssignmentReadFault::InvalidStoredState, false)
}

#[test]
fn activity_assignment_retry_releases_transition_during_backoff_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    boss_lever(AssignmentReadFault::UnavailableOnce, true)
}

fn boss_lever(fault: AssignmentReadFault, check_transition: bool) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("activity-assignment-retry", move || {
        run(async move |admin| {
            reset();
            let creature = "oteryn:creature.goshnar_s_spite";
            let source = PinnedActivitySourceRoom::GoshnarsSpite;
            let candidate = captured_boss_levers()
                .map_err(debug)?
                .into_iter()
                .find(|row| row.creature_key.as_deref() == Some(creature))
                .ok_or("Spite lever capture")?;
            let &[x, y, z] = candidate.lever_positions.first().ok_or("Spite lever pad")?;
            let boss = candidate.boss_key().ok_or("Spite boss key")?;
            let scene = SourceScene::new(
                source,
                MovementLocalPosition {
                    x,
                    y,
                    floor: i16::try_from(z)?,
                },
            )?;
            let deps = scene.dependencies()?;
            let h = Harness::create_with_admission_seed(
                admin,
                "activity_assignment_retry",
                false,
                false,
            )
            .await?;
            let evidence = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            super::house_transfer_fixtures::prepare_owned_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let mut owner = deps.owner(&h, &authority);
            owner.evidence = &evidence.evidence;
            install_scene(&mut owner, &scene, source)?;
            super::boss_activity_fixtures::issue_content_and_reset(&h, &scene.pin).await?;
            let mut admitted = deps.admitted;
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &[
                    4,
                    6,
                    7,
                    10,
                    11,
                    15,
                    18,
                    23,
                    92,
                    wire::CAPABILITY_BOSS_ENCOUNTER_V1,
                ],
            )
            .ok_or("native boss capabilities")?;
            prepare_player(&h, &owner, &mut admitted, MINIMUM_LEVEL).await?;
            let grant = super::soul_war_fixtures::command(
                &owner,
                admitted.game_session_id,
                1,
                SoulWarCommand::Start,
            )
            .await?;
            assert_eq!(grant.result, Ok(()));
            let origin = super::soul_war_fixtures::current(&owner, admitted.game_session_id)
                .await?
                .item_fence();
            admitted.item_fence = Some(origin);
            owner
                .activity_runtimes
                .remember(admitted)
                .map_err(|_| "current boss lever connection")?;
            let destination =
                super::activity_runtime_fixtures::allocate_ready_instance(&h, 218).await?;
            // Publish content as fixture setup, before checking the refused entry for writes.
            owner
                .prepare_soul_war_catalogue(admitted, &boss)
                .await
                .map_err(|_| "publish Spite catalogue")?;

            let payload = wire::encode_boss_key(creature).map_err(debug)?;
            let (reply, failures) = tokio::time::timeout(
                COMMAND_HOLDER_WINDOW * 5,
                ASSIGNMENT_READ_FAILURES.scope((fault, Cell::new(0)), async {
                    let command = owner.boss_activity_wire(
                        admitted,
                        admitted.continuity.next_command_id,
                        wire::COMMAND_TYPE_BOSS_LEVER,
                        &payload,
                    );
                    tokio::pin!(command);
                    if check_transition {
                        use std::{future::Future, task::Poll};

                        std::future::poll_fn(|cx| match command.as_mut().poll(cx) {
                            Poll::Ready(_) => Poll::Ready(Err("boss lever completed before backoff")),
                            Poll::Pending
                                if ASSIGNMENT_READ_FAILURES.with(|(_, failures)| failures.get() > 0) =>
                            {
                                Poll::Ready(Ok(()))
                            }
                            Poll::Pending => Poll::Pending,
                        })
                        .await?;
                        assert!(
                            owner.activity_runtimes.transitions.try_lock().is_ok(),
                            "another room must be able to take the transition lock during backoff"
                        );
                    }
                    Ok::<_, &str>((
                        command.await,
                        ASSIGNMENT_READ_FAILURES.with(|(_, failures)| failures.get()),
                    ))
                }),
            )
            .await
            .map_err(|_| "boss lever exceeded its assignment retry deadline")??;
            assert!(
                failures > 0,
                "the boss lever must reach the injected assignment read"
            );
            let (status, bytes) = reply.ok_or("boss lever command result")?;
            let reply = wire::decode_boss_activity_reply(&bytes).map_err(debug)?;
            if fault != AssignmentReadFault::UnavailableOnce {
                let expected = match fault {
                    AssignmentReadFault::InvalidStoredState => BossActivityRefusal::AuthorityRejected,
                    _ => BossActivityRefusal::ContentUnavailable,
                };
                assert_eq!(reply, BossActivityReply::Refused(expected));
                assert_eq!(status, CommandStatus::Rejected);
                if fault == AssignmentReadFault::Unavailable {
                    assert!(
                        failures > 1,
                        "persistent unavailability must exhaust retries"
                    );
                } else {
                    assert_eq!(failures, 1, "integrity failures are terminal");
                }
                assert!(owner.activity_runtimes.get(destination, 1).is_none());
                assert_eq!(
                    super::soul_war_fixtures::current(&owner, admitted.game_session_id)
                        .await?
                        .item_fence(),
                    origin,
                );
                let entry_exists: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM game_activity_handoff_groups)
                        OR EXISTS (SELECT 1 FROM game_activity_runtime_entries)
                        OR EXISTS (SELECT 1 FROM game_activity_handoff_participants)
                        OR EXISTS (SELECT 1 FROM game_activity_runtime_placements)
                        OR EXISTS (SELECT 1 FROM game_boss_room_activities)
                        OR EXISTS (SELECT 1 FROM game_boss_room_participants)",
                )
                .fetch_one(&h.pool)
                .await?;
                assert!(
                    !entry_exists,
                    "the refusal must leave no durable boss entry"
                );
            } else {
                let BossActivityReply::Accepted { handoff, .. } = reply else {
                    return Err(format!("expected accepted boss entry, got {reply:?}").into());
                };
                assert_eq!(status, CommandStatus::Accepted);
                assert_eq!(failures, 1);
                let RuntimeScopeRefV1::Instance { instance_id, .. } = destination else {
                    return Err("allocated boss destination must be an instance".into());
                };
                let committed: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM game_activity_handoff_groups
                        JOIN game_activity_runtime_entries USING (handoff_id)
                        WHERE handoff_id = encode($1, 'hex')::uuid
                          AND instance_id = encode($2, 'hex')::uuid AND state = 2)",
                )
                .bind(handoff.as_slice())
                .bind(instance_id.as_slice())
                .fetch_one(&h.pool)
                .await?;
                assert!(
                    committed,
                    "accepted boss entry must commit the allocated handoff"
                );
            }
            eprintln!(
                "ACTRETRY POSTGRES_CASE_COMPLETED failures={failures}"
            );
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}
