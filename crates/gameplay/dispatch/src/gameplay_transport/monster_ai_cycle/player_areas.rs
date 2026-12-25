//! The players of one monster pass by tile area, so that a creature looks only at the players
//! near it and not at every player of the Channel.
//!
//! The areas are built from the pass's own census, under the runtime lock the pass holds: a
//! second copy of the positions that a writer had to keep would be one more thing to go stale.
use crate::foundation::MovementLocalPosition;
use crate::movement::interest::VisibilitySettings;
use std::collections::HashMap;

/// Side of an area in tiles: at least the reach of every view a creature is seen or sees
/// through (18 for the native 23 x 23 view, 16 for the client's reference view), so the players
/// within reach of a tile stand in its area or in one of the eight around it.
const AREA_TILES: i64 = 18;
const _: () = assert!(VisibilitySettings::REFERENCE.reach() as i64 <= AREA_TILES);

fn area(position: MovementLocalPosition) -> (i64, i64) {
    (
        i64::from(position.x).div_euclid(AREA_TILES),
        i64::from(position.y).div_euclid(AREA_TILES),
    )
}

pub(super) struct PlayerAreas {
    players: Vec<MovementLocalPosition>,
    /// Per area, the players in it and in the eight around it, in ascending index. A pass asks
    /// for every creature of the World, so the asking is one lookup and the nine are paid once
    /// per player.
    near: HashMap<(i64, i64), Vec<usize>>,
}

impl PlayerAreas {
    /// The index of a player is its place in `players`. Floors are left to the exact check.
    pub(super) fn new(players: impl IntoIterator<Item = MovementLocalPosition>) -> Self {
        let players = players.into_iter().collect::<Vec<_>>();
        let mut near = HashMap::<_, Vec<usize>>::new();
        for (index, player) in players.iter().enumerate() {
            let (x, y) = area(*player);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    near.entry((x + dx, y + dy)).or_default().push(index);
                }
            }
        }
        Self { players, near }
    }

    /// Every player within `AREA_TILES` of `position` on both axes, and some farther ones, in
    /// ascending index.
    pub(super) fn near(&self, position: MovementLocalPosition) -> &[usize] {
        self.near.get(&area(position)).map_or(&[], Vec::as_slice)
    }

    /// Whether the native view of a creature at `creature` holds any player.
    pub(super) fn any_seen_native(&self, creature: MovementLocalPosition) -> bool {
        self.near(creature).iter().any(|index| {
            self.players
                .get(*index)
                .is_some_and(|player| crate::ai_think::targeting::sees_native(creature, *player))
        })
    }
}

#[cfg(test)]
#[path = "player_areas_tests.rs"]
mod tests;
