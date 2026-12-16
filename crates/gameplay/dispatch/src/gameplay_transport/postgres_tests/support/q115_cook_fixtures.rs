use super::fixture::debug;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest};
use crate::foundation::{CommandId, CommandRef};
use std::sync::Arc;

pub(super) const SCENARIO: &str = "q115-cook";

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    authority: &ReconciledCharacterAuthority<'_, '_>,
) -> TestResult {
    let session = admitted.game_session_id;
    let catalogue = owner.quest_catalogue.as_ref().ok_or("quest catalogue")?;
    let commit = async |name: &str, number| -> TestResult<_> {
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(|()| "quest fence")?
            .ok_or("quest fence")?;
        let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
        Ok(slot
            .commit_quest_transition(
                owner.root,
                authority,
                owner.holder,
                fence,
                QuestTransitionRequest {
                    transition_key: format!("oteryn:quest-reward/authored-cook/{name}"),
                    cause: QuestCause::Command(CommandRef::new(
                        session,
                        CommandId::new(number).map_err(debug)?,
                    )),
                },
                Arc::clone(catalogue),
            )
            .await
            .map_err(debug)?)
    };
    let QuestTransitionOutcome::Committed(first) = commit("accept", 8100).await? else {
        return Err("Cook acceptance did not commit".into());
    };
    assert_eq!(
        first.quest_key,
        "oteryn:quest.authored.20_years_a_cook_quest"
    );
    let [story] = first.changes.as_slice() else {
        return Err("expected one Cook story change".into());
    };
    assert_eq!((story.before, story.after), (0, 1));
    let QuestTransitionOutcome::AlreadyCommitted(replay) = commit("accept", 8100).await? else {
        return Err("Cook acceptance did not replay".into());
    };
    assert_eq!(
        first.committed_character_revision,
        replay.committed_character_revision
    );
    assert!(matches!(
        commit("s7", 8101).await?,
        QuestTransitionOutcome::Refused(oteryn_gameplay_quests::quest::QuestRefusal::StageMismatch)
    ));
    Ok(())
}
