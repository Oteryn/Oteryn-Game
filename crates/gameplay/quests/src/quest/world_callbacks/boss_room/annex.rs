//! An entrance in the main hall and the chamber its guardian seals.
use super::{Deserialize, EncounterMonster, Position, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Annex {
    pub entry: Position,
    pub min: Position,
    pub max: Position,
    pub guardian: String,
}

impl Annex {
    pub(super) fn valid(
        &self,
        monsters: &[EncounterMonster],
        inside: &dyn Fn(Position) -> bool,
    ) -> bool {
        inside(self.entry)
            && inside(self.min)
            && inside(self.max)
            && self.min.floor == self.max.floor
            && monsters.iter().any(|m| {
                m.creature == self.guardian
                    && m.position.floor == self.min.floor
                    && (self.min.x..=self.max.x).contains(&m.position.x)
                    && (self.min.y..=self.max.y).contains(&m.position.y)
            })
    }
}
