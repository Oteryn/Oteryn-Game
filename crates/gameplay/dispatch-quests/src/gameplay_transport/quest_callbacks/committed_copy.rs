//! Reuse questl2b be6626b4: the next command observes a committed world stage.

use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::quest_state::CommittedQuestTransition;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_quests::quest::world_callbacks::Callback;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HoardTreasures {
    pub descriptions: std::collections::HashMap<String, String>,
}

// Malformed embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static HOARD_TREASURES: std::sync::LazyLock<HoardTreasures> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/hoard-treasures.json"
    ))
    .expect("invalid embedded hoard-treasures")
});

#[test]
pub fn hoard_treasures_loads() {
    assert!(
        !HOARD_TREASURES.descriptions.is_empty()
            && HOARD_TREASURES
                .descriptions
                .values()
                .all(|value| !value.is_empty())
    );
}

pub fn hoard_message(item: &str) -> Option<String> {
    let treasure = HOARD_TREASURES.descriptions.get(item)?;
    Some(format!(
        "It is impossible to take along all of the treasures here. But you pick out {treasure}"
    ))
}

/// Encounter publication immediately captures the committed entry for scoped death credit.
pub fn requires_encounter_copy(callback: &Callback) -> bool {
    callback.key == oteryn_gameplay_quests::quest::koshei_amulet::TOMB_ENTRY
        || (callback.requires_durable_commit() && callback.effects.encounter.is_some())
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// A death can advance the Character revision without changing its quest tracks.
    /// Encounter credit needs a coherent predecessor before applying an entry receipt.
    pub async fn prepare_encounter_quest_copy(&self, fence: CurrentCharacterGameplayFence) -> bool {
        let version = {
            let Ok(sessions) = self.states.quest_sessions.lock() else {
                return false;
            };
            let Some(entry) = sessions.get(&fence.game_session_id) else {
                return false;
            };
            if entry
                .copy
                .as_ref()
                .and_then(|copy| copy.character_revision())
                == Some(fence.expected_character_revision)
            {
                return true;
            }
            entry.version
        };
        let Ok(copy) = self
            .root
            .read_character_quest_state(self.character, fence.character_id)
            .await
        else {
            return false;
        };
        if copy.character_revision() != Some(fence.expected_character_revision) {
            return false;
        }
        let Ok(mut sessions) = self.states.quest_sessions.lock() else {
            return false;
        };
        let Some(entry) = sessions.get_mut(&fence.game_session_id) else {
            return false;
        };
        if entry.version != version {
            return entry
                .copy
                .as_ref()
                .and_then(|copy| copy.character_revision())
                == Some(fence.expected_character_revision);
        }
        let Some(next) = version.checked_add(1) else {
            return false;
        };
        entry.copy = Some(copy);
        entry.version = next;
        true
    }

    pub fn apply_committed_quest_copy(
        &self,
        session: GameSessionId,
        fresh: bool,
        committed: &CommittedQuestTransition,
    ) {
        if let Ok(mut sessions) = self.states.quest_sessions.lock()
            && let Some(entry) = sessions.get_mut(&session)
        {
            entry.copy = entry.copy.take().and_then(|mut copy| {
                // Recovered receipts cannot replace a newer session snapshot.
                if !fresh
                    && copy.character_revision() != Some(committed.original_character_revision)
                {
                    return Some(copy);
                }
                let next = entry.version.checked_add(1)?;
                if !copy.apply(committed) {
                    return None;
                }
                entry.version = next;
                Some(copy)
            });
        }
    }
}
