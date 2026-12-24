//! Shared read-only occupancy evidence for path costs, collected once while the owner is held.
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, MovementLocalPosition};

/// Every visible actor within `reach` tiles of `centre`, on every floor, and possibly some
/// farther ones.
pub fn standing_around(
    runtime: &ChannelRuntimeV1,
    centre: MovementLocalPosition,
    reach: i32,
) -> Vec<(ExactActorRef, MovementLocalPosition)> {
    let reach = u16::try_from(reach.unsigned_abs()).unwrap_or(u16::MAX);
    let visible = runtime.visible_entities_near(centre, reach);
    visible
        .creatures
        .iter()
        .chain(&visible.npcs)
        .chain(&visible.players)
        .map(|other| (other.actor, other.position))
        .collect()
}

/// One occupancy cut under the held runtime lock, shared by all tiles of one search.
pub struct PathOccupancy {
    counts: std::collections::BTreeMap<(i32, i32, i16), usize>,
}
impl PathOccupancy {
    /// For a search from `start` that asks for no tile beyond `distance` (Chebyshev).
    pub fn around(runtime: &ChannelRuntimeV1, start: MovementLocalPosition, distance: i32) -> Self {
        let mut counts = std::collections::BTreeMap::new();
        for (_, at) in standing_around(runtime, start, distance) {
            *counts.entry((at.x, at.y, at.floor)).or_default() += 1;
        }
        Self { counts }
    }
    /// For the default bounds of a creature's search, to the `exact` cell or next to it.
    pub fn for_creature(
        runtime: &ChannelRuntimeV1,
        start: MovementLocalPosition,
        exact: bool,
    ) -> Self {
        let distance = super::default_search_bounds(exact, false).distance;
        Self::around(runtime, start, distance)
    }
    pub fn extra_cost(
        &self,
        at: MovementLocalPosition,
        own_position: MovementLocalPosition,
    ) -> u32 {
        if self
            .counts
            .get(&(at.x, at.y, at.floor))
            .copied()
            .unwrap_or(0)
            > usize::from(at == own_position)
        {
            super::CREATURE_COST
        } else {
            0
        }
    }
}
