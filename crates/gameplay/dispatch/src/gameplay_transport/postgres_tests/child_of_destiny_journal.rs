use std::collections::BTreeMap;
use std::sync::Arc;

use crate::domain::CharacterRevision;
use crate::durability::quest_state::{CommittedQuestTransition, QuestCause, QuestStateCopy};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::quest_log::{
    QuestLogContinuity, QuestLogLines, QuestLogObservation, QuestLogSource, QuestLogState,
};
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
};
use oteryn_protocol_oteryn::quest_log::{QuestLogQuery, QuestLogView, decode_quest_log};

use super::TestResult;
use super::fixture::debug;

#[test]
fn child_of_destiny_journal_dispatch_follows_training_receipts() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| exercise_journal().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "Child of Destiny journal worker panicked")?
        .map_err(Into::into)
}

fn exercise_journal() -> TestResult {
    const QUEST: &str = "oteryn:quest.authored.child_of_destiny_quest";
    const REVISION: &str = "child-of-destiny-journal";
    let lowered = load_embedded_quest_state(REVISION).map_err(debug)?;
    let catalogue = lowered.catalogue();
    let hash = catalogue
        .definition_hash(QUEST)
        .ok_or("Child of Destiny definition")?;
    let journal = load_embedded_quest_log(&lowered)?;
    let index = journal
        .content
        .active()
        .quests()
        .iter()
        .position(|quest| quest.key == QUEST)
        .ok_or("Child of Destiny journal")?;
    let query = QuestLogQuery::Quest {
        quest_index: u32::try_from(index)?,
    };
    let content = QuestLogLines::new(journal.content).ok_or("journal line bounds")?;
    let mut continuity = QuestLogContinuity::FRESH;
    let mut dispatch = QuestLogState::default();
    let mut copy = QuestStateCopy::default();
    let observation = |copy: &QuestStateCopy, version| {
        QuestLogObservation::Changed(QuestLogSource {
            content: content.clone(),
            copy: Arc::new(copy.clone()),
            version,
            map_marks: Vec::new(),
        })
    };
    assert!(
        dispatch
            .query(&mut continuity, &query, observation(&copy, 0))
            .is_none()
    );

    let mut tracks = BTreeMap::new();
    let fence = super::fixture::fence(1)?;
    let lesson_keys = [
        "oteryn:quest-reward/engenc-child-s1",
        "oteryn:quest-transition/native-kills/engenc-child-s2",
        "oteryn:quest-transition/native-hits/engenc-child-s3",
        "oteryn:quest-transition/native-hits/engenc-child-s4",
        "oteryn:quest-reward/engenc-child-s5",
        "oteryn:quest-reward/engenc-child-s6",
    ];
    let mut previous_text = String::new();
    for (offset, key) in lesson_keys.into_iter().enumerate() {
        let version = u64::try_from(offset)? + 1;
        let transition = catalogue.transition(key).ok_or(key)?;
        let changes = catalogue.evaluate(transition, &tracks, 0).map_err(debug)?;
        for change in &changes {
            tracks.insert(change.track.clone(), change.after);
        }
        let command = CommandRef::new(
            fence.game_session_id,
            CommandId::new(version).map_err(debug)?,
        );
        assert!(copy.apply(&CommittedQuestTransition {
            character_id: fence.character_id,
            cause: QuestCause::Command(command),
            transition_key: key.into(),
            quest_key: QUEST.into(),
            original_character_revision: CharacterRevision::new(version).map_err(debug)?,
            committed_character_revision: CharacterRevision::new(version + 1).map_err(debug)?,
            pinned_content_revision: REVISION.into(),
            definition_hash: hash,
            completes: transition.completes,
            changes,
            experience: None,
            hoard_reward: None,
            reward_roll: None,
        }));
        let payload = dispatch
            .query(&mut continuity, &query, observation(&copy, version))
            .ok_or("visible training journal")?
            .map_err(debug)?
            .payload;
        let Some(QuestLogView::Line(line)) = decode_quest_log(&payload).map_err(debug)?.view else {
            return Err("missing training journal line".into());
        };
        assert_eq!(line.completed, offset + 1 == lesson_keys.len());
        assert_eq!(line.missions.len(), 1);
        let mission = line.missions.into_iter().next().ok_or("training mission")?;
        assert_eq!(mission.done, line.completed);
        assert!(!mission.text.is_empty());
        assert_ne!(mission.text, previous_text);
        previous_text = mission.text;
    }
    Ok(())
}
