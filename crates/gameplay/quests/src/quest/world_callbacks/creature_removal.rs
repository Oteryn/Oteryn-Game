//! Administrative removal selects live monsters in an authored, single-floor area.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CreatureRemoval {
    pub minimum: Position,
    pub maximum: Position,
    /// Empty selects every monster in the area.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub creatures: Vec<String>,
}

impl CreatureRemoval {
    pub fn contains(&self, position: Position) -> bool {
        self.minimum.floor == position.floor
            && (self.minimum.x..=self.maximum.x).contains(&position.x)
            && (self.minimum.y..=self.maximum.y).contains(&position.y)
    }

    fn valid(&self) -> bool {
        (-15..=0).contains(&self.minimum.floor)
            && self.minimum.floor == self.maximum.floor
            && self
                .maximum
                .x
                .checked_sub(self.minimum.x)
                .is_some_and(|span| span < 64)
            && self
                .maximum
                .y
                .checked_sub(self.minimum.y)
                .is_some_and(|span| span < 64)
            && self.creatures.len() <= MAX_EFFECTS
            && self.creatures.iter().collect::<BTreeSet<_>>().len() == self.creatures.len()
            && self.creatures.iter().all(|key| {
                key.strip_prefix("oteryn:creature.")
                    .is_some_and(|tail| !tail.is_empty())
                    && super::super::valid_quest_key(key)
            })
    }
}

pub(super) fn valid(callback: &Callback) -> bool {
    callback
        .effects
        .creature_removal
        .as_ref()
        .is_none_or(|removal| {
            callback.actor_kind == ActorKind::Player
                && callback.effects.scene.is_none()
                && callback.effects.encounter.is_none()
                && callback.effects.party_transfer.is_none()
                && callback.effects.reward_door.is_none()
                && removal.valid()
        })
}
