//! The player candidates of one pass by tile area, so a creature looks only at the players near
//! it and not at every player of the Channel.

use super::targeting::{self, TargetCandidate};
use crate::foundation::MovementLocalPosition;
use std::collections::HashMap;

/// Side of an area in tiles: at least the reach of every view a creature perceives through, 18
/// for the native 23 x 23 view with its shift of one tile per floor, so the players within it
/// stand in the creature's area or in one of the eight around it.
const AREA_TILES: i32 = 18;

fn area(at: MovementLocalPosition) -> (i32, i32) {
    (at.x.div_euclid(AREA_TILES), at.y.div_euclid(AREA_TILES))
}

#[derive(Debug, Default)]
pub(super) struct NearPlayers(HashMap<(i32, i32), Vec<TargetCandidate>>);

impl NearPlayers {
    pub(super) fn new(players: impl IntoIterator<Item = TargetCandidate>) -> Self {
        let mut areas = HashMap::<_, Vec<TargetCandidate>>::new();
        for player in players {
            areas.entry(area(player.position)).or_default().push(player);
        }
        Self(areas)
    }

    /// Every player a creature at `at` can perceive, and some farther ones.
    pub(super) fn around(
        &self,
        at: MovementLocalPosition,
    ) -> impl Iterator<Item = &TargetCandidate> {
        let (x, y) = area(at);
        (-1..=1)
            .flat_map(move |dx| (-1..=1).map(move |dy| (x + dx, y + dy)))
            .filter_map(|key| self.0.get(&key))
            .flatten()
    }

    pub(super) fn any_perceived(&self, native: bool, at: MovementLocalPosition) -> bool {
        self.around(at)
            .any(|player| targeting::perceives(native, at, player.position))
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "test fixtures name what they need")]
mod tests {
    use super::*;
    use crate::foundation::{ActorLocalId, ChannelId, ExactActorRef, WorldId};

    fn actor(index: u32) -> ExactActorRef {
        let id = |tag| [1, 144, 0, 0, 0, tag, 112, 0, 128, 0, 0, 0, 0, 0, 0, tag];
        let mut actor = ExactActorRef::transport_fixture(
            WorldId::decode(&id(1)).expect("world"),
            ChannelId::decode(&id(2)).expect("channel"),
        );
        actor.0.actor_local_id = ActorLocalId(index);
        actor
    }

    fn draw(seed: &mut u64) -> i64 {
        *seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        i64::try_from(*seed >> 33).unwrap_or_default()
    }

    fn place(seed: &mut u64, native: bool) -> MovementLocalPosition {
        let floor = i16::try_from(draw(seed) % 16).unwrap_or_default();
        MovementLocalPosition {
            x: i32::try_from(draw(seed) % 90 - 45).unwrap_or_default(),
            y: i32::try_from(draw(seed) % 90 - 45).unwrap_or_default(),
            floor: if native { -floor } else { floor },
        }
    }

    /// The look at the areas around a creature gives the same candidates in the same order as
    /// the look at every player.
    #[test]
    fn near_players_hold_everyone_a_creature_perceives() {
        let mut seed = 11;
        for native in [false, true] {
            let players = (0..400)
                .map(|index| TargetCandidate {
                    actor: actor(index),
                    position: place(&mut seed, native),
                    eligible: true,
                    invisible: false,
                    recifar_disguise: false,
                    health: 100,
                    damage: 0,
                })
                .collect::<Vec<_>>();
            let near = NearPlayers::new(players.iter().copied());
            let mut seen = 0;
            for _ in 0..500 {
                let at = place(&mut seed, native);
                let around = near.around(at).copied().collect::<Vec<_>>();
                let expected = targeting::perceive_mode(native, at, &players);
                assert_eq!(targeting::perceive_mode(native, at, &around), expected);
                assert_eq!(near.any_perceived(native, at), !expected.is_empty());
                seen += expected.len();
            }
            assert!(seen > 0, "the worlds hold perceived players");
        }
    }
}
