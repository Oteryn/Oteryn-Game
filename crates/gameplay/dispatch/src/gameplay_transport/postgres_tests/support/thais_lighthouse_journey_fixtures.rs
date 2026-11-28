use super::fixture::{Harness, debug, id};
use super::quest_world_callbacks_fixtures::wire;
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, SessionContinuity, TestResult};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::gameplay_transport::connection::{ControllerBinding, LogoutReply};
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::gameplay_transport::quest_log::{QUEST_LOG_QUERY_WINDOW, QuestLogObservation};
use oteryn_protocol_oteryn::logout::LogoutResult;
use oteryn_protocol_oteryn::quest_log::{
    COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
    encode_quest_log_query,
};

pub(super) async fn relog(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    old: AdmittedSession,
    h: &Harness,
) -> TestResult<AdmittedSession> {
    assert_eq!(
        owner.logout_session(old).await,
        LogoutReply::Result(LogoutResult::Accepted)
    );
    let session = super::full_world_support::relogin(h).await?;
    assert_ne!(session, old.game_session_id);
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let fence = super::death_ml_loss_composed_fixtures::current_fence(owner, session).await?;
    assert_eq!(
        fence.character_lease_generation,
        old.item_fence
            .ok_or("old fence")?
            .character_lease_generation
            + 1
    );
    let position = owner.read_admission_position(fence).await.map_err(debug)?;
    assert!(matches!(position, AdmissionPosition::Stored(_)));
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let slot = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(slot).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        owner
            .initialize_admitted_position(&mut runtime, actor, session, &position)
            .await
            .map_err(debug)?;
        actor
    };
    assert!(owner.track_restored(session, actor, &position, fence));
    let mut successor = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        controller: Some(ControllerBinding {
            transport: current.current_transport().ok_or("successor transport")?,
            account_id: id(40),
        }),
        item_fence: Some(fence.item_fence()),
        continuity: SessionContinuity {
            connection_generation: current.current_connection_generation().get(),
            selected_capabilities: old.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        ..old
    };
    owner.admit_progression_session(&mut successor).await;
    owner.admit_quest_session(&successor).await;
    deps.initialize_player(owner, actor, session).await;
    Ok(successor)
}

/// Script-only quests retain durable state but have no player-facing journal line.
pub(super) async fn assert_script_only_log(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
    journal_index: Option<usize>,
) -> TestResult {
    // The copied window lets the test wait for the same budget the real command uses.
    tokio::time::timeout(QUEST_LOG_QUERY_WINDOW * 2, async {
        let mut poll = tokio::time::interval(QUEST_LOG_QUERY_WINDOW / 20);
        loop {
            let mut budget = player.continuity.quest_log.queries;
            if budget.admit(tokio::time::Instant::now()) {
                break;
            }
            poll.tick().await;
        }
    })
    .await?;
    let command = player.continuity.next_command_id;
    let query = encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?;
    let reply = wire(owner, player, command, COMMAND_TYPE_QUEST_LOG_QUERY, query).await?;
    let Some(QuestLogView::List(entries)) = decode_quest_log(&reply).map_err(debug)?.view else {
        return Err("missing quest log list".into());
    };
    assert!(
        entries
            .iter()
            .all(|entry| Some(entry.quest_index as usize) != journal_index)
    );
    Ok(())
}

pub(super) async fn assert_completed_session_quest(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: &AdmittedSession,
    quest: &str,
) -> TestResult {
    let observation = owner
        .quest_log_observation(
            player.runtime_actor.ok_or("relogged actor")?,
            player.game_session_id,
            None,
        )
        .await;
    let QuestLogObservation::Changed(source) = observation else {
        return Err("fresh session has no quest log projection".into());
    };
    assert!(
        source
            .copy
            .quest_state(quest)
            .is_some_and(|state| state.completed)
    );
    Ok(())
}
