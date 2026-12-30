//! Apply access to existing spawn points without adding or duplicating sources.
use crate::foundation::{CarrierError, ChannelRuntimeV1, MovementLocalPosition};
use oteryn_gameplay_entities::carrier::WorldSpawnProjection;
use oteryn_gameplay_world_change::counter::ordered_use::{State, mummy};

pub struct RewardSpawns {
    generation: u64,
    after_defeat: bool,
    profile: Option<(i64, bool)>,
    binding: &'static mummy::Bindings,
}

impl RewardSpawns {
    pub fn new(
        runtime: &ChannelRuntimeV1,
        state: State,
        day: &oteryn_gameplay_world_change::daily::DailyWorldChanges,
    ) -> Result<Self, CarrierError> {
        let binding = mummy::bindings().ok_or(CarrierError::InvalidSpawnDefinition)?;
        let profile = if state.opened_ms.is_some() {
            let policy = runtime.companion_policy(&binding.reward)?;
            Some((policy.maximum_health, policy.blocked_by_nearby_players))
        } else {
            None
        };
        Ok(Self {
            after_defeat: day.after_ordered_boss,
            generation: day
                .reset_epoch
                .checked_add(1)
                .ok_or(CarrierError::InvalidSpawnDefinition)?,
            profile,
            binding,
        })
    }

    pub fn point(&self, base: &str, at: MovementLocalPosition) -> Option<WorldSpawnProjection> {
        // Fandom Horestis Tomb and the five creature articles identify these
        // species as tomb-exclusive undead. Leave unrelated spawn points alone.
        if self.after_defeat && self.binding.undead.iter().any(|key| key == base) {
            return Some(WorldSpawnProjection {
                change_key: mummy::KEY.to_owned(),
                generation: self.generation,
                creature: None,
            });
        }
        if base != self.binding.reward
            || !self.binding.reward_homes.contains(&(at.x, at.y, at.floor))
        {
            return None;
        }
        Some(WorldSpawnProjection {
            change_key: mummy::KEY.to_owned(),
            generation: self.generation,
            creature: self
                .profile
                .map(|(health, blocked)| (base.to_owned(), health, blocked)),
        })
    }
}
