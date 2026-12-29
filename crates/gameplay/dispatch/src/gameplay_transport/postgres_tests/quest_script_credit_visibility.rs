use super::TestResult;
use super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack;
use super::m39_bone_journey_fixtures::stage;
use super::quest_world_callbacks_fixtures::scenario::quest_npc_scenario;
use super::rottin_rewards_fixtures::seed_tracks;
use crate::foundation::{CommandId, CommandRef};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::script_debts::Debt;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::Turn;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::sync::atomic::Ordering;

#[test]
fn misguided_credit_stays_owed_until_its_script_sees_the_tenth_kill() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_with_stack("misguided-credit-visibility", 256 << 20, || {
        quest_npc_scenario(
            Position {
                x: 32600,
                y: 32200,
                floor: -7,
            },
            Some(100),
            true,
            16,
            |owner, admitted, h| {
                Box::pin(async move {
                    const ROW: &str = "oteryn:quest-callback/cults_of_tibia/misguided_charge";
                    const MONSTERS: &str =
                        "oteryn:quest-progress/quest/u11_40/cults_of_tibia/misguided/monsters";
                    const MISSION: &str =
                        "oteryn:quest-progress/quest/u11_40/cults_of_tibia/misguided/mission";
                    seed_tracks(h, owner, admitted, &[(MISSION, 3), (MONSTERS, 9)]).await?;
                    let session = admitted.game_session_id;
                    let actor = admitted.runtime_actor.ok_or("quest actor")?;
                    let command = CommandRef::new(
                        session,
                        CommandId::new(600).map_err(super::fixture::debug)?,
                    );
                    owner.states.test_owner_time.store(1, Ordering::Relaxed);
                    owner.owe_credit_for_test((actor, session), command, ROW);
                    let pause = crate::gameplay_transport::quest_admission::test_pause::install();
                    let mut pay = std::pin::pin!(owner.pay_due_script_debts());
                    tokio::select! {
                        () = pay.as_mut() => return Err("credit ended before post-credit refresh".into()),
                        reached = tokio::time::timeout(std::time::Duration::from_secs(5), pause.reached.notified()) => reached?,
                    }
                    let held = crate::gameplay_transport::fixture_checkout(
                        h.root.checkout_semantic_pass(),
                    )?;
                    pause.resume.notify_one();
                    pay.await;
                    held.run(|_, _| Box::pin(async { Ok(()) })).await?;
                    assert_eq!(stage(h, MONSTERS).await?, Some(10));
                    assert_eq!(
                        owner.open_script_debts(),
                        1,
                        "a stale copy must keep the credited script owed"
                    );
                    owner
                        .states
                        .test_owner_time
                        .store(2_000_001, Ordering::Relaxed);
                    owner.pay_due_script_debts().await;
                    {
                        let scripts = owner
                            .states
                            .quest_callbacks
                            .scripts
                            .lock()
                            .map_err(super::fixture::debug)?;
                        assert!(scripts.debts.of(session).any(|(_, open)| matches!(
                            open.owed.debt,
                            Debt::Exchange("oteryn:item.tibia.i25296", "oteryn:item.tibia.i25297")
                        )));
                    }
                    assert_eq!(stage(h, MONSTERS).await?, Some(10));
                    eprintln!(
                        "PG_EXECUTED misguided_credit_stays_owed_until_its_script_sees_the_tenth_kill"
                    );
                    Ok(())
                })
            },
        )
    })
}

#[test]
fn gnomedix_late_first_cycle_preserves_the_second_examination_step() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_with_stack("gnomedix-late-script-cycle", 256 << 20, || {
        const TILE: Position = Position {
            x: 32767,
            y: 31771,
            floor: -10,
        };
        // This fixture starts one tile west of its argument.
        quest_npc_scenario(
            Position {
                x: TILE.x + 1,
                ..TILE
            },
            Some(100),
            true,
            16,
            |owner, admitted, h| {
                Box::pin(async move {
                    const LINE: &str =
                        "oteryn:quest-progress/quest/u9_60/bigfoots_burden/quest_line";
                    const EXAM: &str =
                        "oteryn:quest-progress/quest/u9_60/bigfoots_burden/gnomedix_msg";
                    const START: &str = "oteryn:quest-callback/bigfoot-burden/ear-exam-start";
                    seed_tracks(h, owner, admitted, &[(LINE, 10), (EXAM, 2)]).await?;
                    let actor = admitted.runtime_actor.ok_or("quest actor")?;
                    let command = CommandRef::new(
                        admitted.game_session_id,
                        CommandId::new(600).map_err(super::fixture::debug)?,
                    );
                    let quests = owner.quests();
                    let turn = Turn::of_player(actor, command, TILE);
                    owner.states.test_owner_time.store(1, Ordering::Relaxed);
                    assert!(quests.scripts_admit(START, &turn).await);
                    quests
                        .settle_scripts(START, &turn, UseDisposition::Committed)
                        .await;
                    owner
                        .states
                        .test_owner_time
                        .store(8_000_001, Ordering::Relaxed);
                    quests.run_due_scripts().await;
                    assert_eq!(stage(h, EXAM).await?, Some(3));
                    owner
                        .states
                        .test_owner_time
                        .store(9_000_001, Ordering::Relaxed);
                    quests.run_due_scripts().await;
                    assert_eq!(
                        stage(h, EXAM).await?,
                        Some(4),
                        "the second credit must survive a late owner cycle"
                    );
                    eprintln!(
                        "PG_EXECUTED gnomedix_late_first_cycle_preserves_the_second_examination_step"
                    );
                    Ok(())
                })
            },
        )
    })
}
