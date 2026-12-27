//! Doors and walls that let a player through from both sides: the `side_passage` rows of
//! `content/quests/mechanic-tables`. No row of this kind is needed.
use super::mechanic_tables::{self, Key, leaked};
use super::world_callbacks::Position;
use serde::Deserialize;

const MAX_SHIFT: u16 = 8;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    X,
    Y,
}

/// The USE of `callback` puts the player `shift` tiles behind the used object, on the far side
/// along `axis`. The landing keeps the other coordinate of the object, not that of the player.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SidePassage {
    #[serde(deserialize_with = "leaked")]
    pub callback: Key,
    pub axis: Axis,
    pub shift: u16,
    /// A player level with the object lands on the lower side. Without it, on the higher side.
    #[serde(default)]
    pub level_lands_lower: bool,
    pub sources: Vec<String>,
}

impl SidePassage {
    pub(super) fn check(&self) -> Result<(), String> {
        if (1..=MAX_SHIFT).contains(&self.shift) && !self.sources.is_empty() {
            Ok(())
        } else {
            Err(format!("invalid side passage {}", self.callback))
        }
    }

    /// Where a player who stands at `actor` lands. `None` from another floor.
    #[must_use]
    pub fn destination(&self, object: Position, actor: Position) -> Option<Position> {
        if actor.floor != object.floor {
            return None;
        }
        let (door, stands) = match self.axis {
            Axis::X => (object.x, actor.x),
            Axis::Y => (object.y, actor.y),
        };
        let lower = stands > door || (stands == door && self.level_lands_lower);
        let lands = if lower {
            door.checked_sub(self.shift)
        } else {
            door.checked_add(self.shift)
        }?;
        Some(match self.axis {
            Axis::X => Position { x: lands, ..object },
            Axis::Y => Position { y: lands, ..object },
        })
    }
}

#[must_use]
pub fn rows() -> &'static [SidePassage] {
    &mechanic_tables::get().side_passages
}

#[must_use]
pub fn passage(callback: &str) -> Option<&'static SidePassage> {
    rows().iter().find(|row| row.callback == callback)
}

#[cfg(test)]
#[path = "side_passages_tests.rs"]
mod tests;
