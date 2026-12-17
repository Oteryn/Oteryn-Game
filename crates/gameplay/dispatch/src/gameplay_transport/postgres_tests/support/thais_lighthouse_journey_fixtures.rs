use super::fixture::{Harness, debug};
use super::quest_world_callbacks_fixtures::wire;
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::gameplay_transport::quest_log::QuestLogObservation;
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
    let successor = super::serpentine_tower_journey_fixtures::reconnect(owner, old, h).await?;
    let actor = successor.runtime_actor.ok_or("successor actor")?;
    deps.initialize_player(owner, actor, successor.game_session_id)
        .await;
    Ok(successor)
}

/// Script-only quests retain durable state but have no player-facing journal line.
pub(super) async fn assert_script_only_log(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
    journal_index: Option<usize>,
) -> TestResult {
    super::alawars_vault_journey_fixtures::wait_for_quest_log_query(player).await?;
    let command = player.continuity.next_command_id;
    let query = encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?;
    let reply = wire(owner, player, command, COMMAND_TYPE_QUEST_LOG_QUERY, query).await?;
    let Some(QuestLogView::List(entries)) = decode_quest_log(&reply).map_err(debug)?.view else {
        return Err("missing quest log list".into());
    };
    if let Some(index) = journal_index {
        assert!(
            entries
                .iter()
                .all(|entry| entry.quest_index as usize != index)
        );
    } else {
        assert!(entries.is_empty());
    }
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
