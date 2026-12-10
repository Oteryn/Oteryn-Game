use std::time::Duration;

use super::super::source_boss_handoff_fixtures::with_client_peer;
use super::{Case, Harness, TestResult, debug, settle, writes};
use crate::gameplay_transport::{
    ComposedFreshAdmission, connection::AdmittedSession, quest_log::QuestLogLines,
};
use oteryn_dev_client::client_runtime::quest_log::{
    QuestListEntry, QuestLogQuery, QuestRefusal, QuestState, STATE_DOMAIN_QUEST_LOG,
    encode_quest_log_query, send,
};
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
};
use oteryn_session::{CommandStatus, SessionEvent};

const QUEST: &str = "oteryn:quest.a_father_s_burden_quest";

#[test]
fn client_e2e_w15a_started_quest_list_and_unknown_quest_refusal() -> TestResult {
    settle(
        "client_e2e_w15a_started_quest_list_and_unknown_quest_refusal",
        Case::ClientLog,
    )
}

pub(super) fn configure(owner: &mut ComposedFreshAdmission<'_, '_, '_>) -> TestResult<u32> {
    let state = load_embedded_quest_state("content-1").map_err(debug)?;
    let log = load_embedded_quest_log(&state)?.content;
    let index = log
        .active()
        .quests()
        .iter()
        .position(|quest| quest.key == QUEST)
        .ok_or("A Father's Burden journal")?;
    owner.quest_log_content = Some(QuestLogLines::new(log).ok_or("journal bounds")?);
    Ok(index.try_into()?)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    quest_index: u32,
) -> TestResult {
    with_client_peer(owner, admitted, async |mut peer| {
        let mut journal = QuestState::from_snapshot(
            peer.selected_capabilities(),
            peer.gated_snapshot(STATE_DOMAIN_QUEST_LOG),
        )
        .map_err(debug)?;
        let payload = journal.command(&QuestLogQuery::List).map_err(debug)?;
        let result = send(&mut peer, &payload).await?;
        assert_eq!(result.status, CommandStatus::Accepted);
        journal
            .record_result(result.status, &result.payload)
            .map_err(debug)?;
        peer.service_liveness(Duration::from_millis(250)).await?;
        for event in peer.take_events() {
            if let SessionEvent::QuestLog(delta) = event {
                journal.apply(&delta).map_err(debug)?;
            }
        }
        assert!(journal.list.contains(&QuestListEntry {
            quest_index,
            completed: false
        }));
        let before = journal.log.clone();
        assert_eq!(writes(h).await?, (1, 1, 1, 1, 1));

        let query = QuestLogQuery::Quest {
            quest_index: quest_index + 10_000,
        };
        assert_eq!(journal.command(&query), Err(QuestRefusal::UnknownQuest));
        let refused = send(&mut peer, &encode_quest_log_query(&query).map_err(debug)?).await?;
        assert_eq!(refused.status, CommandStatus::Rejected);
        journal
            .record_result(refused.status, &refused.payload)
            .map_err(debug)?;
        peer.service_liveness(Duration::from_millis(250)).await?;
        assert!(
            peer.take_events()
                .iter()
                .all(|event| !matches!(event, SessionEvent::QuestLog(_)))
        );
        assert_eq!(journal.refusal, Some(QuestRefusal::Rejected));
        assert_eq!(journal.log, before);
        assert_eq!(writes(h).await?, (1, 1, 1, 1, 1));
        Ok(())
    })
    .await?;
    Ok(())
}
