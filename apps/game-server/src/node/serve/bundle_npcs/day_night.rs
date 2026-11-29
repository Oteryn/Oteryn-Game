use crate::foundation::MovementLocalPosition;
use crate::map::{facts::BundleFacts, overlay::TilePos};

// Crystal 201189f8: spawns_npc_by_time.lua:150-170 and utils_definitions.hpp:66.
pub(super) const ARRIVAL_DELAY_MS: u64 = 5_000;
pub(super) const TELEPORT_EFFECT: u16 = 11;

#[derive(Debug, Default)]
pub(super) struct Transition {
    day: Option<bool>,
    arrival_at: Option<u64>,
}

impl Transition {
    pub(super) fn observe(&mut self, day: bool, now: u64) {
        if self
            .day
            .replace(day)
            .is_some_and(|previous| previous != day)
        {
            self.arrival_at = Some(now + ARRIVAL_DELAY_MS);
        }
    }

    pub(super) fn pending_arrival(&self, now: u64) -> Option<u64> {
        self.arrival_at.filter(|deadline| now < *deadline)
    }

    pub(super) fn departure(&self, effects: Option<&BundleFacts>, position: MovementLocalPosition) {
        if let (Ok(x), Ok(y), Some(floor)) = (
            u16::try_from(position.x),
            u16::try_from(position.y),
            i8::try_from(position.floor).ok().and_then(i8::checked_neg),
        ) {
            self.effect(effects, TilePos { x, y, floor });
        }
    }

    pub(super) fn effect(&self, effects: Option<&BundleFacts>, at: TilePos) {
        if self.arrival_at.is_some()
            && let Some(effects) = effects
        {
            effects.emit_movement_effect(at, TELEPORT_EFFECT);
        }
    }
}
