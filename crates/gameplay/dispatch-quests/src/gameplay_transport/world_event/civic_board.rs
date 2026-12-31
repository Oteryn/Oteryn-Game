//! Read the same closed period as the election routes and the voting clerk.
use super::{QuestHost, QuestOwner};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use std::{borrow::Cow, collections::BTreeMap, sync::LazyLock};

#[derive(serde::Deserialize)]
pub(super) struct Board {
    items: Vec<String>,
    messages: BTreeMap<String, BTreeMap<String, String>>,
}

pub(super) fn matching(matches_item: impl Fn(&str) -> bool) -> Option<&'static Board> {
    static BOARD: LazyLock<Option<Board>> = LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/encounters/world-changes/civic-board.json"
        ))
        .ok()
    });
    BOARD
        .as_ref()
        .filter(|board| board.items.iter().any(|key| matches_item(key)))
}

impl Board {
    pub(super) async fn lines(
        &'static self,
        owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
        fence: CurrentCharacterItemFence,
    ) -> Option<Vec<Cow<'static, str>>> {
        let current = owner
            .current_quest_fence(fence.game_session_id)
            .await
            .ok()??;
        (current.item_fence() == fence).then_some(())?;
        let results = owner
            .root
            .observe_civic_results(owner.character, owner.holder, current)
            .await
            .ok()?;
        results
            .into_iter()
            .filter_map(|(topic, winner)| self.messages.get(topic).map(|lines| lines.get(winner)))
            .map(|line| line.map(|text| Cow::Borrowed(text.as_str())))
            .collect()
    }
}
