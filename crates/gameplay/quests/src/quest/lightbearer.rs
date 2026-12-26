//! The Lightbearer's authored physical sources use the ordinary World callback owner.
use super::world_callbacks::Callback;
use std::sync::OnceLock;

use crate::quest::mechanic_facts::facts;

facts!(
    "../../../../../content/quests/mechanic-facts/lightbearer.json",
    pub EVENT: str = event,
    pub QUEST: str = quest,
    pub TRACK: str = track,
    pub BASINS: usize = basins,
    PREFIX: str = prefix,
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Visit,
    Torch,
    Basin(usize),
    Reward { all: bool },
    Deed,
}

pub fn action(key: &str) -> Option<Action> {
    match key.strip_prefix(PREFIX)? {
        "entry" => Some(Action::Visit),
        "torch" => Some(Action::Torch),
        "reward" => Some(Action::Reward { all: false }),
        "all" => Some(Action::Reward { all: true }),
        "deed" => Some(Action::Deed),
        basin => {
            let (index, _) = basin.strip_prefix("basin-")?.split_once('-')?;
            let index = index.parse().ok()?;
            (index < BASINS).then_some(Action::Basin(index))
        }
    }
}

pub(super) fn annual_reward(callback: &Callback) -> bool {
    callback.quest == QUEST
        && callback.requires_world_admission
        && matches!(
            action(&callback.key),
            Some(Action::Torch | Action::Reward { .. })
        )
}

pub fn callbacks() -> Result<&'static [Callback], String> {
    static CALLBACKS: OnceLock<Result<Vec<Callback>, String>> = OnceLock::new();
    CALLBACKS
        .get_or_init(|| {
            super::world_callbacks::parse(include_str!(
                "../../../../../content/quests/world-callbacks/lightbearer.json"
            ))
        })
        .as_deref()
        .map_err(Clone::clone)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quest::{loader, world_callbacks};

    #[test]
    fn lightbearer_callbacks_are_loaded_and_have_fenced_operations() -> Result<(), String> {
        let catalogue = loader::load_embedded_quest_state("lightbearer-test")
            .map_err(|error| format!("{error:?}"))?;
        let loaded = world_callbacks::load()?;
        for callback in callbacks()? {
            assert!(loaded.contains(callback));
            if action(&callback.key).is_some() {
                assert!(callback.requires_world_admission && callback.requires_durable_commit());
                assert!(catalogue.catalogue().transition(&callback.key).is_some());
            } else {
                assert!(callback.teleport.is_some() && !callback.requires_durable_commit());
            }
        }
        assert_eq!(
            callbacks()?
                .iter()
                .filter(|c| matches!(action(&c.key), Some(Action::Basin(_))))
                .count(),
            BASINS
        );
        assert!(
            catalogue
                .catalogue()
                .transition(&format!("{PREFIX}reward"))
                .is_some_and(|t| t.completes)
        );
        Ok(())
    }
}
