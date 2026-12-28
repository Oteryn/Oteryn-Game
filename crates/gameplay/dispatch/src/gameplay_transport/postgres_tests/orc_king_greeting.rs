use super::classic_quests_fixtures::{install, talk};
use super::fixture::{Harness, debug};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::foundation::ControlLossMark;
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::session_ingress::{CommandAction, SessionCommandStream};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};

const NPC: &str = "oteryn:npc.the_orc_king";
const TRACK: &str = "oteryn:quest-progress/orc-fortress/king-greeted";
const AMBUSH: &str = "Arrrrgh! A dirty paleskin! To me my children! Kill them my guards!";

#[test]
fn orc_king_first_greeting_claims_personal_flag_and_ambushes_only_once() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    super::kill_reward_e2e_fixtures::scenario_thread::run("orc-king-first-greeting", || {
        super::quest_world_callbacks_fixtures::npc_scenario(
            Position {
                x: 33294,
                y: 31677,
                floor: -15,
            },
            |owner, admitted, harness| Box::pin(exercise(owner, admitted, harness)),
        )
    })
}

#[test]
fn a_greeting_recovered_after_a_disconnect_ambushes_once_control_is_back() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    super::kill_reward_e2e_fixtures::scenario_thread::run("orc-king-disconnected", || {
        super::quest_world_callbacks_fixtures::npc_scenario(
            Position {
                x: 33294,
                y: 31677,
                floor: -15,
            },
            |owner, admitted, _| Box::pin(disconnected(owner, admitted)),
        )
    })
}

async fn creatures(owner: &ComposedFreshAdmission<'_, '_, '_>) -> TestResult<usize> {
    let runtime = owner.runtime.lock().await;
    Ok(runtime.current_live_creature_census().map_err(debug)?.len())
}

async fn disconnected(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult {
    let session = admitted.game_session_id;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    owner.quest_catalogue = Some(super::quest_container_chests_fixtures::embedded_catalogue()?);
    owner.refresh_quest_session(session, false).await;
    let [king] = install(owner, admitted, [NPC]).await?;
    let before = creatures(owner).await?;
    let id = admitted.continuity.next_command_id;
    owner
        .states
        .npc_conversations
        .fixture_interrupt_quest_dialogue_commit(session, id)?;
    let item_fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?
        .item_fence();
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    let commands = &owner.states.command_ingress;
    commands.admit(session);
    let mut stream = SessionCommandStream::open(Some(commands), admitted).ok_or("stream")?;
    assert!(matches!(
        stream.begin(
            id,
            admitted.continuity.connection_generation,
            admitted.continuity.server_sequence,
            false,
        ),
        Ok(CommandAction::Execute)
    ));
    let lost = owner
        .npc_talk(
            actor,
            UseCommand {
                game_session_id: session,
                command_id: id,
                item_fence: Some(item_fence),
            },
            NpcTalkIntent {
                npc_actor: king,
                text: "hi".into(),
            },
        )
        .await;
    assert!(lost.unknown);
    drop(stream);

    let mark = ControlLossMark {
        epoch: 1,
        grace_deadline: i64::MAX,
    };
    owner
        .runtime
        .lock()
        .await
        .record_control_loss(actor, session, mark)
        .map_err(debug)?;
    assert!(owner.prepare_quest_dialogue_resume(session).await);
    assert_eq!(creatures(owner).await?, before, "nobody is there to ambush");
    owner
        .runtime
        .lock()
        .await
        .restore_control(actor, session, mark.epoch)
        .map_err(debug)?;
    assert!(owner.prepare_quest_dialogue_resume(session).await);
    assert_eq!(creatures(owner).await?, before + 8);
    assert!(owner.states.chat.engaged(session).is_none());
    assert!(owner.prepare_quest_dialogue_resume(session).await);
    assert_eq!(creatures(owner).await?, before + 8, "the wave comes once");
    Ok(())
}

async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    harness: &Harness,
) -> TestResult {
    owner.quest_catalogue = Some(super::quest_container_chests_fixtures::embedded_catalogue()?);
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let [king] = install(owner, admitted, [NPC]).await?;
    let before = owner
        .runtime
        .lock()
        .await
        .current_live_creature_census()
        .map_err(debug)?
        .len();

    owner
        .states
        .npc_conversations
        .fixture_interrupt_quest_dialogue_commit(admitted.game_session_id, 6301)?;
    let item_fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?
        .item_fence();
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: 6301,
        item_fence: Some(item_fence),
    };
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let lost = owner
        .npc_talk(
            actor,
            command,
            NpcTalkIntent {
                npc_actor: king,
                text: "hi".into(),
            },
        )
        .await;
    assert!(lost.unknown && lost.conversation.is_none());
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .current_live_creature_census()
            .map_err(debug)?
            .len(),
        before
    );
    let recovered = owner
        .resume_npc_bank(actor, command)
        .await
        .ok_or("retained greeting")?;
    assert_eq!(recovered.disposition, NpcIntentDisposition::Ok);
    assert!(!recovered.unknown);
    let greeting = recovered.conversation.ok_or("ambush reply")?;
    assert_eq!(greeting.lines, [AMBUSH]);
    assert!(greeting.open.is_none());
    assert!(
        owner
            .states
            .chat
            .engaged(admitted.game_session_id)
            .is_none()
    );
    let value: i64 =
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(TRACK)
            .fetch_one(&harness.pool)
            .await?;
    assert_eq!(value, 1);
    let spawned = owner
        .runtime
        .lock()
        .await
        .current_live_creature_census()
        .map_err(debug)?
        .len();
    assert_eq!(spawned, before + 8);

    assert_ne!(talk(owner, admitted, king, 6302, "hi").await?, [AMBUSH]);
    assert!(
        owner
            .states
            .chat
            .engaged(admitted.game_session_id)
            .is_some()
    );
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .current_live_creature_census()
            .map_err(debug)?
            .len(),
        spawned
    );
    Ok(())
}
