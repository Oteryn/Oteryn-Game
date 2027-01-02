//! Crystal 201189f the_primal_menace.lua:156-347: the actual Instance owner's
//! cadence schedules source beasts/pods and retires beasts into Fungosaurus.
use super::ComposedFreshAdmission;
use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, MovementLocalPosition};

#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::primal_menace::closest_free;

pub(super) fn spawn_creature(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut ChannelRuntimeV1,
    key: &str,
    position: MovementLocalPosition,
) -> Option<ExactActorRef> {
    oteryn_gameplay_dispatch_quests::gameplay_transport::primal_menace::spawn_creature(
        &owner.quests(),
        runtime,
        key,
        position,
    )
}

#[cfg(test)]
pub(super) fn spawn_fungosaurus_from_pod(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut ChannelRuntimeV1,
    position: MovementLocalPosition,
) -> Option<ExactActorRef> {
    oteryn_gameplay_dispatch_quests::gameplay_transport::primal_menace::spawn_fungosaurus_from_pod(
        &owner.quests(),
        runtime,
        position,
    )
}

pub(super) fn hazard_drops(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut ChannelRuntimeV1,
    now_ms: u64,
) {
    oteryn_gameplay_dispatch_quests::gameplay_transport::primal_menace::hazard_drops(
        &owner.quests(),
        runtime,
        now_ms,
    );
}

pub(super) fn tick(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    content: &NativeGameplayState,
    now_ms: u64,
) {
    oteryn_gameplay_dispatch_quests::gameplay_transport::primal_menace::tick(
        &owner.quests(),
        runtime,
        room,
        content,
        now_ms,
    );
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    #[test]
    fn source_free_tile_takes_the_first_ring_and_the_tile_nearest_the_player() {
        let at = |x, y| MovementLocalPosition { x, y, floor: 13 };
        let around = at(100, 100);
        // Ring order breaks ties: the walk goes north from the south-west corner.
        assert_eq!(closest_free(around, around, |_| true), Some(at(99, 100)));
        assert_eq!(
            closest_free(around, at(105, 95), |_| true),
            Some(at(101, 99))
        );
        // A nearer tile on an outer ring loses to the first ring with any free tile.
        let free = |tile: MovementLocalPosition| tile == at(99, 101) || tile == at(102, 100);
        assert_eq!(closest_free(around, at(105, 100), free), Some(at(99, 101)));
        assert_eq!(closest_free(around, around, |tile| tile == around), None);
        assert_eq!(
            closest_free(around, around, |tile| tile == at(105, 100)),
            None
        );
    }
}
